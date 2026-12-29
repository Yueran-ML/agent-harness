//! Object Removal (video spec §16.1, D26; the research §3.17): the job `object_removal` (Scene
//! Analysis), which fills what a node's key takes away of its clip's picture at each source frame
//! with what the frames about it show there, kept as the series `fill` of the derived cache; and
//! the plane of a frame, which the node's code lays (`clavilux_compose::grade::effects::removal`).
//!
//! # The hole and the picture
//!
//! At each source frame that the clip shows, the off-screen probe draws the node's key as the
//! Highlight BW mode draws it, of the clip alone over the upright picture of its source at the
//! size of the analysis (long side 1280 at most), and the picture that the node is given there
//! (`Probe::draw_key`); of a node of a composition, the picture linked into its Matte input, and
//! the clip's source. The hole is where the key is (above [`KEYED`]), grown by `grow` pixels of a
//! picture 1080 high; what lies within [`RING`] cells of it is asked too, for the seam and for
//! Adaptive.
//!
//! # The fill
//!
//! - **The flows** between each frame and the next are the compositor's Dense Inverse Search of
//!   the pictures as their file holds them, read back from the card
//!   (`clavilux_compose::flow::FlowReader`) and laid over the grid of the analysis, upright;
//!   within each hole they are made again of the flow about it as the Scene Mode says
//!   (`clavilux_ai::vision::flow::completed`: Background the motion of the picture fitted as an
//!   affine map and the rest made harmonic, Boundary made harmonic, Object as measured), by the
//!   multigrid Poisson of the compositor. With Assume No Motion, and of a still, nothing moves.
//! - **Propagation**: a sweep forward and a sweep backward carry the pixels of the nearest frames
//!   within the Search Range that show them along the flows into each hole, where the way back
//!   holds; what the two found is combined, the nearer frame weighing more.
//! - **What no frame shows**: with the Internal clean plate, of a moving camera, MI-GAN fills it on
//!   key frames (every 8th), and what it made is carried along the flows to the frames before it,
//!   until the next key frame makes it again; of a still camera (Assume No Motion, or a still), the
//!   median of the frames' unmasked pixels, the clean plate, fills it. With the External clean
//!   plate, the frame `plate_frame` of the clip is moved onto each frame by the homography that the
//!   cloud tracker of `clavilux-track` finds between them, in place of propagation; with Gray,
//!   nothing. What is left is grey (0.5), Resolve's sign that nothing was found. Where MI-GAN is
//!   not installed, what it would make is left grey too, and the result says so (`inpainted`).
//! - **The seam**: what fills the hole is laid with the Laplace correction of the photo spec §9.2
//!   (`photo::retouch::seam_corrected`): the difference about the hole between the frame's picture
//!   and what the fill's frames show there, made harmonic over the hole.
//!
//! The frames are worked in segments of at most [`SEGMENT`] frames that are not made yet, each read
//! with the frames of the Search Range about it: the forward sweep from the first of those, keeping
//! what it found of the segment, then the backward sweep from the last, which writes each frame's
//! item as it goes. So a job cancelled goes on, asked again, from the frames that are missing.
//!
//! # The series
//!
//! `fill`, an item a source frame: `u32` x, y, width and height of the patch (the bounds of the
//! hole and its ring) in cells of the analysis, `u16` width and height of the analysis, then RGBA
//! `f16` of each pixel of the patch (the fill within the hole, grey where nothing was found, the
//! picture about it; alpha 1 where the colour is known, 0 where nothing was found), then a byte a
//! pixel of the patch, 255 within the hole. A frame whose hole is empty has a patch of no pixels.
//! Its key holds the settings of the analysis (Assume No Motion, the Scene Mode, `grow`, the Search
//! Range, the clean plate and its frame, `generation`), the size of the analysis, whether it is of
//! a composition's node, and the digest of what draws the hole (the node's key, windows, qualifier
//! and Magic Mask, and the keys linked into it; of a composition, its nodes and links but the node
//! itself); never Blend Mode nor Show Mask, which the code does as it draws.
//!
//! # The plane
//!
//! `Rgba16Float` of the size of the analysis over the whole picture, made of the item of the frame:
//! of a grade's node, alpha 1 and the fill within the hole (grey where nothing was found), alpha 0
//! and the picture about it within the patch, alpha -1 beyond, as the code's Adaptive reads it; of
//! a composition's node, alpha 1 and the fill within the hole and nothing elsewhere. A frame with
//! no item is `Off` (no correction), never `Pending`, as a track's frames are: the analysis is asked
//! by Scene Analysis alone.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "cells of the analysis counted in floats and back, far below 2^24, colours made bytes \
              once held to 0..=1, counts of frames, and colours and places read between cells \
              named by the letters of their formulas"
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_ai::ranges::Ranges;
use clavilux_ai::vision::flow as holes;
use clavilux_ai::vision::flow::{Between, Completion, Grid, Rect, Seen, Sweep};
use clavilux_compose::flow::FlowReader;
use clavilux_compose::grade::effects::removal::GREY;
use clavilux_compose::plane::{Plane as CardPlane, PlaneFormat};
use clavilux_compose::poisson::{harmonic_cpu, Problem, CYCLES};
use clavilux_compose::Gpu;
use clavilux_infer::models::migan;
use clavilux_infer::{InferError, Input};
use clavilux_media::photo::{float_of_half, half};
use clavilux_media::NativePicture;
use clavilux_model::fusion::{Input as FusionInput, NodeKind as FusionKind};
use clavilux_model::grade::ai::{CleanPlate, NodeEffect, ObjectRemoval, SceneMode};
use clavilux_model::grade::{Port, Target as GradeTarget};
use clavilux_model::resolve::Content;
use clavilux_model::{Clip, Id, Media, Project, Timeline, TrackKind, VideoFacts};
use clavilux_pixels::Plane;
use clavilux_track::{CloudOptions, CloudTracker, Luma, Mat3, Region};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::probe::key::{analysis_size, KeyOf};
use crate::rpc::Fault;
use crate::video_ai::draw::Found;
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{Frames, FramesWant};
use crate::video_ai::planes::{self, PlaneAsk};
use crate::video_ai::store::{Encoding, Series, SeriesId, StoreError};
use crate::video_ai::{Hooks, VideoParts};

/// The kind of the jobs.
pub const KIND: &str = "object_removal";

type FlowPair = (Vec<[f32; 2]>, Vec<[f32; 2]>);

/// The kind of the series that the jobs make (§6.3).
pub const SERIES: &str = "fill";

/// The items of a chunk of the series (§6.3).
pub const CHUNK: u32 = 16;

/// How the items of the series are kept: packed (§6.3).
pub const ENCODING: Encoding = Encoding::Packed;

/// The version of how a fill is made, in the key of its series.
pub const VERSION: u32 = 1;

/// The model that fills what no frame shows, and its file (photo spec §12.6.5).
pub const MIGAN: &str = "migan";
const MIGAN_FILE: &str = "migan_pipeline_v2.onnx";

/// The least value of the key drawn of a pixel that is of the hole: a soft edge of a window is.
pub const KEYED: f32 = 1.0 / 255.0;

/// How far about the hole the ring reaches whose fill the seam is corrected by, and whose picture
/// Adaptive reads, in cells of the analysis.
pub const RING: f32 = 8.0;

/// The lines of a picture that `grow` is counted in.
pub const LINES: f64 = 1080.0;

/// The most frames of a segment: what the forward sweep found of each is kept until the backward
/// one reaches it, eight bytes a cell asked.
pub const SEGMENT: usize = 64;

