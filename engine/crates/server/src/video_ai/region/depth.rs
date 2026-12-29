//! Depth Map and Relight (video spec §14.3, §14.4; research §3.14, §3.15): the depth and the
//! surfaces of the picture of a clip's source, made by models in the jobs `depth` and `normals`
//! and kept as the series `depth` and `normals` of its media (§6.3), and the planes that the codes
//! of the two effects read of them (`clavilux_compose::grade::effects::{depth, relight}`), for a
//! corrector of a clip's grade and for a node of its composition (§14.5) alike.
//!
//! # Depth
//!
//! - **Faster**: Depth Anything V2 Small (`da2_small`) of each frame, its picture at a short side
//!   of [`SHORT_SIDE`], each depth made to agree with the one before it by the scale and the shift
//!   of least squares (`depth::align`, the tenth of each border left out) and smoothed
//!   exponentially, [`SMOOTHING`] of it and the rest of the frame before. No flow is made of the
//!   frames on the processor, so the frame before is taken where it lies, and each pixel is
//!   weighed by how alike the two pictures are there: where its luma moved by [`MOVED`] or more,
//!   it weighs nothing in the fit, and its new depth is taken as it is.
//! - **Better**: Video Depth Anything Small (`vda_small`) in windows of 32 frames, each sharing 10
//!   with the window before, whose depths it is made to agree with. Where the model does not run
//!   on the card it falls back to Faster's, which its result says (`"reason": "vda_cpu"`), and
//!   its series is Faster's.
//!
//! An item of `depth` is `u16` width and height, the depth of each pixel as a `u16` (0 farthest,
//! 65535 nearest, over the range of its frame: the depths from its 1st to its 99th hundredth,
//! its blanking left out), then the bars of black found at its edges (`u16` left, right, top and
//! bottom, in its pixels), which its Blanking Regions are made of on the plane, so that their modes
//! need no series of their own.
//!
//! # Surfaces
//!
//! - **Better** with Use Internal and `MoGe`-2 installed: its normals of each frame (towards facing
//!   the viewer where it is unsure that a surface is there), smoothed along time as the depth is,
//!   and made unit again.
//! - **Otherwise** the normals of the depth of the Relight's quality (the series `depth`, made in
//!   the job where it is missing), as `normals::of_depth` makes them.
//!
//! An item of `normals` is `u16` width and height, then `i16` x and y of each normal (its z, 0 or
//! more, is what is left of 1; x right, y up, z towards the viewer), then the bars as of a depth.
//!
//! # Planes
//!
//! [`depth_plane`] gives the depth (`R16Float`, 1 near and 0 far) with Map Finesse done to it
//! (Post Filter, a smoothing that keeps the edges of the depth; Contract/Expand; Blur) and its
//! Blanking Regions made 0 (Handle Automatically: the bars; Auto + Extra Crop: the bars and the
//! crop within them; Manual Cropping: the crop alone; Process Entire Frame: none); of a Relight,
//! for the distance of its light, with the bars made 0. [`normals_plane`] gives the normals
//! (`Rgba8`, `n × 0.5 + 0.5`, the alpha 0 in the bars). A frame not made yet is `Pending` in a
//! preview (its job asked as the engine's own) and made for an export, which waits for its job; a
//! frame whose picture could not be read is `Off`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    reason = "pictures are counted in pixels and worked in floats, and their channels and sides \
              are named alike but for what they are of"
)]

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_ai::ranges::Ranges;
use clavilux_compose::grade::effects::relight::needs_depth;
use clavilux_compose::plane::{Plane as Bitmap, PlaneFormat};
use clavilux_infer::models::frames::depth::{
    self as models_depth, DA2_FILE, DA2_MODEL, VDA_ENCODER, VDA_HEAD, VDA_MODEL, VDA_OVERLAP,
    VDA_WINDOW,
};
use clavilux_infer::models::frames::normals::{
    self as models_normals, FILE as MOGE_FILE, MODEL as MOGE_MODEL,
};
use clavilux_infer::{Cancel, Device, InferError, Input, Output, Runtime};
use clavilux_media::photo::half;
use clavilux_model::fusion::{Input as FusionInput, NodeKind as FusionKind};
use clavilux_model::grade::ai::{Blanking, DepthMap, NodeEffect, Quality, Relight, SurfaceSource};
use clavilux_model::resolve::Content;
use clavilux_model::{Clip, Id, Media, Project, Timeline, TrackKind};
use clavilux_pixels::Plane;
use serde_json::{json, Value};

use crate::log::log;
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::session::Kind;
use crate::video_ai::draw::{Found, Wanted};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{managed_space, Frames, FramesWant};
use crate::video_ai::planes::{self, PlaneAsk};
use crate::video_ai::store::{Encoding, Series, SeriesId, StoreError, Stores};
use crate::video_ai::{Hooks, VideoParts};

/// The kind of the job and of the series of the depth.
pub const DEPTH: &str = "depth";

/// The kind of the job and of the series of the surfaces.
pub const NORMALS: &str = "normals";

/// The items of a chunk of either series (§6.3).
pub const CHUNK: u32 = 64;

/// How the items of either series are kept (§6.3).
pub const ENCODING: Encoding = Encoding::Packed;

/// The version of the models, as the registry gives every entry of this round.
pub const VERSION: &str = "1";

/// The short side of the pictures that the models are given (§6.3).
pub const SHORT_SIDE: u32 = 518;

/// The share of a frame's own depth (or normal) in its smoothing along time, where its picture
/// did not move (§14.3: an exponential smoothing of 0.3, as `clavilux_ai::filter::ema` takes
/// its share).
pub const SMOOTHING: f32 = 0.3;

/// The difference of luma between a pixel and the same pixel of the frame before at which it is
/// taken as moved (ours: no flow moves the frame before on the processor).
pub const MOVED: f32 = 0.1;

/// The luma below which a pixel at the edge of a frame is of a bar of black (§14.3).
pub const BAR_LUMA: f32 = 0.02;

/// The share of the pixels of a row (or a column) of a bar that may be brighter: specks of noise.
const BAR_SPECKS: f64 = 0.01;

/// The most that a bar may take of its side of the frame.
const MOST_BAR: f64 = 0.4;

/// The share of the depths of a frame at each end of its range that its item leaves out.
const RANGE_TAIL: f64 = 0.01;

/// What is added to a depth of an item (0 far, 1 near) before normals are made of it, so that
/// its farthest is at a finite distance (ours).
pub const NORMALS_OFFSET: f32 = 0.1;

/// The share of the short side of a plane that a control of Map Finesse reaches at 100 (ours:
/// the manual gives none).
pub const FINESSE_REACH: f32 = 0.02;

/// The difference of depth at which Post Filter stops at an edge (ours).
pub const POST_RANGE: f32 = 0.1;

/// The passes of Post Filter, each across and down (a domain transform's recursive filter).
const POST_PASSES: u32 = 3;

/// The passes of boxes that Blur is made of.
const BLUR_PASSES: usize = 3;

/// The stage that a job tells while it runs its model.
const RUNNING: &str = "running_model";

/// The stage that a job tells while it makes normals of the depth.
const WRITING: &str = "writing";

/// The least time between two progresses of one stage of a job.
const TOLD_EVERY: Duration = Duration::from_millis(250);

/// How many frames the estimate of the time left waits for.
const ESTIMATED_AFTER: usize = 4;

// ---------------------------------------------------------------------------------------------
// What the jobs read: the models and the pictures
// ---------------------------------------------------------------------------------------------

/// What runs the models of depth and of surfaces: the engine's runtime, or the fakes of the
/// tests.
pub(crate) trait Models {
    /// Where the sessions of `model` run.
    fn device(&self, model: &str) -> Device;
    /// Whether `model` can run as it is installed.
    fn installed(&self, model: &str) -> bool;
    /// A run of the graph (or file) `graph` of `model`.
    fn infer(
        &self,
        model: &str,
        graph: &str,
        inputs: Vec<Input>,
        cancel: &Cancel,
    ) -> Result<Vec<Output>, InferError>;
}

impl Models for Runtime {
    fn device(&self, model: &str) -> Device {
        if model == VDA_MODEL && !self.fits_card(model) {
            Device::Cpu
        } else {
            self.device_of(model)
        }
    }

    fn installed(&self, model: &str) -> bool {
        self.ready(model)
    }

    fn infer(
        &self,
        model: &str,
        graph: &str,
        inputs: Vec<Input>,
        cancel: &Cancel,
    ) -> Result<Vec<Output>, InferError> {
        self.run(model, graph, inputs, cancel)
    }
}

/// The pictures of a media that the models are given: of its file ([`Frames`]), or of the tests.
pub(crate) trait Pictures {
    /// The picture of source frame `frame`, upright, display R'G'B' 0..1; none past the end or
    /// where it cannot be read.
    fn at(&mut self, frame: i64) -> Option<Plane<[f32; 3]>>;
}

impl Pictures for Frames {
    fn at(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        self.picture(frame)
    }
}

/// What opens the pictures of a media for a job.
pub(crate) type Opener<'a> =
    dyn FnMut(&Project, &Media) -> Result<Box<dyn Pictures>, JobFailure> + 'a;

/// The long side of the pictures of `media` whose short side is [`SHORT_SIDE`]: never past its
/// own.
fn long_side_for(media: &Media) -> u32 {
    let Some(video) = media.facts.video.as_ref() else {
        return SHORT_SIDE;
    };
    let long = video.width.max(video.height).max(1);
    let short = video.width.min(video.height).max(1);
    let wanted =
        (u64::from(long) * u64::from(SHORT_SIDE) + u64::from(short) / 2) / u64::from(short);
    u32::try_from(wanted).unwrap_or(long).clamp(1, long)
}

/// The pictures of `media` of `project` as the models of this module take them (video spec §9):
/// of the original (a result kept by source frame), managed, at a short side of [`SHORT_SIDE`].
fn open_frames(project: &Project, media: &Media) -> Result<Box<dyn Pictures>, JobFailure> {
    let want = FramesWant {
        long_side: long_side_for(media),
        original: true,
        managed: true,
    };
    Frames::open(project, media, want)
        .map(|frames| Box::new(frames) as Box<dyn Pictures>)
        .map_err(failed)
}

// ---------------------------------------------------------------------------------------------
// What a job is of
// ---------------------------------------------------------------------------------------------

