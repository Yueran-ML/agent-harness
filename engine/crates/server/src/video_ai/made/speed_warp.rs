//! Speed Warp and Smooth Cut (video spec §10.2, §10.3): in-betweens of two pictures made by RIFE
//! (Practical-RIFE 4.25, the model `rife_425`), kept by the frames of their media in the derived
//! cache (§6), never in the render cache.
//!
//! - **Speed Warp.** A clip drawn by Speed Warp (`motion::speed_warp`: Optical Flow its Retime
//!   Process, Speed Warp its motion estimation in force) shows, at a frame whose place lies
//!   between two pictures of its media that follow one another, the in-between that RIFE makes of
//!   them: an item of the series `warp` of the media, `a × 1024 + t` ([`warp_item`]), `a` the
//!   source frame of the first picture and `t` how far between them the frame lies, in 1024ths.
//!   Two pictures across a cut (their grey pictures of 32 × 32 alike by less than [`CUT`], as
//!   SSIM measures it) are not mixed: an empty item is kept, and the first is shown alone.
//!   Standard and Enhanced estimation are the optical flow of the compositor, drawn as they were.
//! - **Smooth Cut.** With Speed Warp, the morph of a Smooth Cut at its frame `k` is made by RIFE
//!   of the pictures of its two sides (`clavilux_model::resolve::Morph`), item `k` of a series
//!   `smooth` of the transition: of both media, the pictures of every `k`, its mode and the scale.
//!   Of two sides that are not alike (`draw::morphable`), nothing is made: the transition is a
//!   dissolve.
//! - **What RIFE is given.** The pictures as their files hold them, in their own coding
//!   (`media_io::coded`), of the original, never of a proxy; of a clip with `UltraNR` in force,
//!   denoised first (§10.5), and the series then says so (`nr`). Its scale is that of
//!   [`scale_for`]: Better at full size up to 1080 lines, Faster a step smaller, the range of the
//!   motion a step more or less.
//! - **Jobs.** `speed_warp {timeline, clip, frames?}` and `smooth_cut {timeline, transition}`
//!   make what their series lack, each picture read and each picture's head of RIFE run once
//!   for all the pairs that it is in; the engine asks them itself for every clip drawn by Speed
//!   Warp and every Smooth Cut with Speed Warp ([`wanted`]). A job that is to give way keeps
//!   what it made and stops.

use std::collections::HashSet;
use std::convert::Infallible;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_infer::models::frames::rife;
use clavilux_infer::{Cancel, Device, InferError, Input, Output, Runtime};
use clavilux_media::NativePicture;
use clavilux_model::motion::{self, MotionEstimation, MotionRange, SmoothCut};
use clavilux_model::project::{Clip, Media, Project, Timeline, Track, TrackKind};
use clavilux_model::project::{Transition, TransitionKind};
use clavilux_model::resolve::{self, Content};
use clavilux_model::{grade, span, Id, Rate, Time};
use clavilux_pixels::Plane;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{ultra_nr, Picture};
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::play::sources::{Provenance, Read};
use crate::rpc::Fault;
use crate::video_ai::draw::{self, Found, Wanted};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{coded_range, Frames, FramesWant};
use crate::video_ai::store::{Encoding, Series, SeriesId};
use crate::video_ai::{Hooks, VideoParts};

/// The model that makes the in-betweens.
pub const MODEL: &str = "rife_425";

/// The version of what makes them, in the settings of their series.
pub const VERSION: &str = "2";

/// The head of RIFE: the feature of one picture.
pub const HEAD: &str = "rife425_head.onnx";

/// The kind of the series of Speed Warp's in-betweens.
pub const WARP: &str = "warp";

/// The kind of the series of the morphs of Smooth Cuts.
pub const SMOOTH: &str = "smooth";

/// The kind of the job that makes Speed Warp's in-betweens.
pub const WARP_JOB: &str = "speed_warp";

/// The kind of the job that makes the morphs of a Smooth Cut.
pub const SMOOTH_JOB: &str = "smooth_cut";

/// How many items a chunk of either series holds: one made picture each (§6.3).
pub const CHUNK: u32 = 1;

/// How the items of either series are kept: as they are (§6.3).
pub const ENCODING: Encoding = Encoding::Raw;

/// How alike, by SSIM, two grey pictures of 32 × 32 are at least for the in-between of the two
/// to be made: below it they lie across a cut.
pub const CUT: f64 = 0.5;

/// How many steps a weight between two pictures is counted in, in the item of an in-between.
pub const STEPS: i64 = 1024;

/// How often, at most, a job tells how far it has come within a stage.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// How many pictures a job makes before it tells an estimate of the time left.
const ESTIMATED_AFTER: usize = 4;

/// The side of the grey pictures that tell a cut.
const SIDE: usize = 32;

/// How many pictures, and features of RIFE's head, a job keeps for the pairs that follow.
const KEPT: usize = 3;

/// A scale that RIFE runs at, each its own file of the flow (`rife425_flow_s100.onnx` …).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Full,
    Half,
    Quarter,
}

impl Scale {
    /// As the settings of a series write it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Scale::Full => "full",
            Scale::Half => "half",
            Scale::Quarter => "quarter",
        }
    }

    /// The file of the flow that runs at it.
    #[must_use]
    pub const fn file(self) -> &'static str {
        match self {
            Scale::Full => "rife425_flow_s100.onnx",
            Scale::Half => "rife425_flow_s050.onnx",
            Scale::Quarter => "rife425_flow_s025.onnx",
        }
    }

    /// As the processing of the model takes it.
    fn rife(self) -> rife::Scale {
        match self {
            Scale::Full => rife::Scale::Full,
            Scale::Half => rife::Scale::Half,
            Scale::Quarter => rife::Scale::Quarter,
        }
    }
}

/// The scale that RIFE runs at for pictures of `height` lines, of a clip whose motion estimation
/// and range in force are `estimation` and `range` (§10.2).
#[must_use]
pub fn scale_for(height: u32, estimation: MotionEstimation, range: MotionRange) -> Scale {
    let range = match range {
        MotionRange::Small => rife::Range::Small,
        MotionRange::Medium => rife::Range::Medium,
        MotionRange::Large => rife::Range::Large,
    };
    match rife::scale_for(height, estimation.is_better(), range) {
        rife::Scale::Full => Scale::Full,
        rife::Scale::Half => Scale::Half,
        rife::Scale::Quarter => Scale::Quarter,
    }
}

/// The scale that the in-betweens of `clip`, of `media`, are made at.
#[must_use]
pub fn scale_of(project: &Project, clip: &Clip, media: &Media) -> Scale {
    let (estimation, range) = motion::in_force(project, clip);
    scale_for(height_of(media), estimation, range)
}

/// How many lines the pictures of `media` have, as its file holds them.
fn height_of(media: &Media) -> u32 {
    media
        .facts
        .video
        .as_ref()
        .map_or(1080, |video| video.height)
}

/// The device class that the series of a model run on `device` say (§2).
#[must_use]
pub const fn class(device: Device) -> &'static str {
    match device {
        Device::Cpu => "cpu",
        Device::Gpu => "gpu",
    }
}

/// The item of the in-between that lies `weight` of the way from source frame `first` to the
/// next: `first × 1024 + t`, `t` the weight in 1024ths, 1 to 1023.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "a weight of 0 to 1 in 1024ths, rounded"
)]
pub fn warp_item(first: i64, weight: f32) -> i64 {
    let steps = (f64::from(weight) * 1024.0).round() as i64;
    first
        .saturating_mul(STEPS)
        .saturating_add(steps.clamp(1, STEPS - 1))
}