/// The most frames that the clean plate of a still camera is the median of.
pub const PLATE_SAMPLES: usize = 16;

/// The least time between two progresses of one stage.
const TOLD_EVERY: Duration = Duration::from_millis(250);

/// The stages that the job tells (`video.job.progress`), which the page has words for: the plate
/// read, the forward sweep, and the backward one, which writes.
const READING: &str = "reading_frames";
const TRACKING: &str = "tracking";
const WRITING: &str = "writing";

/// The bytes of the head of an item: its patch's place and size, and the size of the analysis.
const HEAD: usize = 20;

// ---------------------------------------------------------------------------------------------
// What a job is asked
// ---------------------------------------------------------------------------------------------

/// The fields of a job `object_removal`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// `object_removal`: whoever routed the job here read it.
    #[serde(rename = "kind", default)]
    _kind: Option<String>,
    target: TargetAsked,
}

/// The node of a job, as it is asked (video spec §7.2): a corrector of a clip's grade, or a node
/// of its composition.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetAsked {
    #[serde(default)]
    grade: Option<GradeTarget>,
    #[serde(default)]
    node: Option<Id>,
    #[serde(default)]
    fusion: Option<FusionAsked>,
}

/// A node of a composition, as it is asked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FusionAsked {
    timeline: Id,
    clip: Id,
    node: Id,
}

/// The node whose hole a job fills: of the grade of clip `clip` of timeline `timeline`, or, with
/// `fusion`, of its composition.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    timeline: Id,
    clip: Id,
    node: Id,
    fusion: bool,
}

/// The node of the job of `params`.
///
/// # Errors
/// Fields that it does not take, or a target that is neither a node of a clip's grade nor one of a
/// composition (`job_fields`).
fn target_of(params: &Value) -> Result<Target, JobFailure> {
    let taken = r#"object_removal takes {"target": {"grade": {"level": "clip", "timeline", "clip"}, "node"} or {"fusion": {"timeline", "clip", "node"}}}"#;
    let asked = Asked::deserialize(params)
        .map_err(|error| JobFailure::new("job_fields", format!("{taken}: {error}")))?;
    match asked.target {
        TargetAsked {
            grade: Some(GradeTarget::Clip { timeline, clip }),
            node: Some(node),
            fusion: None,
        } => Ok(Target {
            timeline,
            clip,
            node,
            fusion: false,
        }),
        TargetAsked {
            grade: None,
            node: None,
            fusion:
                Some(FusionAsked {
                    timeline,
                    clip,
                    node,
                }),
        } => Ok(Target {
            timeline,
            clip,
            node,
            fusion: true,
        }),
        _ => Err(JobFailure::new(
            "job_fields",
            format!("{taken}: Object Removal is of a node of a clip"),
        )),
    }
}

// ---------------------------------------------------------------------------------------------
// The node, its settings and its series
// ---------------------------------------------------------------------------------------------

/// What a node holds that its fill is made by: its settings of Object Removal, and the digest of
/// what draws its hole.
struct Holder<'a> {
    settings: &'a ObjectRemoval,
    key: String,
}

/// The Object Removal of node `node` of `clip` (of its grade, or with `fusion` of its
/// composition), and the digest of what draws its hole; none where the node is not there or holds
/// none.
fn holder_of<'c>(clip: &'c Clip, node: &str, fusion: bool) -> Option<Holder<'c>> {
    if fusion {
        let composition = clip.fusion.as_ref()?;
        let FusionKind::ObjectRemoval(boxed) = &composition.node(node)?.kind else {
            return None;
        };
        let settings: &ObjectRemoval = boxed;
        // Only the Matte branch defines the hole. Layout and names do not change pixels.
        let mut upstream = std::collections::BTreeSet::new();
        let mut pending = vec![node];
        while let Some(to) = pending.pop() {
            for link in composition.links.iter().filter(|link| link.to == to) {
                if (to != node || link.input == FusionInput::Matte)
                    && upstream.insert(link.from.as_str())
                {
                    pending.push(&link.from);
                }
            }
        }
        let links: Vec<_> = composition
            .links
            .iter()
            .filter(|link| {
                (link.to == node && link.input == FusionInput::Matte)
                    || upstream.contains(link.to.as_str())
            })
            .collect();
        let inputs: Vec<_> = composition
            .nodes
            .iter()
            .filter(|each| upstream.contains(each.id.as_str()))
            .cloned()
            .map(|mut each| {
                each.label.clear();
                each.pos = None;
                each
            })
            .collect();
        let written = serde_json::to_vec(&(links, inputs)).unwrap_or_default();
        return Some(Holder {
            settings,
            key: digest_of(&written),
        });
    }
    let corrector = clip.grade.node(node)?.as_corrector()?;
    let Some(NodeEffect::ObjectRemoval(settings)) = &corrector.effect else {
        return None;
    };
    let mut upstream = std::collections::BTreeSet::new();
    let mut pending = vec![node];
    while let Some(to) = pending.pop() {
        for link in &clip.grade.links {
            if link.to == to && link.kind == Port::Key && upstream.insert(link.from.as_str()) {
                pending.push(link.from.as_str());
            }
        }
    }
    let keys: Vec<_> = clip
        .grade
        .links
        .iter()
        .filter(|link| {
            link.kind == Port::Key && (link.to == node || upstream.contains(link.to.as_str()))
        })
        .collect();
    let inputs: Vec<_> = upstream
        .iter()
        .filter_map(|id| clip.grade.node(id))
        .collect();
    let written = serde_json::to_vec(&(
        &corrector.key,
        &corrector.qualifier,
        &corrector.windows,
        &corrector.magic_mask,
        &keys,
        &inputs,
    ))
    .unwrap_or_default();
    Some(Holder {
        settings,
        key: digest_of(&written),
    })
}

/// The SHA-256 of `bytes`, in 64 lowercase hexadecimal digits.
fn digest_of(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
        text.push(char::from(b"0123456789abcdef"[usize::from(byte & 15)]));
    }
    text
}

/// The settings that decide the fill of `holder` over `grid` (§6.3), as the key of its series
/// holds them.
fn settings_of(holder: &Holder<'_>, grid: Grid, fusion: bool) -> Value {
    let removal = holder.settings;
    json!({
        "version": VERSION,
        "size": [grid.width, grid.height],
        "fusion": fusion,
        "assume_no_motion": removal.assume_no_motion,
        "scene": removal.scene,
        "grow": removal.grow,
        "search": removal.search,
        "clean_plate": removal.clean_plate,
        "plate_frame": removal.plate_frame,
        "generation": removal.generation,
        "key": holder.key,
    })
}

/// The series of the fill of `holder` of `media` over `grid`.
fn series_of(
    media: &Media,
    holder: &Holder<'_>,
    grid: Grid,
    fusion: bool,
    inference: &Value,
) -> SeriesId {
    let mut settings = settings_of(holder, grid, fusion);
    if holder.settings.clean_plate == CleanPlate::Internal
        && !holder.settings.assume_no_motion
        && media.facts.video.as_ref().is_some_and(|video| !video.still)
    {
        settings["inference"] = inference.clone();
    }
    SeriesId::new(SERIES, &media.identity.digest, settings)
}

/// MI-GAN content and availability for a moving internal plate. Devices may change mid-job.
fn model_key(ai: &clavilux_infer::Runtime) -> Value {
    json!({
        "model": MIGAN,
        "version": ai.registry().model(MIGAN).map(|entry| &entry.version),

        "available": ai.ready(MIGAN),
    })
}

/// The grid of the analysis of pictures of `video`.
fn grid_of(video: &VideoFacts) -> Grid {
    let (width, height) = analysis_size(video);
    Grid { width, height }
}

