//! `UltraNR` (video spec §10.5, D3; research §3.12): the Spatial NR mode of Motion Effects,
//! honoured on the node that a clip's grade sends its source into first (`grade::ai::source_nr`).
//! Each picture of the clip's media is denoised before everything else is done to it: before
//! Frame Blend, Optical Flow and Speed Warp mix or move pictures, and before the composition and
//! the grade, so that every frame of such a clip is of denoised pictures.
//!
//! - **What is made**: the denoised picture D of each source frame, by `SCUNet`
//!   (`scunet_real_psnr`) of the picture as its file holds it (`media_io::coded`), kept as a made
//!   picture in the series `ultra_nr` of the media, by its source frame (settings: the model, its
//!   version and the device class). The job `ultra_nr {timeline, clip, frames?}` makes the frames
//!   of a clip that are not made yet, a frame at a time, and an export makes the one it draws
//!   there and then ([`denoised`]). A frame whose picture cannot be read is kept as an empty item:
//!   it is shown as it is read. Camera raw is not denoised: its pictures are developed on the
//!   card from their mosaic, which no model is given.
//! - **What is shown** is mixed when it is drawn, on the processor ([`mix`]): from O, the picture
//!   as read (D resized to its size where it is a proxy's, or the scaled file of Super Scale), and
//!   D, in Y'CbCr of the weights of BT.709 on their codes, `Y = O_Y + w_Y (D_Y − O_Y)` and the
//!   same of Cb and Cr by `w_C`, `w = min(1, threshold / FULL_AT)`, then NR Blend's share of O
//!   mixed back; made a picture of half floats, opaque. Linked, the chroma's threshold is the
//!   luma's. It runs in bands of rows over up to [`THREADS`] threads, and each thread that draws
//!   keeps its last [`KEPT_MOST`] results, by the item of the series and the node's settings, so
//!   that a frame drawn again (a pause, a redraw) is not mixed again.
//! - **Analyze** (`video.nr_analyze {timeline, clip, frame, patch?}`): the noise of the original's
//!   picture at a frame of the timeline, in the patch given, or in the 64 × 64 block of least
//!   gradient energy on a grid of 16 pixels, by the median absolute value of a Laplacian residual
//!   ([`analyze`]); the page writes what it finds with `set_node`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    clippy::many_single_char_names,
    reason = "pictures are counted in pixels and mixed in floats, and their channels and axes are \
              named alike but for what they are of"
)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use clavilux_ai::ranges::Ranges;
use clavilux_infer::models::frames::scunet;
use clavilux_infer::models::Run;
use clavilux_infer::{Cancel, Device, InferError, Input, Runtime};
use clavilux_media::photo::{float_of_half, half};
use clavilux_media::NativePicture;
use clavilux_model::grade::ai::{source_nr, SpatialNr};
use clavilux_model::resolve::Content;
use clavilux_model::{Clip, Id, Media, Project, Timeline, TrackKind};
use clavilux_pixels::Plane;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::play::sources::Read;
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::draw::{Found, Wanted};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::made::Picture;
use crate::video_ai::media_io::{self, Frames, FramesWant};
use crate::video_ai::store::{Encoding, Series, SeriesId, SeriesKey, StoreError};
use crate::video_ai::{Hooks, VideoParts};

/// The model that denoises, as the registry names it (§8.2).
pub const MODEL: &str = "scunet_real_psnr";

/// Its version, as the registry gives every entry of this round.
pub const VERSION: &str = "1";

/// Its file (§8.2).
const FILE: &str = "scunet_color_real_psnr_512.onnx";

/// The kind of the jobs and of the series.
pub const KIND: &str = "ultra_nr";

/// The items of a chunk of the series: one made picture (§6.3).
pub const CHUNK: u32 = 1;

/// How the items of the series are kept: as they are (§6.3).
pub const ENCODING: Encoding = Encoding::Raw;

/// The threshold at which a channel is wholly the denoised picture's (§10.5: a guess, tuned at
/// verification).
pub const FULL_AT: f64 = 25.0;

/// The most threads that a picture is mixed, resized or coded on.
pub const THREADS: usize = 8;

/// How many mixes each thread that draws keeps.
const KEPT_MOST: usize = 4;

/// How many pictures the estimate of the time left waits for (§10.5).
const ESTIMATED_AFTER: usize = 4;

/// The least time between two progresses of one stage of a job.
const TOLD_EVERY: Duration = Duration::from_millis(250);

/// The stage that the job tells while it runs the model (`video.job.progress`), which the page
/// has words for.
const STAGE: &str = "running_model";

/// The side of the block that Analyze looks for, in pixels.
const BLOCK: u32 = 64;

/// The step between two blocks that Analyze looks at, in pixels.
const GRID: u32 = 16;

/// BT.709's weight of red in luma.
pub(super) const KR: f32 = 0.2126;

/// BT.709's weight of blue in luma.
pub(super) const KB: f32 = 0.0722;

/// BT.709's weight of green in luma.
pub(super) const KG: f32 = 1.0 - KR - KB;

// ---------------------------------------------------------------------------------------------
// What the jobs of both made pictures and scaled files share
// ---------------------------------------------------------------------------------------------

/// The name of a device class, as the keys of series write it.
pub(super) fn class_of(device: Device) -> &'static str {
    match device {
        Device::Cpu => "cpu",
        Device::Gpu => "gpu",
    }
}