/// The series of the in-betweens of `clip`, of `media`, made on `device` (§6.3): of the
/// media's identity, the model, its scale, the device class and the clip's `UltraNR` as written.
#[must_use]
pub fn warp_id(project: &Project, clip: &Clip, media: &Media, device: Device) -> SeriesId {
    let settings = json!({
        "model": MODEL,
        "version": VERSION,
        "scale": scale_of(project, clip, media).name(),
        "device": class(device),
        "nr": grade::ai::source_nr(clip),
    });
    SeriesId::new(WARP, &media.identity.digest, settings)
}

/// The item of the morph of a Smooth Cut of `length` frames at `weight`: its frame `k`, of
/// `(k + 1) / (length + 1)`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a frame of a transition, of a weight of 0 to 1"
)]
pub fn smooth_item(weight: f32, length: i64) -> i64 {
    let k = (f64::from(weight) * (length as f64 + 1.0)).round() as i64 - 1;
    k.clamp(0, (length - 1).max(0))
}

/// A Smooth Cut as it lies on a track of picture.
pub struct Cut<'p> {
    pub timeline: &'p Timeline,
    /// The place of its track among those of the timeline.
    pub track_at: usize,
    pub transition: &'p Transition,
    /// The clip that ends at its cut: the first of its id on the track.
    pub left: &'p Clip,
    /// The clip that starts there.
    pub right: &'p Clip,
}

/// The Smooth Cut `transition` of the track at place `track_at` of `timeline`, with both its
/// clips; none of another kind, or where the track has not both.
fn cut_on<'p>(
    timeline: &'p Timeline,
    track_at: usize,
    transition: &'p Transition,
) -> Option<Cut<'p>> {
    if transition.kind != TransitionKind::SmoothCut {
        return None;
    }
    let track: &Track = timeline.tracks.get(track_at)?;
    let clip = |id: &str| {
        track
            .clips
            .iter()
            .find(|clip| clip.id == id)
            .map(|clip| &**clip)
    };
    Some(Cut {
        timeline,
        track_at,
        transition,
        left: clip(&transition.left)?,
        right: clip(&transition.right)?,
    })
}

/// The places of the tracks of picture of `timeline`.
fn of_picture(timeline: &Timeline) -> impl Iterator<Item = usize> + '_ {
    timeline
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| track.kind == TrackKind::Video)
        .map(|(at, _)| at)
}

/// The Smooth Cut `transition` of timeline `timeline` of `project`, on a track of picture.
#[must_use]
pub fn cut_named<'p>(project: &'p Project, timeline: &str, transition: &str) -> Option<Cut<'p>> {
    let timeline: &Timeline = project.timelines.iter().find(|each| each.id == timeline)?;
    of_picture(timeline).find_map(|at| {
        let found = timeline.tracks[at]
            .transitions
            .iter()
            .find(|each| each.id == transition)?;
        cut_on(timeline, at, found)
    })
}

/// The Smooth Cuts of `project` from clip `left` to clip `right`, in the order of the timelines
/// and of their tracks of picture: one, but where the project holds copies of a timeline.
#[must_use]
pub fn cuts_between<'p>(project: &'p Project, left: &str, right: &str) -> Vec<Cut<'p>> {
    let mut cuts = Vec::new();
    for timeline in &project.timelines {
        let timeline: &Timeline = timeline;
        for at in of_picture(timeline) {
            let found = timeline.tracks[at]
                .transitions
                .iter()
                .filter(|each| each.left == left && each.right == right);
            cuts.extend(found.filter_map(|transition| cut_on(timeline, at, transition)));
        }
    }
    cuts
}

/// The media of `clip` in `project`: the first of its id.
#[must_use]
pub fn media_of<'p>(project: &'p Project, clip: &Clip) -> Option<&'p Media> {
    let id = clip.media()?;
    project
        .media
        .iter()
        .find(|media| media.id == *id)
        .map(|media| &**media)
}

/// The source frames of the pictures that a Smooth Cut morphs at each of its frames, from the
/// first: of the left clip's and of the right clip's, as their layers show them. None where a
/// frame of it shows no morph (a side that is off, a track that is off, or no picture of
/// media).
#[must_use]
pub fn smooth_frames(project: &Project, cut: &Cut<'_>) -> Option<Vec<[i64; 2]>> {
    let (left, right) = (media_of(project, cut.left)?, media_of(project, cut.right)?);
    let frame_of = |media: &Media, tick: i64| {
        let video = media.facts.video.as_ref()?;
        Some(span::media_frame(tick, video.rate, media.facts.duration))
    };
    let indexed = resolve::Indexed::of(cut.timeline);
    let (after, before) = cut.transition.handles();
    let (start, end) = (cut.right.start - before, cut.right.start + after);
    let mut frames = Vec::with_capacity(usize::try_from(end - start).unwrap_or(0));
    for frame in start..end {
        let layers = indexed.video_of_track_at(project, cut.track_at, frame);
        let tick = |clip: &Clip| {
            layers
                .iter()
                .find_map(|layer| match (&layer.content, &layer.morph) {
                    (Content::Media { tick, .. }, Some(_)) if layer.clip == clip.id => Some(*tick),
                    _ => None,
                })
        };
        frames.push([
            frame_of(left, tick(cut.left)?)?,
            frame_of(right, tick(cut.right)?)?,
        ]);
    }
    Some(frames)
}

/// The series of the morphs of the Smooth Cut `cut`, whose frames morph the pictures `frames`
/// ([`smooth_frames`]), made on `device` (§10.3): of both media, the pictures of every frame of
/// it, its mode, the scale and the device class, and the `UltraNR` of each side as written. None
/// where a side is of no media.
#[must_use]
pub fn smooth_id(
    project: &Project,
    cut: &Cut<'_>,
    frames: &[[i64; 2]],
    device: Device,
) -> Option<SeriesId> {
    let (left, right) = (media_of(project, cut.left)?, media_of(project, cut.right)?);
    let settings = cut.transition.smooth.unwrap_or(SmoothCut::DEFAULT);
    let settings = json!({
        "model": MODEL,
        "version": VERSION,
        "scale": scale_of(project, cut.left, left).name(),
        "device": class(device),
        "mode": settings.mode,
        "media": [left.identity.digest, right.identity.digest],
        "frames": frames,
        "nr": [grade::ai::source_nr(cut.left), grade::ai::source_nr(cut.right)],
    });
    Some(SeriesId::new(SMOOTH, &left.identity.digest, settings))
}

/// R'G'B' of a picture as its file holds it, in its own coding: what RIFE takes.
fn rgb_of(picture: &NativePicture) -> Plane<[f32; 3]> {
    let coded = coded_range(picture, true);
    Plane {
        width: coded.width,
        height: coded.height,
        data: coded.data.iter().map(|&[r, g, b, _]| [r, g, b]).collect(),
    }
}

/// `plane` with an alpha of 1, as a made picture is made of.
fn rgba_of(plane: &Plane<[f32; 3]>) -> Plane<[f32; 4]> {
    Plane {
        width: plane.width,
        height: plane.height,
        data: plane.data.iter().map(|&[r, g, b]| [r, g, b, 1.0]).collect(),
    }
}