/// The node that a job works on: of a clip's grade, or (`fusion`) of its composition.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    timeline: String,
    clip: String,
    node: String,
    fusion: bool,
}

/// What a job's `target` is, as the queue and the planes write it (video spec §7.2).
fn target_json(timeline: &str, clip: &str, node: &str, fusion: bool) -> Value {
    if fusion {
        json!({"fusion": {"timeline": timeline, "clip": clip, "node": node}})
    } else {
        json!({"grade": {"level": "clip", "timeline": timeline, "clip": clip}, "node": node})
    }
}

/// The refusal of the fields of a job of this module.
fn refused_fields() -> JobFailure {
    JobFailure::new(
        "job_fields",
        r#"a job of depth or normals takes {"target": {"grade": {"level": "clip", "timeline", "clip"}, "node"} or {"fusion": {"timeline", "clip", "node"}}, "frames"?: [first, last]}"#,
    )
}

/// The target of a job, of its field `target`.
fn target_of(value: Option<&Value>) -> Result<Target, JobFailure> {
    let target = value
        .and_then(Value::as_object)
        .ok_or_else(refused_fields)?;
    let text = |of: &Value, field: &str| of.get(field).and_then(Value::as_str).map(str::to_owned);
    if let Some(fusion) = target.get("fusion") {
        let (Some(timeline), Some(clip), Some(node)) = (
            text(fusion, "timeline"),
            text(fusion, "clip"),
            text(fusion, "node"),
        ) else {
            return Err(refused_fields());
        };
        return Ok(Target {
            timeline,
            clip,
            node,
            fusion: true,
        });
    }
    let grade = target.get("grade").ok_or_else(refused_fields)?;
    let node = target
        .get("node")
        .and_then(Value::as_str)
        .ok_or_else(refused_fields)?;
    if grade.get("level").and_then(Value::as_str) != Some("clip") {
        return Err(JobFailure::new(
            "params",
            "a depth or a surface is of a node of the grade of a clip, or of its composition",
        ));
    }
    let (Some(timeline), Some(clip)) = (text(grade, "timeline"), text(grade, "clip")) else {
        return Err(refused_fields());
    };
    Ok(Target {
        timeline,
        clip,
        node: node.to_owned(),
        fusion: false,
    })
}

/// The fields of a job of this module: its target, and the source frames asked (the clip's
/// own where none).
struct Asked {
    target: Target,
    frames: Option<[i64; 2]>,
}

/// The fields of `params`.
///
/// # Errors
/// They are not of their kinds (`job_fields`), or the target is not of a clip's grade
/// (`params`).
fn asked_of(params: &Value) -> Result<Asked, JobFailure> {
    let target = target_of(params.get("target"))?;
    let frames = match params.get("frames") {
        None => None,
        Some(value) => serde_json::from_value::<Option<[i64; 2]>>(value.clone())
            .map_err(|_| refused_fields())?,
    };
    Ok(Asked { target, frames })
}

/// The kind of the job of `params`.
fn kind_of(params: &Value) -> &str {
    params
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The effect of a node that a plane of this module is made for.
#[derive(Clone, Copy, Debug)]
enum Effect<'a> {
    Depth(&'a DepthMap),
    Light(&'a Relight),
}

impl Effect<'_> {
    /// Its quality, which decides the model of its depth.
    fn quality(self) -> Quality {
        match self {
            Effect::Depth(depth) => depth.quality,
            Effect::Light(relight) => relight.quality,
        }
    }
}

/// The effect of the node `node` of `clip`: of its composition where `fusion`, else of its
/// grade; none where the node is not there or holds neither a Depth Map nor a Relight.
fn effect_of<'a>(clip: &'a Clip, node: &str, fusion: bool) -> Option<Effect<'a>> {
    if fusion {
        let found = clip
            .fusion
            .as_ref()?
            .nodes
            .iter()
            .find(|each| each.id == node)?;
        return match &found.kind {
            FusionKind::DepthMap(depth) => Some(Effect::Depth(depth)),
            FusionKind::Relight(relight) => Some(Effect::Light(relight)),
            _ => None,
        };
    }
    let corrector = clip
        .grade
        .nodes
        .iter()
        .find(|each| each.id == node)?
        .as_corrector()?;
    match corrector.effect.as_ref()? {
        NodeEffect::DepthMap(depth) => Some(Effect::Depth(depth)),
        NodeEffect::Relight(relight) => Some(Effect::Light(relight)),
        NodeEffect::ObjectRemoval(_) | NodeEffect::FaceRefinement(_) => None,
    }
}

/// Whether `clip` has the node `node`, of its composition where `fusion`, else of its grade.
fn has_node(clip: &Clip, node: &str, fusion: bool) -> bool {
    if fusion {
        clip.fusion
            .as_ref()
            .is_some_and(|composition| composition.nodes.iter().any(|each| each.id == node))
    } else {
        clip.grade.nodes.iter().any(|each| each.id == node)
    }
}

/// The media of `project` of the id `id`.
fn media_named<'a>(project: &'a Project, id: &str) -> Option<&'a Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// What a target names in a project.
struct Aimed<'a> {
    timeline: &'a Timeline,
    clip: &'a Clip,
    media: &'a Media,
    effect: Effect<'a>,
}

/// What `target` names in `project`.
///
/// # Errors
/// Its timeline, clip or node is not there (`missing`), the clip shows no media with a picture,
/// or the node holds neither a Depth Map nor a Relight (`params`).
fn aimed<'a>(project: &'a Project, target: &Target) -> Result<Aimed<'a>, JobFailure> {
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
    let media = clip
        .media()
        .and_then(|id| media_named(project, id))
        .filter(|media| media.facts.video.is_some())
        .ok_or_else(|| {
            JobFailure::new(
                "params",
                format!("the clip {} shows no media with a picture", clip.id),
            )
        })?;
    if !has_node(clip, &target.node, target.fusion) {
        return Err(JobFailure::new(
            "missing",
            format!("the clip {} has no node {}", clip.id, target.node),
        ));
    }
    let effect = effect_of(clip, &target.node, target.fusion).ok_or_else(|| {
        JobFailure::new(
            "params",
            format!(
                "the node {} holds neither a Depth Map nor a Relight",
                target.node
            ),
        )
    })?;
    Ok(Aimed {
        timeline,
        clip,
        media,
        effect,
    })
}

/// The frames of the timeline at which `clip` may be seen: its own, and those of the transitions
/// about it that show it past its ends.
fn shown_span(timeline: &Timeline, clip: &Clip) -> (i64, i64) {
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

/// The source frames of `media` that `clip` of `timeline` shows (both pictures of a frame between
/// two), or those of `asked` (first and last, within the media).
fn frames_shown(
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

/// How many numbers `runs` hold.
fn count_of(runs: &[[i64; 2]]) -> usize {
    runs.iter()
        .map(|&[first, last]| usize::try_from(last - first + 1).unwrap_or(0))
        .sum()
}

// ---------------------------------------------------------------------------------------------
// Which model, and the series it makes
// ---------------------------------------------------------------------------------------------

/// The model that makes a depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DepthModel {
    Da2,
    Vda,
}

/// How the depth of a quality is made where the job runs: by which model, on which device, and
/// whether Better fell back to Faster's model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DepthWay {
    model: DepthModel,
    device: Device,
    fallback: bool,
}

impl DepthWay {
    /// The way of `quality`: Better by VDA-S where it runs on the card, else by DA2-S (Faster's).
    fn of(models: &dyn Models, quality: Quality) -> DepthWay {
        let da2 = DepthWay {
            model: DepthModel::Da2,
            device: models.device(DA2_MODEL),
            fallback: false,
        };
        match quality {
            Quality::Faster => da2,
            Quality::Better
                if models.installed(VDA_MODEL) && models.device(VDA_MODEL) == Device::Gpu =>
            {
                DepthWay {
                    model: DepthModel::Vda,
                    device: Device::Gpu,
                    fallback: false,
                }
            }
            Quality::Better => DepthWay {
                fallback: true,
                ..da2
            },
        }
    }

    /// The id of its model in the registry.
    fn model_id(self) -> &'static str {
        match self.model {
            DepthModel::Da2 => DA2_MODEL,
            DepthModel::Vda => VDA_MODEL,
        }
    }

    /// The quality that it makes, as its series' settings write it: Faster's of DA2-S, Better's of
    /// VDA-S.
    fn quality(self) -> &'static str {
        match self.model {
            DepthModel::Da2 => "faster",
            DepthModel::Vda => "better",
        }
    }
}

/// How the surfaces of a Relight are made where the job runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NormalsWay {
    /// By `MoGe`-2, on this device.
    Moge(Device),
    /// Of the depth made this way.
    OfDepth(DepthWay),
}

impl NormalsWay {
    /// The way of `relight`: `MoGe`-2 for Use Internal with Better where it is installed, else
    /// of the depth of its quality.
    fn of(models: &dyn Models, relight: &Relight) -> NormalsWay {
        let internal = relight.surface == SurfaceSource::Internal
            && relight.quality == Quality::Better
            && models.installed(MOGE_MODEL);
        if internal {
            NormalsWay::Moge(models.device(MOGE_MODEL))
        } else {
            NormalsWay::OfDepth(DepthWay::of(models, relight.quality))
        }
    }
}

/// The name of a device class, as the keys of series write it.
fn class_of(device: Device) -> &'static str {
    match device {
        Device::Cpu => "cpu",
        Device::Gpu => "gpu",
    }
}

/// The series of the depth of `media` of `project` made `way` (§6.3): its settings the model,
/// its version, the device class, the quality made, the short side of the analysis and the space
/// that the pictures were managed from.
fn depth_id(project: &Project, media: &Media, way: DepthWay) -> SeriesId {
    SeriesId::new(
        DEPTH,
        &media.identity.digest,
        json!({
            "model": way.model_id(),
            "version": VERSION,
            "device": class_of(way.device),
            "quality": way.quality(),
            "short_side": SHORT_SIDE,
            "managed": managed_space(project, media),
        }),
    )
}