/// The lane of the jobs whose main model is `model`: the card where its sessions run there, else
/// the processor (§7.3).
pub(super) fn lane_of_model(parts: &VideoParts, model: &str) -> Lane {
    if parts.ai.device_of(model) == Device::Gpu {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// That `model` can be run as it is: its files for the device that it runs on are there and
/// checked (`Runtime::ready`), asked before anything is read.
///
/// # Errors
/// It is not (`model`, its id in the result, §7.1).
pub(super) fn installed(ai: &Runtime, model: &'static str) -> Result<(), JobFailure> {
    if ai.ready(model) {
        return Ok(());
    }
    Err(JobFailure {
        reason: "model",
        message: format!("{model} is not installed"),
        result: Some(json!({ "model": model })),
    })
}

/// The failure of a job whose run of `model` met `error`: `cancelled` where it was cancelled,
/// else `model`, the model named in its result.
pub(super) fn inferred(model: &str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a job that was cancelled.
pub(super) fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of an engine's own job that gives way (§7.3): it goes on from what it kept when
/// it is asked again.
pub(super) fn yielded() -> JobFailure {
    JobFailure::new(
        "yielded",
        "the job gives way: it goes on from what it made when it is asked again",
    )
}

/// The failure of a job that the engine could not read for: its words, and its data.
pub(super) fn failed(fault: Fault) -> JobFailure {
    JobFailure {
        reason: "failed",
        message: fault.message,
        result: fault.data,
    }
}

/// The failure of a job whose series could not be kept.
fn kept_failure(error: &StoreError) -> JobFailure {
    JobFailure::new("failed", error.to_string())
}

/// The media of `project` of the id `id`.
pub(super) fn media_named<'a>(project: &'a Project, id: &str) -> Option<&'a Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// Whether `media` is camera raw (its own settings of it, or read by a source of camera raw):
/// its pictures are mosaics developed on the card, which no model of this round is given.
pub(super) fn of_camera_raw(media: &Media) -> bool {
    media.raw.is_some() || media.read_by.is_some()
}

/// The threads that `rows` rows are worked on: as many as the processor runs at once, at most
/// [`THREADS`], and no more than the rows.
pub(super) fn threads_for(rows: usize) -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(THREADS)
        .min(rows)
        .max(1)
}

/// The R'G'B' of a picture of R'G'B'A, its alpha left out.
pub(super) fn rgb_of(coded: &Plane<[f32; 4]>) -> Plane<[f32; 3]> {
    Plane {
        width: coded.width,
        height: coded.height,
        data: coded
            .data
            .iter()
            .map(|&[red, green, blue, _]| [red, green, blue])
            .collect(),
    }
}

/// How long the pictures of a job took, for its share and the estimate of the time left.
pub(super) struct Timing {
    count: usize,
    done: usize,
    busy: Duration,
    after: usize,
}

impl Timing {
    /// The timing of `count` pictures, estimated once `after` are done.
    pub(super) fn new(count: usize, after: usize) -> Timing {
        Timing {
            count,
            done: 0,
            busy: Duration::ZERO,
            after,
        }
    }

    /// A picture done, which took `took`.
    pub(super) fn done(&mut self, took: Duration) {
        self.done += 1;
        self.busy += took;
    }

    /// The share done, `within` a share of the picture under way.
    pub(super) fn share(&self, within: f64) -> f64 {
        if self.count == 0 {
            return 1.0;
        }
        ((self.done as f64 + within) / self.count as f64).clamp(0.0, 1.0)
    }

    /// The seconds left, at the pace of the pictures done; none before `after` are.
    pub(super) fn eta(&self) -> Option<f64> {
        if self.done < self.after.max(1) {
            return None;
        }
        let each = self.busy.as_secs_f64() / self.done as f64;
        Some(each * self.count.saturating_sub(self.done) as f64)
    }
}

/// When the progress of a job is told: at most every [`TOLD_EVERY`] within a stage, and at once
/// where the stage changes.
#[derive(Default)]
pub(super) struct Teller {
    stage: Option<&'static str>,
    last: Option<Instant>,
}

impl Teller {
    /// Whether a progress of `stage` is to be told now; if so, it is counted as told.
    pub(super) fn due(&mut self, stage: &'static str) -> bool {
        let now = Instant::now();
        let due = self.stage != Some(stage)
            || self
                .last
                .is_none_or(|last| now.duration_since(last) >= TOLD_EVERY);
        if due {
            self.stage = Some(stage);
            self.last = Some(now);
        }
        due
    }
}

// ---------------------------------------------------------------------------------------------
// The job
// ---------------------------------------------------------------------------------------------

/// The fields of a job `ultra_nr`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// `ultra_nr`: whoever routed the job here read it.
    #[serde(rename = "kind", default)]
    _kind: Option<String>,
    timeline: Id,
    clip: Id,
    /// Source frames, first and last: the clip's own where none.
    #[serde(default)]
    frames: Option<[i64; 2]>,
}

/// The fields of `params`.
///
/// # Errors
/// Fields that the job does not take, or not of their kind (`job_fields`).
fn asked_of(params: &Value) -> Result<Asked, JobFailure> {
    Asked::deserialize(params).map_err(|error| {
        JobFailure::new(
            "job_fields",
            format!(r#"ultra_nr takes {{"timeline", "clip", "frames"?: [first, last]}}: {error}"#),
        )
    })
}

/// The settings of the series `ultra_nr` of pictures made on `device` (§6.3).
fn settings(device: Device) -> Value {
    json!({"model": MODEL, "version": VERSION, "device": class_of(device)})
}

/// The series of the denoised pictures of `media`, made on `device`.
fn series_of(media: &Media, device: Device) -> SeriesId {
    SeriesId::new(KIND, &media.identity.digest, settings(device))
}

/// The timeline, the clip of picture and its media that `timeline` and `clip` name.
///
/// # Errors
/// One is not there (`missing`), or the clip shows no media (`params`).
fn clip_of<'a>(
    project: &'a Project,
    timeline: &str,
    clip: &str,
) -> Result<(&'a Timeline, &'a Clip, &'a Media), JobFailure> {
    let found: &Timeline = project
        .timelines
        .iter()
        .find(|each| each.id == timeline)
        .map(|each| &**each)
        .ok_or_else(|| JobFailure::new("missing", format!("there is no timeline {timeline}")))?;
    let shown: &Clip = found
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
        .find(|each| each.id == clip)
        .map(|each| &**each)
        .ok_or_else(|| {
            JobFailure::new(
                "missing",
                format!("there is no clip {clip} of picture in timeline {timeline}"),
            )
        })?;
    let media = shown
        .media()
        .and_then(|id| media_named(project, id))
        .ok_or_else(|| JobFailure::new("params", format!("the clip {clip} shows no media")))?;
    Ok((found, shown, media))
}

/// The frames of the timeline at which `clip` may be seen: its own, and those of the
/// transitions about it that show it past its ends (`Transition::handles`).
pub(super) fn shown_span(timeline: &Timeline, clip: &Clip) -> (i64, i64) {
    let (mut before, mut after) = (0_i64, 0_i64);
    let tracks = timeline
        .tracks
        .iter()
        .filter(|track| track.clips.iter().any(|each| each.id == clip.id));
    for transition in tracks.flat_map(|track| &track.transitions) {
        let (left, right) = transition.handles();
        if transition.left == clip.id {
            after = after.max(left);
        }
        if transition.right == clip.id {
            before = before.max(right);
        }
    }
    (
        clip.start.saturating_sub(before),
        clip.end().saturating_add(after),
    )
}