/// `picture` grey, made 32 × 32 by the mean of what each pixel covers.
#[allow(
    clippy::cast_precision_loss,
    reason = "a mean of a few thousand values of 0 to 1"
)]
fn grey_of(picture: &Plane<[f32; 3]>) -> Vec<f64> {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let mut sums = vec![0.0; SIDE * SIDE];
    let mut counts = vec![0_u32; SIDE * SIDE];
    for (y, row) in picture.data.chunks(width.max(1)).enumerate().take(height) {
        let down = y * SIDE / height.max(1);
        for (x, &[r, g, b]) in row.iter().enumerate() {
            let at = down * SIDE + x * SIDE / width.max(1);
            sums[at] += 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
            counts[at] += 1;
        }
    }
    sums.iter()
        .zip(&counts)
        .map(|(sum, count)| sum / f64::from((*count).max(1)))
        .collect()
}

/// How alike two grey pictures of one size are, by SSIM over the whole of them (constants of
/// values of 0 to 1).
#[allow(clippy::cast_precision_loss, reason = "a count of 1024 values")]
fn ssim(first: &[f64], second: &[f64]) -> f64 {
    let count = first.len().max(1) as f64;
    let mean = |values: &[f64]| values.iter().sum::<f64>() / count;
    let (of_first, of_second) = (mean(first), mean(second));
    let (mut spread_first, mut spread_second, mut together) = (0.0, 0.0, 0.0);
    for (a, b) in first.iter().zip(second) {
        let (da, db) = (a - of_first, b - of_second);
        spread_first += da * da;
        spread_second += db * db;
        together += da * db;
    }
    let (spread_first, spread_second, together) = (
        spread_first / count,
        spread_second / count,
        together / count,
    );
    let (low, high) = (0.01_f64.powi(2), 0.03_f64.powi(2));
    (2.0 * of_first * of_second + low) * (2.0 * together + high)
        / ((of_first * of_first + of_second * of_second + low)
            * (spread_first + spread_second + high))
}

/// Whether two pictures lie across a cut: their grey pictures of 32 × 32 alike by less than
/// [`CUT`].
#[must_use]
pub fn across_cut(first: &Plane<[f32; 3]>, second: &Plane<[f32; 3]>) -> bool {
    ssim(&grey_of(first), &grey_of(second)) < CUT
}

/// The last few things made of pictures (their R'G'B', the features of RIFE's head), each by
/// what it is known by (its source frame, told apart from those of another media where a job
/// reads two): a picture between two pairs is read, and run through the head, once.
struct Kept<T> {
    kept: Vec<(i64, T)>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self { kept: Vec::new() }
    }
}

impl<T> Kept<T> {
    /// Whether the thing known by `known` is kept, made by `make` where it is not (none where
    /// it cannot be made): the one used last is kept last, and the oldest let go past [`KEPT`].
    ///
    /// # Errors
    /// What `make` met.
    fn ensure<E>(
        &mut self,
        known: i64,
        make: impl FnOnce() -> Result<Option<T>, E>,
    ) -> Result<bool, E> {
        if let Some(at) = self.kept.iter().position(|(of, _)| *of == known) {
            let found = self.kept.remove(at);
            self.kept.push(found);
            return Ok(true);
        }
        let Some(value) = make()? else {
            return Ok(false);
        };
        if self.kept.len() >= KEPT {
            self.kept.remove(0);
        }
        self.kept.push((known, value));
        Ok(true)
    }

    /// As [`Kept::ensure`], of what is made without fail.
    fn ensure_some(&mut self, known: i64, make: impl FnOnce() -> Option<T>) -> bool {
        match self.ensure::<Infallible>(known, || Ok(make())) {
            Ok(held) => held,
            Err(never) => match never {},
        }
    }

    /// The thing known by `known`, where it is kept.
    fn get(&self, known: i64) -> Option<&T> {
        self.kept
            .iter()
            .find(|(of, _)| *of == known)
            .map(|(_, kept)| kept)
    }
}

/// A picture that RIFE is given, with what its feature is known by ([`Kept`]).
type Side<'a> = (i64, &'a Plane<[f32; 3]>);

/// Run the file `file` of RIFE through the runtime `ai` (a fake of the tests where one stands
/// in for it).
///
/// # Errors
/// What the run met.
fn run_of(
    ai: &Runtime,
    file: &str,
    inputs: Vec<Input>,
    cancel: &Cancel,
) -> Result<Vec<Output>, InferError> {
    #[cfg(test)]
    if let Some(fake) = fakes::of(ai) {
        return fake(file, inputs);
    }
    ai.run(MODEL, file, inputs, cancel)
}

/// The in-between of `first` and `second`, pictures as their files hold them, `weight` of the
/// way, made by RIFE at `scale` through the runtime `ai`; none where `cut` asks whether they lie
/// across a cut and they do, or where they are not of one size, which are not mixed.
///
/// # Errors
/// What the runs of the model met: a file missing, a run that failed or was cancelled.
pub fn between(
    ai: &Runtime,
    (first, second): (&NativePicture, &NativePicture),
    weight: f32,
    scale: Scale,
    cut: bool,
    cancel: &Cancel,
) -> Result<Option<Picture>, InferError> {
    let (first, second) = (rgb_of(first), rgb_of(second));
    let sides = ((0, &first), (1, &second));
    made_of(
        ai,
        sides,
        weight,
        (scale, cut),
        cancel,
        &mut Kept::default(),
    )
}

/// As [`between`], of pictures already made R'G'B', each known by its own for `heads`.
///
/// # Errors
/// As [`between`].
fn made_of(
    ai: &Runtime,
    ((at_first, first), (at_second, second)): (Side<'_>, Side<'_>),
    weight: f32,
    (scale, cut): (Scale, bool),
    cancel: &Cancel,
    heads: &mut Kept<rife::Feature>,
) -> Result<Option<Picture>, InferError> {
    if (first.width, first.height) != (second.width, second.height)
        || (cut && across_cut(first, second))
    {
        return Ok(None);
    }
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for &value in first.data.iter().chain(&second.data).flatten() {
        low = low.min(value);
        high = high.max(value);
    }
    // Cached heads are keyed by frame, so keep pair-specific scaling local.
    let mut local = Kept::default();
    let scaled;
    let (first, second, heads) = if low < 0.0 || high > 1.0 {
        scaled = [first, second].map(|picture| Plane {
            width: picture.width,
            height: picture.height,
            data: picture
                .data
                .iter()
                .map(|pixel| pixel.map(|v| (v - low) / (high - low)))
                .collect(),
        });
        (&scaled[0], &scaled[1], &mut local)
    } else {
        (first, second, heads)
    };
    let head = |inputs: Vec<Input>| run_of(ai, HEAD, inputs, cancel);
    let flow = |inputs: Vec<Input>| run_of(ai, scale.file(), inputs, cancel);
    for (known, picture) in [(at_first, first), (at_second, second)] {
        heads.ensure(known, || {
            rife::feature(picture, scale.rife(), &head).map(Some)
        })?;
    }
    let (Some(of_first), Some(of_second)) = (heads.get(at_first), heads.get(at_second)) else {
        return Err(InferError::Run(
            "the features of RIFE's head were let go before their pair was made".into(),
        ));
    };
    let mut made = rife::between(
        first,
        second,
        of_first,
        of_second,
        weight,
        scale.rife(),
        &flow,
    )?;
    if low < 0.0 || high > 1.0 {
        for value in made.data.iter_mut().flatten() {
            *value = *value * (high - low) + low;
        }
    }
    Ok(Some(Picture::of(&rgba_of(&made))))
}