/// What a job works on, read once of the project: the timeline, the clip, its media and its
/// pictures' facts, the node's settings, the grid of the analysis and the series it makes.
struct Removing<'p> {
    timeline: &'p Timeline,
    clip: &'p Clip,
    media: &'p Media,
    video: &'p VideoFacts,
    settings: &'p ObjectRemoval,
    grid: Grid,
    id: SeriesId,
}

/// The media of `project` of the id `id`.
fn media_named<'p>(project: &'p Project, id: &str) -> Option<&'p Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// What a job on `target` of `project` works on.
///
/// # Errors
/// The timeline, the clip or the node is not there (`missing`); the node holds no Object Removal,
/// or a grade's node is of a clip with a composition of its own (`params`); the clip shows no media
/// with a picture (`no_media`).
fn removing_of<'p>(
    project: &'p Project,
    target: &Target,
    inference: &Value,
) -> Result<Removing<'p>, JobFailure> {
    let timeline: &Timeline = project
        .timelines
        .iter()
        .find(|each| each.id == target.timeline)
        .map(|each| &**each)
        .ok_or_else(|| {
            JobFailure::new(
                "missing",
                format!("there is no timeline {}", target.timeline),
            )
        })?;
    let clip: &Clip = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
        .find(|each| each.id == target.clip)
        .map(|each| &**each)
        .ok_or_else(|| {
            JobFailure::new(
                "missing",
                format!(
                    "there is no clip {} of picture in timeline {}",
                    target.clip, target.timeline
                ),
            )
        })?;
    let there = if target.fusion {
        clip.fusion
            .as_ref()
            .is_some_and(|composition| composition.node(&target.node).is_some())
    } else {
        clip.grade.node(&target.node).is_some()
    };
    if !there {
        return Err(JobFailure::new(
            "missing",
            format!("there is no node {} of clip {}", target.node, clip.id),
        ));
    }
    if !target.fusion && clip.fusion.is_some() {
        return Err(JobFailure::new(
            "params",
            format!(
                "clip {} has a composition of its own, where the nodes of its grade have no plane: \
                 its composition's Object Removal serves it",
                clip.id
            ),
        ));
    }
    let media = clip
        .media()
        .and_then(|id| media_named(project, id))
        .ok_or_else(|| JobFailure::new("no_media", format!("clip {} shows no media", clip.id)))?;
    let video = media.facts.video.as_ref().ok_or_else(|| {
        JobFailure::new(
            "no_media",
            format!("the media of clip {} has no picture", clip.id),
        )
    })?;
    let holder = holder_of(clip, &target.node, target.fusion).ok_or_else(|| {
        JobFailure::new(
            "params",
            format!(
                "node {} of clip {} holds no Object Removal",
                target.node, clip.id
            ),
        )
    })?;
    let grid = grid_of(video);
    let id = series_of(media, &holder, grid, target.fusion, inference);
    Ok(Removing {
        timeline,
        clip,
        media,
        video,
        settings: holder.settings,
        grid,
        id,
    })
}

/// A source frame that the clip shows, and the first frame of the timeline that shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    source: i64,
    at: i64,
}

/// The frames of the timeline at which `clip` may be seen: its own, and those of the transitions
/// about it that show it past its ends (`Transition::handles`).
fn span_of(timeline: &Timeline, clip: &Clip) -> (i64, i64) {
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

/// The source frames of `media` that `clip` of `timeline` shows, its transitions' too, in their
/// order, each once at the first frame of the timeline that shows it.
fn shown_frames(project: &Project, timeline: &Timeline, clip: &Clip, media: &Media) -> Vec<Shown> {
    let Some(video) = media.facts.video.as_ref() else {
        return Vec::new();
    };
    let mut first: BTreeMap<i64, i64> = BTreeMap::new();
    let (from, to) = span_of(timeline, clip);
    for at in from..to {
        for layer in crate::render::clip_layers(project, timeline, &clip.id, at) {
            let Content::Media { media: of, tick } = &layer.content else {
                continue;
            };
            if *of != media.id {
                continue;
            }
            let source = clavilux_model::span::media_frame(*tick, video.rate, media.facts.duration);
            first.entry(source).or_insert(at);
        }
    }
    first
        .into_iter()
        .map(|(source, at)| Shown { source, at })
        .collect()
}

/// The runs of consecutive indices of `missing` (ascending), each cut into segments of at most
/// [`SEGMENT`].
fn segments(missing: &[usize]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for &index in missing {
        let joins = out.last().is_some_and(|segment| {
            segment.len() < SEGMENT && segment.last().is_some_and(|last| last + 1 == index)
        });
        if joins {
            if let Some(segment) = out.last_mut() {
                segment.push(index);
            }
        } else {
            out.push(vec![index]);
        }
    }
    out
}

/// The way the flow within a hole is made again, of the Scene Mode.
fn completion_of(scene: SceneMode) -> Completion {
    match scene {
        SceneMode::Background => Completion::Background,
        SceneMode::Boundary => Completion::Boundary,
        SceneMode::Object => Completion::Measured,
    }
}

// ---------------------------------------------------------------------------------------------
// The failures of a job
// ---------------------------------------------------------------------------------------------

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of a job that gives way (video spec §7.3): it goes on from what it made.
fn yielded() -> JobFailure {
    JobFailure::new(
        "yielded",
        "the job gives way: it goes on from what it made when it is asked again",
    )
}

/// The failure of a job that the engine could not draw or read for: its words, and its data.
fn failed(fault: Fault) -> JobFailure {
    JobFailure {
        reason: "failed",
        message: fault.message,
        result: fault.data,
    }
}

/// The failure of a job whose series could not be kept.
fn kept_failure(error: &StoreError) -> JobFailure {
    JobFailure::new(
        if matches!(error, StoreError::Full) {
            "disk_space"
        } else {
            "failed"
        },
        error.to_string(),
    )
}

/// The failure of a job whose run of MI-GAN met `error`.
fn inferred(error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{MIGAN}: {error}"),
        result: Some(json!({ "model": MIGAN })),
    }
}

// ---------------------------------------------------------------------------------------------
// The job
// ---------------------------------------------------------------------------------------------

/// Fill the hole of the node of `params` at every source frame that its clip shows and that its
/// series does not hold yet (see the module), and tell the frames held and those where something
/// of the hole was not found.
///
/// # Errors
/// Fields that it does not take (`job_fields`); the timeline, the clip or the node is not there
/// (`missing`); the node holds no Object Removal, a grade's node is of a clip with a composition of
/// its own, or the plate frame is not shown by the clip (`params`); the clip shows no media with a
/// picture (`no_media`); MI-GAN failing (`model`); a frame cannot be drawn or the series kept
/// (`failed`); the job cancelled (`cancelled`), or asked to give way (`yielded`).
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let target = target_of(params)?;
    let project = context.parts.state.blocking_lock().snapshot();
    let removing = removing_of(&project, &target, &model_key(&context.parts.ai))?;
    let shown = shown_frames(&project, removing.timeline, removing.clip, removing.media);
    if shown.is_empty() {
        return Err(JobFailure::new(
            "no_media",
            format!("clip {} shows no frame of its media", removing.clip.id),
        ));
    }
    let series = Series::open(&context.parts.stores, &removing.id, CHUNK, ENCODING)
        .map_err(|error| kept_failure(&error))?;
    let held = series.done();
    let missing: Vec<usize> = (0..shown.len())
        .filter(|&index| !held.contains(shown[index].source))
        .collect();
    let mut inpainted = removing.settings.clean_plate != CleanPlate::Internal
        || removing.settings.assume_no_motion
        || removing.video.still
        || context.parts.ai.ready(MIGAN);
    let mut flow_failures = 0;
    let mut flow_error = None;
    if !missing.is_empty() {
        let mut filling = Filling::new(context, &project, &removing, &target, &shown, &series)?;
        inpainted = filling.inpaint || !filling.wants_inpainting();
        filling.all(context, &missing)?;
        flow_failures = filling.flow_failures;
        flow_error = filling.flow_error;
    }
    series.flush().map_err(|error| kept_failure(&error))?;
    let (done, unfilled) = told_of(&series, &shown);
    let mut result = json!({ "done": done, "unfilled": unfilled });
    if flow_failures > 0 {
        result["flow_failures"] = json!(flow_failures);
        result["flow_error"] = json!(flow_error);
    }
    if !inpainted {
        result["inpainted"] = json!(false);
        result["model"] = json!(MIGAN);
    }
    Ok(JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result,
        unrecorded: false,
    })
}