/// The source frames that `clip` of `timeline` shows (both pictures of a frame between two), or
/// those of `asked` (first and last, within the media).
fn frames_of(
    project: &Project,
    timeline: &Timeline,
    clip: &Clip,
    media: &Media,
    asked: Option<[i64; 2]>,
) -> Ranges {
    let mut frames = Ranges::new();
    let Some(video) = media.facts.video.as_ref() else {
        return frames;
    };
    if video.still {
        frames.add(0, 0);
        return frames;
    }
    let frame_of =
        |tick: i64| clavilux_model::span::media_frame(tick, video.rate, media.facts.duration);
    if let Some([first, last]) = asked {
        frames.add(first.max(0), last.min(frame_of(i64::MAX)));
        return frames;
    }
    let (from, to) = shown_span(timeline, clip);
    for at in from..to {
        for layer in crate::render::clip_layers(project, timeline, &clip.id, at) {
            let Content::Media { media: of, tick } = &layer.content else {
                continue;
            };
            if *of != media.id {
                continue;
            }
            let frame = frame_of(*tick);
            frames.add(frame, frame);
            if let Some(blend) = layer.blend {
                let second = frame_of(blend.tick);
                frames.add(second, second);
            }
        }
    }
    frames
}

/// The runs of `wanted` that `held` does not hold.
fn gaps_of(wanted: &Ranges, held: &Ranges) -> Vec<[i64; 2]> {
    wanted
        .runs()
        .iter()
        .flat_map(|&[first, last]| held.gaps(first, last))
        .collect()
}

/// The numbers of `wanted` that `held` holds.
fn within(wanted: &Ranges, held: &Ranges) -> Ranges {
    let mut done = wanted.clone();
    for [first, last] in gaps_of(wanted, held) {
        done.remove(first, last);
    }
    done
}

/// What the original of `media` is read as for a model that makes pictures (§9): as its file
/// holds it, at its own size.
pub(super) fn original_want(media: &Media) -> FramesWant {
    FramesWant {
        long_side: media
            .facts
            .video
            .as_ref()
            .map_or(0, |video| video.width.max(video.height)),
        original: true,
        managed: false,
    }
}

/// Make the denoised pictures of the frames of a clip that are not made yet (§10.5): each kept
/// in the series as it is made, so that a job cancelled, yielded or failed goes on from there.
///
/// # Errors
/// Fields that it does not take (`job_fields`); a timeline or clip that is not there
/// (`missing`); a clip that has no `UltraNR` in force, or whose media is camera raw (`params`);
/// the model not installed or failing (`model`); the job cancelled (`cancelled`), or, of the
/// engine's own, asked to give way (`yielded`); the series or the picture that cannot be read or
/// kept (`failed`).
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let asked = asked_of(params)?;
    let project = context.parts.state.blocking_lock().snapshot();
    let found = clip_of(&project, &asked.timeline, &asked.clip);
    if context.asker.is_none()
        && found.as_ref().map_or(true, |(_, clip, media)| {
            source_nr(clip).is_none() || of_camera_raw(media)
        })
    {
        return Ok(JobOutcome {
            changes: Vec::new(),
            check: Box::new(|_: &Project| true),
            result: json!({ "done": [] }),
            unrecorded: false,
        });
    }
    let (timeline, clip, media) = found?;
    if source_nr(clip).is_none() {
        return Err(JobFailure::new(
            "params",
            format!("the clip {} has no UltraNR in force", clip.id),
        ));
    }
    if of_camera_raw(media) {
        return Err(JobFailure::new(
            "params",
            format!(
                "the media {} is camera raw, which is not denoised",
                media.id
            ),
        ));
    }
    let wanted = frames_of(&project, timeline, clip, media, asked.frames);
    let id = series_of(media, context.parts.ai.device_of(MODEL));
    let series =
        Series::open(&context.parts.stores, &id, CHUNK, ENCODING).map_err(|e| kept_failure(&e))?;
    let mut held = series.done();
    let missing = gaps_of(&wanted, &held);
    if !missing.is_empty() {
        installed(&context.parts.ai, MODEL)?;
        let mut frames = Frames::open(&project, media, original_want(media)).map_err(failed)?;
        make_all(context, &series, &mut frames, &missing, &mut held)?;
    }
    series.flush().map_err(|e| kept_failure(&e))?;
    Ok(JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result: json!({ "done": within(&wanted, &held) }),
        unrecorded: false,
    })
}

/// Make and keep the denoised picture of each frame of `missing` (runs of source frames) in
/// `series`, `held` told what it holds as they are made.
///
/// # Errors
/// As [`run`].
fn make_all(
    context: &mut VideoJobContext<'_>,
    series: &Series,
    frames: &mut Frames,
    missing: &[[i64; 2]],
    held: &mut Ranges,
) -> Result<(), JobFailure> {
    let count = missing
        .iter()
        .map(|&[first, last]| usize::try_from(last - first + 1).unwrap_or(0))
        .sum();
    let mut timing = Timing::new(count, ESTIMATED_AFTER);
    let mut teller = Teller::default();
    for frame in missing.iter().flat_map(|&[first, last]| first..=last) {
        if context.cancelled() {
            return Err(cancelled());
        }
        if context.should_yield() {
            return Err(yielded());
        }
        let began = Instant::now();
        let bytes = match frames.native(frame) {
            Some(native) => made_of(context, &native, &timing, &mut teller)?.to_bytes(),
            // A failed read must not become a permanent successful cache entry.
            None => {
                return Err(JobFailure::new(
                    "failed",
                    format!("UltraNR could not read source frame {frame}"),
                ))
            }
        };
        series.put(frame, &bytes).map_err(|e| kept_failure(&e))?;
        held.add(frame, frame);
        timing.done(began.elapsed());
        if teller.due(STAGE) {
            (context.progress)(Progress {
                stage: STAGE,
                share: timing.share(0.0),
                done: Some(held.clone()),
                eta: timing.eta(),
            });
        }
    }
    Ok(())
}

/// The denoised picture of `native` by the runtime of `context`, its progress told within the
/// picture.
///
/// # Errors
/// What the run gives (`model`, `cancelled`).
fn made_of(
    context: &mut VideoJobContext<'_>,
    native: &NativePicture,
    timing: &Timing,
    teller: &mut Teller,
) -> Result<Picture, JobFailure> {
    let ai: &Runtime = &context.parts.ai;
    let cancel = &context.cancel;
    let run = |inputs: Vec<Input>| ai.run(MODEL, FILE, inputs, cancel);
    let progress = &mut *context.progress;
    let mut within = |share: f64| {
        if teller.due(STAGE) {
            progress(Progress {
                stage: STAGE,
                share: timing.share(share),
                done: None,
                eta: timing.eta(),
            });
        }
    };
    denoised_of(native, &run, cancel, &mut within).map_err(|error| inferred(MODEL, &error))
}