/// The bytes that a series keeps of an in-between, or of none (an empty item: a cut).
#[must_use]
pub fn bytes_of(made: Option<&Picture>) -> Vec<u8> {
    made.map_or_else(Vec::new, Picture::to_bytes)
}

/// An in-between that a clip drawn by Speed Warp shows: its item, the source frame of its first
/// picture (the second is the next), and how far between the two it lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warped {
    pub item: i64,
    pub first: i64,
    pub weight: f32,
}

/// The frames of its track at which `clip` is seen: its own, and those of the transitions at
/// either end of it, where it is shown beyond its ends.
fn shown_over(track: &Track, clip: &Clip) -> Range<i64> {
    let mut over = clip.start..clip.end();
    for transition in &track.transitions {
        if transition.left != clip.id && transition.right != clip.id {
            continue;
        }
        let Some(right) = track.clips.iter().find(|each| each.id == transition.right) else {
            continue;
        };
        let (after, before) = transition.handles();
        over.start = over.start.min(right.start - before);
        over.end = over.end.max(right.start + after);
    }
    over
}

/// The in-betweens that `clip`, a clip of the track at place `track_at` of `timeline` of
/// `project`, of `media`, shows at each of the frames at which it is seen whose place lies
/// between two pictures that follow one another (as `resolve` gives its layers there), each
/// once, in the order of its frames; of the first pictures from `frames[0]` to `frames[1]`
/// alone where they are given.
#[must_use]
pub fn warped_frames(
    project: &Project,
    (timeline, track_at): (&Timeline, usize),
    clip: &Clip,
    media: &Media,
    frames: Option<[i64; 2]>,
) -> Vec<Warped> {
    let (Some(video), Some(track)) = (media.facts.video.as_ref(), timeline.tracks.get(track_at))
    else {
        return Vec::new();
    };
    let frame_of = |tick: i64| span::media_frame(tick, video.rate, media.facts.duration);
    let indexed = resolve::Indexed::of(timeline);
    let mut seen = HashSet::new();
    let mut warped = Vec::new();
    for frame in shown_over(track, clip) {
        for layer in indexed.video_of_track_at(project, track_at, frame) {
            let (Content::Media { tick, .. }, Some(blend)) = (&layer.content, layer.blend) else {
                continue;
            };
            let first = frame_of(*tick);
            let within = frames.is_none_or(|[from, to]| (from..=to).contains(&first));
            if layer.clip != clip.id || !blend.flow || frame_of(blend.tick) != first + 1 || !within
            {
                continue;
            }
            let item = warp_item(first, blend.weight);
            if seen.insert(item) {
                warped.push(Warped {
                    item,
                    first,
                    weight: blend.weight,
                });
            }
        }
    }
    warped
}

/// The fields of `speed_warp`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WarpAsked {
    /// `speed_warp`: whoever routed the job here read it.
    #[serde(rename = "kind", default)]
    _kind: serde::de::IgnoredAny,
    timeline: Id,
    clip: Id,
    /// Of the source frames of the first pictures, from the first to the last.
    #[serde(default)]
    frames: Option<[i64; 2]>,
}

/// The fields of `smooth_cut`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SmoothAsked {
    /// `smooth_cut`: whoever routed the job here read it.
    #[serde(rename = "kind", default)]
    _kind: serde::de::IgnoredAny,
    timeline: Id,
    transition: Id,
}

/// The fields of a job, read; else why not, as `video.job` refuses them.
fn fields<T: for<'de> Deserialize<'de>>(params: &Value) -> Result<T, String> {
    T::deserialize(params).map_err(|error| error.to_string())
}

/// Where a clip lies: its timeline and the place of its track of picture, the clip, and its
/// media.
type Placed<'p> = (&'p Timeline, usize, &'p Clip, &'p Media);

/// The clip `clip` of timeline `timeline` of `project`, on a track of picture, of media.
fn clip_of<'p>(project: &'p Project, timeline: &str, clip: &str) -> Result<Placed<'p>, String> {
    let shown: &Timeline = project
        .timelines
        .iter()
        .find(|each| each.id == timeline)
        .ok_or_else(|| format!("there is no timeline {timeline}"))?;
    let (track_at, found) = of_picture(shown)
        .find_map(|at| {
            let found = shown.tracks[at].clips.iter().find(|each| each.id == clip)?;
            Some((at, &**found))
        })
        .ok_or_else(|| format!("there is no clip {clip} of picture on timeline {timeline}"))?;
    let media = media_of(project, found).ok_or_else(|| format!("clip {clip} is of no media"))?;
    Ok((shown, track_at, found, media))
}

/// The refusal of fields that a job does not take, or that name nothing there.
fn refused(message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": "job_fields"}))
}

/// The failure of a job of `reason`, saying `message`.
fn failure(reason: &'static str, message: impl Into<String>) -> JobFailure {
    JobFailure::new(reason, message)
}

/// The failure of a job whose run of the model met `error`: `cancelled` where it was cancelled,
/// else `model`, the model named in its result, so that the page can offer it.
fn inferred(error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return failure("cancelled", "the job was cancelled");
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{MODEL}: {error}"),
        result: Some(json!({ "model": MODEL })),
    }
}

/// That the head of RIFE and its flow at `scale` can be run, before anything is read (§7.1: a
/// kind that needs a model that is not installed fails at once).
///
/// # Errors
/// A file is not installed, cannot be trusted, or the runtime does not load (`model`).
fn ready(ai: &Runtime, scale: Scale) -> Result<(), JobFailure> {
    #[cfg(test)]
    if fakes::of(ai).is_some() {
        return Ok(());
    }
    for file in [HEAD, scale.file()] {
        ai.session(MODEL, file).map_err(|error| inferred(&error))?;
    }
    Ok(())
}

/// What a job of a series gives once it has made what it lacks: no change, and the runs held.
fn outcome(done: Value) -> JobOutcome {
    JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_| true),
        result: Value::Object(serde_json::Map::from_iter([("done".to_owned(), done)])),
        unrecorded: false,
    }
}

/// A job that stopped where it was: cancelled, or giving way (it keeps what it made).
///
/// # Errors
/// Always where it stops: `cancelled`, or `yielded` for an engine's own job that is to give
/// way (§7.3).
fn stopped(context: &VideoJobContext<'_>, series: &Series) -> Result<(), JobFailure> {
    if context.cancelled() {
        let _ = series.flush();
        return Err(failure("cancelled", "the job was cancelled"));
    }
    if context.should_yield() {
        series
            .flush()
            .map_err(|error| failure("failed", error.to_string()))?;
        return Err(failure(
            "yielded",
            "the job gave way and keeps what it made",
        ));
    }
    Ok(())
}

/// How a job tells how far it has come: its stage, when it began to make, when it last told,
/// and how many it has to make.
struct Telling {
    stage: &'static str,
    began: Instant,
    told: Option<Instant>,
    count: usize,
}

impl Telling {
    /// A job of stage `stage` that is to make `count` pictures.
    fn new(stage: &'static str, count: usize) -> Telling {
        Telling {
            stage,
            began: Instant::now(),
            told: None,
            count,
        }
    }