/// The series of the surfaces of `media` of `project` made `way` (§6.3): as of the depth, with
/// `surface` `internal` (of `MoGe`-2) or `depth`.
fn normals_id(project: &Project, media: &Media, way: NormalsWay) -> SeriesId {
    let (model, device, surface, quality) = match way {
        NormalsWay::Moge(device) => (MOGE_MODEL, device, "internal", "better"),
        NormalsWay::OfDepth(depth) => (depth.model_id(), depth.device, "depth", depth.quality()),
    };
    SeriesId::new(
        NORMALS,
        &media.identity.digest,
        json!({
            "model": model,
            "version": VERSION,
            "device": class_of(device),
            "surface": surface,
            "quality": quality,
            "short_side": SHORT_SIDE,
            "managed": managed_space(project, media),
        }),
    )
}

// ---------------------------------------------------------------------------------------------
// Items of the series
// ---------------------------------------------------------------------------------------------

/// The bars of black at the edges of a frame, in its pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bars {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}

impl Bars {
    /// As an item writes them: four `u16`, left, right, top and bottom.
    fn bytes(self) -> [u8; 8] {
        let mut bytes = [0_u8; 8];
        for (place, side) in [self.left, self.right, self.top, self.bottom]
            .into_iter()
            .enumerate()
        {
            let value = u16::try_from(side).unwrap_or(u16::MAX);
            bytes[2 * place..2 * place + 2].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// As an item holds them; none of fewer than eight bytes.
    fn of_bytes(bytes: &[u8]) -> Bars {
        let side = |place: usize| -> u32 {
            bytes
                .get(2 * place..2 * place + 2)
                .map_or(0, |pair| u32::from(u16::from_le_bytes([pair[0], pair[1]])))
        };
        Bars {
            left: side(0),
            right: side(1),
            top: side(2),
            bottom: side(3),
        }
    }

    /// Whether the pixel at `(x, y)` of a frame of `width` × `height` lies within them.
    fn hold(self, x: u32, y: u32, width: u32, height: u32) -> bool {
        x < self.left
            || x >= width.saturating_sub(self.right)
            || y < self.top
            || y >= height.saturating_sub(self.bottom)
    }
}

/// The luma of a pixel of display R'G'B', by BT.709's weights.
fn luma([red, green, blue]: [f32; 3]) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// The luma of each pixel of `picture`.
fn luma_of(picture: &Plane<[f32; 3]>) -> Plane<f32> {
    Plane {
        width: picture.width,
        height: picture.height,
        data: picture.data.iter().copied().map(luma).collect(),
    }
}

/// The bars of black at the edges of `picture` (§14.3): the rows from the top and from the
/// bottom, then the columns from the left and from the right between those, whose pixels are of
/// a luma below [`BAR_LUMA`] but for a hundredth of them, each at most [`MOST_BAR`] of its side.
/// A frame that is black through has none: it is no picture in bars.
#[must_use]
pub(crate) fn bars_of(picture: &Plane<[f32; 3]>) -> Bars {
    let (width, height) = (picture.width as usize, picture.height as usize);
    if width == 0 || height == 0 || picture.data.len() < width * height {
        return Bars::default();
    }
    let bright = |x: usize, y: usize| luma(picture.data[y * width + x]) >= BAR_LUMA;
    let dark = |count: usize, of: usize| count as f64 <= BAR_SPECKS * of as f64;
    let dark_row = |y: usize| dark((0..width).filter(|&x| bright(x, y)).count(), width);
    let top = (0..height).take_while(|&y| dark_row(y)).count();
    if top == height {
        return Bars::default();
    }
    let bottom = (0..height).rev().take_while(|&y| dark_row(y)).count();
    let most_rows = (MOST_BAR * height as f64) as usize;
    let (top, bottom) = (top.min(most_rows), bottom.min(most_rows));
    let rows = top..height - bottom;
    let dark_column = |x: usize| dark(rows.clone().filter(|&y| bright(x, y)).count(), rows.len());
    let left = (0..width).take_while(|&x| dark_column(x)).count();
    let most_columns = (MOST_BAR * width as f64) as usize;
    let (left, right) = if left == width {
        (0, 0)
    } else {
        let right = (0..width).rev().take_while(|&x| dark_column(x)).count();
        (left.min(most_columns), right.min(most_columns))
    };
    let side = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
    Bars {
        left: side(left),
        right: side(right),
        top: side(top),
        bottom: side(bottom),
    }
}

/// The first four bytes of an item of a frame of `width` × `height`; none of a side past what
/// a `u16` holds.
fn head_of(width: u32, height: u32) -> Option<[u8; 4]> {
    let (width, height) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
    let mut head = [0_u8; 4];
    head[..2].copy_from_slice(&width.to_le_bytes());
    head[2..].copy_from_slice(&height.to_le_bytes());
    Some(head)
}

/// The width and the height of the frame of an item.
fn size_in(bytes: &[u8]) -> Option<(u32, u32)> {
    let head = bytes.get(..4)?;
    Some((
        u32::from(u16::from_le_bytes([head[0], head[1]])),
        u32::from(u16::from_le_bytes([head[2], head[3]])),
    ))
}

/// The places of the pixels of a frame of `width` × `height` that are not of `bars`.
fn inside(width: u32, height: u32, bars: Bars) -> impl Iterator<Item = usize> {
    let columns = bars.left..width.saturating_sub(bars.right);
    (bars.top..height.saturating_sub(bars.bottom)).flat_map(move |y| {
        columns
            .clone()
            .map(move |x| y as usize * width as usize + x as usize)
    })
}

/// The range of the depths of a frame that its item spans: of its pixels outside `bars`, the
/// depth at its 1st and at its 99th hundredth; none where none is finite.
fn range_of(values: &[f32], width: u32, height: u32, bars: Bars) -> Option<(f32, f32)> {
    let mut held: Vec<f32> = inside(width, height, bars)
        .filter_map(|at| values.get(at).copied())
        .filter(|value| value.is_finite())
        .collect();
    let last = held.len().checked_sub(1)?;
    let low_at = (last as f64 * RANGE_TAIL).round() as usize;
    let high_at = (last as f64 * (1.0 - RANGE_TAIL)).round() as usize;
    let low = *held.select_nth_unstable_by(low_at, f32::total_cmp).1;
    let high = *held.select_nth_unstable_by(high_at, f32::total_cmp).1;
    Some((low, high))
}

/// The item of the depth `depth` (larger nearer) of a frame whose bars are `bars`: as the module
/// says; empty where its sides do not fit.
fn depth_bytes(depth: &Plane<f32>, bars: Bars) -> Vec<u8> {
    let pixels = depth.width as usize * depth.height as usize;
    let Some(head) = head_of(depth.width, depth.height).filter(|_| depth.data.len() >= pixels)
    else {
        return Vec::new();
    };
    let values = &depth.data[..pixels];
    let (low, high) = range_of(values, depth.width, depth.height, bars).unwrap_or((0.0, 0.0));
    let span = high - low;
    let mut bytes = Vec::with_capacity(4 + 2 * pixels + 8);
    bytes.extend_from_slice(&head);
    for &value in values {
        let share = if span > 0.0 && value.is_finite() {
            ((value - low) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        bytes.extend_from_slice(&((share * 65535.0).round() as u16).to_le_bytes());
    }
    bytes.extend_from_slice(&bars.bytes());
    bytes
}

/// What an item of `depth` holds: its frame's size, each depth 0 (far) to 1 (near), its bars.
#[derive(Clone, Debug, PartialEq)]
struct DepthItem {
    width: u32,
    height: u32,
    values: Vec<f32>,
    bars: Bars,
}

impl DepthItem {
    /// Its depths as a plane.
    fn plane(&self) -> Plane<f32> {
        Plane {
            width: self.width,
            height: self.height,
            data: self.values.clone(),
        }
    }
}

/// The item of `depth` that `bytes` are; none where they are not one (an empty item is a frame
/// whose picture could not be read). One without its bars has none.
fn depth_item(bytes: &[u8]) -> Option<DepthItem> {
    let (width, height) = size_in(bytes)?;
    let end = 4 + 2 * width as usize * height as usize;
    let values = bytes
        .get(4..end)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f32::from(u16::from_le_bytes(*pair)) / 65535.0)
        .collect();
    let bars = bytes.get(end..).map_or_else(Bars::default, Bars::of_bytes);
    Some(DepthItem {
        width,
        height,
        values,
        bars,
    })
}

/// A normal of a surface as an item keeps it: x and y, z made 0 or more (a surface turned
/// away from the viewer laid on the edge of facing it).
fn kept_xy([x, y, z]: [f32; 3]) -> [f32; 2] {
    if z >= 0.0 {
        return [x, y];
    }
    let size = x.hypot(y);
    if size > 0.0 {
        [x / size, y / size]
    } else {
        [0.0, 0.0]
    }
}

/// `value` of -1..1 as an `i16`.
fn signed(value: f32) -> i16 {
    (value.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// The item of the normals `normals` (unit, x right, y up, z towards the viewer) of a frame
/// whose bars are `bars`; empty where its sides do not fit.
fn normals_bytes(normals: &Plane<[f32; 3]>, bars: Bars) -> Vec<u8> {
    let pixels = normals.width as usize * normals.height as usize;
    let Some(head) =
        head_of(normals.width, normals.height).filter(|_| normals.data.len() >= pixels)
    else {
        return Vec::new();
    };
    let mut bytes = Vec::with_capacity(4 + 4 * pixels + 8);
    bytes.extend_from_slice(&head);
    for &normal in &normals.data[..pixels] {
        let [x, y] = kept_xy(normal);
        bytes.extend_from_slice(&signed(x).to_le_bytes());
        bytes.extend_from_slice(&signed(y).to_le_bytes());
    }
    bytes.extend_from_slice(&bars.bytes());
    bytes
}

/// What an item of `normals` holds: its frame's size, each normal (z 0 or more), its bars.
#[derive(Clone, Debug, PartialEq)]
struct NormalsItem {
    width: u32,
    height: u32,
    normals: Vec<[f32; 3]>,
    bars: Bars,
}

impl NormalsItem {
    /// Its normals as a plane.
    fn plane(&self) -> Plane<[f32; 3]> {
        Plane {
            width: self.width,
            height: self.height,
            data: self.normals.clone(),
        }
    }
}

/// The item of `normals` that `bytes` are; none where they are not one.
fn normals_item(bytes: &[u8]) -> Option<NormalsItem> {
    let (width, height) = size_in(bytes)?;
    let end = 4 + 4 * width as usize * height as usize;
    let normals = bytes
        .get(4..end)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|four| {
            let x = f32::from(i16::from_le_bytes([four[0], four[1]])) / 32767.0;
            let y = f32::from(i16::from_le_bytes([four[2], four[3]])) / 32767.0;
            [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()]
        })
        .collect();
    let bars = bytes.get(end..).map_or_else(Bars::default, Bars::of_bytes);
    Some(NormalsItem {
        width,
        height,
        normals,
        bars,
    })
}

// ---------------------------------------------------------------------------------------------
// Along time
// ---------------------------------------------------------------------------------------------

/// How far each pixel of a frame moved from the frame before, of their lumas: 0 where they are
/// alike, 1 where they differ by [`MOVED`] or more.
fn moved_of(luma: &Plane<f32>, before: &Plane<f32>) -> Plane<f32> {
    Plane {
        width: luma.width,
        height: luma.height,
        data: luma
            .data
            .iter()
            .zip(&before.data)
            .map(|(now, then)| ((now - then).abs() / MOVED).clamp(0.0, 1.0))
            .collect(),
    }
}

/// The share of a frame's own value in its smoothing, at a pixel that moved so far: [`SMOOTHING`]
/// where it did not, all of it where it moved.
fn own_share(moved: f32) -> f32 {
    SMOOTHING + (1.0 - SMOOTHING) * moved
}

/// `now` (a depth made to agree with `before`) smoothed with `before` along time: at each pixel
/// its own share ([`own_share`]) of it and the rest of the one before, as an exponential
/// smoothing of the frames takes it.
fn smoothed_of(now: &Plane<f32>, before: &Plane<f32>, moved: &Plane<f32>) -> Plane<f32> {
    Plane {
        width: now.width,
        height: now.height,
        data: now
            .data
            .iter()
            .zip(&before.data)
            .zip(&moved.data)
            .map(|((&now, &then), &moved)| {
                let share = own_share(moved);
                share * now + (1.0 - share) * then
            })
            .collect(),
    }
}

/// `vector` made unit; facing the viewer where it has no length.
fn unit([x, y, z]: [f32; 3]) -> [f32; 3] {
    let size = (x * x + y * y + z * z).sqrt();
    if size > 0.0 && size.is_finite() {
        [x / size, y / size, z / size]
    } else {
        models_normals::FACING
    }
}

/// The normals `now` smoothed with `before` along time as a depth is, made unit again.
fn smoothed_normals(
    now: &Plane<[f32; 3]>,
    before: &Plane<[f32; 3]>,
    moved: &Plane<f32>,
) -> Plane<[f32; 3]> {
    Plane {
        width: now.width,
        height: now.height,
        data: now
            .data
            .iter()
            .zip(&before.data)
            .zip(&moved.data)
            .map(|((now, then), &moved)| {
                let share = own_share(moved);
                unit([0, 1, 2].map(|axis| share * now[axis] + (1.0 - share) * then[axis]))
            })
            .collect(),
    }
}

/// Whether two planes are of one size.
fn alike<A, B>(a: &Plane<A>, b: &Plane<B>) -> bool {
    a.width == b.width
        && a.height == b.height
        && a.data.len() == b.data.len()
        && a.data.len() == a.width as usize * a.height as usize
}

/// The depths of the frames of a run of DA2-S, each made to agree with the one before it and
/// smoothed: what it keeps of the frame before, its depth as it was kept and its luma.
#[derive(Default)]
struct Chain {
    before: Option<(Plane<f32>, Plane<f32>)>,
}

impl Chain {
    /// The depth `depth` of a frame of luma `luma`, made to agree with the frame before and
    /// smoothed with it where there is one of its size; kept for the next.
    fn next(&mut self, depth: Plane<f32>, luma: Plane<f32>) -> Plane<f32> {
        let made = match self.before.as_ref() {
            Some((then, then_luma)) if alike(then, &depth) && alike(then_luma, &luma) => {
                let moved = moved_of(&luma, then_luma);
                let still = Plane {
                    width: moved.width,
                    height: moved.height,
                    data: moved.data.iter().map(|share| 1.0 - share).collect(),
                };
                let mut agreed = depth;
                models_depth::align(&mut agreed, then, &still);
                smoothed_of(&agreed, then, &moved)
            }
            _ => depth,
        };
        self.before = Some((made.clone(), luma));
        made
    }
}

/// The normals of the frames of a run of `MoGe`-2, each smoothed with the one before it.
#[derive(Default)]
struct NormalsChain {
    before: Option<(Plane<[f32; 3]>, Plane<f32>)>,
}

impl NormalsChain {
    /// The normals `normals` of a frame of luma `luma`, smoothed with the frame before where
    /// there is one of its size; kept for the next.
    fn next(&mut self, normals: Plane<[f32; 3]>, luma: Plane<f32>) -> Plane<[f32; 3]> {
        let made = match self.before.as_ref() {
            Some((then, then_luma)) if alike(then, &normals) && alike(then_luma, &luma) => {
                smoothed_normals(&normals, then, &moved_of(&luma, then_luma))
            }
            _ => normals,
        };
        self.before = Some((made.clone(), luma));
        made
    }
}

// ---------------------------------------------------------------------------------------------
// The windows of VDA-S
// ---------------------------------------------------------------------------------------------

/// A window of VDA-S: its first and last source frames, and how many of its first it shares
/// with the window before (or with the frames held before its run).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    start: i64,
    end: i64,
    shared: usize,
}

/// The windows of VDA-S over the run `first..=last`, its first sharing the `before` frames held
/// just before it (at most [`VDA_OVERLAP`]): each of at most [`VDA_WINDOW`] frames, each after
/// the first sharing [`VDA_OVERLAP`] with the one before, the last ending at `last`.
fn windows_of(first: i64, last: i64, before: usize) -> Vec<Window> {
    let mut windows = Vec::new();
    if first > last {
        return windows;
    }
    let most = VDA_WINDOW as i64;
    let mut shared = before.min(VDA_OVERLAP);
    let mut start = first - shared as i64;
    loop {
        let end = (start + most - 1).min(last);
        windows.push(Window { start, end, shared });
        if end >= last {
            return windows;
        }
        start = end + 1 - VDA_OVERLAP as i64;
        shared = VDA_OVERLAP;
    }
}

/// What a window of VDA-S keeps of each of its frames for the window after it: its depth, and its
/// picture where it was read.
struct Kept {
    frame: i64,
    depth: Plane<f32>,
    picture: Option<Plane<[f32; 3]>>,
}

/// The depths of a window of pictures, made to agree with the depths of the frames that it
/// shares with the window before (`vda`'s own); a test's own in the tests.
pub(crate) type DepthOfWindow<'a> =
    dyn FnMut(&[Plane<[f32; 3]>], &[Plane<f32>]) -> Result<Vec<Plane<f32>>, InferError> + 'a;

/// What the series holds of the frames just before `first`: the depths of those held, at most
/// [`VDA_OVERLAP`] of them one after another, in order.
fn kept_before(series: &Series, held: &Ranges, first: i64) -> Vec<Kept> {
    let mut kept = Vec::new();
    for frame in (first - VDA_OVERLAP as i64..first).rev() {
        if frame < 0 || !held.contains(frame) {
            break;
        }
        let Some(item) = series
            .get(frame)
            .ok()
            .flatten()
            .and_then(|bytes| depth_item(&bytes))
        else {
            break;
        };
        kept.push(Kept {
            frame,
            depth: item.plane(),
            picture: None,
        });
    }
    kept.reverse();
    kept
}

/// Read the actual source frame numbers rather than a dense interval of frames.
/// At 2x speed consecutive samples can be several source frames apart.
fn window_pictures(
    frames: &[i64],
    kept: &[Kept],
    pictures: &mut dyn Pictures,
) -> Vec<Option<Plane<[f32; 3]>>> {
    frames
        .iter()
        .map(|&frame| {
            kept.iter()
                .find(|each| each.frame == frame)
                .and_then(|each| each.picture.clone())
                .or_else(|| pictures.at(frame))
        })
        .collect()
}

/// Replace holes in model context with adjacent valid inputs. The holes
/// themselves must never be committed as successful depth estimates.
/// If every frame is missing the entire window fails.
fn stood_in(read: &[Option<Plane<[f32; 3]>>]) -> Option<Vec<Plane<[f32; 3]>>> {
    let first = read.iter().flatten().next()?;
    let mut last = first;
    Some(
        read.iter()
            .map(|picture| {
                if let Some(picture) = picture {
                    last = picture;
                }
                last.clone()
            })
            .collect(),
    )
}

/// Make the depths of the runs `missing` by windows of VDA-S (`depth_of`), each kept in `series`
/// (the frames shared written again, as the window before made them agree), `held` told what it
/// holds as they are made.
///
/// # Errors
/// What a window gives (`model`, `cancelled`); the job cancelled, or asked to give way; the series
/// that cannot be kept (`failed`).
fn better(
    context: &mut VideoJobContext<'_>,
    pictures: &mut dyn Pictures,
    series: &Series,
    missing: &[[i64; 2]],
    held: &mut Ranges,
    depth_of: &mut DepthOfWindow<'_>,
) -> Result<(), JobFailure> {
    let Some(&[first, _]) = missing.first() else {
        return Ok(());
    };
    let mut pace = Pace::new(count_of(missing));
    let mut kept = kept_before(series, held, first);
    let mut frames: Vec<i64> = kept.iter().map(|sample| sample.frame).collect();
    let initial = kept.len();
    frames.extend(missing.iter().flat_map(|&[first, last]| first..=last));
    for window in windows_of(initial as i64, frames.len() as i64 - 1, initial) {
        stop_if_asked(context)?;
        let began = Instant::now();
        let numbers = &frames[window.start as usize..=window.end as usize];
        let read = window_pictures(numbers, &kept, pictures);
        let Some(stood) = stood_in(&read) else {
            return Err(JobFailure::new(
                "unreadable",
                format!("cannot read depth frame {}", numbers[0]),
            ));
        };
        if let Some((index, _)) = read
            .iter()
            .enumerate()
            .skip(window.shared)
            .find(|(_, p)| p.is_none())
        {
            return Err(JobFailure::new(
                "unreadable",
                format!("cannot read depth frame {}", numbers[index]),
            ));
        }
        let overlap: Vec<Plane<f32>> = kept
            .iter()
            .take(window.shared)
            .map(|each| each.depth.clone())
            .collect();
        let depths = depth_of(&stood, &overlap).map_err(|e| inferred(VDA_MODEL, &e))?;
        let mut made = Vec::with_capacity(depths.len());
        for ((&frame, depth), picture) in numbers.iter().zip(depths).zip(read) {
            if let Some(image) = &picture {
                let bytes = depth_bytes(&depth, bars_of(image));
                series.put(frame, &bytes).map_err(|e| kept_failure(&e))?;
                held.add(frame, frame);
            }
            made.push(Kept {
                frame,
                depth,
                picture,
            });
        }
        kept = made.split_off(made.len().saturating_sub(VDA_OVERLAP));
        pace.made((numbers.len() - window.shared) as i64, began.elapsed());
        depth_progress(context, &mut pace, held, series)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The jobs
// ---------------------------------------------------------------------------------------------

/// How far a job has come: what it makes, what it made, how long that took, and when it told it.
struct Pace {
    count: usize,
    made: usize,
    busy: Duration,
    stage: Option<&'static str>,
    last: Option<Instant>,
}

impl Pace {
    /// The pace of a job that makes `count` items.
    fn new(count: usize) -> Pace {
        Pace {
            count,
            made: 0,
            busy: Duration::ZERO,
            stage: None,
            last: None,
        }
    }

    /// `items` more made, which took `took`.
    fn made(&mut self, items: i64, took: Duration) {
        self.made += usize::try_from(items).unwrap_or(0);
        self.busy += took;
    }

    /// The share made.
    fn share(&self) -> f64 {
        if self.count == 0 {
            return 1.0;
        }
        (self.made as f64 / self.count as f64).clamp(0.0, 1.0)
    }

    /// The seconds left at the pace of what was made; none before [`ESTIMATED_AFTER`] were.
    fn eta(&self) -> Option<f64> {
        if self.made < ESTIMATED_AFTER {
            return None;
        }
        let each = self.busy.as_secs_f64() / self.made as f64;
        Some(each * self.count.saturating_sub(self.made) as f64)
    }

    /// Whether a progress of `stage` is to be told now: at once where the stage changes, else at
    /// most every [`TOLD_EVERY`]; if so, it is counted as told.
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

/// Tell how far the job of `context` has come, where it is due.
fn depth_progress(
    context: &mut VideoJobContext<'_>,
    pace: &mut Pace,
    held: &Ranges,
    series: &Series,
) -> Result<(), JobFailure> {
    if context.kind == NORMALS {
        if pace.due(RUNNING) {
            (context.progress)(Progress {
                stage: RUNNING,
                share: pace.share(),
                done: None,
                eta: pace.eta(),
            });
        }
    } else {
        told(context, pace, RUNNING, held, series)?;
    }
    Ok(())
}

fn told(
    context: &mut VideoJobContext<'_>,
    pace: &mut Pace,
    stage: &'static str,
    held: &Ranges,
    series: &Series,
) -> Result<(), JobFailure> {
    if pace.due(stage) {
        series.flush().map_err(|error| kept_failure(&error))?;
        (context.progress)(Progress {
            stage,
            share: pace.share(),
            done: Some(held.clone()),
            eta: pace.eta(),
        });
    }
    Ok(())
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of an engine's own job that gives way: it goes on from what it kept when it is
/// asked again.
fn yielded() -> JobFailure {
    JobFailure::new(
        "yielded",
        "the job gives way: it goes on from what it made when it is asked again",
    )
}

/// Stop where the job is cancelled, or an engine's own job is asked to give way.
fn stop_if_asked(context: &VideoJobContext<'_>) -> Result<(), JobFailure> {
    if context.cancelled() {
        return Err(cancelled());
    }
    if context.should_yield() {
        return Err(yielded());
    }
    Ok(())
}

/// The failure of a job that the engine could not read for.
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

/// The failure of a job whose run of `model` met `error`.
fn inferred(model: &str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

/// That `model` is installed.
///
/// # Errors
/// It is not (`model`, its id in the result, video spec §7.1).
fn installed(models: &dyn Models, model: &'static str) -> Result<(), JobFailure> {
    if models.installed(model) {
        return Ok(());
    }
    Err(JobFailure {
        reason: "model",
        message: format!("{model} is not installed"),
        result: Some(json!({ "model": model })),
    })
}

/// What the series of `id` holds of the frames before `first` for a run of DA2-S to agree with:
/// the depth and the luma of the frame just before it, where both are there and of one size.
fn chained_before(
    series: &Series,
    held: &Ranges,
    pictures: &mut dyn Pictures,
    first: i64,
) -> Option<(Plane<f32>, Plane<f32>)> {
    let before = first.checked_sub(1).filter(|&frame| frame >= 0)?;
    if !held.contains(before) {
        return None;
    }
    let item = depth_item(&series.get(before).ok()??)?;
    let luma = luma_of(&pictures.at(before)?);
    let depth = item.plane();
    alike(&depth, &luma).then_some((depth, luma))
}

/// Make the depths of the runs `missing` by DA2-S, each frame made to agree with the one before
/// and smoothed, each kept in `series` as it is made, `held` told what it holds.
///
/// # Errors
/// What a run gives (`model`, `cancelled`); the job cancelled, or asked to give way; the series
/// that cannot be kept (`failed`).
fn faster(
    context: &mut VideoJobContext<'_>,
    models: &dyn Models,
    pictures: &mut dyn Pictures,
    series: &Series,
    missing: &[[i64; 2]],
    held: &mut Ranges,
) -> Result<(), JobFailure> {
    let cancel = context.cancel.clone();
    let run = |inputs: Vec<Input>| models.infer(DA2_MODEL, DA2_FILE, inputs, &cancel);
    let mut pace = Pace::new(count_of(missing));
    let mut chain = Chain {
        before: missing
            .first()
            .and_then(|run| chained_before(series, held, pictures, run[0])),
    };
    for &[first, last] in missing {
        for frame in first..=last {
            stop_if_asked(context)?;
            let began = Instant::now();
            let bytes = if let Some(picture) = pictures.at(frame) {
                let raw = models_depth::da2(&picture, &run).map_err(|e| inferred(DA2_MODEL, &e))?;
                let depth = chain.next(raw, luma_of(&picture));
                depth_bytes(&depth, bars_of(&picture))
            } else {
                return Err(JobFailure::new(
                    "unreadable",
                    format!("cannot read depth frame {frame}"),
                ));
            };
            series.put(frame, &bytes).map_err(|e| kept_failure(&e))?;
            held.add(frame, frame);
            pace.made(1, began.elapsed());
            depth_progress(context, &mut pace, held, series)?;
        }
    }
    Ok(())
}

/// Make the depths of the runs `missing` the way `way`, each kept in `series`.
///
/// # Errors
/// As [`faster`] and [`better`].
fn make_depth(
    context: &mut VideoJobContext<'_>,
    models: &dyn Models,
    pictures: &mut dyn Pictures,
    series: &Series,
    way: DepthWay,
    missing: &[[i64; 2]],
    held: &mut Ranges,
) -> Result<(), JobFailure> {
    match way.model {
        DepthModel::Da2 => faster(context, models, pictures, series, missing, held),
        DepthModel::Vda => {
            let cancel = context.cancel.clone();
            let encoder =
                |inputs: Vec<Input>| models.infer(VDA_MODEL, VDA_ENCODER, inputs, &cancel);
            let head = |inputs: Vec<Input>| models.infer(VDA_MODEL, VDA_HEAD, inputs, &cancel);
            let mut depth_of = |window: &[Plane<[f32; 3]>], shared: &[Plane<f32>]| {
                models_depth::vda(window, shared, &encoder, &head)
            };
            better(context, pictures, series, missing, held, &mut depth_of)
        }
    }
}

/// What a job of this module ends with: the frames held of those wanted, and `vda_cpu` where
/// Better was made by Faster's model.
fn outcome(done: &Ranges, fallback: bool, models: &dyn Models) -> JobOutcome {
    let mut result = json!({ "done": done });
    if fallback {
        result["reason"] = json!(if models.installed(VDA_MODEL) {
            "vda_cpu"
        } else {
            "vda_missing"
        });
    }
    JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result,
        unrecorded: false,
    }
}

/// Make the depth of the frames of a node's clip that are not made yet (video spec §14.3): each
/// kept in the series as it is made, so that a job cancelled, yielded or failed goes on from
/// there.
///
/// # Errors
/// Fields that it does not take (`job_fields`); a timeline, clip or node that is not there
/// (`missing`); a node that holds neither a Depth Map nor a Relight, or a clip that shows no
/// picture (`params`); the model not installed or failing (`model`); the job cancelled
/// (`cancelled`), or, of the engine's own, asked to give way (`yielded`); the pictures or the
/// series that cannot be read or kept (`failed`).
pub fn run_depth(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let project = context.parts.state.blocking_lock().snapshot();
    let ai = Arc::clone(&context.parts.ai);
    depth_job(context, &project, params, ai.as_ref(), &mut open_frames)
}

/// [`run_depth`] of `project`, its models those of `models` and its pictures opened by `open`.
fn depth_job(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    params: &Value,
    models: &dyn Models,
    open: &mut Opener<'_>,
) -> Result<JobOutcome, JobFailure> {
    let asked = asked_of(params)?;
    let aimed = aimed(project, &asked.target)?;
    let wanted = frames_shown(
        project,
        aimed.timeline,
        aimed.clip,
        aimed.media,
        asked.frames,
    );
    let way = DepthWay::of(models, aimed.effect.quality());
    let id = depth_id(project, aimed.media, way);
    let series =
        Series::open(&context.parts.stores, &id, CHUNK, ENCODING).map_err(|e| kept_failure(&e))?;
    let mut held = series.done();
    let missing = gaps_of(&wanted, &held);
    if !missing.is_empty() {
        installed(models, way.model_id())?;
        let mut pictures = open(project, aimed.media)?;
        make_depth(
            context,
            models,
            &mut *pictures,
            &series,
            way,
            &missing,
            &mut held,
        )?;
    }
    series.flush().map_err(|e| kept_failure(&e))?;
    Ok(outcome(&within(&wanted, &held), way.fallback, models))
}

/// The normals of a depth of an item, as `normals::of_depth` makes them of it.
fn normals_of(item: &DepthItem) -> Plane<[f32; 3]> {
    models_normals::of_depth(&Plane {
        width: item.width,
        height: item.height,
        data: item
            .values
            .iter()
            .map(|value| value + NORMALS_OFFSET)
            .collect(),
    })
}

/// Make the normals of the frames of `missing` of the depths that `depth` holds, each kept in
/// `series`; a frame whose depth is not held is left, one whose picture could not be read kept
/// empty.
///
/// # Errors
/// The job cancelled, or asked to give way; the series that cannot be kept (`failed`).
fn normals_of_depth(
    context: &mut VideoJobContext<'_>,
    depth: &Series,
    series: &Series,
    missing: &[[i64; 2]],
    held: &mut Ranges,
) -> Result<(), JobFailure> {
    let mut pace = Pace::new(count_of(missing));
    for frame in missing.iter().flat_map(|&[first, last]| first..=last) {
        stop_if_asked(context)?;
        let began = Instant::now();
        let Ok(Some(bytes)) = depth.get(frame) else {
            return Err(JobFailure::new(
                "unreadable",
                format!("missing depth at {frame}"),
            ));
        };
        let item = depth_item(&bytes)
            .ok_or_else(|| JobFailure::new("unreadable", format!("missing depth at {frame}")))?;
        let made = normals_bytes(&normals_of(&item), item.bars);
        series.put(frame, &made).map_err(|e| kept_failure(&e))?;
        held.add(frame, frame);
        pace.made(1, began.elapsed());
        told(context, &mut pace, WRITING, held, series)?;
    }
    Ok(())
}

/// The normals of a surface of `MoGe`-2, each turned towards facing the viewer as much as the
/// model is unsure that a surface is there.
fn surely(surface: &models_normals::Surface) -> Plane<[f32; 3]> {
    Plane {
        width: surface.normals.width,
        height: surface.normals.height,
        data: surface
            .normals
            .data
            .iter()
            .zip(&surface.mask.data)
            .map(|(normal, &sure)| {
                let facing = models_normals::FACING;
                unit([0, 1, 2].map(|axis| sure * normal[axis] + (1.0 - sure) * facing[axis]))
            })
            .collect(),
    }
}

/// What the series of the normals holds of the frame before `first` for a run of `MoGe`-2 to be
/// smoothed with: its normals and luma, where both are there and of one size.
fn normals_before(
    series: &Series,
    held: &Ranges,
    pictures: &mut dyn Pictures,
    first: i64,
) -> Option<(Plane<[f32; 3]>, Plane<f32>)> {
    let before = first.checked_sub(1).filter(|&frame| frame >= 0)?;
    if !held.contains(before) {
        return None;
    }
    let item = normals_item(&series.get(before).ok()??)?;
    let luma = luma_of(&pictures.at(before)?);
    let normals = item.plane();
    alike(&normals, &luma).then_some((normals, luma))
}

/// Make the normals of the runs `missing` by `MoGe`-2, smoothed along time, each kept in
/// `series` as it is made.
///
/// # Errors
/// As [`faster`].
fn moge(
    context: &mut VideoJobContext<'_>,
    models: &dyn Models,
    pictures: &mut dyn Pictures,
    series: &Series,
    missing: &[[i64; 2]],
    held: &mut Ranges,
) -> Result<(), JobFailure> {
    let cancel = context.cancel.clone();
    let run = |inputs: Vec<Input>| models.infer(MOGE_MODEL, MOGE_FILE, inputs, &cancel);
    let mut pace = Pace::new(count_of(missing));
    for &[first, last] in missing {
        let mut chain = NormalsChain {
            before: normals_before(series, held, pictures, first),
        };
        for frame in first..=last {
            stop_if_asked(context)?;
            let began = Instant::now();
            let bytes = if let Some(picture) = pictures.at(frame) {
                let surface = models_normals::moge_surface(&picture, &run)
                    .map_err(|e| inferred(MOGE_MODEL, &e))?;
                let normals = chain.next(surely(&surface), luma_of(&picture));
                normals_bytes(&normals, bars_of(&picture))
            } else {
                return Err(JobFailure::new(
                    "unreadable",
                    format!("cannot read normals frame {frame}"),
                ));
            };
            series.put(frame, &bytes).map_err(|e| kept_failure(&e))?;
            held.add(frame, frame);
            pace.made(1, began.elapsed());
            told(context, &mut pace, RUNNING, held, series)?;
        }
    }
    Ok(())
}

/// Make the surfaces of the frames of a Relight's clip that are not made yet (video spec §14.4):
/// by `MoGe`-2, or of the depth, which is made first where it is missing.
///
/// # Errors
/// As [`run_depth`]; and a node that holds no Relight (`params`).
pub fn run_normals(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let project = context.parts.state.blocking_lock().snapshot();
    let ai = Arc::clone(&context.parts.ai);
    normals_job(context, &project, params, ai.as_ref(), &mut open_frames)
}

/// The Relight that `aimed` holds.
///
/// # Errors
/// It holds a Depth Map (`params`).
fn relight_of<'a>(aimed: &Aimed<'a>) -> Result<&'a Relight, JobFailure> {
    match aimed.effect {
        Effect::Light(relight) => Ok(relight),
        Effect::Depth(_) => Err(JobFailure::new(
            "params",
            "the surfaces are of a Relight, and the node holds a Depth Map",
        )),
    }
}

/// [`run_normals`] of `project`, its models those of `models` and its pictures opened by `open`.
fn normals_job(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    params: &Value,
    models: &dyn Models,
    open: &mut Opener<'_>,
) -> Result<JobOutcome, JobFailure> {
    let asked = asked_of(params)?;
    let aimed = aimed(project, &asked.target)?;
    let relight = relight_of(&aimed)?;
    let wanted = frames_shown(
        project,
        aimed.timeline,
        aimed.clip,
        aimed.media,
        asked.frames,
    );
    let way = NormalsWay::of(models, relight);
    let id = normals_id(project, aimed.media, way);
    let series =
        Series::open(&context.parts.stores, &id, CHUNK, ENCODING).map_err(|e| kept_failure(&e))?;
    let mut held = series.done();
    let missing = gaps_of(&wanted, &held);
    let fallback = matches!(way, NormalsWay::OfDepth(depth) if depth.fallback);
    if missing.is_empty() {
        return Ok(outcome(&within(&wanted, &held), fallback, models));
    }
    match way {
        NormalsWay::Moge(_) => {
            installed(models, MOGE_MODEL)?;
            let mut pictures = open(project, aimed.media)?;
            moge(
                context,
                models,
                &mut *pictures,
                &series,
                &missing,
                &mut held,
            )?;
        }
        NormalsWay::OfDepth(depth_way) => {
            let depth_series = Series::open(
                &context.parts.stores,
                &depth_id(project, aimed.media, depth_way),
                CHUNK,
                ENCODING,
            )
            .map_err(|e| kept_failure(&e))?;
            let mut depth_held = depth_series.done();
            let depth_missing = gaps_of(&Ranges::from(missing.clone()), &depth_held);
            if !depth_missing.is_empty() {
                installed(models, depth_way.model_id())?;
                let mut pictures = open(project, aimed.media)?;
                make_depth(
                    context,
                    models,
                    &mut *pictures,
                    &depth_series,
                    depth_way,
                    &depth_missing,
                    &mut depth_held,
                )?;
                depth_series.flush().map_err(|e| kept_failure(&e))?;
            }
            normals_of_depth(context, &depth_series, &series, &missing, &mut held)?;
        }
    }
    series.flush().map_err(|e| kept_failure(&e))?;
    Ok(outcome(&within(&wanted, &held), fallback, models))
}

/// The lane of a job of this module (video spec §7.3): the card where a model that it may run
/// does there, else the processor. It is asked while the state may be held, so it does not read
/// the project to know the node's quality.
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    lane_with(parts.ai.as_ref(), params)
}

/// [`lane`] of the models of `models`.
fn lane_with(models: &dyn Models, params: &Value) -> Lane {
    let surfaces: &[&str] = if kind_of(params) == NORMALS {
        &[MOGE_MODEL]
    } else {
        &[]
    };
    let card = [DA2_MODEL, VDA_MODEL]
        .iter()
        .chain(surfaces)
        .any(|model| models.device(model) == Device::Gpu);
    if card {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// Every node of `clip` whose plane this module makes, with its effect, and whether it is of the
/// clip's composition: the nodes of its composition where it has one (its grade's then have no
/// plane, video spec §11.4), else the enabled correctors of its grade where the grade colours.
fn effects_of(clip: &Clip) -> Vec<(&str, Effect<'_>, bool)> {
    let mut found = Vec::new();
    if let Some(composition) = clip.fusion.as_ref() {
        for node in composition.nodes.iter().filter(|node| !node.pass_through) {
            match &node.kind {
                FusionKind::DepthMap(depth) => {
                    found.push((node.id.as_str(), Effect::Depth(depth), true));
                }
                FusionKind::Relight(relight) => {
                    found.push((node.id.as_str(), Effect::Light(relight), true));
                }
                _ => {}
            }
        }
        return found;
    }
    if !clip.grade.is_complete() {
        return found;
    }
    for node in clip.grade.nodes.iter().filter(|node| node.enabled) {
        match node
            .as_corrector()
            .and_then(|corrector| corrector.effect.as_ref())
        {
            Some(NodeEffect::DepthMap(depth)) => {
                found.push((node.id.as_str(), Effect::Depth(depth), false));
            }
            Some(NodeEffect::Relight(relight)) => {
                found.push((node.id.as_str(), Effect::Light(relight), false));
            }
            _ => {}
        }
    }
    found
}

/// Whether the Relight `node` of the composition of `clip` is given its surfaces by its input
/// of normals (Use Normals Input), which then needs none of this module.
fn normals_linked(clip: &Clip, node: &str) -> bool {
    clip.fusion.as_ref().is_some_and(|composition| {
        composition
            .links
            .iter()
            .any(|link| link.to == node && link.input == FusionInput::Normals)
    })
}

/// The jobs that the project asks for (video spec §7.6): of each node of a Depth Map, one
/// `depth`; of each node of a Relight, one `normals` (but of a node of a composition given them
/// by its input) and, of a point source or a spotlight, one `depth` too; of clips that are on,
/// showing media with a picture, on tracks of picture that are on, of every timeline.
#[must_use]
pub fn wanted(project: &Project) -> Vec<Value> {
    let mut wanted = Vec::new();
    for timeline in &project.timelines {
        let tracks = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video && track.enabled);
        for clip in tracks.flat_map(|track| &track.clips) {
            let shows = clip.enabled
                && clip
                    .media()
                    .and_then(|id| media_named(project, id))
                    .is_some_and(|media| media.facts.video.is_some());
            if !shows {
                continue;
            }
            for (node, effect, fusion) in effects_of(clip) {
                let target = target_json(&timeline.id, &clip.id, node, fusion);
                let (surfaces, depth) = match effect {
                    Effect::Depth(_) => (false, true),
                    Effect::Light(relight) => (
                        !(fusion && normals_linked(clip, node)),
                        needs_depth(relight),
                    ),
                };
                if surfaces {
                    wanted.push(json!({"kind": NORMALS, "target": target}));
                }
                if depth {
                    wanted.push(json!({"kind": DEPTH, "target": target}));
                }
            }
        }
    }
    wanted
}

/// Resolve visible depth and normal jobs before writing any exported frame.
pub(crate) fn ensure_for_export(
    hooks: &Hooks,
    project: &Project,
    timeline: &str,
    range: Option<(i64, i64)>,
    asker: Kind,
    cancel: &Cancel,
) -> Result<(), JobFailure> {
    for params in wanted(project) {
        let target = target_of(params.get("target"))?;
        if target.timeline != timeline {
            continue;
        }
        let input = aimed(project, &target)?;
        let (first, end) = shown_span(input.timeline, input.clip);
        if range.is_some_and(|(from, to)| end <= from || first >= to) {
            continue;
        }
        let Some(parts) = hooks.parts() else {
            return Err(JobFailure::new("failed", "depth processing is unavailable"));
        };
        parts.jobs.ask_and_wait(asker, params, cancel)?;
    }
    Ok(())
}

/// The series that a job of `params` makes, by media id (video spec §7.9): of a `depth`, its
/// depth; of a `normals`, its surfaces, and the depth that it makes them of where it does.
///
/// # Errors
/// Fields that it does not take, or a target that is not there or not of these effects
/// (`-32602`).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    series_ids_with(parts.ai.as_ref(), project, params)
}

/// [`series_ids`] of the models of `models`.
fn series_ids_with(
    models: &dyn Models,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let refused = |failure: JobFailure| {
        Fault::params(failure.message).with_data(json!({"reason": failure.reason}))
    };
    let asked = asked_of(params).map_err(refused)?;
    let aimed = aimed(project, &asked.target).map_err(refused)?;
    let media = aimed.media.id.clone();
    if kind_of(params) != NORMALS {
        let way = DepthWay::of(models, aimed.effect.quality());
        return Ok(vec![(media, depth_id(project, aimed.media, way))]);
    }
    let relight = relight_of(&aimed).map_err(refused)?;
    let way = NormalsWay::of(models, relight);
    let mut ids = vec![(media.clone(), normals_id(project, aimed.media, way))];
    if let NormalsWay::OfDepth(depth) = way {
        ids.push((media, depth_id(project, aimed.media, depth)));
    }
    Ok(ids)
}

// ---------------------------------------------------------------------------------------------
// The planes
// ---------------------------------------------------------------------------------------------

/// What makes a plane of depth of an item: Blanking Regions (with Manual Cropping) and Map
/// Finesse.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Finish {
    blanking: Blanking,
    crop: [f64; 4],
    post_filter: f64,
    contract: f64,
    blur: f64,
}

impl Finish {
    /// The depth of a Relight, for the distance of its light: its bars made 0, nothing else.
    const LIGHT: Finish = Finish {
        blanking: Blanking::Automatic,
        crop: [0.0; 4],
        post_filter: 0.0,
        contract: 0.0,
        blur: 0.0,
    };

    /// Of a Depth Map's settings.
    fn of_map(depth: &DepthMap) -> Finish {
        Finish {
            blanking: depth.blanking,
            crop: depth.crop,
            post_filter: depth.post_filter,
            contract: depth.contract,
            blur: depth.blur,
        }
    }

    /// Of the node that `ask` names: of its Depth Map, else of a Relight's depth.
    fn of_ask(ask: &PlaneAsk<'_>) -> Finish {
        match effect_of(ask.clip, ask.node, ask.fusion) {
            Some(Effect::Depth(depth)) => Finish::of_map(depth),
            _ => Finish::LIGHT,
        }
    }

    /// As the id of a plane is made of it.
    fn json(self) -> Value {
        json!({
            "blanking": self.blanking,
            "crop": self.crop,
            "post_filter": self.post_filter,
            "contract": self.contract,
            "blur": self.blur,
        })
    }
}

/// The pixels within `margin` of the sides of a frame of `width` × `height` that a Finish makes
/// 0 (video spec §14.3, the module): of the bars, of the crop within them, or of the crop.
fn margins_of(finish: &Finish, bars: Bars, width: u32, height: u32) -> Bars {
    let share = |of: f64, side: u32| (of.clamp(0.0, 0.5) * f64::from(side)).round() as u32;
    let [left, right, top, bottom] = finish.crop;
    match finish.blanking {
        Blanking::Entire => Bars::default(),
        Blanking::Automatic => bars,
        Blanking::AutomaticCrop => {
            let across = width.saturating_sub(bars.left + bars.right);
            let down = height.saturating_sub(bars.top + bars.bottom);
            Bars {
                left: bars.left + share(left, across),
                right: bars.right + share(right, across),
                top: bars.top + share(top, down),
                bottom: bars.bottom + share(bottom, down),
            }
        }
        Blanking::Manual => Bars {
            left: share(left, width),
            right: share(right, width),
            top: share(top, height),
            bottom: share(bottom, height),
        },
    }
}

/// The plane of depth of `item`, its Map Finesse done and its margins made 0 by `finish`, of the
/// id `id`.
fn depth_bitmap(item: &DepthItem, finish: &Finish, id: u64) -> Bitmap {
    let (width, height) = (item.width, item.height);
    let mut values = item.values.clone();
    finished(&mut values, width as usize, height as usize, finish);
    let margins = margins_of(finish, item.bars, width, height);
    let bytes: Vec<u8> = values
        .iter()
        .enumerate()
        .flat_map(|(at, &value)| {
            let (x, y) = ((at % width as usize) as u32, (at / width as usize) as u32);
            let shown = if margins.hold(x, y, width, height) {
                0.0
            } else {
                value.clamp(0.0, 1.0)
            };
            half(shown).to_le_bytes()
        })
        .collect();
    Bitmap {
        id,
        width,
        height,
        format: PlaneFormat::R16Float,
        bytes: bytes.into(),
    }
}

/// A share of 0..1 as a byte.
fn byte(share: f32) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The plane of normals of `item` (`n × 0.5 + 0.5`, the alpha 0 in its bars), of the id `id`.
fn normals_bitmap(item: &NormalsItem, id: u64) -> Bitmap {
    let (width, height) = (item.width, item.height);
    let bytes: Vec<u8> = item
        .normals
        .iter()
        .enumerate()
        .flat_map(|(at, normal)| {
            let (x, y) = ((at % width as usize) as u32, (at / width as usize) as u32);
            let alpha = if item.bars.hold(x, y, width, height) {
                0
            } else {
                255
            };
            let [red, green, blue] = normal.map(|axis| byte(axis * 0.5 + 0.5));
            [red, green, blue, alpha]
        })
        .collect();
    Bitmap {
        id,
        width,
        height,
        format: PlaneFormat::Rgba8,
        bytes: bytes.into(),
    }
}

/// What a series holds of a frame.
enum Item {
    /// Its item.
    Held(Arc<Vec<u8>>),
    /// An empty item: its picture could not be read.
    Empty,
    /// Not made yet.
    Missing,
}

/// What the series `id` of `stores` holds of `frame`.
fn item_of(stores: &Stores, id: &SeriesId, frame: i64) -> Item {
    let Ok(series) = Series::open(stores, id, CHUNK, ENCODING) else {
        return Item::Missing;
    };
    match series.get(frame) {
        Ok(Some(bytes)) if bytes.is_empty() => Item::Empty,
        Ok(Some(bytes)) => Item::Held(bytes),
        Ok(None) | Err(_) => Item::Missing,
    }
}

/// What a draw for `wanted` takes of what a series holds: what is held; in a preview, where
/// nothing is, nothing yet, its job asked (`ask`); in an export, what its job made there and then
/// (`wait`).
fn decided(item: Item, wanted: Wanted, ask: impl FnOnce(), wait: impl FnOnce() -> Item) -> Item {
    match (item, wanted) {
        (Item::Missing, Wanted::Preview) => {
            ask();
            Item::Missing
        }
        (Item::Missing, Wanted::Export) => wait(),
        (other, _) => other,
    }
}

/// Wait for the job `job` as the desktop's, on the thread of an export (video spec §10.6); then
/// what the series `id` holds of `frame`. Why it could not be made is logged.
fn waited_for(hooks: &Hooks, parts: &VideoParts, job: Value, id: &SeriesId, frame: i64) -> Item {
    let wait = |cancel: &Cancel| parts.jobs.ask_and_wait(Kind::Desktop, job, cancel);
    let result = if let Some(cancelled) = &hooks.cancelled {
        crate::render::waiting(cancelled, wait)
    } else {
        wait(&Cancel::new())
    };
    if let Err(failure) = result {
        crate::video_ai::draw::record_failure(format!(
            "{} frame {frame}: {}",
            id.kind, failure.message
        ));
        log(
            "depth_not_made",
            &json!({"kind": id.kind, "frame": frame, "reason": failure.reason, "message": failure.message}),
        );
        return Item::Missing;
    }
    item_of(&parts.stores, id, frame)
}

/// The job of `kind` that makes what the plane that `ask` asks for is of.
fn job_of(kind: &str, ask: &PlaneAsk<'_>) -> Value {
    json!({"kind": kind, "target": target_json(ask.timeline, &ask.clip.id, ask.node, ask.fusion)})
}

/// The item of the frame that `ask` asks for of the series `id`, made by the job of `kind`
/// (video spec §10.6): held; asked in a preview; waited for in an export.
fn item_asked(
    hooks: &Hooks,
    parts: &VideoParts,
    ask: &PlaneAsk<'_>,
    kind: &str,
    id: &SeriesId,
) -> Item {
    decided(
        item_of(&parts.stores, id, ask.frame),
        ask.wanted,
        || {
            parts.jobs.ask_own(job_of(kind, ask));
        },
        || waited_for(hooks, parts, job_of(kind, ask), id, ask.frame),
    )
}

/// The depth of the picture at the source frame that `ask` asks for, of `quality`: the plane of
/// Depth Map, and of Relight for the distance of its point and spot lights (video spec §14.3,
/// §11.4). `Pending` at once while the hooks are off.
#[must_use]
pub fn depth_plane(hooks: &Hooks, ask: &PlaneAsk<'_>, quality: Quality) -> Found<Arc<Bitmap>> {
    let Some(parts) = hooks.parts() else {
        return Found::Pending;
    };
    depth_plane_with(hooks, &parts, parts.ai.as_ref(), ask, quality)
}

/// [`depth_plane`] of the parts `parts` and the models of `models`.
fn depth_plane_with(
    hooks: &Hooks,
    parts: &VideoParts,
    models: &dyn Models,
    ask: &PlaneAsk<'_>,
    quality: Quality,
) -> Found<Arc<Bitmap>> {
    if ask.media.facts.video.is_none() {
        return Found::Off;
    }
    let id = depth_id(ask.project, ask.media, DepthWay::of(models, quality));
    let finish = Finish::of_ask(ask);
    let plane_id = planes::plane_id(id.key, ask.frame, &finish.json());
    if let Some(plane) = planes::kept(plane_id) {
        return Found::Ready(plane);
    }
    match item_asked(hooks, parts, ask, DEPTH, &id) {
        Item::Held(bytes) => depth_item(&bytes).map_or(Found::Off, |item| {
            let plane = Arc::new(depth_bitmap(&item, &finish, plane_id));
            planes::keep(&plane);
            Found::Ready(plane)
        }),
        Item::Empty => Found::Off,
        Item::Missing => Found::Pending,
    }
}

/// The normals of the surfaces of the picture at the source frame that `ask` asks for, as
/// `relight` makes them: the plane of Relight (video spec §14.4, §11.4). `Pending` at once while
/// the hooks are off.
#[must_use]
pub fn normals_plane(hooks: &Hooks, ask: &PlaneAsk<'_>, relight: &Relight) -> Found<Arc<Bitmap>> {
    let Some(parts) = hooks.parts() else {
        return Found::Pending;
    };
    normals_plane_with(hooks, &parts, parts.ai.as_ref(), ask, relight)
}

/// [`normals_plane`] of the parts `parts` and the models of `models`.
fn normals_plane_with(
    hooks: &Hooks,
    parts: &VideoParts,
    models: &dyn Models,
    ask: &PlaneAsk<'_>,
    relight: &Relight,
) -> Found<Arc<Bitmap>> {
    if ask.media.facts.video.is_none() {
        return Found::Off;
    }
    let id = normals_id(ask.project, ask.media, NormalsWay::of(models, relight));
    let plane_id = planes::plane_id(id.key, ask.frame, &json!({"plane": NORMALS}));
    if let Some(plane) = planes::kept(plane_id) {
        return Found::Ready(plane);
    }
    match item_asked(hooks, parts, ask, NORMALS, &id) {
        Item::Held(bytes) => normals_item(&bytes).map_or(Found::Off, |item| {
            let plane = Arc::new(normals_bitmap(&item, plane_id));
            planes::keep(&plane);
            Found::Ready(plane)
        }),
        Item::Empty => Found::Off,
        Item::Missing => Found::Pending,
    }
}

// ---------------------------------------------------------------------------------------------
// Map Finesse
// ---------------------------------------------------------------------------------------------

/// `values` (a depth of `width` × `height`) with the Map Finesse of `finish` done to them: Post
/// Filter, then Contract/Expand, then Blur, each reaching [`FINESSE_REACH`] of the short side at
/// 100.
fn finished(values: &mut [f32], width: usize, height: usize, finish: &Finish) {
    if width == 0 || height == 0 || values.len() < width * height {
        return;
    }
    let short = width.min(height) as f32;
    let reach = |amount: f64| (amount.abs() / 100.0) as f32 * FINESSE_REACH * short;
    if finish.post_filter > 0.0 {
        post_filtered(values, width, height, reach(finish.post_filter), POST_RANGE);
    }
    let radius = reach(finish.contract).round() as usize;
    if radius > 0 {
        let grow = finish.contract > 0.0;
        along_rows(values, width, height, &|line| slid(line, radius, grow));
        along_columns(values, width, height, &|line| slid(line, radius, grow));
    }
    if finish.blur > 0.0 {
        blurred(values, width, height, reach(finish.blur));
    }
}

/// Each row of `values` (of `width` × `height`) made `each` of it.
fn along_rows(values: &mut [f32], width: usize, height: usize, each: &dyn Fn(&[f32]) -> Vec<f32>) {
    for row in values.chunks_mut(width).take(height) {
        let made = each(row);
        row.copy_from_slice(&made);
    }
}

/// Each column of `values` (of `width` × `height`) made `each` of it.
fn along_columns(
    values: &mut [f32],
    width: usize,
    height: usize,
    each: &dyn Fn(&[f32]) -> Vec<f32>,
) {
    let mut column = vec![0.0_f32; height];
    for x in 0..width {
        for (y, slot) in column.iter_mut().enumerate() {
            *slot = values[y * width + x];
        }
        for (y, value) in each(&column).into_iter().enumerate() {
            values[y * width + x] = value;
        }
    }
}

/// The most (`grow`) or the least of the values of `line` within `radius` of each: a dilation or
/// an erosion along it, by a window's queue of the candidates.
fn slid(line: &[f32], radius: usize, grow: bool) -> Vec<f32> {
    let count = line.len();
    let ahead = |a: f32, b: f32| if grow { a >= b } else { a <= b };
    let mut order: VecDeque<usize> = VecDeque::new();
    let mut next = 0;
    let mut out = Vec::with_capacity(count);
    for (at, &own) in line.iter().enumerate() {
        let reach = (at + radius).min(count - 1);
        while next <= reach {
            let candidate = line[next];
            while order
                .back()
                .is_some_and(|&back| ahead(candidate, line[back]))
            {
                order.pop_back();
            }
            order.push_back(next);
            next += 1;
        }
        while order.front().is_some_and(|&front| front + radius < at) {
            order.pop_front();
        }
        out.push(order.front().map_or(own, |&front| line[front]));
    }
    out
}

/// The mean of the values of `line` within `radius` of each, the values at its ends standing for
/// those beyond them.
fn boxed(line: &[f32], radius: usize) -> Vec<f32> {
    let count = line.len() as isize;
    let reach = radius as isize;
    let at = |index: isize| line[index.clamp(0, count - 1) as usize];
    let width = (2 * radius + 1) as f32;
    let mut sum: f32 = (-reach..=reach).map(at).sum();
    let mut out = Vec::with_capacity(line.len());
    for index in 0..count {
        out.push(sum / width);
        sum += at(index + reach + 1) - at(index - reach);
    }
    out
}

/// `values` blurred as by a Gaussian of `sigma` pixels: [`BLUR_PASSES`] boxes across and down.
fn blurred(values: &mut [f32], width: usize, height: usize, sigma: f32) {
    let passes = BLUR_PASSES as f32;
    let ideal = (12.0 * sigma * sigma / passes + 1.0).sqrt();
    let radius = ((ideal - 1.0) / 2.0).round() as usize;
    if radius == 0 {
        return;
    }
    for _ in 0..BLUR_PASSES {
        along_rows(values, width, height, &|line| boxed(line, radius));
        along_columns(values, width, height, &|line| boxed(line, radius));
    }
}

/// One pass of the recursive filter of a domain transform along `line`, left to right and back:
/// each value drawn towards its neighbour by `feedback` raised to the distance between them in
/// the transformed domain (`distances[k]`, between `k − 1` and `k`).
fn recursed(line: &mut [f32], distances: &[f32], feedback: f32) {
    let weights: Vec<f32> = distances
        .iter()
        .map(|distance| feedback.powf(*distance))
        .collect();
    let mut before: Option<f32> = None;
    for (value, &weight) in line.iter_mut().zip(&weights) {
        if let Some(left) = before {
            *value += weight * (left - *value);
        }
        before = Some(*value);
    }
    // Back: the weight between a value and the one after it is the one after it's own.
    let mut after: Option<(f32, f32)> = None;
    for (value, &weight) in line.iter_mut().zip(&weights).rev() {
        if let Some((right, between)) = after {
            *value += between * (right - *value);
        }
        after = Some((*value, weight));
    }
}

/// `values` smoothed within their surfaces and not across the edges of the depth (Post Filter):
/// the recursive filter of the domain transform of Gastal and Oliveira (2011), of a spatial
/// sigma of `space` pixels and a range sigma of `range` of depth, guided by the depth as it came,
/// [`POST_PASSES`] passes across and down.
fn post_filtered(values: &mut [f32], width: usize, height: usize, space: f32, range: f32) {
    if space <= 0.0 {
        return;
    }
    let ratio = space / range.max(1e-6);
    let guide = values.to_vec();
    let step = |a: f32, b: f32| 1.0 + ratio * (a - b).abs();
    let across: Vec<f32> = (0..guide.len())
        .map(|at| {
            if at % width == 0 {
                1.0
            } else {
                step(guide[at], guide[at - 1])
            }
        })
        .collect();
    let down: Vec<f32> = (0..guide.len())
        .map(|at| {
            if at < width {
                1.0
            } else {
                step(guide[at], guide[at - width])
            }
        })
        .collect();
    let passes = POST_PASSES as i32;
    let mut column = vec![0.0_f32; height];
    let mut column_steps = vec![0.0_f32; height];
    for pass in 0..passes {
        let sigma = space * 3.0_f32.sqrt() * 2.0_f32.powi(passes - pass - 1)
            / (4.0_f32.powi(passes) - 1.0).sqrt();
        let feedback = (-std::f32::consts::SQRT_2 / sigma).exp();
        for (row, steps) in values.chunks_mut(width).zip(across.chunks(width)) {
            recursed(row, steps, feedback);
        }
        for x in 0..width {
            for (y, (slot, distance)) in column.iter_mut().zip(&mut column_steps).enumerate() {
                *slot = values[y * width + x];
                *distance = down[y * width + x];
            }
            recursed(&mut column, &column_steps, feedback);
            for (y, value) in column.iter().enumerate() {
                values[y * width + x] = *value;
            }
        }
    }
}

#[cfg(test)]
#[path = "depth_tests.rs"]
mod tests;