/// The picture of R'G'B' 0..1 `plane` as a made picture.
fn picture_of(plane: &Plane<[f32; 3]>) -> Picture {
    Picture {
        width: plane.width,
        height: plane.height,
        halves: plane
            .data
            .iter()
            .flat_map(|pixel| pixel.map(half))
            .collect(),
    }
}

/// The denoised picture of `native` (as its file holds it) by `run`, as the series keeps it.
///
/// # Errors
/// What the run gives.
fn denoised_of(
    native: &NativePicture,
    run: Run<'_>,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Picture, InferError> {
    let picture = rgb_of(&media_io::coded(native));
    let made = scunet::denoise(&picture, run, cancel, progress)?;
    Ok(picture_of(&made))
}

/// The lane of a job: the card where `SCUNet` runs there, else the processor.
#[must_use]
pub fn lane(parts: &VideoParts, _params: &Value) -> Lane {
    lane_of_model(parts, MODEL)
}

/// The jobs that the project asks for (§7.6): one per clip with `UltraNR` in force, on, of media
/// with a picture that is not camera raw, on a track of picture that is on, of every timeline.
#[must_use]
pub fn wanted(project: &Project) -> Vec<Value> {
    let mut wanted = Vec::new();
    for timeline in &project.timelines {
        let tracks = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video && track.enabled);
        for clip in tracks.flat_map(|track| &track.clips) {
            let denoised = clip.enabled
                && source_nr(clip).is_some()
                && clip
                    .media()
                    .and_then(|id| media_named(project, id))
                    .is_some_and(|media| media.facts.video.is_some() && !of_camera_raw(media));
            if denoised {
                wanted.push(json!({"kind": KIND, "timeline": timeline.id, "clip": clip.id}));
            }
        }
    }
    wanted
}

/// The series that a job of `params` makes: that of the clip's media, on the device of the
/// model now; none of camera raw.
///
/// # Errors
/// Fields that it does not take, or a timeline or clip that is not there (`-32602`).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let refused = |failure: JobFailure| {
        Fault::params(failure.message).with_data(json!({"reason": failure.reason}))
    };
    let asked = asked_of(params).map_err(refused)?;
    let (_, _, media) = clip_of(project, &asked.timeline, &asked.clip).map_err(refused)?;
    if of_camera_raw(media) {
        return Ok(Vec::new());
    }
    Ok(vec![(
        media.id.clone(),
        series_of(media, parts.ai.device_of(MODEL)),
    )])
}

// ---------------------------------------------------------------------------------------------
// What is drawn
// ---------------------------------------------------------------------------------------------

/// The weights of a mix of `UltraNR`: how far luma and chroma go towards the denoised picture,
/// and how much of the picture as read is mixed back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Weights {
    pub luma: f32,
    pub chroma: f32,
    pub kept: f32,
}

impl Weights {
    /// The weights of a node's settings: `min(1, threshold / FULL_AT)` of each (Chroma's that of
    /// Luma where they are linked), and NR Blend's share.
    pub(crate) fn of(nr: &SpatialNr) -> Weights {
        let share = |threshold: f64| (threshold / FULL_AT).clamp(0.0, 1.0) as f32;
        let chroma = if nr.linked { nr.luma } else { nr.chroma };
        Weights {
            luma: share(nr.luma),
            chroma: share(chroma),
            kept: (nr.blend / 100.0).clamp(0.0, 1.0) as f32,
        }
    }
}

/// The denoised picture that a mix reads: the halves of a made picture of the size of the
/// picture read, or floats resized to it.
pub(crate) enum Denoised<'a> {
    Halves(&'a Picture),
    Floats(&'a Plane<[f32; 3]>),
}

impl Denoised<'_> {
    /// Its R'G'B' at pixel `index`.
    fn at(&self, index: usize) -> [f32; 3] {
        match self {
            Denoised::Halves(picture) => {
                let at = 3 * index;
                [
                    float_of_half(picture.halves[at]),
                    float_of_half(picture.halves[at + 1]),
                    float_of_half(picture.halves[at + 2]),
                ]
            }
            Denoised::Floats(plane) => plane.data[index],
        }
    }
}

/// A pixel shown of `read` (R'G'B'A) and its denoised `denoised` (R'G'B'), mixed by `weights`.
/// In Y'CbCr of BT.709's weights the luma goes `weights.luma` of the way to the denoised and the
/// chroma `weights.chroma`, and NR Blend's share of the picture read is mixed back; as both are
/// linear in R'G'B', that is the difference of the two pictures, its luma taken by the one
/// weight and the rest by the other. Nothing of the picture read changes where both weights are
/// 0 or NR Blend keeps all of it.
fn mixed([red, green, blue, _]: [f32; 4], denoised: [f32; 3], weights: Weights) -> [f32; 3] {
    let delta = [denoised[0] - red, denoised[1] - green, denoised[2] - blue];
    let luma = KR * delta[0] + KG * delta[1] + KB * delta[2];
    let taken = 1.0 - weights.kept;
    let grey = taken * weights.luma * luma;
    let colour = taken * weights.chroma;
    [
        red + grey + colour * (delta[0] - luma),
        green + grey + colour * (delta[1] - luma),
        blue + grey + colour * (delta[2] - luma),
    ]
}

/// The pixels `first..` of `out` (three halves a pixel) mixed of `read` and `denoised`.
fn mixed_band(
    read: &Plane<[f32; 4]>,
    denoised: &Denoised<'_>,
    weights: Weights,
    first: usize,
    out: &mut [u16],
) {
    for (offset, pixel) in out.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let at = first + offset;
        *pixel = mixed(read.data[at], denoised.at(at), weights).map(half);
    }
}

/// What is shown of the picture `read` (R'G'B'A, as read) and `denoised` (of its size), mixed by
/// `weights` (§10.5), as the halves of a made picture: in bands of rows over `threads` threads
/// (at most [`THREADS`]), each pixel alone, so that it is the same whatever their number.
pub(crate) fn mix(
    read: &Plane<[f32; 4]>,
    denoised: &Denoised<'_>,
    weights: Weights,
    threads: usize,
) -> Vec<u16> {
    let (width, rows) = (read.width as usize, read.height as usize);
    let mut halves = vec![0_u16; 3 * width * rows];
    if halves.is_empty() {
        return halves;
    }
    let band = rows.div_ceil(threads.clamp(1, THREADS).min(rows));
    if band >= rows {
        mixed_band(read, denoised, weights, 0, &mut halves);
        return halves;
    }
    std::thread::scope(|scope| {
        for (index, out) in halves.chunks_mut(3 * width * band).enumerate() {
            let first = index * band * width;
            scope.spawn(move || mixed_band(read, denoised, weights, first, out));
        }
    });
    halves
}