    /// Tell that `done` of the pictures are made, with the runs held of `series` and, once a
    /// few are made, an estimate of the seconds left: at most every [`PROGRESS_EVERY`], and
    /// always at the end (`last`).
    #[allow(clippy::cast_precision_loss, reason = "counts of pictures")]
    fn tell(
        &mut self,
        context: &mut VideoJobContext<'_>,
        series: &Series,
        done: usize,
        last: bool,
    ) {
        if !last && self.told.is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
            return;
        }
        self.told = Some(Instant::now());
        let share = if self.count == 0 {
            1.0
        } else {
            done as f64 / self.count as f64
        };
        let eta = (done >= ESTIMATED_AFTER && done < self.count)
            .then(|| self.began.elapsed().as_secs_f64() / done as f64 * (self.count - done) as f64);
        (context.progress)(Progress {
            stage: self.stage,
            share,
            done: Some(series.done()),
            eta,
        });
    }
}

/// The hooks of a job: its own parts attached, so that what it asks of `UltraNR` is made there.
fn hooks_of(parts: &Arc<VideoParts>) -> Hooks {
    let hooks = Hooks::default();
    hooks.attach(parts);
    hooks
}

/// A read of `picture`, source frame `frame` of the original of `media`, as `clip` shows it:
/// what [`ultra_nr::denoised`] is given of a picture that a job read for itself.
fn read_of(picture: Arc<NativePicture>, clip: &Clip, media: &Media, frame: i64) -> Read {
    let video = media.facts.video.as_ref();
    let rate = video.map_or(Rate { num: 25, den: 1 }, |video| video.rate);
    let scale = media.facts.duration.scale;
    let tick = Time {
        ticks: rate.ticks_of(frame, scale),
        scale,
    };
    Read {
        picture,
        exact: true,
        source: crate::transport::Source::Original,
        rotation: video.map_or(0, |video| video.rotation),
        provenance: Provenance {
            clip: clip.id.clone(),
            media: media.id.clone(),
            identity: media.identity.clone(),
            source: crate::transport::Source::Original,
            proxy_version: 0,
            requested_tick: tick,
            requested_frame: frame,
            decoded_frame: frame,
            decoded_tick: tick,
        },
        raw: None,
        scaled_pending: false,
    }
}

/// The picture of source frame `frame` of the original of `media`, as RIFE is given it for
/// `clip`: denoised first where `UltraNR` is in force for it (§10.5, made there and then where
/// it is not yet), else as its file holds it. None past the end, or where it cannot be read.
fn source_picture(
    (hooks, project): (&Hooks, &Project),
    (clip, media): (&Clip, &Media),
    frames: &mut Frames,
    frame: i64,
) -> Option<Plane<[f32; 3]>> {
    let picture = frames.native(frame)?;
    if picture.alpha != clavilux_media::Alpha::Opaque {
        return None;
    }
    if grade::ai::source_nr(clip).is_none() {
        return Some(rgb_of(&picture));
    }
    let read = read_of(Arc::clone(&picture), clip, media, frame);
    Some(
        match ultra_nr::denoised(hooks, project, clip, media, &read, Wanted::Export) {
            Found::Ready(denoised) => rgb_of(&denoised),
            Found::Pending => return None,
            Found::Off => rgb_of(&picture),
        },
    )
}

/// What a job asks of the pictures of the original of `media`: as its file holds them.
fn wanted_frames(media: &Media) -> FramesWant {
    let video = media.facts.video.as_ref();
    FramesWant {
        long_side: video.map_or(1920, |video| video.width.max(video.height)),
        original: true,
        managed: false,
    }
}

/// The project as the engine has it now, a snapshot shared with it.
fn snapshot(parts: &VideoParts) -> Arc<Project> {
    parts.state.blocking_lock().snapshot()
}

/// Run `speed_warp {timeline, clip, frames?}`: every in-between that the clip shows and its
/// series lacks made by RIFE and kept, a cut kept as an empty item; nothing changes in the
/// project. A clip that is no longer drawn by Speed Warp has nothing to make.
///
/// # Errors
/// Fields it does not take (`job_fields`) or that name nothing (`missing`); the model cannot be
/// run (`model`); the job was cancelled (`cancelled`) or gave way (`yielded`); the derived cache
/// or the media could not be read or written (`failed`).
pub fn run_speed_warp(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: WarpAsked = fields(params).map_err(|message| failure("job_fields", message))?;
    let parts = Arc::clone(&context.parts);
    let project = snapshot(&parts);
    let (timeline, track_at, clip, media) = clip_of(&project, &asked.timeline, &asked.clip)
        .map_err(|message| failure("missing", message))?;
    if !motion::speed_warp(&project, clip) {
        return Ok(outcome(json!([])));
    }
    let scale = scale_of(&project, clip, media);
    ready(&parts.ai, scale)?;
    let id = warp_id(&project, clip, media, parts.ai.device_of(MODEL));
    let series = Series::open(&parts.stores, &id, CHUNK, ENCODING)
        .map_err(|error| failure("failed", error.to_string()))?;
    let missing: Vec<Warped> =
        warped_frames(&project, (timeline, track_at), clip, media, asked.frames)
            .into_iter()
            .filter(|warped| !series.has(warped.item))
            .collect();
    if missing.is_empty() {
        return Ok(outcome(json!(series.done())));
    }
    let mut frames = Frames::open(&project, media, wanted_frames(media))
        .map_err(|fault| failure("failed", fault.message))?;
    let hooks = hooks_of(&parts);
    let mut heads = Kept::default();
    let mut pictures = Kept::default();
    let mut telling = Telling::new("warping", missing.len());
    for (done, warped) in missing.iter().enumerate() {
        stopped(context, &series)?;
        let (place, next) = (warped.first, warped.first + 1);
        for frame in [place, next] {
            pictures.ensure_some(frame, || {
                source_picture((&hooks, &project), (clip, media), &mut frames, frame)
            });
        }
        // A picture that cannot be read leaves its in-between unmade: the stand-in is drawn.
        let (Some(first), Some(second)) = (pictures.get(place), pictures.get(next)) else {
            continue;
        };
        let made = made_of(
            &parts.ai,
            ((place, first), (next, second)),
            warped.weight,
            (scale, true),
            &context.cancel,
            &mut heads,
        )
        .map_err(|error| inferred(&error))?;
        series
            .put(warped.item, &bytes_of(made.as_ref()))
            .map_err(|error| failure("failed", error.to_string()))?;
        telling.tell(context, &series, done + 1, false);
    }
    series
        .flush()
        .map_err(|error| failure("failed", error.to_string()))?;
    telling.tell(context, &series, missing.len(), true);
    Ok(outcome(json!(series.done())))
}

/// The rotation of the pictures of `media`, as its facts say.
fn turned(media: &Media) -> i16 {
    media.facts.video.as_ref().map_or(0, |video| video.rotation)
}