/// The lane of a job: the card, which draws its keys and finds its flows (video spec §7.2).
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Gpu
}

/// The series that a job of `params` makes: that of the fill of its node, of its clip's media.
///
/// # Errors
/// Fields that it does not take, or a node that is not there or holds no Object Removal
/// (`-32602`).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    series_for(project, params, &model_key(&parts.ai))
}

/// The series that a job of `params` makes of `project`, as [`series_ids`] gives it.
///
/// # Errors
/// As [`series_ids`].
fn series_for(
    project: &Project,
    params: &Value,
    inference: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let refused = |failure: JobFailure| {
        Fault::params(failure.message).with_data(json!({ "reason": failure.reason }))
    };
    let target = target_of(params).map_err(refused)?;
    let removing = removing_of(project, &target, inference).map_err(refused)?;
    Ok(vec![(removing.media.id.clone(), removing.id)])
}

/// The frames of `shown` that `series` holds, and those of them where something of the hole was
/// not found, as runs of source frames.
fn told_of(series: &Series, shown: &[Shown]) -> (Ranges, Ranges) {
    let held = series.done();
    let mut done = Ranges::new();
    let mut unfilled = Ranges::new();
    for frame in shown {
        if !held.contains(frame.source) {
            continue;
        }
        done.add(frame.source, frame.source);
        let missed = series
            .get(frame.source)
            .ok()
            .flatten()
            .and_then(|bytes| Item::of(&bytes))
            .is_some_and(|item| item.unfilled());
        if missed {
            unfilled.add(frame.source, frame.source);
        }
    }
    (done, unfilled)
}

/// A frame read for a fill, over the grid of the analysis: its hole, the cells asked of it (the
/// hole and its ring), and its picture (what the node is given).
struct Read {
    hole: Vec<bool>,
    asked: Vec<bool>,
    picture: Vec<[f32; 3]>,
}

impl Read {
    /// As a sweep takes it.
    fn taken(&self) -> holes::Frame<'_> {
        holes::Frame {
            picture: &self.picture,
            hole: &self.hole,
            asked: &self.asked,
        }
    }
}

/// What the forward sweep found of a frame, kept until the backward sweep reaches it: of each cell
/// of `rect`, its colour in half floats and its age with [`MADE`] where the model made it, or
/// [`NOTHING`] where nothing was found.
struct Kept {
    rect: Rect,
    cells: Vec<[u16; 4]>,
}

/// The bit of the age of a cell kept that says that the model made it.
const MADE: u16 = 1 << 15;

/// The age of a cell kept where nothing was found.
const NOTHING: u16 = u16::MAX;

impl Kept {
    /// What `found` holds, kept.
    fn of(found: &holes::Found) -> Kept {
        Kept {
            rect: found.rect,
            cells: found
                .seen
                .iter()
                .map(|seen| Self::cell(seen.as_ref()))
                .collect(),
        }
    }

    /// A cell kept of what a sweep found there.
    fn cell(seen: Option<&Seen>) -> [u16; 4] {
        let Some(seen) = seen else {
            return [0, 0, 0, NOTHING];
        };
        let [r, g, b] = seen.colour.map(half);
        // At most `MADE - 2`, so that a cell made is never taken for nothing.
        let age = u16::try_from(seen.age).map_or(MADE - 2, |age| age.min(MADE - 2));
        [r, g, b, if seen.made { age | MADE } else { age }]
    }

    /// What it keeps, as the sweep found it (its colours as half floats keep them).
    fn found(&self) -> holes::Found {
        let seen = self
            .cells
            .iter()
            .map(|&[r, g, b, age]| {
                (age != NOTHING).then(|| Seen {
                    colour: [r, g, b].map(float_of_half),
                    age: u32::from(age & !MADE),
                    made: (age & MADE) != 0,
                })
            })
            .collect();
        holes::Found {
            rect: self.rect,
            seen,
        }
    }
}

/// The clean plate of the External clean plate: the picture of the frame `plate_frame`, where its
/// own hole is, and its luma, which the tracker finds its motion to each frame of.
struct Outside {
    picture: Vec<[f32; 3]>,
    hole: Vec<bool>,
    luma: Luma,
}

/// When the progress of a job is told: at most every [`TOLD_EVERY`] within a stage, and at once
/// where the stage changes.
#[derive(Default)]
struct Teller {
    stage: Option<&'static str>,
    last: Option<Instant>,
}

impl Teller {
    /// Whether a progress of `stage` is to be told now; if so, it is counted as told.
    fn due(&mut self, stage: &'static str) -> bool {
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

/// What the passes of a job read and keep.
struct Filling<'a> {
    project: &'a Arc<Project>,
    removing: &'a Removing<'a>,
    target: &'a Target,
    shown: &'a [Shown],
    series: &'a Series,
    /// The pictures as their file holds them, which the flows are found between; none where
    /// nothing moves, or the clean plate is External.
    frames: Option<Frames>,
    /// The two pictures of the file read last, by source frame: of consecutive pairs, each picture
    /// is read once.
    natives: Vec<(i64, Arc<NativePicture>)>,
    gpu: Option<Arc<Gpu>>,
    reader: Option<FlowReader>,
    /// Whether nothing moves: Assume No Motion, or a still.
    still: bool,
    /// Whether MI-GAN fills what no frame shows, on key frames.
    inpaint: bool,
    /// The clean plate of a still camera, over the grid.
    plate: Option<Vec<Option<[f32; 3]>>>,
    /// The External clean plate.
    outside: Option<Outside>,
    /// Whether the reader of flows could not be made, told once.
    flows_told: bool,
    flow_failures: usize,
    flow_error: Option<String>,
    teller: Teller,
    total: usize,
    finished: usize,
    done: Ranges,
}

impl<'a> Filling<'a> {
    /// What the passes of a job read and keep, the clean plate made where it is wanted.
    ///
    /// # Errors
    /// The card cannot be had, the media cannot be read, or the plate cannot be drawn (`failed`).
    fn new(
        context: &mut VideoJobContext<'_>,
        project: &'a Arc<Project>,
        removing: &'a Removing<'a>,
        target: &'a Target,
        shown: &'a [Shown],
        series: &'a Series,
    ) -> Result<Filling<'a>, JobFailure> {
        let settings = removing.settings;
        let still = settings.assume_no_motion || removing.video.still;
        let external = settings.clean_plate == CleanPlate::External;
        let gpu = context
            .parts
            .graphics
            .gpu()
            .map_err(|error| JobFailure::new("failed", error.to_string()))?;
        let frames = if still || external {
            None
        } else {
            let want = FramesWant {
                long_side: removing.video.width.max(removing.video.height),
                original: true,
                managed: false,
            };
            Some(Frames::open(project, removing.media, want).map_err(failed)?)
        };
        let inpaint =
            settings.clean_plate == CleanPlate::Internal && !still && context.parts.ai.ready(MIGAN);
        let mut filling = Filling {
            project,
            removing,
            target,
            shown,
            series,
            frames,
            natives: Vec::new(),
            gpu: Some(gpu),
            reader: None,
            still,
            inpaint,
            plate: None,
            outside: None,
            flows_told: false,
            flow_failures: 0,
            flow_error: None,
            teller: Teller::default(),
            total: 0,
            finished: 0,
            done: series.done(),
        };
        if still && settings.clean_plate == CleanPlate::Internal {
            filling.plate = Some(filling.still_plate(context)?);
        }
        if external {
            filling.outside = Some(filling.external_plate(context)?);
        }
        Ok(filling)
    }