/// The weights of a side of `from` samples made `to` long: for each sample made, the first
/// sample of the source that it weighs and the weights of those from it on, which add up to 1.
/// Each is a tent as wide as a sample of the larger of the two; the samples beyond the edges are
/// those at the edges.
fn tents(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
    let ratio = f64::from(from) / f64::from(to.max(1));
    let reach = ratio.max(1.0);
    let last = i64::from(from.max(1)) - 1;
    (0..to)
        .map(|at| {
            let centre = (f64::from(at) + 0.5) * ratio - 0.5;
            let left = (centre - reach).ceil() as i64;
            let right = ((centre + reach).floor() as i64).max(left);
            let (start, end) = (left.clamp(0, last), right.clamp(0, last));
            let mut weights = vec![0.0_f64; (end - start + 1) as usize];
            for place in left..=right {
                let weight = 1.0 - (place as f64 - centre).abs() / reach;
                if weight > 0.0 {
                    weights[(place.clamp(0, last) - start) as usize] += weight;
                }
            }
            let sum: f64 = weights.iter().sum();
            let sum = if sum > 0.0 { sum } else { 1.0 };
            let weights = weights.iter().map(|weight| (weight / sum) as f32).collect();
            (start as usize, weights)
        })
        .collect()
}

/// The sum of `sample` of each place from 0 on, weighed by `weights`.
pub(super) fn weighed(weights: &[f32], sample: impl Fn(usize) -> [f32; 3]) -> [f32; 3] {
    let mut sum = [0.0_f32; 3];
    for (offset, weight) in weights.iter().enumerate() {
        for (total, part) in sum.iter_mut().zip(sample(offset)) {
            *total += weight * part;
        }
    }
    sum
}

/// Fill the rows of `out` (each `width` long) by `each(row, its pixels)`, in bands of rows over
/// [`threads_for`] threads.
fn banded<F>(out: &mut [[f32; 3]], width: usize, each: F)
where
    F: Fn(usize, &mut [[f32; 3]]) + Sync,
{
    if width == 0 || out.is_empty() {
        return;
    }
    let rows = out.len() / width;
    let band = rows.div_ceil(threads_for(rows));
    let each = &each;
    std::thread::scope(|scope| {
        for (index, chunk) in out.chunks_mut(band * width).enumerate() {
            scope.spawn(move || {
                for (offset, row) in chunk.chunks_mut(width).enumerate() {
                    each(index * band + offset, row);
                }
            });
        }
    });
}

/// `denoised` (of no zero side) resized to `width` × `height` (§10.5: to the size of what was
/// read), by tents across and then down, in bands of rows over [`threads_for`] threads.
pub(crate) fn resized(denoised: &Picture, width: u32, height: u32) -> Plane<[f32; 3]> {
    let (from_width, from_height) = (denoised.width as usize, denoised.height as usize);
    let source = Denoised::Halves(denoised);
    let across = tents(denoised.width, width);
    let down = tents(denoised.height, height);
    let wide_width = width as usize;
    // Across: each row of the source made `width` wide.
    let mut wide = vec![[0.0_f32; 3]; from_height * wide_width];
    banded(&mut wide, wide_width, |row, out| {
        for (pixel, (first, weights)) in out.iter_mut().zip(&across) {
            *pixel = weighed(weights, |offset| {
                let x = (first + offset).min(from_width.saturating_sub(1));
                source.at(row * from_width + x)
            });
        }
    });
    // Down: each row of the result of the rows of `wide`.
    let mut data = vec![[0.0_f32; 3]; height as usize * wide_width];
    banded(&mut data, wide_width, |row, out| {
        let (first, weights) = &down[row];
        for (x, pixel) in out.iter_mut().enumerate() {
            *pixel = weighed(weights, |offset| {
                let y = (first + offset).min(from_height.saturating_sub(1));
                wide[y * wide_width + x]
            });
        }
    });
    Plane {
        width,
        height,
        data,
    }
}

/// The picture shown of `read` and its denoised picture `denoised` by the settings `nr`: mixed
/// at the size of what was read (`denoised` resized to it where they differ), a picture of the
/// file's frame and mirror (`Picture::native`), drawn with the rotation of the read.
fn mixed_picture(read: &Read, denoised: &Picture, nr: &SpatialNr) -> Arc<NativePicture> {
    if denoised.width == 0 || denoised.height == 0 {
        return Arc::clone(&read.picture);
    }
    let shown = media_io::coded(&read.picture);
    let weights = Weights::of(nr);
    let threads = threads_for(shown.height as usize);
    let halves = if (denoised.width, denoised.height) == (shown.width, shown.height) {
        mix(&shown, &Denoised::Halves(denoised), weights, threads)
    } else {
        let resized = resized(denoised, shown.width, shown.height);
        mix(&shown, &Denoised::Floats(&resized), weights, threads)
    };
    let made = Picture {
        width: shown.width,
        height: shown.height,
        halves,
    };
    let mut result = made.native(&read.picture);
    if read.picture.alpha != clavilux_media::Alpha::Opaque {
        result.alpha = read.picture.alpha;
        for y in 0..result.height {
            for x in 0..result.width {
                let offset = y as usize * result.luma_stride + x as usize * 8 + 6;
                #[allow(clippy::cast_possible_truncation)]
                let alpha = half(read.picture.alpha_at(x, y) as f32);
                result.luma[offset..offset + 2].copy_from_slice(&alpha.to_le_bytes());
            }
        }
    }
    Arc::new(result)
}

/// What a mix is told apart by: the series and item of its denoised picture, the node's weights
/// and the picture read (its media and file, where it was read from, and its size).
#[derive(Clone, Debug, PartialEq)]
struct MixKey {
    series: SeriesKey,
    item: i64,
    weights: Weights,
    media: Id,
    digest: String,
    source: crate::transport::Source,
    proxy_version: u64,
    size: (u32, u32),
}