/// Run `smooth_cut {timeline, transition}`: the morph of every frame of the Smooth Cut that its
/// series lacks made by RIFE of the two sides' pictures and kept. A Smooth Cut without Speed
/// Warp, or whose sides are not alike (a dissolve), has nothing to make.
///
/// # Errors
/// As [`run_speed_warp`].
#[allow(
    clippy::too_many_lines,
    reason = "the Smooth Cut found, its series and its pictures opened, then each frame made"
)]
pub fn run_smooth_cut(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: SmoothAsked = fields(params).map_err(|message| failure("job_fields", message))?;
    let parts = Arc::clone(&context.parts);
    let project = snapshot(&parts);
    let cut = cut_named(&project, &asked.timeline, &asked.transition).ok_or_else(|| {
        failure(
            "missing",
            format!(
                "there is no Smooth Cut {} on timeline {}",
                asked.transition, asked.timeline
            ),
        )
    })?;
    let settings = cut.transition.smooth.unwrap_or(SmoothCut::DEFAULT);
    let (Some(left), Some(right)) = (media_of(&project, cut.left), media_of(&project, cut.right))
    else {
        return Ok(outcome(json!([])));
    };
    let device = parts.ai.device_of(MODEL);
    let Some(frames) = smooth_frames(&project, &cut).filter(|_| settings.speed_warp) else {
        return Ok(outcome(json!([])));
    };
    let Some(id) = smooth_id(&project, &cut, &frames, device) else {
        return Ok(outcome(json!([])));
    };
    let scale = scale_of(&project, cut.left, left);
    ready(&parts.ai, scale)?;
    let series = Series::open(&parts.stores, &id, CHUNK, ENCODING)
        .map_err(|error| failure("failed", error.to_string()))?;
    let count = i64::try_from(frames.len()).unwrap_or(i64::MAX);
    let missing: Vec<(i64, [i64; 2])> = (0_i64..)
        .zip(frames.iter().copied())
        .filter(|(k, _)| !series.has(*k))
        .collect();
    if missing.is_empty() {
        return Ok(outcome(json!(series.done())));
    }
    let mut of_left = Frames::open(&project, left, wanted_frames(left))
        .map_err(|fault| failure("failed", fault.message))?;
    let mut of_right = Frames::open(&project, right, wanted_frames(right))
        .map_err(|fault| failure("failed", fault.message))?;
    let hooks = hooks_of(&parts);
    // The pictures of the two sides are told apart by what they are known by: even of the
    // left, odd of the right, so that a picture of a Faster cut, the same at every frame, is
    // read and run through the head once.
    let mut heads = Kept::default();
    let mut pictures = Kept::default();
    let mut telling = Telling::new("morphing", missing.len());
    for (done, (k, [at_left, at_right])) in missing.iter().copied().enumerate() {
        stopped(context, &series)?;
        let sides = (of_left.native(at_left), of_right.native(at_right));
        let (Some(first), Some(second)) = sides else {
            continue;
        };
        let alike = draw::morphable(
            &project,
            (cut.left, left, &*first, turned(left)),
            (cut.right, right, &*second, turned(right)),
        );
        if !alike {
            // A dissolve: nothing of it is made.
            series
                .flush()
                .map_err(|error| failure("failed", error.to_string()))?;
            return Ok(outcome(json!(series.done())));
        }
        let known = (
            at_left.saturating_mul(2),
            at_right.saturating_mul(2).saturating_add(1),
        );
        pictures.ensure_some(known.0, || {
            source_picture((&hooks, &project), (cut.left, left), &mut of_left, at_left)
        });
        pictures.ensure_some(known.1, || {
            source_picture(
                (&hooks, &project),
                (cut.right, right),
                &mut of_right,
                at_right,
            )
        });
        let (Some(a), Some(b)) = (pictures.get(known.0), pictures.get(known.1)) else {
            continue;
        };
        let made = made_of(
            &parts.ai,
            ((known.0, a), (known.1, b)),
            weight_of(k, count),
            (scale, false),
            &context.cancel,
            &mut heads,
        )
        .map_err(|error| inferred(&error))?;
        series
            .put(k, &bytes_of(made.as_ref()))
            .map_err(|error| failure("failed", error.to_string()))?;
        telling.tell(context, &series, done + 1, false);
    }
    series
        .flush()
        .map_err(|error| failure("failed", error.to_string()))?;
    telling.tell(context, &series, missing.len(), true);
    Ok(outcome(json!(series.done())))
}

/// How far the morph of frame `k` of a Smooth Cut of `count` frames is: `(k + 1) / (count + 1)`,
/// as `resolve` gives it.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a share of the frames of a transition"
)]
fn weight_of(k: i64, count: i64) -> f32 {
    ((k as f64 + 1.0) / (count as f64 + 1.0)) as f32
}

/// Where a job of `params` runs: on the card where RIFE's sessions run there, else on the
/// processor.
pub fn lane(parts: &VideoParts, _params: &Value) -> Lane {
    if parts.ai.device_of(MODEL) == Device::Gpu {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// The jobs that `project` asks of this module (§7.6), each with its `kind`: a `speed_warp`
/// for every clip of media drawn by Speed Warp that is on, on a track of picture that is on,
/// and a `smooth_cut` for every Smooth Cut with Speed Warp on such a track, of every timeline.
/// Nothing is read but the project.
#[must_use]
pub fn wanted(project: &Project) -> Vec<Value> {
    let mut wanted = Vec::new();
    for timeline in &project.timelines {
        let tracks = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video && track.enabled);
        for track in tracks {
            for clip in track.clips.iter().filter(|clip| clip.enabled) {
                if clip.media().is_some() && motion::speed_warp(project, clip) {
                    wanted
                        .push(json!({"kind": WARP_JOB, "timeline": timeline.id, "clip": clip.id}));
                }
            }
            for transition in &track.transitions {
                let settings = transition.smooth.unwrap_or(SmoothCut::DEFAULT);
                if transition.kind == TransitionKind::SmoothCut && settings.speed_warp {
                    wanted.push(json!({
                        "kind": SMOOTH_JOB,
                        "timeline": timeline.id,
                        "transition": transition.id,
                    }));
                }
            }
        }
    }
    wanted
}

/// The series that a job of `params` makes, by the id of its media (of the left side's, for a
/// Smooth Cut), as the job opens it: what `video.series` answers from. A Smooth Cut that shows
/// no morph makes none.
///
/// # Errors
/// Fields that the kind does not take, or that name nothing there (`-32602`, `job_fields`).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let device = parts.ai.device_of(MODEL);
    if params.get("kind").and_then(Value::as_str) == Some(SMOOTH_JOB) {
        let asked: SmoothAsked = fields(params).map_err(refused)?;
        let cut = cut_named(project, &asked.timeline, &asked.transition).ok_or_else(|| {
            refused(format!(
                "there is no Smooth Cut {} on timeline {}",
                asked.transition, asked.timeline
            ))
        })?;
        let id = smooth_frames(project, &cut)
            .and_then(|frames| smooth_id(project, &cut, &frames, device));
        let media = media_of(project, cut.left).map(|media| media.id.clone());
        return Ok(media.zip(id).into_iter().collect());
    }
    let asked: WarpAsked = fields(params).map_err(refused)?;
    let (_, _, clip, media) = clip_of(project, &asked.timeline, &asked.clip).map_err(refused)?;
    Ok(vec![(
        media.id.clone(),
        warp_id(project, clip, media, device),
    )])
}

/// Runs of RIFE that stand in for the model in the tests, by the runtime that they stand in
/// for: no file of a model is ever run by a test.
#[cfg(test)]
pub(crate) mod fakes {
    use std::sync::{Arc, Mutex, PoisonError};

    use clavilux_infer::{InferError, Input, Output, OutputData, Runtime};

    /// A run of a file of RIFE: the file, its inputs, its outputs.
    pub(crate) type Fake =
        Arc<dyn Fn(&str, Vec<Input>) -> Result<Vec<Output>, InferError> + Send + Sync>;

    /// The fakes, by the address of the runtime that each stands in for.
    static FAKES: Mutex<Vec<(usize, Fake)>> = Mutex::new(Vec::new());

    /// While it is held, the runs of RIFE through its runtime are its fake's.
    pub(crate) struct Faked(usize);