    /// Whether what no frame shows would be made by MI-GAN, were it installed: the Internal clean
    /// plate of a moving camera.
    fn wants_inpainting(&self) -> bool {
        self.removing.settings.clean_plate == CleanPlate::Internal && !self.still
    }

    /// Fill the frames of `missing` (indices of the shown frames, ascending), segment by segment.
    ///
    /// # Errors
    /// As [`run`].
    fn all(
        &mut self,
        context: &mut VideoJobContext<'_>,
        missing: &[usize],
    ) -> Result<(), JobFailure> {
        let parts = segments(missing);
        let last = self.shown.len().saturating_sub(1);
        let search = self.removing.settings.search as usize;
        self.total = parts
            .iter()
            .map(|segment| match (segment.first(), segment.last()) {
                (Some(&first), Some(&end)) if self.outside.is_none() => {
                    (end - first.saturating_sub(search) + 1)
                        + ((end + search).min(last) - first + 1)
                }
                _ => segment.len(),
            })
            .sum();
        for segment in &parts {
            if self.outside.is_some() {
                self.fill_from_outside(context, segment)?;
            } else {
                self.sweeps(context, segment)?;
            }
        }
        Ok(())
    }

    /// Tell that a frame of `stage` was read.
    fn tell(&mut self, context: &mut VideoJobContext<'_>, stage: &'static str) {
        self.finished += 1;
        if self.teller.due(stage) {
            let share = (self.finished as f64 / self.total.max(1) as f64).min(1.0);
            (context.progress)(Progress {
                stage,
                share,
                done: Some(self.done.clone()),
                eta: None,
            });
        }
    }

    /// That the job goes on: not cancelled, nor asked to give way.
    ///
    /// # Errors
    /// It was cancelled (`cancelled`), or is to give way (`yielded`).
    fn going_on(context: &VideoJobContext<'_>) -> Result<(), JobFailure> {
        if context.cancelled() {
            return Err(cancelled());
        }
        if context.should_yield() {
            return Err(yielded());
        }
        Ok(())
    }

    /// The frame `index` of the shown frames read: its key drawn, made the hole, grown, and its
    /// ring; and its picture.
    ///
    /// # Errors
    /// It cannot be drawn, or is drawn of another size than the analysis (`failed`).
    fn read(&self, context: &VideoJobContext<'_>, index: usize) -> Result<Read, JobFailure> {
        let grid = self.removing.grid;
        let of = KeyOf {
            timeline: &self.target.timeline,
            clip: &self.target.clip,
            node: &self.target.node,
            fusion: self.target.fusion,
            frame: self.shown[index].at,
            picture: true,
        };
        let keyed = context
            .parts
            .probe
            .draw_key(self.project, &of)
            .map_err(failed)?;
        if (keyed.width, keyed.height) != (grid.width, grid.height) || keyed.key.len() != grid.len()
        {
            return Err(JobFailure::new(
                "failed",
                format!(
                    "the key was drawn {} × {}, not as the analysis is, {} × {}",
                    keyed.width, keyed.height, grid.width, grid.height
                ),
            ));
        }
        let keyed_hole: Vec<bool> = keyed.key.iter().map(|&value| value > KEYED).collect();
        let grow = (self.removing.settings.grow * f64::from(grid.height) / LINES) as f32;
        let hole = holes::grown(&keyed_hole, grid, grow);
        let asked = holes::grown(&hole, grid, RING);
        let picture = keyed
            .picture
            .filter(|picture| picture.len() == grid.len())
            .unwrap_or_else(|| vec![[0.0; 3]; grid.len()]);
        Ok(Read {
            hole,
            asked,
            picture,
        })
    }

    /// The flows between the shown frames `first` and `second` over the grid, made again within
    /// their holes (`masks`): forward, from the first to the second, within the first's hole, and
    /// backward within the second's. No move where nothing moves; none where they cannot be found,
    /// so that nothing is carried between the two.
    fn flows(
        &mut self,
        parts: &VideoParts,
        (first, second): (usize, usize),
        masks: (&[bool], &[bool]),
    ) -> Result<Option<FlowPair>, JobFailure> {
        let pair = self.try_flows(parts, (first, second), masks);
        if let Some(lost) = self.gpu.as_ref().and_then(|gpu| gpu.lost_reason()) {
            return Err(JobFailure::new(
                "failed",
                format!("optical flow device lost: {lost}"),
            ));
        }
        if pair.is_none() {
            self.flow_failures += 1;
            self.flow_error.get_or_insert_with(|| {
                format!(
                    "Could not read motion between frames {} and {}",
                    self.shown[first].source, self.shown[second].source
                )
            });
        }
        Ok(pair)
    }

    fn try_flows(
        &mut self,
        parts: &VideoParts,
        (first, second): (usize, usize),
        masks: (&[bool], &[bool]),
    ) -> Option<FlowPair> {
        let grid = self.removing.grid;
        if self.still {
            return Some((vec![[0.0; 2]; grid.len()], vec![[0.0; 2]; grid.len()]));
        }
        let gpu = self.gpu.clone()?;
        if self.reader.is_none() {
            // A reader that could not be made is not made again for each pair: its passes take a
            // while to fail too.
            if self.flows_told {
                return None;
            }
            match FlowReader::new(&gpu) {
                Ok(reader) => self.reader = Some(reader),
                Err(message) => {
                    self.flows_told = true;
                    self.flow_error.get_or_insert_with(|| message.clone());
                    crate::log::log(
                        "removal_flows",
                        &json!({ "message": format!("no flows are found: {message}") }),
                    );
                    return None;
                }
            }
        }
        let one = self.native(self.shown[first].source)?;
        let other = self.native(self.shown[second].source)?;
        let reader = self.reader.as_mut()?;
        let field = {
            let _turn = parts.graphics.draw_turn(false);
            match reader.read_checked(&gpu, &one, &other) {
                Ok(value) => value?,
                Err(error) => {
                    self.flow_error.get_or_insert(error);
                    return None;
                }
            }
        };
        let (forward, backward) = field.upright(
            self.removing.video.rotation,
            one.mirrored,
            (grid.width, grid.height),
        );
        let completion = completion_of(self.removing.settings.scene);
        let harmonic = |width: u32, height: u32, values: &[[f32; 4]], known: &[u8]| {
            harmonic_cpu(
                &Problem {
                    width,
                    height,
                    values,
                    known,
                },
                CYCLES,
            )
        };
        Some((
            holes::completed(&forward, masks.0, grid, completion, &harmonic),
            holes::completed(&backward, masks.1, grid, completion, &harmonic),
        ))
    }