impl MixKey {
    fn of(series: &SeriesId, item: i64, nr: &SpatialNr, read: &Read) -> MixKey {
        MixKey {
            series: series.key,
            item,
            weights: Weights::of(nr),
            media: read.provenance.media.clone(),
            digest: read.provenance.identity.digest.clone(),
            source: read.provenance.source,
            proxy_version: read.provenance.proxy_version,
            size: (read.picture.width, read.picture.height),
        }
    }
}

/// A mix kept: of which engine's parts, of what, and the picture.
struct KeptMix {
    parts: Weak<VideoParts>,
    key: MixKey,
    picture: Arc<NativePicture>,
}

thread_local! {
    /// The last mixes that this thread drew (§10.5): a frame drawn again, as at a pause or a
    /// redraw, is not mixed again.
    static KEPT: RefCell<VecDeque<KeptMix>> = const { RefCell::new(VecDeque::new()) };
}

/// The mix of `key` that this thread keeps of the engine of `parts`.
fn kept(parts: &Arc<VideoParts>, key: &MixKey) -> Option<Arc<NativePicture>> {
    KEPT.with_borrow(|kept| {
        kept.iter()
            .find(|each| each.key == *key && std::ptr::eq(each.parts.as_ptr(), Arc::as_ptr(parts)))
            .map(|each| Arc::clone(&each.picture))
    })
}

/// Keep the mix `picture` of `key`, of the engine of `parts`: the oldest let go past
/// [`KEPT_MOST`], and those of engines that are gone.
fn keep(parts: &Arc<VideoParts>, key: MixKey, picture: &Arc<NativePicture>) {
    KEPT.with_borrow_mut(|kept| {
        kept.retain(|each| each.parts.strong_count() > 0 && each.key != key);
        while kept.len() >= KEPT_MOST {
            kept.pop_front();
        }
        kept.push_back(KeptMix {
            parts: Arc::downgrade(parts),
            key,
            picture: Arc::clone(picture),
        });
    });
}

/// What the series holds of a source frame.
enum Stored {
    /// Its denoised picture.
    Made(Picture),
    /// Nothing could be made of it: it is shown as it is read.
    Nothing,
    /// Not made yet.
    Missing,
}

/// What the series `id` holds of `item`.
fn stored(parts: &VideoParts, id: &SeriesId, item: i64) -> Stored {
    let Ok(series) = Series::open(&parts.stores, id, CHUNK, ENCODING) else {
        return Stored::Missing;
    };
    match series.get(item) {
        Ok(Some(bytes)) if bytes.is_empty() => Stored::Nothing,
        Ok(Some(bytes)) => Picture::from_bytes(&bytes).map_or(Stored::Missing, Stored::Made),
        Ok(None) | Err(_) => Stored::Missing,
    }
}

/// What a draw takes of a frame.
enum Decided {
    /// The denoised picture, to be mixed.
    Made(Picture),
    /// The picture as read, as it is: nothing could be made of it.
    AsRead,
    /// None yet: what is read stands in.
    Pending,
}

/// What a draw for `wanted` takes where the series holds `stored` (§10.6): what is made; in a
/// preview, where none is, a stand-in, and the job asked (`ask`); in an export, the picture made
/// there and then (`make`), a stand-in where it could not be.
fn decided(
    stored: Stored,
    wanted: Wanted,
    ask: impl FnOnce(),
    make: impl FnOnce() -> Option<Picture>,
) -> Decided {
    match (stored, wanted) {
        (Stored::Made(picture), _) => Decided::Made(picture),
        (Stored::Nothing, _) => Decided::AsRead,
        (Stored::Missing, Wanted::Preview) => {
            ask();
            Decided::Pending
        }
        (Stored::Missing, Wanted::Export) => make().map_or(Decided::Pending, Decided::Made),
    }
}

/// The timeline of `project` that holds the clip `clip`.
fn timeline_of<'a>(project: &'a Project, clip: &str) -> Option<&'a Timeline> {
    project
        .timelines
        .iter()
        .find(|timeline| {
            timeline
                .tracks
                .iter()
                .flat_map(|track| &track.clips)
                .any(|each| each.id == clip)
        })
        .map(|timeline| &**timeline)
}

/// Ask, as the engine's own, the job that makes the denoised pictures of `clip` (the queue
/// answers the one that waits or runs where there is one).
fn ask(parts: &VideoParts, project: &Project, clip: &Clip) {
    if let Some(timeline) = timeline_of(project, &clip.id) {
        parts
            .jobs
            .ask_own(json!({"kind": KIND, "timeline": timeline.id, "clip": clip.id}));
    }
}

/// The picture of source frame `item` of `media` as its file holds it: the one read, where it is
/// that (the original, not camera raw, at its own size and frame), else read anew.
fn original_of(
    project: &Project,
    media: &Media,
    read: &Read,
    item: i64,
) -> Option<Arc<NativePicture>> {
    let video = media.facts.video.as_ref()?;
    let as_read = read.source == crate::transport::Source::Original
        && read.raw.is_none()
        && read.provenance.decoded_frame == item
        && (read.picture.width, read.picture.height) == (video.width, video.height);
    if as_read {
        return Some(Arc::clone(&read.picture));
    }
    Frames::open(project, media, original_want(media))
        .ok()?
        .native(item)
}

/// The denoised picture of source frame `item` of `media`, made there and then on the thread
/// that draws (an export's), and kept in the series `id`; none where it could not be (said in
/// the log).
fn made_now(
    parts: &VideoParts,
    project: &Project,
    media: &Media,
    read: &Read,
    id: &SeriesId,
    item: i64,
) -> Option<Picture> {
    let told = |what: &str| {
        crate::log::log(
            "ultra_nr_not_made",
            &json!({"media": media.id, "frame": item, "message": what}),
        );
    };
    let failed = |reason: &str| {
        told(reason);
        crate::video_ai::draw::record_failure(format!(
            "UltraNR media {} frame {item}: {reason}",
            media.id
        ));
    };
    let Some(original) = original_of(project, media, read, item) else {
        failed("the picture cannot be read");
        return None;
    };
    let cancel = Cancel::new();
    let ai: &Runtime = &parts.ai;
    let run = |inputs: Vec<Input>| ai.run(MODEL, FILE, inputs, &cancel);
    let made = match denoised_of(&original, &run, &cancel, &mut |_| {}) {
        Ok(made) => made,
        Err(error) => {
            failed(&error.to_string());
            return None;
        }
    };
    let kept = Series::open(&parts.stores, id, CHUNK, ENCODING).and_then(|series| {
        series
            .put(item, &made.to_bytes())
            .and_then(|()| series.flush())
    });
    if let Err(error) = kept {
        told(&error.to_string());
    }
    Some(made)
}