    impl Drop for Faked {
        fn drop(&mut self) {
            let mut fakes = FAKES.lock().unwrap_or_else(PoisonError::into_inner);
            fakes.retain(|(of, _)| *of != self.0);
        }
    }

    /// From now on, while what it gives is held, the runs of RIFE through `ai` are `fake`'s.
    #[must_use]
    pub(crate) fn set(ai: &Arc<Runtime>, fake: Fake) -> Faked {
        let at = Arc::as_ptr(ai).addr();
        let mut fakes = FAKES.lock().unwrap_or_else(PoisonError::into_inner);
        fakes.retain(|(of, _)| *of != at);
        fakes.push((at, fake));
        Faked(at)
    }

    /// The fake that stands in for the runs of RIFE through `ai`, where one does.
    pub(super) fn of(ai: &Runtime) -> Option<Fake> {
        let at = std::ptr::from_ref(ai).addr();
        let fakes = FAKES.lock().unwrap_or_else(PoisonError::into_inner);
        fakes
            .iter()
            .find(|(of, _)| *of == at)
            .map(|(_, fake)| Arc::clone(fake))
    }

    /// A fake of RIFE: its head gives a feature of 0.5 everywhere, of the size of its picture,
    /// and its flow an in-between of `value` everywhere.
    pub(crate) fn flat(value: f32) -> Fake {
        Arc::new(
            move |file: &str, inputs: Vec<Input>| -> Result<Vec<Output>, InferError> {
                let shape = inputs
                    .first()
                    .map(|input| input.shape().to_vec())
                    .unwrap_or_default();
                let (high, wide) = (
                    shape.get(2).copied().unwrap_or(0),
                    shape.get(3).copied().unwrap_or(0),
                );
                let (name, channels, fill) = if file == super::HEAD {
                    ("feature", 4, 0.5)
                } else {
                    ("image", 3, value)
                };
                let side = |count: usize| i64::try_from(count).unwrap_or(i64::MAX);
                Ok(vec![Output {
                    name: name.into(),
                    shape: vec![1, side(channels), side(high), side(wide)],
                    data: OutputData::F32(vec![fill; channels * high * wide]),
                }])
            },
        )
    }

    /// A fake of RIFE whose every run fails, as one whose file is not installed does.
    pub(crate) fn failing() -> Fake {
        Arc::new(
            |file: &str, _: Vec<Input>| -> Result<Vec<Output>, InferError> {
                Err(InferError::Missing(format!("{file} of rife_425")))
            },
        )
    }
}

#[cfg(test)]
mod tests {
    //! What the series of Speed Warp and Smooth Cut are keyed by, the cut that is not mixed, the
    //! jobs that a project asks for, the frames that a clip warps, and an in-between made by a
    //! fake run of RIFE; no file of a model is run.

    use super::*;
    use clavilux_model::motion::{Motion, SmoothMode};
    use clavilux_model::retime::RetimeProcess;
    use clavilux_model::{Alignment, CrossfadeLevel, Speed};

    /// The sample with c1, of m1 at half its speed, drawn by Speed Warp (Better) over [0, 20).
    fn warped_sample() -> Project {
        let mut project = Project::sample();
        let timeline = &mut project.timelines[0];
        timeline
            .tracks
            .retain(|track| track.kind == TrackKind::Video);
        let clip = &mut timeline.tracks[0].clips[0];
        (clip.start, clip.length) = (0, 20);
        clip.speed = Speed { num: 1, den: 2 };
        clip.retime_process = RetimeProcess::OpticalFlow;
        clip.ai.motion = Some(Motion {
            estimation: Some(MotionEstimation::SpeedWarpBetter),
            range: None,
        });
        project
    }

    /// A Smooth Cut `id` of 4 frames from c1 to c9, of `settings`.
    fn cut(id: &str, settings: Option<SmoothCut>) -> Transition {
        Transition {
            id: id.into(),
            kind: TransitionKind::SmoothCut,
            left: "c1".into(),
            right: "c9".into(),
            length: 4,
            align: Alignment::Center,
            fade_in_level_db: CrossfadeLevel::Zero,
            fade_out_level_db: CrossfadeLevel::Zero,
            smooth: settings,
        }
    }

    /// The sample with c9, a copy of c1 cut at its frame 50, after it on V1, and the Smooth Cut
    /// `x1` of `settings` between them.
    fn smoothed(settings: Option<SmoothCut>) -> Project {
        let mut project = Project::sample();
        let track = &mut project.timelines[0].tracks[0];
        track.clips[0].length = 50;
        let mut second = (*track.clips[0]).clone();
        second.id = "c9".into();
        second.start = 50;
        track.clips.push(second.into());
        track.transitions = vec![cut("x1", settings)];
        project
    }

    #[test]
    fn an_in_between_is_kept_by_its_first_picture_and_its_weight_in_1024ths() {
        let parts = |item: i64| (item.div_euclid(STEPS), item.rem_euclid(STEPS));
        assert_eq!(warp_item(10, 0.5), 10 * 1024 + 512);
        assert_eq!(parts(warp_item(10, 0.5)), (10, 512));
        // Weights at the ends are held within the steps between two pictures.
        assert_eq!(warp_item(3, 0.0001), 3 * 1024 + 1);
        assert_eq!(warp_item(3, 0.9999), 3 * 1024 + 1023);
        assert_eq!(parts(warp_item(0, 0.25)), (0, 256));
    }

    #[test]
    fn the_frame_of_a_morph_is_found_again_from_its_weight() {
        for length in [1_i64, 2, 10, 24, 48] {
            for k in 0..length {
                assert_eq!(
                    smooth_item(weight_of(k, length), length),
                    k,
                    "{k} of {length}"
                );
            }
        }
    }

    #[test]
    fn the_series_of_a_clip_changes_with_its_scale_device_and_ultra_nr_and_not_with_its_place() {
        let project = warped_sample();
        let clip = &project.timelines[0].tracks[0].clips[0];
        let media = &project.media[0];
        let id = warp_id(&project, clip, media, Device::Gpu);
        assert_eq!(id.kind, WARP);
        assert_eq!(id.media, media.identity.digest);
        assert_eq!(id.settings["model"], MODEL);
        assert_eq!(id.settings["scale"], "full");
        assert_eq!(id.settings["nr"], Value::Null);
        // The same clip moved along the timeline keeps its series (D2).
        let mut moved = project.clone();
        moved.timelines[0].tracks[0].clips[0].start = 40;
        let clip_moved = &moved.timelines[0].tracks[0].clips[0];
        assert_eq!(warp_id(&moved, clip_moved, media, Device::Gpu), id);
        // On the processor, its series is another.
        assert_ne!(warp_id(&project, clip, media, Device::Cpu), id);
        // Faster runs a step smaller.
        let mut faster = project.clone();
        faster.timelines[0].tracks[0].clips[0].ai.motion = Some(Motion {
            estimation: Some(MotionEstimation::SpeedWarpFaster),
            range: None,
        });
        let clip_faster = &faster.timelines[0].tracks[0].clips[0];
        let id_faster = warp_id(&faster, clip_faster, media, Device::Gpu);
        assert_ne!(id_faster, id);
        assert_eq!(id_faster.settings["scale"], "half");
    }