    /// The picture of source frame `source` as its file holds it: one of the two read last, or
    /// read now; none where nothing moves or it cannot be read.
    fn native(&mut self, source: i64) -> Option<Arc<NativePicture>> {
        if let Some((_, kept)) = self.natives.iter().find(|(at, _)| *at == source) {
            return Some(Arc::clone(kept));
        }
        let read = self.frames.as_mut()?.native(source)?;
        if self.natives.len() >= 2 {
            self.natives.remove(0);
        }
        self.natives.push((source, Arc::clone(&read)));
        Some(read)
    }

    /// Fill the frames of `segment` (consecutive indices of the shown frames) by the two sweeps,
    /// each item written as the backward sweep reaches its frame.
    ///
    /// # Errors
    /// As [`run`].
    fn sweeps(
        &mut self,
        context: &mut VideoJobContext<'_>,
        segment: &[usize],
    ) -> Result<(), JobFailure> {
        let (Some(&first), Some(&end)) = (segment.first(), segment.last()) else {
            return Ok(());
        };
        let grid = self.removing.grid;
        let search = self.removing.settings.search;
        let reach = search as usize;
        let last = self.shown.len() - 1;
        let parts = Arc::clone(&context.parts);
        // Forward, from the Search Range before the segment.
        let mut ahead = Sweep::new(grid, search);
        let mut kept: Vec<Option<Kept>> = (0..segment.len()).map(|_| None).collect();
        let mut before: Option<(usize, Read)> = None;
        for index in first.saturating_sub(reach)..=end {
            Self::going_on(context)?;
            let read = self.read(context, index)?;
            let flows = match &before {
                Some((at, earlier)) => {
                    self.flows(&parts, (*at, index), (&earlier.hole, &read.hole))?
                }
                None => None,
            };
            let between = flows.as_ref().map(|(forward, backward)| Between {
                back: backward,
                there: forward,
            });
            let found = ahead.step(&read.taken(), between.as_ref());
            if let Some(slot) = index.checked_sub(first).and_then(|at| kept.get_mut(at)) {
                *slot = Some(Kept::of(&found));
            }
            before = Some((index, read));
            self.tell(context, TRACKING);
        }
        drop(before);
        // Backward, from the Search Range after the segment, writing each frame of it.
        let mut behind = Sweep::new(grid, search);
        let mut after: Option<(usize, Read)> = None;
        let mut taken = 0_usize;
        for index in (first..=(end + reach).min(last)).rev() {
            Self::going_on(context)?;
            let read = self.read(context, index)?;
            let flows = match &after {
                Some((at, later)) => self.flows(&parts, (index, *at), (&read.hole, &later.hole))?,
                None => None,
            };
            let between = flows.as_ref().map(|(forward, backward)| Between {
                back: forward,
                there: backward,
            });
            let found = behind.step(&read.taken(), between.as_ref());
            if index <= end {
                let forward = kept
                    .get_mut(index - first)
                    .and_then(Option::take)
                    .map_or_else(holes::Found::default, |kept| kept.found());
                let key = holes::is_key(taken);
                taken += 1;
                self.finish(context, index, &read, (&forward, &found), key, &mut behind)?;
            }
            after = Some((index, read));
            self.tell(context, WRITING);
        }
        Ok(())
    }

    /// Make and write the item of the shown frame `index`, `read`: what the sweeps found of it
    /// combined; what is left of its hole filled by the clean plate of a still camera, or, at a key
    /// frame, by MI-GAN, what it made given to the backward sweep `behind` to carry on; the seam
    /// corrected.
    ///
    /// # Errors
    /// MI-GAN failing (`model`, `cancelled`); the series not kept (`failed`).
    fn finish(
        &mut self,
        context: &VideoJobContext<'_>,
        index: usize,
        read: &Read,
        (forward, backward): (&holes::Found, &holes::Found),
        key: bool,
        behind: &mut Sweep,
    ) -> Result<(), JobFailure> {
        let grid = self.removing.grid;
        let source = self.shown[index].source;
        let Some(rect) = holes::bounds(&read.asked, grid) else {
            return self.write(source, &Item::empty(grid).bytes());
        };
        let mut fill: Vec<Option<Seen>> = rect
            .cells()
            .map(|(x, y)| holes::combined(forward.at(x, y), backward.at(x, y)))
            .collect();
        let left: Vec<(usize, usize)> = rect
            .cells()
            .zip(0..)
            .filter_map(|((x, y), at)| {
                let cell = grid.at(x, y);
                (read.hole[cell] && fill[at].is_none()).then_some((at, cell))
            })
            .collect();
        if !left.is_empty() {
            if let Some(plate) = &self.plate {
                for &(at, cell) in &left {
                    fill[at] = plate[cell].map(|colour| Seen {
                        colour,
                        age: 0,
                        made: true,
                    });
                }
            } else if key && self.inpaint {
                let mut wanted = vec![false; grid.len()];
                for &(_, cell) in &left {
                    wanted[cell] = true;
                }
                let made = inpainted(context, grid, &read.picture, &wanted)?;
                behind.made(&made);
                let by_cell: BTreeMap<usize, [f32; 3]> = made.into_iter().collect();
                for &(at, cell) in &left {
                    fill[at] = by_cell.get(&cell).map(|&colour| Seen {
                        colour,
                        age: 0,
                        made: true,
                    });
                }
            }
        }
        let item = item_of_fill(grid, read, rect, &fill);
        self.write(source, &item.bytes())
    }

    /// Write the item `bytes` of source frame `source`.
    ///
    /// # Errors
    /// The series is not kept (`failed`).
    fn write(&mut self, source: i64, bytes: &[u8]) -> Result<(), JobFailure> {
        self.series
            .put(source, bytes)
            .map_err(|error| kept_failure(&error))?;
        self.done.add(source, source);
        Ok(())
    }

    /// The clean plate of a still camera: the median of the unmasked pixels of at most
    /// [`PLATE_SAMPLES`] frames spread over those the clip shows.
    ///
    /// # Errors
    /// A frame cannot be drawn (`failed`); the job is cancelled (`cancelled`).
    fn still_plate(
        &mut self,
        context: &mut VideoJobContext<'_>,
    ) -> Result<Vec<Option<[f32; 3]>>, JobFailure> {
        let grid = self.removing.grid;
        let step = self.shown.len().div_ceil(PLATE_SAMPLES).max(1);
        let count = self.shown.len().div_ceil(step).max(1);
        let mut reads = Vec::new();
        for index in (0..self.shown.len()).step_by(step) {
            if context.cancelled() {
                return Err(cancelled());
            }
            reads.push(self.read(context, index)?);
            if self.teller.due(READING) {
                (context.progress)(Progress {
                    stage: READING,
                    share: (reads.len() as f64 / count as f64).min(1.0),
                    done: None,
                    eta: None,
                });
            }
        }
        let frames: Vec<holes::Frame<'_>> = reads.iter().map(Read::taken).collect();
        let whole = Rect {
            x: 0,
            y: 0,
            width: grid.width,
            height: grid.height,
        };
        Ok(holes::median_plate(&frames, grid, whole))
    }

    /// The External clean plate: the frame `plate_frame` of the clip as the node is given it.
    ///
    /// # Errors
    /// It has no plate frame, or the clip does not show it (`params`); it cannot be drawn
    /// (`failed`).
    fn external_plate(&self, context: &VideoJobContext<'_>) -> Result<Outside, JobFailure> {
        let plate = self.removing.settings.plate_frame.ok_or_else(|| {
            JobFailure::new(
                "params",
                "the External clean plate names no frame of the clip",
            )
        })?;
        let index = self
            .shown
            .iter()
            .position(|frame| frame.source == plate)
            .ok_or_else(|| {
                JobFailure::new(
                    "params",
                    format!("the clip does not show frame {plate}, its clean plate"),
                )
            })?;
        let read = self.read(context, index)?;
        let luma = luma_of(&read.picture, self.removing.grid)
            .ok_or_else(|| JobFailure::new("failed", "the clean plate has no picture"))?;
        Ok(Outside {
            picture: read.picture,
            hole: read.hole,
            luma,
        })
    }