/// The denoised picture of what was read (§10.5), for the monitor and the export alike: `Off`
/// where the clip has no `UltraNR` in force (and of camera raw, which is not denoised); where its
/// denoised picture is made, the two mixed; where it is not, in a preview `Pending` (what is
/// read stands in, and the job is asked as the engine's own), in an export made there and then
/// and kept. While the hooks are off it is `Pending`: the hooks off are no sign that the clip has
/// no `UltraNR`.
pub fn denoised(
    hooks: &Hooks,
    project: &Project,
    clip: &Clip,
    media: &Media,
    read: &Read,
    wanted: Wanted,
) -> Found<Arc<NativePicture>> {
    let Some(nr) = source_nr(clip) else {
        return Found::Off;
    };
    if of_camera_raw(media) || read.raw.is_some() {
        return Found::Off;
    }
    let Some(parts) = hooks.parts() else {
        return Found::Pending;
    };
    let id = series_of(media, parts.ai.device_of(MODEL));
    let item = read.provenance.decoded_frame;
    let key = MixKey::of(&id, item, nr, read);
    if let Some(picture) = kept(&parts, &key) {
        return Found::Ready(picture);
    }
    let made = decided(
        stored(&parts, &id, item),
        wanted,
        || ask(&parts, project, clip),
        || made_now(&parts, project, media, read, &id, item),
    );
    match made {
        Decided::Made(denoised) => {
            let picture = mixed_picture(read, &denoised, nr);
            keep(&parts, key, &picture);
            Found::Ready(picture)
        }
        Decided::AsRead => Found::Ready(Arc::clone(&read.picture)),
        Decided::Pending => Found::Pending,
    }
}

// ---------------------------------------------------------------------------------------------
// Analyze
// ---------------------------------------------------------------------------------------------

/// What Analyze found: Luma and Chroma Threshold (0..=100), and the patch it measured (x, y,
/// width and height in shares of the upright picture).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Analysis {
    pub luma: f64,
    pub chroma: f64,
    pub patch: [f64; 4],
}

/// The planes of Y', Cb and Cr of a picture of R'G'B'A (BT.709's weights on its codes).
fn planes_of(coded: &Plane<[f32; 4]>) -> [Plane<f32>; 3] {
    let plane = |of: &dyn Fn([f32; 3]) -> f32| Plane {
        width: coded.width,
        height: coded.height,
        data: coded
            .data
            .iter()
            .map(|&[red, green, blue, _]| of([red, green, blue]))
            .collect(),
    };
    let luma = |[red, green, blue]: [f32; 3]| KR * red + KG * green + KB * blue;
    [
        plane(&luma),
        plane(&|pixel: [f32; 3]| (pixel[2] - luma(pixel)) / (2.0 * (1.0 - KB))),
        plane(&|pixel: [f32; 3]| (pixel[0] - luma(pixel)) / (2.0 * (1.0 - KR))),
    ]
}

/// `plane` (as its file holds it) upright (§2): mirrored left for right where `mirror`, then
/// turned clockwise by `rotation` degrees.
fn upright(plane: &Plane<f32>, rotation: i16, mirror: bool) -> Plane<f32> {
    let (width, height) = (plane.width, plane.height);
    let turn = rotation.rem_euclid(360);
    let (wide, high) = if turn == 90 || turn == 270 {
        (height, width)
    } else {
        (width, height)
    };
    let mut data = Vec::with_capacity(plane.data.len());
    for v in 0..high {
        for u in 0..wide {
            let (x, y) = match turn {
                90 => (v, height - 1 - u),
                180 => (width - 1 - u, height - 1 - v),
                270 => (width - 1 - v, u),
                _ => (u, v),
            };
            let x = if mirror { width - 1 - x } else { x };
            data.push(plane.at(x, y));
        }
    }
    Plane {
        width: wide,
        height: high,
        data,
    }
}

/// The pixels (x, y, width, height) of `patch` (shares) in a picture of `width` × `height`.
///
/// # Errors
/// It is not a patch of numbers, or it covers fewer than 3 × 3 pixels of the picture.
fn pixels_of(patch: [f64; 4], width: u32, height: u32) -> Result<[u32; 4], String> {
    if patch.iter().any(|value| !value.is_finite()) {
        return Err("patch: four numbers, x, y, width and height in shares".into());
    }
    let span = |start: f64, length: f64, side: u32| {
        let whole = f64::from(side);
        let from = (start * whole).floor().clamp(0.0, whole) as u32;
        let to = ((start + length) * whole).ceil().clamp(0.0, whole) as u32;
        (from, to.saturating_sub(from))
    };
    let (x, wide) = span(patch[0], patch[2], width);
    let (y, high) = span(patch[1], patch[3], height);
    if wide < 3 || high < 3 {
        return Err("patch: it covers fewer than 3 × 3 pixels of the picture".into());
    }
    Ok([x, y, wide, high])
}

/// The shares of the pixels `rect` of a picture of `width` × `height`.
fn shares_of(rect: [u32; 4], width: u32, height: u32) -> [f64; 4] {
    let (wide, high) = (f64::from(width.max(1)), f64::from(height.max(1)));
    [
        f64::from(rect[0]) / wide,
        f64::from(rect[1]) / high,
        f64::from(rect[2]) / wide,
        f64::from(rect[3]) / high,
    ]
}

/// The block of [`BLOCK`] pixels a side (the whole of a smaller picture) of least gradient
/// energy, of those at every [`GRID`] pixels across and down: the first of the least.
fn flattest(luma: &Plane<f32>) -> [u32; 4] {
    let (width, height) = (luma.width, luma.height);
    let side = BLOCK.min(width).min(height);
    if side == 0 {
        return [0, 0, width, height];
    }
    // The sums of the energy above and left of each point, a row and a column of zeros first.
    let (wide, high) = (width as usize + 1, height as usize + 1);
    let mut sums = vec![0.0_f64; wide * high];
    for y in 0..height {
        let mut row = 0.0_f64;
        for x in 0..width {
            let here = luma.at(x, y);
            let across = if x + 1 < width {
                luma.at(x + 1, y) - here
            } else {
                0.0
            };
            let down = if y + 1 < height {
                luma.at(x, y + 1) - here
            } else {
                0.0
            };
            row += f64::from(across * across + down * down);
            let at = (y as usize + 1) * wide + x as usize + 1;
            sums[at] = sums[at - wide] + row;
        }
    }
    let energy = |x: u32, y: u32| {
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = (x0 + side as usize, y0 + side as usize);
        sums[y1 * wide + x1] - sums[y0 * wide + x1] - sums[y1 * wide + x0] + sums[y0 * wide + x0]
    };
    let mut best = (f64::INFINITY, 0, 0);
    for y in (0..=height - side).step_by(GRID as usize) {
        for x in (0..=width - side).step_by(GRID as usize) {
            let here = energy(x, y);
            if here < best.0 {
                best = (here, x, y);
            }
        }
    }
    [best.1, best.2, side, side]
}