    #[test]
    fn a_clip_drawn_by_speed_warp_warps_each_frame_between_two_pictures_once() {
        let project = warped_sample();
        let timeline = &project.timelines[0];
        let clip = &timeline.tracks[0].clips[0];
        let media = &project.media[0];
        let warped = warped_frames(&project, (timeline, 0), clip, media, None);
        // At half the speed, every second frame lies halfway between two pictures.
        assert_eq!(warped.len(), 10);
        let first_picture = warped[0].first;
        for (n, each) in (0_i64..).zip(&warped) {
            assert_eq!(each.first, first_picture + n);
            assert!((each.weight - 0.5).abs() < 1e-6, "{each:?}");
            assert_eq!(each.item, warp_item(each.first, 0.5));
        }
        // Of some first pictures alone.
        let some = [first_picture + 2, first_picture + 4];
        let fewer = warped_frames(&project, (timeline, 0), clip, media, Some(some));
        assert_eq!(fewer.len(), 3);
        // A clip retimed by Frame Blend mixes its pictures as they are: nothing is warped.
        let mut blended = project.clone();
        blended.timelines[0].tracks[0].clips[0].retime_process = RetimeProcess::FrameBlend;
        let timeline = &blended.timelines[0];
        let none = warped_frames(
            &blended,
            (timeline, 0),
            &timeline.tracks[0].clips[0],
            media,
            None,
        );
        assert_eq!(none, [] as [Warped; 0]);
    }

    #[test]
    fn a_project_asks_for_its_clips_drawn_by_speed_warp_and_its_smooth_cuts_with_it() {
        let mut project = warped_sample();
        assert_eq!(
            wanted(&project),
            [json!({"kind": "speed_warp", "timeline": "t1", "clip": "c1"})]
        );
        // Off, or on a track that is off: not asked for.
        project.timelines[0].tracks[0].clips[0].enabled = false;
        assert_eq!(wanted(&project), [] as [Value; 0]);
        project.timelines[0].tracks[0].clips[0].enabled = true;
        project.timelines[0].tracks[0].enabled = false;
        assert_eq!(wanted(&project), [] as [Value; 0]);
        // A Smooth Cut with Speed Warp, as a new one is, and one without it.
        let smooth = smoothed(None);
        assert_eq!(
            wanted(&smooth),
            [json!({"kind": "smooth_cut", "timeline": "t1", "transition": "x1"})]
        );
        let live = smoothed(Some(SmoothCut {
            mode: SmoothMode::Better,
            speed_warp: false,
        }));
        assert_eq!(wanted(&live), [] as [Value; 0]);
    }

    #[test]
    fn a_smooth_cut_morphs_each_of_its_frames_and_its_series_names_the_frames_and_both_media() {
        let better = smoothed(None);
        let found = cuts_between(&better, "c1", "c9");
        assert_eq!(found.len(), 1);
        let cut = &found[0];
        assert_eq!((cut.transition.id.as_str(), cut.track_at), ("x1", 0));
        let frames = smooth_frames(&better, cut).expect("a morph at each frame");
        // Of 4 frames, over [48, 52): Better morphs what the dissolve shows, frame by frame.
        assert_eq!(frames.len(), 4);
        assert_eq!(frames[0][0], 48);
        assert_eq!(frames[3][0], 51);
        let id = smooth_id(&better, cut, &frames, Device::Gpu).expect("a series");
        assert_eq!(id.kind, SMOOTH);
        assert_eq!(id.settings["frames"], json!(frames));
        assert_eq!(id.settings["mode"], "better");
        // Faster morphs the last picture before the cut with the first after it, at every frame.
        let faster = smoothed(Some(SmoothCut {
            mode: SmoothMode::Faster,
            speed_warp: true,
        }));
        let found = cuts_between(&faster, "c1", "c9");
        let frames = smooth_frames(&faster, &found[0]).expect("a morph at each frame");
        assert!(frames.iter().all(|pair| *pair == [49, 0]), "{frames:?}");
        assert_ne!(
            smooth_id(&faster, &found[0], &frames, Device::Gpu),
            Some(id)
        );
        // The job's fields name the transition.
        assert!(cut_named(&faster, "t1", "x1").is_some());
        assert!(cut_named(&faster, "t1", "x9").is_none());
    }

    #[test]
    fn two_pictures_of_one_shot_are_mixed_and_two_of_two_shots_are_not() {
        let plain = |value: f32| Plane::new(64, 36, [value; 3]);
        // A gradient and the same gradient a little moved: one shot.
        let gradient = |shift: u8| Plane {
            width: 64,
            height: 36,
            data: (0..36_u8)
                .flat_map(|_| (0..64_u8).map(move |x| [f32::from((x + shift) % 64) / 64.0; 3]))
                .collect(),
        };
        assert!(!across_cut(&gradient(0), &gradient(1)));
        // A gradient and its opposite: a cut.
        let opposite = Plane {
            width: 64,
            height: 36,
            data: gradient(0)
                .data
                .iter()
                .map(|&[r, g, b]| [1.0 - r, 1.0 - g, 1.0 - b])
                .collect(),
        };
        assert!(across_cut(&gradient(0), &opposite));
        // Two flat pictures far apart in brightness are of two shots.
        assert!(across_cut(&plain(0.05), &plain(0.95)));
        assert!(!across_cut(&plain(0.5), &plain(0.5)));
    }

    #[test]
    fn an_in_between_is_made_by_the_head_once_for_each_picture_and_the_flow_once_for_each_pair() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let heads = Arc::new(AtomicUsize::new(0));
        let flows = Arc::new(AtomicUsize::new(0));
        let flat = fakes::flat(0.25);
        let counted: fakes::Fake = {
            let (heads, flows) = (Arc::clone(&heads), Arc::clone(&flows));
            Arc::new(move |file: &str, inputs: Vec<Input>| {
                let count = if file == HEAD { &heads } else { &flows };
                count.fetch_add(1, Ordering::SeqCst);
                flat(file, inputs)
            })
        };
        let ai = Arc::new(Runtime::new(clavilux_infer::Paths::from_env()));
        let _faked = fakes::set(&ai, counted);
        let gradient = |shift: u8| Plane {
            width: 40,
            height: 20,
            data: (0..20_u8)
                .flat_map(|_| (0..40_u8).map(move |x| [f32::from((x + shift) % 40) / 40.0; 3]))
                .collect(),
        };
        let pictures = [gradient(0), gradient(1), gradient(2)];
        let mut kept = Kept::default();
        let cancel = Cancel::new();
        for (at, pair) in (0_i64..).zip(pictures.windows(2)) {
            let made = made_of(
                &ai,
                ((at, &pair[0]), (at + 1, &pair[1])),
                0.5,
                (Scale::Full, true),
                &cancel,
                &mut kept,
            )
            .unwrap()
            .expect("one shot");
            assert_eq!((made.width, made.height), (40, 20));
            assert!(made.halves.iter().all(|half| *half == 0x3400), "a quarter");
        }
        // Three pictures, two pairs: the middle picture's head ran once.
        assert_eq!(heads.load(Ordering::SeqCst), 3);
        assert_eq!(flows.load(Ordering::SeqCst), 2);
        // Across a cut, nothing is run, and none is made.
        let opposite = Plane {
            width: 40,
            height: 20,
            data: pictures[0]
                .data
                .iter()
                .map(|&[r, g, b]| [1.0 - r, 1.0 - g, 1.0 - b])
                .collect(),
        };
        let made = made_of(
            &ai,
            ((10, &pictures[0]), (11, &opposite)),
            0.5,
            (Scale::Full, true),
            &cancel,
            &mut Kept::default(),
        )
        .unwrap();
        assert!(made.is_none());
        assert_eq!(flows.load(Ordering::SeqCst), 2);
    }
}