    /// Fill the frames of `segment` from the External clean plate, moved onto each by the
    /// homography that the cloud tracker finds from it.
    ///
    /// # Errors
    /// As [`run`].
    fn fill_from_outside(
        &mut self,
        context: &mut VideoJobContext<'_>,
        segment: &[usize],
    ) -> Result<(), JobFailure> {
        let grid = self.removing.grid;
        for &index in segment {
            Self::going_on(context)?;
            let read = self.read(context, index)?;
            let source = self.shown[index].source;
            let item = match (holes::bounds(&read.asked, grid), &self.outside) {
                (Some(rect), Some(outside)) => {
                    let fill = from_plate(outside, &read, grid, rect);
                    item_of_fill(grid, &read, rect, &fill)
                }
                _ => Item::empty(grid),
            };
            self.write(source, &item.bytes())?;
            self.tell(context, WRITING);
        }
        Ok(())
    }
}

/// What MI-GAN makes of the cells `wanted` of `picture` over `grid` (made bytes, display values
/// held to 0..1): each cell and its colour.
///
/// # Errors
/// What its run gives (`model`, `cancelled`).
fn inpainted(
    context: &VideoJobContext<'_>,
    grid: Grid,
    picture: &[[f32; 3]],
    wanted: &[bool],
) -> Result<Vec<(usize, [f32; 3])>, JobFailure> {
    let image = Plane {
        width: grid.width,
        height: grid.height,
        data: picture.iter().map(|pixel| pixel.map(to_byte)).collect(),
    };
    let hole = Plane {
        width: grid.width,
        height: grid.height,
        data: wanted
            .iter()
            .map(|&inside| if inside { 255 } else { 0 })
            .collect(),
    };
    let ai = &context.parts.ai;
    let cancel = &context.cancel;
    let run = |inputs: Vec<Input>| ai.run(MIGAN, MIGAN_FILE, inputs, cancel);
    let made = migan::fill(&image, &hole, &run).map_err(|error| inferred(&error))?;
    if made.data.len() != grid.len() {
        return Err(JobFailure::new(
            "failed",
            "MI-GAN made a picture of another size",
        ));
    }
    Ok(wanted
        .iter()
        .enumerate()
        .filter(|(_, inside)| **inside)
        .map(|(at, _)| (at, made.data[at].map(|byte| f32::from(byte) / 255.0)))
        .collect())
}

/// A colour from 0 to 1 made a byte.
fn to_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The luma of `picture` over `grid`, held to 0..1, as the tracker takes it; none where the picture
/// is not of the grid's size.
fn luma_of(picture: &[[f32; 3]], grid: Grid) -> Option<Luma> {
    let data = picture
        .iter()
        .map(|&[r, g, b]| (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0))
        .collect();
    Luma::new(grid.width as usize, grid.height as usize, data).ok()
}

/// What the External clean plate `outside` shows of the cells of `rect` of `read`: the plate moved
/// onto the frame by the homography from it that the cloud tracker finds over what lies outside its
/// hole, read between its pixels; none where it lies beyond the plate, in the plate's own hole, or
/// where no motion was found.
fn from_plate(outside: &Outside, read: &Read, grid: Grid, rect: Rect) -> Vec<Option<Seen>> {
    let Some(luma) = luma_of(&read.picture, grid) else {
        return vec![None; rect.len()];
    };
    let region = Region::Mask {
        width: grid.width as usize,
        height: grid.height as usize,
        data: outside
            .hole
            .iter()
            .map(|&inside| if inside { 0 } else { 255 })
            .collect(),
    };
    let options = CloudOptions {
        perspective: true,
        max_features: 300,
        ..CloudOptions::default()
    };
    let back: Option<Mat3> = CloudTracker::new(&outside.luma, region, options)
        .and_then(|mut tracker| tracker.step(&luma))
        .ok()
        .filter(|step| !step.lost)
        .and_then(|step| step.motion.inverse());
    let Some(back) = back else {
        return vec![None; rect.len()];
    };
    rect.cells()
        .map(|(x, y)| {
            let [u, v] = back.apply([f64::from(x), f64::from(y)]);
            plate_at(outside, grid, [u as f32, v as f32])
        })
        .collect()
}

/// What the plate `outside` shows at the place `at` (in cells, the centre of a cell at its column
/// and row), read between the four cells about it; none beyond it, or where any of them is of its
/// hole.
fn plate_at(outside: &Outside, grid: Grid, at: [f32; 2]) -> Option<Seen> {
    let (right, bottom) = (
        grid.width.saturating_sub(1) as f32,
        grid.height.saturating_sub(1) as f32,
    );
    let within = at[0] >= 0.0 && at[1] >= 0.0 && at[0] <= right && at[1] <= bottom;
    if !within {
        return None;
    }
    let (x0, y0) = (at[0].floor() as u32, at[1].floor() as u32);
    let (x1, y1) = ((x0 + 1).min(grid.width - 1), (y0 + 1).min(grid.height - 1));
    let (s, t) = (at[0] - at[0].floor(), at[1] - at[1].floor());
    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
    if corners.iter().any(|&(x, y)| outside.hole[grid.at(x, y)]) {
        return None;
    }
    let pixel = |x: u32, y: u32| outside.picture[grid.at(x, y)];
    let mix = |a: [f32; 3], b: [f32; 3], k: f32| -> [f32; 3] {
        std::array::from_fn(|c| a[c] + (b[c] - a[c]) * k)
    };
    let colour = mix(
        mix(pixel(x0, y0), pixel(x1, y0), s),
        mix(pixel(x0, y1), pixel(x1, y1), s),
        t,
    );
    Some(Seen {
        colour,
        age: 0,
        made: false,
    })
}

// ---------------------------------------------------------------------------------------------
// Items of the series
// ---------------------------------------------------------------------------------------------

/// An item of the series `fill` (see the module): the patch's place in the analysis, the size of
/// the analysis, the patch (RGBA, alpha 1 where its colour is known, 0 where nothing was found),
/// and which of its pixels are of the hole.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    rect: Rect,
    size: (u32, u32),
    patch: Vec<[f32; 4]>,
    hole: Vec<bool>,
}

impl Item {
    /// The item of a frame whose hole is empty, over `grid`.
    fn empty(grid: Grid) -> Item {
        Item {
            rect: Rect::default(),
            size: (grid.width, grid.height),
            patch: Vec::new(),
            hole: Vec::new(),
        }
    }

    /// Whether something of its hole was not found.
    fn unfilled(&self) -> bool {
        self.patch
            .iter()
            .zip(&self.hole)
            .any(|(pixel, &inside)| inside && pixel[3] < 0.5)
    }

    /// It as the series keeps it.
    fn bytes(&self) -> Vec<u8> {
        let count = self.rect.len();
        let mut bytes = Vec::with_capacity(HEAD + count * 9);
        for word in [self.rect.x, self.rect.y, self.rect.width, self.rect.height] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for side in [self.size.0, self.size.1] {
            bytes.extend_from_slice(&u16::try_from(side).unwrap_or(u16::MAX).to_le_bytes());
        }
        for pixel in &self.patch {
            for channel in pixel {
                bytes.extend_from_slice(&half(*channel).to_le_bytes());
            }
        }
        bytes.extend(self.hole.iter().map(|&inside| if inside { 255 } else { 0 }));
        bytes
    }