/// The noise σ of `planes` in `rect` (pixels): 1.4826 × the median absolute value of the
/// residual of a 3 × 3 Laplacian (4 at the pixel, −1 at each of its four neighbours), whose
/// variance is 20 σ² of white noise, / √20; the residuals of every plane taken together. 0 where
/// the rect has no pixel inside its edge.
fn sigma(planes: &[&Plane<f32>], rect: [u32; 4]) -> f64 {
    let [x0, y0, wide, high] = rect;
    let mut residuals = Vec::new();
    for plane in planes {
        let (x1, y1) = (
            (x0 + wide).min(plane.width).saturating_sub(1),
            (y0 + high).min(plane.height).saturating_sub(1),
        );
        for y in y0 + 1..y1 {
            for x in x0 + 1..x1 {
                let around = plane.at(x - 1, y)
                    + plane.at(x + 1, y)
                    + plane.at(x, y - 1)
                    + plane.at(x, y + 1);
                residuals.push((4.0 * plane.at(x, y) - around).abs());
            }
        }
    }
    if residuals.is_empty() {
        return 0.0;
    }
    let middle = residuals.len() / 2;
    let (_, median, _) = residuals.select_nth_unstable_by(middle, f32::total_cmp);
    1.4826 * f64::from(*median) / 20.0_f64.sqrt()
}

/// Luma or Chroma Threshold of a noise σ (of codes 0..1): `σ × 255 × 2` (the factor 2 a guess,
/// §10.5), within 0..=100.
fn threshold_of(sigma: f64) -> f64 {
    (sigma * 255.0 * 2.0).clamp(0.0, 100.0)
}

/// Analyze (§10.5) of a picture as its file holds it (`coded`), turned and mirrored as its media
/// says: the noise of Y' and of Cb and Cr in `patch` (shares of the upright picture), or in the
/// flattest block where none is given.
///
/// # Errors
/// The patch is not one of numbers, or covers fewer than 3 × 3 pixels.
pub(crate) fn analyze(
    coded: &Plane<[f32; 4]>,
    rotation: i16,
    mirror: bool,
    patch: Option<[f64; 4]>,
) -> Result<Analysis, String> {
    let [luma, blue, red] = planes_of(coded).map(|plane| upright(&plane, rotation, mirror));
    let rect = match patch {
        Some(patch) => pixels_of(patch, luma.width, luma.height)?,
        None => flattest(&luma),
    };
    Ok(Analysis {
        luma: threshold_of(sigma(&[&luma], rect)),
        chroma: threshold_of(sigma(&[&blue, &red], rect)),
        patch: patch.unwrap_or_else(|| shares_of(rect, luma.width, luma.height)),
    })
}

/// The params of `video.nr_analyze`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Analyze {
    timeline: Id,
    clip: Id,
    /// A frame of the timeline that the clip is seen at.
    frame: i64,
    #[serde(default)]
    patch: Option<[f64; 4]>,
}

/// A fault of something that is not there.
fn missing(what: &str, id: &str) -> Fault {
    Fault::params(format!("there is no {what} {id}"))
        .with_data(json!({"reason": "missing", what: id}))
}

/// Analyze of the original's picture of `asked.clip` at `asked.frame` of its timeline.
///
/// # Errors
/// A timeline, clip or media that is not there; a clip not of media or not seen at the frame;
/// a picture that cannot be read; a patch refused.
fn analyzed(project: &Project, asked: &Analyze) -> Result<Value, Fault> {
    let timeline: &Timeline = project
        .timelines
        .iter()
        .find(|each| each.id == asked.timeline)
        .map(|each| &**each)
        .ok_or_else(|| missing("timeline", &asked.timeline))?;
    let clip: &Clip = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
        .find(|each| each.id == asked.clip)
        .map(|each| &**each)
        .ok_or_else(|| missing("clip", &asked.clip))?;
    let media = clip
        .media()
        .and_then(|id| media_named(project, id))
        .ok_or_else(|| Fault::params(format!("the clip {} shows no media", clip.id)))?;
    let video = media
        .facts
        .video
        .as_ref()
        .ok_or_else(|| Fault::params(format!("the media {} has no picture", media.id)))?;
    let tick = crate::render::clip_layers(project, timeline, &clip.id, asked.frame)
        .into_iter()
        .find_map(|layer| match layer.content {
            Content::Media { media: of, tick } if of == media.id => Some(tick),
            _ => None,
        })
        .ok_or_else(|| {
            Fault::params(format!(
                "the clip {} is not seen at frame {}",
                clip.id, asked.frame
            ))
        })?;
    let frame = if video.still {
        0
    } else {
        clavilux_model::span::media_frame(tick, video.rate, media.facts.duration)
    };
    let native = Frames::open(project, media, original_want(media))?
        .native(frame)
        .ok_or_else(|| {
            Fault::new(
                rpc::CANNOT_READ,
                format!("frame {frame} of media {} cannot be read", media.id),
            )
        })?;
    let found = analyze(
        &media_io::coded(&native),
        video.rotation,
        video.mirror,
        asked.patch,
    )
    .map_err(Fault::params)?;
    Ok(json!({"luma": found.luma, "chroma": found.chroma, "patch": found.patch}))
}

/// Whether `method` is this file's: `video.nr_analyze`.
pub fn is_method(method: &str) -> bool {
    method == "video.nr_analyze"
}

/// `video.nr_analyze {timeline, clip, frame, patch?}` → `{luma, chroma, patch}` (§10.5): read
/// and measured on a blocking thread.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if !is_method(method) {
        return Err(Fault::new(
            rpc::METHOD_NOT_FOUND,
            format!("there is no method {method}"),
        )
        .into());
    }
    let asked: Analyze = rpc::params(
        method,
        r#"{"timeline": "t1", "clip": "c3", "frame": 120, "patch"?: [x, y, width, height]}"#,
        params,
    )?;
    let project = crate::session::snapshot(engine).await;
    let answer = tokio::task::spawn_blocking(move || analyzed(&project, &asked))
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
#[path = "ultra_nr_tests.rs"]
mod tests;