    /// The item that `bytes` keep; none where they are not one.
    fn of(bytes: &[u8]) -> Option<Item> {
        let head = bytes.get(..HEAD)?;
        let word =
            |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let side = |at: usize| u32::from(u16::from_le_bytes([head[at], head[at + 1]]));
        let rect = Rect {
            x: word(0),
            y: word(4),
            width: word(8),
            height: word(12),
        };
        let size = (side(16), side(18));
        let count = rect.len();
        if bytes.len() != HEAD + count * 9 {
            return None;
        }
        let (pixels, hole) = bytes[HEAD..].split_at(count * 8);
        let patch = pixels
            .as_chunks::<8>()
            .0
            .iter()
            .map(|pixel| {
                std::array::from_fn(|channel| {
                    float_of_half(u16::from_le_bytes([
                        pixel[2 * channel],
                        pixel[2 * channel + 1],
                    ]))
                })
            })
            .collect();
        Some(Item {
            rect,
            size,
            patch,
            hole: hole.iter().map(|&byte| byte >= 128).collect(),
        })
    }
}

/// The item of `read` over `grid` whose fill over `rect` (the bounds of its cells asked) is
/// `fill`: within the hole what fills it, the seam corrected (the Laplace correction of the photo
/// spec §9.2, of the difference about the hole between the frame's picture and what the fill's
/// frames show there), grey where nothing was found; about it the frame's picture.
fn item_of_fill(grid: Grid, read: &Read, rect: Rect, fill: &[Option<Seen>]) -> Item {
    let mut dest = Plane::new(rect.width, rect.height, [0.0_f32; 4]);
    let mut source = Plane::new(rect.width, rect.height, [0.0_f32; 4]);
    let mut mask = Plane::new(rect.width, rect.height, 0_u8);
    for ((x, y), at) in rect.cells().zip(0..) {
        let cell = grid.at(x, y);
        let [r, g, b] = read.picture[cell];
        dest.data[at] = [r, g, b, 1.0];
        source.data[at] = match fill.get(at).copied().flatten() {
            Some(seen) if read.asked[cell] => {
                let [r, g, b] = seen.colour;
                if read.hole[cell] {
                    mask.data[at] = 255;
                }
                [r, g, b, 1.0]
            }
            _ => dest.data[at],
        };
    }
    let corrected = crate::photo::retouch::seam_corrected(None, &dest, &source, &mask);
    let mut patch = Vec::with_capacity(rect.len());
    let mut hole = Vec::with_capacity(rect.len());
    for ((x, y), at) in rect.cells().zip(0..) {
        let cell = grid.at(x, y);
        let inside = read.hole[cell];
        patch.push(match (inside, mask.data[at] != 0) {
            (true, true) => {
                let [r, g, b, _] = corrected.data[at];
                [r, g, b, 1.0]
            }
            (true, false) => [GREY, GREY, GREY, 0.0],
            (false, _) => {
                let [r, g, b] = read.picture[cell];
                [r, g, b, 1.0]
            }
        });
        hole.push(inside);
    }
    Item {
        rect,
        size: (grid.width, grid.height),
        patch,
        hole,
    }
}

// ---------------------------------------------------------------------------------------------
// The plane
// ---------------------------------------------------------------------------------------------

/// The fill of the hole of `removal` at the source frame that `ask` asks for (video spec §16.1):
/// the plane of the item of its series at that frame, kept in memory by its id; `Pending` at once
/// while the hooks are off; `Off` where the series holds no item there, or its hole is empty.
#[must_use]
pub fn plane(hooks: &Hooks, ask: &PlaneAsk<'_>, _removal: &ObjectRemoval) -> Found<Arc<CardPlane>> {
    let Some(parts) = hooks.parts() else {
        hooks.missing_fill(&ask.clip.id);
        return Found::Pending;
    };
    let Some(id) = series_at(ask, &model_key(&parts.ai)) else {
        hooks.missing_fill(&ask.clip.id);
        return Found::Off;
    };
    let plane_id = planes::plane_id(id.key, ask.frame, &json!({ "fusion": ask.fusion }));
    if let Some(kept) = planes::kept(plane_id) {
        return Found::Ready(kept);
    }
    let Ok(series) = Series::open(&parts.stores, &id, CHUNK, ENCODING) else {
        hooks.missing_fill(&ask.clip.id);
        return Found::Off;
    };
    let Some(item) = series
        .get(ask.frame)
        .ok()
        .flatten()
        .and_then(|bytes| Item::of(&bytes))
    else {
        hooks.missing_fill(&ask.clip.id);
        return Found::Off;
    };
    if item.rect.is_empty() {
        // A completed analysis can legitimately find no hole on this frame.
        return Found::Off;
    }
    let made = Arc::new(if ask.fusion {
        fusion_plane(&item, plane_id)
    } else {
        grade_plane(&item, plane_id)
    });
    planes::keep(&made);
    Found::Ready(made)
}

/// The series that the plane of `ask` is read of: of the node's settings as they are, the media's
/// grid and the digest of what draws the hole now.
fn series_at(ask: &PlaneAsk<'_>, inference: &Value) -> Option<SeriesId> {
    let holder = holder_of(ask.clip, ask.node, ask.fusion)?;
    let video = ask.media.facts.video.as_ref()?;
    Some(series_of(
        ask.media,
        &holder,
        grid_of(video),
        ask.fusion,
        inference,
    ))
}

/// The plane of the fill of a grade's node of `item` (see the module), its id `id`.
fn grade_plane(item: &Item, id: u64) -> CardPlane {
    laid_plane(item, id, [0.0, 0.0, 0.0, -1.0], |pixel, inside| {
        let [r, g, b, _] = pixel;
        if inside {
            [r, g, b, 1.0]
        } else {
            [r, g, b, 0.0]
        }
    })
}

/// A composition samples straight RGB with bilinear filtering. Keep the patch colours
/// beside the hole at zero alpha so that filtered edges do not pick up black.
fn fusion_plane(item: &Item, id: u64) -> CardPlane {
    laid_plane(item, id, [0.0; 4], |pixel, inside| {
        let [r, g, b, _] = pixel;
        if inside {
            [r, g, b, 1.0]
        } else {
            [r, g, b, 0.0]
        }
    })
}

/// A plane of the size of the analysis of `item`, its id `id`: `beyond` outside the patch, and
/// within it what `laid` makes of each pixel of the patch and whether it is of the hole.
fn laid_plane(
    item: &Item,
    id: u64,
    beyond: [f32; 4],
    laid: impl Fn([f32; 4], bool) -> [f32; 4],
) -> CardPlane {
    let (width, height) = item.size;
    let mut values = vec![beyond; width as usize * height as usize];
    for (((x, y), pixel), &inside) in item.rect.cells().zip(&item.patch).zip(&item.hole) {
        if x < width && y < height {
            values[y as usize * width as usize + x as usize] = laid(*pixel, inside);
        }
    }
    let bytes: Vec<u8> = values
        .iter()
        .flat_map(|pixel| {
            pixel
                .iter()
                .flat_map(|channel| half(*channel).to_le_bytes())
        })
        .collect();
    CardPlane {
        id,
        width,
        height,
        format: PlaneFormat::Rgba16Float,
        bytes: bytes.into(),
    }
}

#[cfg(test)]
#[path = "removal_tests.rs"]
mod tests;
