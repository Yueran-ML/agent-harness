//! Magic Mask (video spec §14.1, §14.2; research §3.13): the jobs `magic_mask`, which tracks the
//! objects clicked on a node's picture through the frames that its clip shows, and `parts`, which
//! finds the parts of the people of each frame; both kept as series of the derived cache; and the
//! plane of a node at a frame, the matte that its grade's code keys the node's correction by.
//!
//! The node is a corrector of a clip's grade (`target.grade`, its `magic_mask`) or a node of the
//! clip's composition (`target.fusion`, the `mask` of its Fusion's Magic Mask): one job and one
//! maker of planes serve both (D18).
//!
//! # Tracking (`magic_mask {target, direction, frame}`)
//!
//! The frames of the clip's media are read at a long side of [`LONG_SIDE`], managed, of the proxy
//! where there is one (`media_io::Frames`); the objects are followed by `EdgeTAM` (Faster) or
//! SAM 2.1 Hiera-T (Better) through one loop (`video_seg`), a track of each object. The tracks are
//! first primed with every frame that has clicks of an object, the nearest to `frame` first:
//! each of those frames is a conditioning frame of the objects clicked there. Then the frames are
//! tracked from `frame` the way `direction` says over the source frames that the clip shows
//! (both pictures of a frame between two, and those that its transitions show past its ends):
//! `forward` to the last, `reverse` to the first, `both` forward and then back from `frame`,
//! `one_forward` and `one_reverse` one frame on, and `frame` that frame alone (which the page asks
//! as a click changes, so that the matte under the pointer is shown; of it, only the objects that
//! have no click at the frame are primed).
//!
//! A frame held already is not made again: tracking skips it, and where a frame that is not held
//! follows held ones, the tracks are warmed up on the held frames before it (as many as the
//! memory of the predictor keeps, its `num_maskmem` − 1) without writing them, so that a job
//! cancelled, yielded or asked again goes on from its gaps as if it had not stopped.
//!
//! An item is a frame of all of the mask's objects, each in the mask's order: `u8` length of its
//! id, its id, `u16` width and `u16` height of its matte (little-endian), then the matte, a share
//! of each pixel times 255, row after row. Of Faster the matte is the logistic of the predictor's
//! 256² logits (of the picture stretched to a square); of Better it is the size of the picture
//! read, made so by the guided filter of the frame's luma (`columbina_retouch::filter::guided`,
//! radius [`GUIDED_RADIUS`], ε [`GUIDED_EPSILON`]), which is done here, where the picture is,
//! since the draw has none. An object not seen at a frame has a matte of nothing. A frame whose
//! picture cannot be read is kept as an empty item: it has no matte. The series' settings are the
//! model, its version, the device class, the size and the colour space of the frames, the
//! objects' ids and clicks, `quality`, `generation`, and the guided filter of Better: a change of
//! any of them is another series, tracked anew; strokes, Smart Refine and Matte Finesse are done
//! at the draw.
//!
//! # The parts of people (`parts {target, frames?}`)
//!
//! Of each frame (the clip's, or `frames`): Selfie Multiclass (`selfie_multiclass`), the people
//! of the pose (`pose_full`), and the mesh of each face that a pose's eyes and nose are seen of
//! (`face_mesh`, the face's box made of the pose's face). An item is the six classes, each 256²
//! shares times 255 in the model's order, then a `u8` count of the people (at most
//! [`MOST_PEOPLE`]), and of each its 33 points of the body (x, y in shares, visibility; `f32`
//! LE), a `u8` 1 where it has a face and then its 478 points (x, y in shares, `f32` LE). An empty
//! item is a frame whose picture could not be read.
//!
//! # The plane
//!
//! [`plane`] makes the matte of a frame of the series of the node's settings: the objects' union
//! of its item, Smart Refine, resized to the picture's aspect at a long side of [`LONG_SIDE`]
//! (each such base kept in memory as a plane of its own); mixed with the bases of the frames about
//! it by Smoothing and Consistency where they are set; times the parts asked of the frame's parts
//! where `parts` is set; painted by the strokes of the frame; through Matte Finesse; an `R8` plane,
//! kept in memory by its id (`planes::plane_id` of the series' key, the frame and every setting
//! that made it of the series). Its Invert is the code's (`compose/src/grade/effects/mask.rs`).
//!
//! A frame that no tracking reached is `Pending` in a preview, `Off` in an export: drawn without
//! the correction, the frame of a preview is provisional, so that it is never written to the
//! render cache and is drawn again when the derived cache is written, as tracking proceeds or a
//! click's frame is made; an export draws it without, for no track reached it. Where the parts
//! of a frame are asked and not made, a preview is `Pending` and asks the job `parts` as the
//! engine's own, and an export makes them there and then; without their models installed, `Off`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    reason = "pictures and mattes are counted in pixels and shared out in floats, of sizes far \
              within what each type holds"
)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use columbina_ai::ranges::Ranges;
use columbina_ai::vision::mask::{self, Matte};
use columbina_compose::plane::{Plane as Bitmap, PlaneFormat};
use columbina_infer::models::region::video_seg::{self, Encoded, Geometry, Graphs};
use columbina_infer::models::{face_mesh, pose, selfie, Detection, FaceBox, Run};
use columbina_infer::{Cancel, Device, InferError, Input, Runtime};
use columbina_model::fusion::NodeKind as FusionKind;
use columbina_model::grade::ai::{MagicMask, MaskQuality, PersonPart};
use columbina_model::grade::Target as GradeTarget;
use columbina_model::resolve::Content;
use columbina_model::{Clip, Id, Media, Project, Timeline, TrackKind};
use columbina_pixels::Plane;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::draw::{Found, Wanted};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{managed_space, Frames, FramesWant};
use crate::video_ai::planes::{self, PlaneAsk};
use crate::video_ai::store::{Encoding, Series, SeriesId, StoreError};
use crate::video_ai::{Hooks, VideoParts};

/// The kinds of the jobs of this module (§7.2).
const MASK_KIND: &str = "magic_mask";
const PARTS_KIND: &str = "parts";

/// The kinds of their series (§6.3).
const MASK_SERIES: &str = "mask";
const PARTS_SERIES: &str = "parts";

/// The items of a chunk of either series (§6.3).
const CHUNK: u32 = 64;

/// How the items of either series are kept: packed (§6.3).
const ENCODING: Encoding = Encoding::Packed;

/// The predictors of Faster and of Better (§8.2), their four graphs and the file of the geometry
/// of their memory.
const EDGETAM: &str = "edgetam_video";
const SAM21: &str = "sam21_tiny_video";
const VISION: &str = "vision_encoder.onnx";
const ATTENTION: &str = "memory_attention.onnx";
const DECODER: &str = "mask_decoder.onnx";
const MEMORY: &str = "memory_encoder.onnx";
const CONSTANTS: &str = "constants.json";

/// The models of the parts of people (§8.2) and their files.
const SELFIE: &str = "selfie_multiclass";
const SELFIE_FILE: &str = "selfie_multiclass_256x256.onnx";
const POSE: &str = "pose_full";
const POSE_DETECTOR: &str = "pose_detector.onnx";
const POSE_LANDMARKS: &str = "pose_landmarks_detector.onnx";
const MESH: &str = "face_mesh";
const MESH_FILE: &str = "face_landmarks_detector.onnx";

/// The models that the job `parts` needs, the main one first.
const PART_MODELS: [&str; 3] = [SELFIE, POSE, MESH];

/// The long side of the frames that the models are given, and of the planes (§14.1).
pub const LONG_SIDE: u32 = 1024;

/// The guided filter that Better makes its mattes the picture's size by (§14.1).
pub const GUIDED_RADIUS: u32 = 8;
pub const GUIDED_EPSILON: f32 = 1e-3;

/// The most people of a frame whose bodies and faces the series of parts keeps, the surest first.
pub const MOST_PEOPLE: usize = 8;

/// The version of how a plane is made of its series, in the ids of the planes.
const PLANE_VERSION: u32 = 1;

/// The frames about a frame whose mattes Smoothing and Consistency mix it with.
const NEAR: [i64; 4] = [-2, -1, 1, 2];

/// The least time between two progresses of a job.
const TOLD_EVERY: Duration = Duration::from_millis(250);

/// How many frames the estimate of the time left waits for.
const ESTIMATED_AFTER: usize = 4;

/// The stages that the jobs tell, which the page has words for.
const TRACKING: &str = "tracking";
const RUNNING: &str = "running_model";

/// The points of a pose that the box of its face is made of: the nose, the eyes, the ears and the
/// corners of the mouth, left and right.
const NOSE: usize = 0;
const EYES: [usize; 2] = [2, 5];
const EARS: [usize; 2] = [7, 8];
const MOUTH: [usize; 2] = [9, 10];

/// Of the distance between the eyes: how far below the nose a mouth that is not seen is, and the
/// least width of a face.
const MOUTH_BELOW_NOSE: f32 = 0.6;
const FACE_OF_EYES: f32 = 2.2;

// ---------------------------------------------------------------------------------------------
// The node of a job
// ---------------------------------------------------------------------------------------------

/// The node that a job of this module is of, as its `target` names it (§7.2).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    timeline: Id,
    clip: Id,
    node: Id,
    /// Whether the node is of the clip's composition, else of its grade.
    fusion: bool,
}

/// A `target` as it is written: `{"grade": <grade target>, "node"}` or
/// `{"fusion": {"timeline", "clip", "node"}}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Targeted {
    #[serde(default)]
    grade: Option<GradeTarget>,
    #[serde(default)]
    node: Option<Id>,
    #[serde(default)]
    fusion: Option<FusionNode>,
}

/// The node of a composition that a `target` names.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FusionNode {
    timeline: Id,
    clip: Id,
    node: Id,
}

/// What a `target` is written as, for the messages of the refusals.
const TARGET: &str = r#"a target is {"grade": {"level": "clip", "timeline", "clip"}, "node"} or {"fusion": {"timeline", "clip", "node"}}"#;

/// The node that `target` names.
///
/// # Errors
/// It is not a target (`job_fields`), or names a grade other than a clip's (`params`).
fn place_of(target: &Value) -> Result<Place, JobFailure> {
    let fields = |message: String| JobFailure::new("job_fields", message);
    let targeted =
        Targeted::deserialize(target).map_err(|error| fields(format!("{TARGET}: {error}")))?;
    match targeted {
        Targeted {
            fusion:
                Some(FusionNode {
                    timeline,
                    clip,
                    node,
                }),
            grade: None,
            node: None,
        } => Ok(Place {
            timeline,
            clip,
            node,
            fusion: true,
        }),
        Targeted {
            grade: Some(GradeTarget::Clip { timeline, clip }),
            node: Some(node),
            fusion: None,
        } => Ok(Place {
            timeline,
            clip,
            node,
            fusion: false,
        }),
        Targeted {
            grade: Some(_),
            node: Some(_),
            fusion: None,
        } => Err(JobFailure::new(
            "params",
            "a Magic Mask is of the grade of a clip, or of its composition",
        )),
        _ => Err(fields(TARGET.to_owned())),
    }
}

/// What the node of a job is of: its timeline, its clip, the clip's media, and the Magic Mask
/// that the node holds.
struct Masked<'p> {
    timeline: &'p Timeline,
    clip: &'p Clip,
    media: &'p Media,
    mask: &'p MagicMask,
}

/// The failure of a job of something that is not there.
fn missing(what: &str, id: &str) -> JobFailure {
    JobFailure::new("missing", format!("there is no {what} {id}"))
}

/// What the node of `place` in `project` is of.
///
/// # Errors
/// The timeline, the clip of picture, its composition or the node is not there (`missing`); the
/// clip shows no media of picture, or the node holds no Magic Mask (`params`).
fn masked<'p>(project: &'p Project, place: &Place) -> Result<Masked<'p>, JobFailure> {
    let timeline: &Timeline = project
        .timelines
        .iter()
        .find(|timeline| timeline.id == place.timeline)
        .map(|timeline| &**timeline)
        .ok_or_else(|| missing("timeline", &place.timeline))?;
    let clip: &Clip = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == place.clip)
        .map(|clip| &**clip)
        .ok_or_else(|| missing("clip of picture", &place.clip))?;
    let media: &Media = clip
        .media()
        .and_then(|id| project.media.iter().find(|media| media.id == *id))
        .map(|media| &**media)
        .filter(|media| media.facts.video.is_some())
        .ok_or_else(|| {
            JobFailure::new(
                "params",
                format!("the clip {} shows no media of picture", clip.id),
            )
        })?;
    let mask = if place.fusion {
        fusion_mask(clip, &place.node)?
    } else {
        grade_mask(clip, &place.node)?
    };
    Ok(Masked {
        timeline,
        clip,
        media,
        mask,
    })
}

/// The Magic Mask of the corrector `node` of the grade of `clip`.
///
/// # Errors
/// There is no such corrector (`missing`), or it holds no Magic Mask (`params`).
fn grade_mask<'p>(clip: &'p Clip, node: &str) -> Result<&'p MagicMask, JobFailure> {
    let corrector = clip
        .grade
        .nodes
        .iter()
        .find(|each| each.id == node)
        .and_then(columbina_model::grade::Node::as_corrector)
        .ok_or_else(|| missing("corrector", node))?;
    corrector
        .magic_mask
        .as_ref()
        .ok_or_else(|| JobFailure::new("params", format!("the node {node} holds no Magic Mask")))
}

/// The mask of Fusion's Magic Mask `node` of the composition of `clip`.
///
/// # Errors
/// The clip has no composition, or it has no such node (`missing`); the node is of another kind
/// (`params`).
fn fusion_mask<'p>(clip: &'p Clip, node: &str) -> Result<&'p MagicMask, JobFailure> {
    let composition = clip
        .fusion
        .as_ref()
        .ok_or_else(|| missing("composition of the clip", &clip.id))?;
    let found = composition
        .nodes
        .iter()
        .find(|each| each.id == node)
        .ok_or_else(|| missing("node", node))?;
    match &found.kind {
        FusionKind::MagicMask(magic) => Ok(&magic.mask),
        _ => Err(JobFailure::new(
            "params",
            format!("the node {node} of the composition is no Magic Mask"),
        )),
    }
}

/// The target of the node that `ask` asks a plane of, as the jobs take it.
fn target_of(ask: &PlaneAsk<'_>) -> Value {
    if ask.fusion {
        json!({"fusion": {"timeline": ask.timeline, "clip": ask.clip.id, "node": ask.node}})
    } else {
        json!({
            "grade": {"level": "clip", "timeline": ask.timeline, "clip": ask.clip.id},
            "node": ask.node,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// The series
// ---------------------------------------------------------------------------------------------

/// The name of a device class, as the keys of series write it.
fn class_of(device: Device) -> &'static str {
    match device {
        Device::Cpu => "cpu",
        Device::Gpu => "gpu",
    }
}

/// The version of `model` as the registry gives it ("1" of one that it has not).
fn version_of(ai: &Runtime, model: &str) -> String {
    ai.registry()
        .model(model)
        .map_or_else(|| "1".to_owned(), |entry| entry.version.clone())
}

/// The model that tracks a Magic Mask of `quality`.
fn model_of(quality: MaskQuality) -> &'static str {
    match quality {
        MaskQuality::Faster => EDGETAM,
        MaskQuality::Better => SAM21,
    }
}

/// The series `mask` of `mask` over `media` of `project` (§6.3): of the model of its quality on
/// the device it runs on now, the frames' size and colour space, its objects' ids and clicks, its
/// quality and generation, and the guided filter of Better.
fn mask_series(ai: &Runtime, project: &Project, media: &Media, mask: &MagicMask) -> SeriesId {
    let model = model_of(mask.quality);
    let objects: Vec<Value> = mask
        .objects
        .iter()
        .map(|object| json!({"id": object.id, "clicks": object.clicks}))
        .collect();
    let guided =
        (mask.quality == MaskQuality::Better).then(|| json!([GUIDED_RADIUS, GUIDED_EPSILON]));
    SeriesId::new(
        MASK_SERIES,
        &media.identity.digest,
        json!({
            "model": model,
            "version": version_of(ai, model),
            "device": class_of(ai.device_of(model)),
            "size": LONG_SIDE,
            "space": managed_space(project, media),
            "objects": objects,
            "quality": mask.quality,
            "generation": mask.generation,
            "guided": guided,
        }),
    )
}

/// The series `parts` of `media` of `project` (§6.3): of the three models' versions, the device of
/// Selfie Multiclass now, the frames' size and colour space, and how many people are kept.
fn parts_series(ai: &Runtime, project: &Project, media: &Media) -> SeriesId {
    let mut models = Map::new();
    for model in PART_MODELS {
        models.insert(model.to_owned(), json!(version_of(ai, model)));
    }
    SeriesId::new(
        PARTS_SERIES,
        &media.identity.digest,
        json!({
            "models": models,
            "device": class_of(ai.device_of(SELFIE)),
            "size": LONG_SIDE,
            "space": managed_space(project, media),
            "people": MOST_PEOPLE,
        }),
    )
}

/// The kind of the job of `params`; empty where it names none.
fn kind_of(params: &Value) -> &str {
    params
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The lane of a job of this module (§7.3): the card where its main model's sessions run there
/// (of `magic_mask` either predictor, as its quality is the project's), else the processor.
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    let models: &[&str] = if kind_of(params) == PARTS_KIND {
        &[SELFIE]
    } else {
        &[EDGETAM, SAM21]
    };
    if models
        .iter()
        .any(|model| parts.ai.device_of(model) == Device::Gpu)
    {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// The fields of a job of this module that `video.series` may be asked with: those of either kind,
/// of which only `target` names its series.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    #[serde(rename = "kind", default)]
    _kind: Option<String>,
    target: Value,
    #[serde(rename = "direction", default)]
    _direction: Option<Value>,
    #[serde(rename = "frame", default)]
    _frame: Option<Value>,
    #[serde(rename = "frames", default)]
    _frames: Option<Value>,
}

/// The series that a job of `params` makes, by media id, as the job opens it: of `magic_mask` the
/// series `mask` of the node's settings (none of a mask that has no object yet), of `parts` the
/// series `parts` of the clip's media.
///
/// # Errors
/// Fields that a job of the kind does not take, or a node that is not there or holds no Magic
/// Mask (`-32602`, with the reason).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let refused = |failure: JobFailure| {
        Fault::params(failure.message).with_data(json!({"reason": failure.reason}))
    };
    let listed = Listed::deserialize(params).map_err(|error| {
        Fault::params(format!("{TARGET}: {error}")).with_data(json!({"reason": "job_fields"}))
    })?;
    let place = place_of(&listed.target).map_err(refused)?;
    let found = masked(project, &place).map_err(refused)?;
    let id = if kind_of(params) == PARTS_KIND {
        parts_series(&parts.ai, project, found.media)
    } else if found.mask.objects.is_empty() {
        return Ok(Vec::new());
    } else {
        mask_series(&parts.ai, project, found.media, found.mask)
    };
    Ok(vec![(found.media.id.clone(), id)])
}

// ---------------------------------------------------------------------------------------------
// What the jobs share
// ---------------------------------------------------------------------------------------------

/// What the frames of the models are read as (§14.1).
fn frames_want() -> FramesWant {
    FramesWant {
        long_side: LONG_SIDE,
        original: false,
        managed: true,
    }
}

/// The failure of a job whose model is not installed (§7.1).
fn model_failure(model: &str) -> JobFailure {
    JobFailure {
        reason: "model",
        message: format!("{model} is not installed"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a job whose run of `model` met `error`: `cancelled` where it was cancelled, else
/// `model`, the model named in its result.
fn inferred(model: &str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: "model",
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of an engine's own job that gives way (§7.3).
fn yielded() -> JobFailure {
    JobFailure::new(
        "yielded",
        "the job gives way: it goes on from what it made when it is asked again",
    )
}

/// The failure of a job whose media could not be read.
fn failed(fault: Fault) -> JobFailure {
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

/// The source frames of `media` that `clip` of `timeline` shows: of each frame where it may be
/// seen, the picture of its layer and, between two, the second too; frame 0 of a still.
fn shown_frames(project: &Project, timeline: &Timeline, clip: &Clip, media: &Media) -> Ranges {
    let mut frames = Ranges::new();
    let Some(video) = media.facts.video.as_ref() else {
        return frames;
    };
    if video.still {
        frames.add(0, 0);
        return frames;
    }
    let frame_of =
        |tick: i64| columbina_model::span::media_frame(tick, video.rate, media.facts.duration);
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

/// The frames of `media` from `first` to `last`, within the media.
fn media_frames(media: &Media, [first, last]: [i64; 2]) -> Ranges {
    let mut frames = Ranges::new();
    let Some(video) = media.facts.video.as_ref() else {
        return frames;
    };
    let final_frame = if video.still {
        0
    } else {
        columbina_model::span::media_frame(i64::MAX, video.rate, media.facts.duration)
    };
    frames.add(first.max(0), last.min(final_frame));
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

/// What a job that makes a series ends with: no change, and the frames of `wanted` that `held`
/// holds (`{done}`).
fn outcome(wanted: &Ranges, held: &Ranges) -> JobOutcome {
    JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result: json!({ "done": within(wanted, held) }),
        unrecorded: false,
    }
}

/// The share of `count` that `done` is, 0 to 1.
fn share_of(done: usize, count: usize) -> f64 {
    if count == 0 {
        1.0
    } else {
        (done as f64 / count as f64).clamp(0.0, 1.0)
    }
}

/// When the progress of a job is told: at most every [`TOLD_EVERY`], and the time it began.
struct Teller {
    began: Instant,
    last: Option<Instant>,
}

impl Teller {
    /// A teller of a job that begins now.
    fn new() -> Teller {
        Teller {
            began: Instant::now(),
            last: None,
        }
    }

    /// Whether a progress is to be told now; if so, it is counted as told.
    fn due(&mut self) -> bool {
        let now = Instant::now();
        let due = self
            .last
            .is_none_or(|last| now.duration_since(last) >= TOLD_EVERY);
        if due {
            self.last = Some(now);
        }
        due
    }

    /// The seconds left of `count` items of which `done` are done, at the pace so far; none
    /// before [`ESTIMATED_AFTER`] are.
    fn eta(&self, done: usize, count: usize) -> Option<f64> {
        if done < ESTIMATED_AFTER {
            return None;
        }
        let each = self.began.elapsed().as_secs_f64() / done as f64;
        Some(each * count.saturating_sub(done) as f64)
    }
}

/// What the loops of the jobs are given and tell: the pictures of the media, whether to stop,
/// where the items go and how far they have come. The jobs' read the media and keep the items in
/// the series; the tests' are fakes.
trait Tracking {
    /// The picture of source frame `frame`, upright, display R'G'B' 0..1; none where it cannot be
    /// read.
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>>;
    /// Why the loop is to stop now (cancelled, or giving way), where it is to.
    fn stop(&self) -> Option<JobFailure>;
    /// Keep the item of `frame`.
    fn keep(&mut self, frame: i64, item: &[u8]) -> Result<(), JobFailure>;
    /// `done` of `count` steps are done.
    fn told(&mut self, done: usize, count: usize);
}

/// What the loop of a job reads, keeps and tells through.
struct JobIo<'c, 'j> {
    context: &'c mut VideoJobContext<'j>,
    frames: &'c mut Frames,
    series: &'c Series,
    /// What the series holds, as the items are kept.
    held: Ranges,
    teller: Teller,
    stage: &'static str,
}

impl Tracking for JobIo<'_, '_> {
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        self.frames.picture(frame)
    }

    fn stop(&self) -> Option<JobFailure> {
        if self.context.cancelled() {
            Some(cancelled())
        } else if self.context.should_yield() {
            Some(yielded())
        } else {
            None
        }
    }

    fn keep(&mut self, frame: i64, item: &[u8]) -> Result<(), JobFailure> {
        self.series
            .put(frame, item)
            .map_err(|error| kept_failure(&error))?;
        self.held.add(frame, frame);
        Ok(())
    }

    fn told(&mut self, done: usize, count: usize) {
        if done < count && !self.teller.due() {
            return;
        }
        (self.context.progress)(Progress {
            stage: self.stage,
            share: share_of(done, count),
            done: Some(self.held.clone()),
            eta: self.teller.eta(done, count),
        });
    }
}

// ---------------------------------------------------------------------------------------------
// The job `magic_mask`
// ---------------------------------------------------------------------------------------------

/// The fields of a job `magic_mask`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaskAsked {
    /// `magic_mask`: whoever routed the job here read it.
    #[serde(rename = "kind", default)]
    _kind: Option<String>,
    target: Value,
    direction: Direction,
    /// The source frame that tracking begins at.
    frame: i64,
}

/// Which way a job `magic_mask` tracks from its frame (§7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Forward,
    Reverse,
    Both,
    OneForward,
    OneReverse,
    Frame,
}

/// A frame that a job tracks: whether its item is written, else only tracked to warm the tracks
/// up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Visit {
    frame: i64,
    write: bool,
}

/// The shown frames after `start`, in order.
fn shown_after(shown: &Ranges, start: i64) -> impl Iterator<Item = i64> + '_ {
    let next = start.saturating_add(1);
    shown
        .runs()
        .iter()
        .filter(move |run| run[1] >= next)
        .flat_map(move |&[first, last]| first.max(next)..=last)
}

/// The shown frames before `start`, the nearest first.
fn shown_before(shown: &Ranges, start: i64) -> impl Iterator<Item = i64> + '_ {
    let previous = start.saturating_sub(1);
    shown
        .runs()
        .iter()
        .rev()
        .filter(move |run| run[0] <= previous)
        .flat_map(move |&[first, last]| (first..=last.min(previous)).rev())
}

/// The ways that a job of `direction` from `start` tracks over the frames of `shown`, each a way
/// through the frames in the order tracked, beginning at `start` (§7.2): forward to the last,
/// back to the first, forward and then back, one frame forward or back, or the frame alone.
fn ways_of(shown: &Ranges, start: i64, direction: Direction) -> Vec<Vec<i64>> {
    let from = |rest: Vec<i64>| -> Vec<i64> { std::iter::once(start).chain(rest).collect() };
    match direction {
        Direction::Frame => vec![vec![start]],
        Direction::Forward => vec![from(shown_after(shown, start).collect())],
        Direction::Reverse => vec![from(shown_before(shown, start).collect())],
        Direction::OneForward => vec![from(shown_after(shown, start).take(1).collect())],
        Direction::OneReverse => vec![from(shown_before(shown, start).take(1).collect())],
        Direction::Both => vec![
            from(shown_after(shown, start).collect()),
            from(shown_before(shown, start).collect()),
        ],
    }
}

/// Every frame of `ways`.
fn covered_by(ways: &[Vec<i64>]) -> Ranges {
    let mut covered = Ranges::new();
    for &frame in ways.iter().flatten() {
        covered.add(frame, frame);
    }
    covered
}

/// The passes of a job over `ways`, `held` held already: of each way, the frames that are not
/// held, each written, and before each of them that follows held ones, at most `warm` of those
/// held, tracked without writing; a frame written by a way is held for the ways after it. A way
/// that writes nothing is not passed over.
fn plan(ways: &[Vec<i64>], held: &Ranges, warm: usize) -> Vec<Vec<Visit>> {
    let mut held = held.clone();
    let mut passes = Vec::new();
    for way in ways {
        let visits = visits_of(way, &held, warm);
        for visit in visits.iter().filter(|visit| visit.write) {
            held.add(visit.frame, visit.frame);
        }
        if visits.iter().any(|visit| visit.write) {
            passes.push(visits);
        }
    }
    passes
}

/// The visits of `way`, `held` held already, `warm` held frames warming up each gap.
fn visits_of(way: &[i64], held: &Ranges, warm: usize) -> Vec<Visit> {
    let mut visits = Vec::new();
    // The first frame of the way that is not visited yet: those from it to the next that is not
    // held are all held.
    let mut next = 0;
    for (at, &frame) in way.iter().enumerate() {
        if held.contains(frame) {
            continue;
        }
        let first = at.saturating_sub(warm).max(next);
        visits.extend(way[first..at].iter().map(|&before| Visit {
            frame: before,
            write: false,
        }));
        visits.push(Visit { frame, write: true });
        next = at + 1;
    }
    visits
}

/// The clicks of an object by the source frame they are on: each its point in shares and whether
/// it adds, as the predictor takes them.
type Clicks = BTreeMap<i64, Vec<([f32; 2], bool)>>;

/// The clicks of each object of `mask`, in its order.
fn clicked(mask: &MagicMask) -> Vec<Clicks> {
    mask.objects
        .iter()
        .map(|object| {
            let mut by_frame = Clicks::new();
            for click in &object.clicks {
                by_frame
                    .entry(click.frame)
                    .or_default()
                    .push(([click.x as f32, click.y as f32], click.add));
            }
            by_frame
        })
        .collect()
}

/// The frames that the tracks are primed with, the nearest to `start` first (the earlier of two
/// as near): those with clicks of an object that `primes` says is primed.
fn primed_frames(clicked: &[Clicks], primes: &[bool], start: i64) -> Vec<i64> {
    let mut frames: Vec<i64> = clicked
        .iter()
        .zip(primes)
        .filter(|(_, primed)| **primed)
        .flat_map(|(clicks, _)| clicks.keys().copied())
        .collect();
    frames.sort_unstable_by_key(|&frame| (frame.abs_diff(start), frame));
    frames.dedup();
    frames
}

/// What follows the objects of a Magic Mask through the frames: the model's predictor, or a fake
/// of the tests.
trait Predictor {
    /// What the predictor makes of the picture of a frame, shared by its objects.
    type Features;
    /// The features of `picture`.
    fn encode(&mut self, picture: &Plane<[f32; 3]>) -> Result<Self::Features, InferError>;
    /// The mask of object `object` at `frame`: of `clicks` there where there are some, else of its
    /// memory; its 256² logits, and whether it is seen. The frame's memory is kept.
    fn step(
        &mut self,
        features: &Self::Features,
        object: usize,
        frame: i64,
        clicks: &[([f32; 2], bool)],
    ) -> Result<(Vec<f32>, bool), InferError>;
}

/// The predictor of `EdgeTAM` or SAM 2.1 (`video_seg`): its graphs, the geometry of its memory,
/// and a track of each object.
struct Predicted<'r> {
    graphs: Graphs<'r>,
    geometry: Geometry,
    tracks: Vec<video_seg::Track>,
}

impl Predictor for Predicted<'_> {
    type Features = Encoded;

    fn encode(&mut self, picture: &Plane<[f32; 3]>) -> Result<Encoded, InferError> {
        video_seg::encode(picture, &self.graphs)
    }

    fn step(
        &mut self,
        features: &Encoded,
        object: usize,
        frame: i64,
        clicks: &[([f32; 2], bool)],
    ) -> Result<(Vec<f32>, bool), InferError> {
        let Some(track) = self.tracks.get_mut(object) else {
            return Ok((Vec::new(), false));
        };
        video_seg::step(features, track, frame, clicks, &self.graphs, &self.geometry)
    }
}

/// What a job tracks: the clicks of each object, where it begins, whether it makes that frame
/// alone, and its passes.
struct Tracks<'a> {
    clicked: &'a [Clicks],
    start: i64,
    alone: bool,
    passes: &'a [Vec<Visit>],
}

/// What the items of a series of masks are made of: the model (for the failures), the objects'
/// ids, and whether the mattes are made the picture's size by the guided filter (Better).
struct Tracked<'m> {
    model: &'static str,
    ids: &'m [&'m str],
    better: bool,
}

impl Tracked<'_> {
    /// The item of a frame of `picture`, of the masks of its objects in their order.
    fn item(&self, picture: &Plane<[f32; 3]>, masks: &[(Vec<f32>, bool)]) -> Vec<u8> {
        let guide = self.better.then(|| luma_of(picture));
        let mut item = Vec::new();
        for (id, (logits, seen)) in self.ids.iter().zip(masks) {
            let matte = matte_of(logits, *seen, guide.as_ref());
            push_object(&mut item, id, &matte);
        }
        item
    }
}

/// Prime the tracks of `tracks` and track its passes by `predictor`, each item kept through
/// `io` as it is made.
///
/// # Errors
/// What a run of the model gives (`model`, `cancelled`); the job cancelled or giving way at a
/// frame (what `io` says); an item that cannot be kept.
fn track<P: Predictor>(
    predictor: &mut P,
    tracks: &Tracks<'_>,
    tracked: &Tracked<'_>,
    io: &mut dyn Tracking,
) -> Result<(), JobFailure> {
    let run = |error: InferError| inferred(tracked.model, &error);
    // Of the frame alone, the objects clicked there need no memory.
    let primes: Vec<bool> = tracks
        .clicked
        .iter()
        .map(|clicks| !(tracks.alone && clicks.contains_key(&tracks.start)))
        .collect();
    let primed = primed_frames(tracks.clicked, &primes, tracks.start);
    let visits: usize = tracks.passes.iter().map(Vec::len).sum();
    let count = primed.len() + visits;
    let first = tracks
        .passes
        .first()
        .and_then(|pass| pass.first())
        .map(|visit| visit.frame);
    let mut kept: Option<(Plane<[f32; 3]>, P::Features)> = None;
    let mut done = 0;
    for frame in primed {
        if let Some(stop) = io.stop() {
            return Err(stop);
        }
        if let Some(picture) = io.picture(frame) {
            let features = predictor.encode(&picture).map_err(run)?;
            for (object, clicks) in tracks.clicked.iter().enumerate() {
                if let (true, Some(at)) = (primes[object], clicks.get(&frame)) {
                    predictor.step(&features, object, frame, at).map_err(run)?;
                }
            }
            if first == Some(frame) {
                kept = Some((picture, features));
            }
        }
        done += 1;
        io.told(done, count);
    }
    for visit in tracks.passes.iter().flatten() {
        if let Some(stop) = io.stop() {
            return Err(stop);
        }
        let reused = kept.take().filter(|_| first == Some(visit.frame));
        let (picture, features) = match reused {
            Some(both) => both,
            None => {
                let Some(picture) = io.picture(visit.frame) else {
                    if visit.write {
                        io.keep(visit.frame, &[])?;
                    }
                    done += 1;
                    io.told(done, count);
                    continue;
                };
                let features = predictor.encode(&picture).map_err(run)?;
                (picture, features)
            }
        };
        let mut masks = Vec::with_capacity(tracks.clicked.len());
        for (object, clicks) in tracks.clicked.iter().enumerate() {
            let at = clicks.get(&visit.frame).map_or(&[][..], Vec::as_slice);
            masks.push(
                predictor
                    .step(&features, object, visit.frame, at)
                    .map_err(run)?,
            );
        }
        if visit.write {
            io.keep(visit.frame, &tracked.item(&picture, &masks))?;
        }
        done += 1;
        io.told(done, count);
    }
    Ok(())
}

/// The logistic function.
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// The luma of `picture` (display R'G'B'), by the weights of BT.709: the guide of Better.
fn luma_of(picture: &Plane<[f32; 3]>) -> Plane<f32> {
    Plane {
        width: picture.width,
        height: picture.height,
        data: picture
            .data
            .iter()
            .map(|&[red, green, blue]| 0.2126 * red + 0.7152 * green + 0.0722 * blue)
            .collect(),
    }
}

/// The matte of an object of the logits that the predictor gave of it, 256² of the picture
/// stretched to a square: their logistic there; where `guide` is given (Better), resized to its
/// size and made to follow its edges by the guided filter. Nothing of an object not seen.
fn matte_of(logits: &[f32], seen: bool, guide: Option<&Plane<f32>>) -> Matte {
    let side = video_seg::MASK as u32;
    let pixels = video_seg::MASK * video_seg::MASK;
    let shown = seen && logits.len() == pixels;
    let Some(guide) = guide else {
        let data = if shown {
            logits.iter().map(|&logit| sigmoid(logit)).collect()
        } else {
            vec![0.0; pixels]
        };
        return Matte {
            width: side,
            height: side,
            data,
        };
    };
    if !shown {
        return Matte::new(guide.width, guide.height, 0.0);
    }
    let square = Matte {
        width: side,
        height: side,
        data: logits.iter().map(|&logit| sigmoid(logit)).collect(),
    };
    let sized = mask::resized(&square, guide.width, guide.height);
    let input = Plane {
        width: sized.width,
        height: sized.height,
        data: sized.data,
    };
    let refined = columbina_retouch::filter::guided(guide, &input, GUIDED_RADIUS, GUIDED_EPSILON);
    Matte {
        width: refined.width,
        height: refined.height,
        data: refined
            .data
            .into_iter()
            .map(|value| value.clamp(0.0, 1.0))
            .collect(),
    }
}

/// An object put at the end of an item: its id, the size of its matte, and the matte.
fn push_object(item: &mut Vec<u8>, id: &str, matte: &Matte) {
    let bytes = id.as_bytes();
    let length = bytes.len().min(usize::from(u8::MAX));
    item.push(length as u8);
    item.extend_from_slice(&bytes[..length]);
    item.extend_from_slice(&(matte.width.min(u32::from(u16::MAX)) as u16).to_le_bytes());
    item.extend_from_slice(&(matte.height.min(u32::from(u16::MAX)) as u16).to_le_bytes());
    item.extend(matte.to_bytes());
}

/// The objects of an item, each its id and its matte, in order; none where it is not an item (an
/// empty item is one of no object).
fn objects_of(item: &[u8]) -> Option<Vec<(String, Matte)>> {
    let mut objects = Vec::new();
    let mut rest = item;
    while let Some((&length, after)) = rest.split_first() {
        let length = usize::from(length);
        let id = std::str::from_utf8(after.get(..length)?).ok()?.to_owned();
        let after = after.get(length..)?;
        let width = u16::from_le_bytes([*after.first()?, *after.get(1)?]);
        let height = u16::from_le_bytes([*after.get(2)?, *after.get(3)?]);
        let end = 4 + usize::from(width) * usize::from(height);
        let matte = Matte::of_bytes(u32::from(width), u32::from(height), after.get(4..end)?)?;
        objects.push((id, matte));
        rest = &after[end..];
    }
    Some(objects)
}

/// The geometry of the memory of the predictor `model`, of its `constants.json`.
///
/// # Errors
/// The file is not installed, not to be trusted or not as the loop takes it (`model`).
fn geometry_of(ai: &Runtime, model: &str) -> Result<Geometry, JobFailure> {
    let constants = ai
        .data_file(model, CONSTANTS)
        .map_err(|error| inferred(model, &error))?;
    Geometry::read(&constants).map_err(|error| inferred(model, &error))
}

/// `work` given the four graphs of the predictor `model`, each run by `ai` with `cancel`.
fn with_graphs<T>(
    ai: &Runtime,
    model: &'static str,
    cancel: &Cancel,
    work: impl FnOnce(Graphs<'_>) -> T,
) -> T {
    let vision = |inputs: Vec<Input>| ai.run(model, VISION, inputs, cancel);
    let attention = |inputs: Vec<Input>| ai.run(model, ATTENTION, inputs, cancel);
    let decoder = |inputs: Vec<Input>| ai.run(model, DECODER, inputs, cancel);
    let memory = |inputs: Vec<Input>| ai.run(model, MEMORY, inputs, cancel);
    work(Graphs {
        vision: &vision,
        attention: &attention,
        decoder: &decoder,
        memory: &memory,
    })
}

/// Track the objects of a node's Magic Mask (§14.1): its tracks primed with the frames of its
/// clicks, then from `frame` the way `direction` says over the frames that the clip shows, each
/// frame of all objects kept in the series `mask` as it is made, the frames held already passed
/// over.
///
/// # Errors
/// Fields that it does not take (`job_fields`); a node that is not there (`missing`), or that is
/// not of a clip's grade or composition, holds no Magic Mask or one of no object (`params`); the
/// model not installed or failing (`model`); the job cancelled (`cancelled`), or, of the engine's
/// own, giving way (`yielded`); the media or the series that cannot be read or kept (`failed`).
pub fn run_magic_mask(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked = MaskAsked::deserialize(params).map_err(|error| {
        JobFailure::new(
            "job_fields",
            format!(r#"{MASK_KIND} takes {{"target", "direction", "frame"}}: {error}"#),
        )
    })?;
    let place = place_of(&asked.target)?;
    let parts = Arc::clone(&context.parts);
    let project = parts.state.blocking_lock().snapshot();
    let found = masked(&project, &place)?;
    if found.mask.objects.is_empty() {
        return Err(JobFailure::new(
            "params",
            format!(
                "the Magic Mask of node {} has no object to track",
                place.node
            ),
        ));
    }
    let id = mask_series(&parts.ai, &project, found.media, found.mask);
    let series =
        Series::open(&parts.stores, &id, CHUNK, ENCODING).map_err(|error| kept_failure(&error))?;
    let shown = shown_frames(&project, found.timeline, found.clip, found.media);
    let ways = ways_of(&shown, asked.frame, asked.direction);
    let covered = covered_by(&ways);
    let held = series.done();
    if plan(&ways, &held, 0).is_empty() {
        return Ok(outcome(&covered, &held));
    }
    let model = model_of(found.mask.quality);
    if !parts.ai.ready(model) {
        return Err(model_failure(model));
    }
    let geometry = geometry_of(&parts.ai, model)?;
    let passes = plan(&ways, &held, geometry.memories.saturating_sub(1).max(1));
    let clicks = clicked(found.mask);
    let ids: Vec<&str> = found.mask.objects.iter().map(|o| o.id.as_str()).collect();
    let tracks = Tracks {
        clicked: &clicks,
        start: asked.frame,
        alone: asked.direction == Direction::Frame,
        passes: &passes,
    };
    let tracked = Tracked {
        model,
        ids: &ids,
        better: found.mask.quality == MaskQuality::Better,
    };
    let mut frames = Frames::open(&project, found.media, frames_want()).map_err(failed)?;
    let cancel = context.cancel.clone();
    let made = with_graphs(&parts.ai, model, &cancel, |graphs| {
        let mut predictor = Predicted {
            graphs,
            geometry,
            tracks: ids.iter().map(|id| video_seg::Track::new(id)).collect(),
        };
        let mut io = JobIo {
            context,
            frames: &mut frames,
            series: &series,
            held,
            teller: Teller::new(),
            stage: TRACKING,
        };
        track(&mut predictor, &tracks, &tracked, &mut io)
    });
    series.flush().map_err(|error| kept_failure(&error))?;
    made?;
    Ok(outcome(&covered, &series.done()))
}

// ---------------------------------------------------------------------------------------------
// The job `parts`
// ---------------------------------------------------------------------------------------------

/// The fields of a job `parts`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartsAsked {
    /// `parts`: whoever routed the job here read it.
    #[serde(rename = "kind", default)]
    _kind: Option<String>,
    target: Value,
    /// Source frames, first and last: the clip's own where none.
    #[serde(default)]
    frames: Option<[i64; 2]>,
}

/// The runs of the models of the parts of people: in the engine closures over `Runtime::run`, in
/// the tests fakes.
#[derive(Clone, Copy)]
struct PartRuns<'r> {
    selfie: Run<'r>,
    detector: Run<'r>,
    landmarks: Run<'r>,
    mesh: Run<'r>,
}

/// `work` given the runs of the models of the parts, each run by `ai` with `cancel`.
fn with_part_runs<T>(ai: &Runtime, cancel: &Cancel, work: impl FnOnce(&PartRuns<'_>) -> T) -> T {
    let selfie = |inputs: Vec<Input>| ai.run(SELFIE, SELFIE_FILE, inputs, cancel);
    let detector = |inputs: Vec<Input>| ai.run(POSE, POSE_DETECTOR, inputs, cancel);
    let landmarks = |inputs: Vec<Input>| ai.run(POSE, POSE_LANDMARKS, inputs, cancel);
    let mesh = |inputs: Vec<Input>| ai.run(MESH, MESH_FILE, inputs, cancel);
    work(&PartRuns {
        selfie: &selfie,
        detector: &detector,
        landmarks: &landmarks,
        mesh: &mesh,
    })
}

/// Whether the models of the parts are installed.
fn parts_ready(ai: &Runtime) -> bool {
    PART_MODELS.iter().all(|model| ai.ready(model))
}

/// Find the parts of the people of the frames of a node's clip, or of `frames` (§14.2), each
/// kept in the series `parts` as it is made, the frames held already passed over.
///
/// # Errors
/// Fields that it does not take (`job_fields`); a node that is not there (`missing`), or that is
/// not of a clip's grade or composition or holds no Magic Mask (`params`); a model not installed
/// or failing (`model`); the job cancelled (`cancelled`), or, of the engine's own, giving way
/// (`yielded`); the media or the series that cannot be read or kept (`failed`).
pub fn run_parts(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked = PartsAsked::deserialize(params).map_err(|error| {
        JobFailure::new(
            "job_fields",
            format!(r#"{PARTS_KIND} takes {{"target", "frames"?: [first, last]}}: {error}"#),
        )
    })?;
    let place = place_of(&asked.target)?;
    let parts = Arc::clone(&context.parts);
    let project = parts.state.blocking_lock().snapshot();
    let found = masked(&project, &place)?;
    let wanted = match asked.frames {
        Some(frames) => media_frames(found.media, frames),
        None => shown_frames(&project, found.timeline, found.clip, found.media),
    };
    let id = parts_series(&parts.ai, &project, found.media);
    let series =
        Series::open(&parts.stores, &id, CHUNK, ENCODING).map_err(|error| kept_failure(&error))?;
    let held = series.done();
    let missing = gaps_of(&wanted, &held);
    if missing.is_empty() {
        return Ok(outcome(&wanted, &held));
    }
    if let Some(absent) = PART_MODELS.iter().find(|model| !parts.ai.ready(model)) {
        return Err(model_failure(absent));
    }
    let mut frames = Frames::open(&project, found.media, frames_want()).map_err(failed)?;
    let cancel = context.cancel.clone();
    let made = with_part_runs(&parts.ai, &cancel, |runs| {
        let mut io = JobIo {
            context,
            frames: &mut frames,
            series: &series,
            held,
            teller: Teller::new(),
            stage: RUNNING,
        };
        analyse(&missing, runs, &mut io)
    });
    series.flush().map_err(|error| kept_failure(&error))?;
    made?;
    Ok(outcome(&wanted, &series.done()))
}

/// The parts of each frame of `missing` (runs of source frames) made by `runs` and kept through
/// `io`; an empty item of a frame whose picture cannot be read.
///
/// # Errors
/// What a run gives (`model`, `cancelled`); the job cancelled or giving way; an item that cannot
/// be kept.
fn analyse(
    missing: &[[i64; 2]],
    runs: &PartRuns<'_>,
    io: &mut dyn Tracking,
) -> Result<(), JobFailure> {
    let count: usize = missing
        .iter()
        .map(|&[first, last]| usize::try_from(last - first + 1).unwrap_or(0))
        .sum();
    let mut done = 0;
    for frame in missing.iter().flat_map(|&[first, last]| first..=last) {
        if let Some(stop) = io.stop() {
            return Err(stop);
        }
        let item = match io.picture(frame) {
            Some(picture) => {
                parts_item(&picture, runs).map_err(|error| inferred(SELFIE, &error))?
            }
            None => Vec::new(),
        };
        io.keep(frame, &item)?;
        done += 1;
        io.told(done, count);
    }
    Ok(())
}

/// The item of the parts of `picture` (§14.2): Selfie Multiclass's classes, and of each person
/// that the pose finds (the surest first, at most [`MOST_PEOPLE`]) its body and, where its eyes
/// and nose are seen, the mesh of its face.
///
/// # Errors
/// What a run gives.
fn parts_item(picture: &Plane<[f32; 3]>, runs: &PartRuns<'_>) -> Result<Vec<u8>, InferError> {
    let classes = selfie::scores(picture, runs.selfie)?;
    let found = pose::people(picture, runs.detector, runs.landmarks)?;
    let (width, height) = (picture.width.max(1) as f32, picture.height.max(1) as f32);
    let mut people = Vec::new();
    for person in found.iter().take(MOST_PEOPLE) {
        let body: Vec<[f32; 3]> = person
            .keypoints
            .iter()
            .take(mask::BODY_POINTS)
            .map(|point| [point[0] / width, point[1] / height, point[2]])
            .collect();
        let face = match face_box(&person.keypoints) {
            Some(face) => face_mesh::landmarks(picture, &face, runs.mesh)?,
            None => None,
        };
        let face = face.map(|mesh| {
            mesh.points
                .iter()
                .map(|point| [point[0] / width, point[1] / height])
                .collect()
        });
        people.push(mask::Person { body, face });
    }
    let classes: Vec<Matte> = classes
        .into_iter()
        .map(|plane| Matte {
            width: plane.width,
            height: plane.height,
            data: plane.data,
        })
        .collect();
    Ok(parts_bytes(&mask::Parts { classes, people }))
}

/// The midpoint of `a` and `b`.
fn midpoint(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [f32::midpoint(a[0], b[0]), f32::midpoint(a[1], b[1])]
}

/// The box of the face of a person of the pose (its points in pixels), as the face mesh takes a
/// face of `BlazeFace`: a square about the middle of its eyes and mouth, as wide as its ears are
/// apart (at least [`FACE_OF_EYES`] times its eyes), its points the eye on the viewer's left,
/// the other, the nose, the mouth, and the ears (the eyes where they are not seen). None where
/// its eyes or nose are not seen.
fn face_box(keypoints: &[[f32; 4]]) -> Option<FaceBox> {
    let seen = |index: usize| {
        keypoints
            .get(index)
            .filter(|point| point[2] >= mask::LEAST_VISIBLE)
            .map(|point| [point[0], point[1]])
    };
    let (a, b) = (seen(EYES[0])?, seen(EYES[1])?);
    let nose = seen(NOSE)?;
    let apart = (a[0] - b[0]).hypot(a[1] - b[1]);
    if apart < 1.0 {
        return None;
    }
    let (left, right) = if a[0] <= b[0] { (a, b) } else { (b, a) };
    let mouth = match (seen(MOUTH[0]), seen(MOUTH[1])) {
        (Some(one), Some(other)) => midpoint(one, other),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => [nose[0], nose[1] + MOUTH_BELOW_NOSE * apart],
    };
    let ears = (seen(EARS[0]), seen(EARS[1]));
    let wide = match ears {
        (Some(one), Some(other)) => (one[0] - other[0]).hypot(one[1] - other[1]),
        _ => 0.0,
    }
    .max(FACE_OF_EYES * apart);
    let (left_ear, right_ear) = match ears {
        (Some(one), Some(other)) if one[0] <= other[0] => (one, other),
        (Some(one), Some(other)) => (other, one),
        _ => (left, right),
    };
    let centre = midpoint(midpoint(a, b), mouth);
    Some(Detection {
        rect: [centre[0] - wide / 2.0, centre[1] - wide / 2.0, wide, wide],
        score: 1.0,
        points: [left, right, nose, mouth, left_ear, right_ear],
    })
}

/// The side of the classes of Selfie Multiclass that the series keeps.
const CLASS_SIDE: u32 = selfie::SIZE;

/// The bytes of the item of `parts` (see the module).
fn parts_bytes(parts: &mask::Parts) -> Vec<u8> {
    let mut item = Vec::new();
    for class in 0..mask::CLASSES {
        let plane = parts.classes.get(class).map_or_else(
            || Matte::new(CLASS_SIDE, CLASS_SIDE, 0.0),
            |plane| mask::resized(plane, CLASS_SIDE, CLASS_SIDE),
        );
        item.extend(plane.to_bytes());
    }
    let people = &parts.people[..parts.people.len().min(MOST_PEOPLE)];
    item.push(people.len() as u8);
    for person in people {
        for at in 0..mask::BODY_POINTS {
            let point = person.body.get(at).copied().unwrap_or([0.0; 3]);
            for value in point {
                item.extend_from_slice(&value.to_le_bytes());
            }
        }
        match &person.face {
            Some(face) if face.len() == mask::MESH_POINTS => {
                item.push(1);
                for value in face.iter().flatten() {
                    item.extend_from_slice(&value.to_le_bytes());
                }
            }
            _ => item.push(0),
        }
    }
    item
}

/// The parts of the bytes of an item; none where it is empty or not such an item.
fn parts_of_bytes(item: &[u8]) -> Option<mask::Parts> {
    let side = CLASS_SIDE as usize * CLASS_SIDE as usize;
    let mut classes = Vec::with_capacity(mask::CLASSES);
    for class in 0..mask::CLASSES {
        let bytes = item.get(class * side..(class + 1) * side)?;
        classes.push(Matte::of_bytes(CLASS_SIDE, CLASS_SIDE, bytes)?);
    }
    let mut rest = item.get(mask::CLASSES * side..)?;
    let (&count, after) = rest.split_first()?;
    rest = after;
    let mut people = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let (body, after) = floats(rest, mask::BODY_POINTS * 3)?;
        let (&has_face, after) = after.split_first()?;
        rest = after;
        let face = if has_face == 1 {
            let (points, after) = floats(rest, mask::MESH_POINTS * 2)?;
            rest = after;
            Some(points.as_chunks::<2>().0.to_vec())
        } else {
            None
        };
        people.push(mask::Person {
            body: body.as_chunks::<3>().0.to_vec(),
            face,
        });
    }
    Some(mask::Parts { classes, people })
}

/// `count` floats (`f32` LE) at the start of `bytes`, and what follows them.
fn floats(bytes: &[u8], count: usize) -> Option<(Vec<f32>, &[u8])> {
    let taken = bytes.get(..count * 4)?;
    let values = taken
        .as_chunks::<4>()
        .0
        .iter()
        .map(|four| f32::from_le_bytes(*four))
        .collect();
    Some((values, &bytes[count * 4..]))
}

// ---------------------------------------------------------------------------------------------
// The plane
// ---------------------------------------------------------------------------------------------

/// The size of the planes of `media`: its upright picture fitted within [`LONG_SIDE`] on its long
/// side (never larger than it is); none of media without a picture.
fn plane_size(media: &Media) -> Option<(u32, u32)> {
    let video = media.facts.video.as_ref()?;
    let upright = if video.rotation.rem_euclid(180) == 0 {
        (video.width, video.height)
    } else {
        (video.height, video.width)
    };
    Some(fitted(upright, LONG_SIDE))
}

/// `shown` fitted within `long_side` on its long side, never larger, at least a pixel each way.
fn fitted(shown: (u32, u32), long_side: u32) -> (u32, u32) {
    let (width, height) = shown;
    let long = width.max(height);
    if long <= long_side {
        return (width.max(1), height.max(1));
    }
    let scaled = |side: u32| {
        let made = (u64::from(side) * u64::from(long_side) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(made).unwrap_or(long_side).max(1)
    };
    (scaled(width), scaled(height))
}

/// What a frame that no tracking reached is: in a preview `Pending` (drawn without the
/// correction, provisional, and drawn again as the derived cache is written), in an export `Off`.
fn untracked<T>(wanted: Wanted) -> Found<T> {
    match wanted {
        Wanted::Preview => Found::Pending,
        Wanted::Export => Found::Off,
    }
}

/// What is done where the parts of a frame are not made (§14.2): without their models, nothing;
/// in a preview their job is asked as the engine's own; an export makes them there and then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lacking {
    Off,
    Ask,
    Make,
}

/// What is done where the parts of a frame are not made, of what is `wanted` and whether their
/// models are installed.
fn lacking(wanted: Wanted, ready: bool) -> Lacking {
    match (ready, wanted) {
        (false, _) => Lacking::Off,
        (true, Wanted::Preview) => Lacking::Ask,
        (true, Wanted::Export) => Lacking::Make,
    }
}

/// The plane of `mask`, the Magic Mask of the node that `ask` names, at the source frame that it
/// asks for (§14.1): the matte of its objects there, made of what their tracking kept, `R8`, of
/// the picture's aspect at a long side of [`LONG_SIDE`]. `Pending` at once while the hooks are
/// off; `Off` of a mask of no object; of a frame that no tracking reached, `Pending` in a preview
/// and `Off` in an export; of a frame whose parts are asked and not made, `Pending` in a preview
/// (their job asked as the engine's own) and made in an export.
#[must_use]
pub fn plane(hooks: &Hooks, ask: &PlaneAsk<'_>, mask: &MagicMask) -> Found<Arc<Bitmap>> {
    let Some(parts) = hooks.parts() else {
        return Found::Pending;
    };
    if mask.objects.is_empty() {
        return Found::Off;
    }
    let Some(size) = plane_size(ask.media) else {
        return Found::Off;
    };
    let id = mask_series(&parts.ai, ask.project, ask.media, mask);
    let Ok(series) = Series::open(&parts.stores, &id, CHUNK, ENCODING) else {
        return Found::Off;
    };
    if !series.has(ask.frame) {
        return untracked(ask.wanted);
    }
    let parted = match &mask.parts {
        None => None,
        Some(asked) => match parts_at(&parts, ask, asked, size) {
            Found::Ready(parted) => Some(parted),
            Found::Pending => return Found::Pending,
            Found::Off => return Found::Off,
        },
    };
    let temporal = mask.finesse.smoothing > 0.0 || mask.finesse.consistency > 0.0;
    let near: Vec<i64> = if temporal {
        NEAR.iter()
            .copied()
            .filter(|&offset| series.has(ask.frame.saturating_add(offset)))
            .collect()
    } else {
        Vec::new()
    };
    let parts_key = parted.as_ref().map(|(_, key)| key.as_str());
    let settings = plane_settings(mask, ask.frame, size, &near, parts_key);
    let plane_id = planes::plane_id(id.key, ask.frame, &settings);
    if let Some(kept) = planes::kept(plane_id) {
        return Found::Ready(kept);
    }
    let made = matte_at(
        &series,
        mask,
        Frame {
            at: ask.frame,
            size,
            near: &near,
        },
        parted.as_ref().map(|(parts, _)| parts),
    );
    let Some(matte) = made else {
        return Found::Off;
    };
    let plane = Arc::new(bitmap_of(plane_id, &matte));
    planes::keep(&plane);
    Found::Ready(plane)
}

/// The settings that make the plane of `mask` at `frame` of what its series holds: in the id of
/// the plane.
fn plane_settings(
    mask: &MagicMask,
    frame: i64,
    size: (u32, u32),
    near: &[i64],
    parts: Option<&str>,
) -> Value {
    let strokes: Vec<Value> = mask
        .objects
        .iter()
        .map(|object| {
            let at: Vec<_> = object
                .strokes
                .iter()
                .filter(|stroke| stroke.frame == frame)
                .collect();
            json!(at)
        })
        .collect();
    json!({
        "v": PLANE_VERSION,
        "size": [size.0, size.1],
        "refine": mask.refine,
        "finesse": mask.finesse,
        "strokes": strokes,
        "parts": mask.parts,
        "parts_series": parts,
        "near": near,
    })
}

/// The frame of a plane: its number, the plane's size, and the frames about it that the series
/// holds, which Smoothing and Consistency mix it with.
#[derive(Clone, Copy)]
struct Frame<'a> {
    at: i64,
    size: (u32, u32),
    near: &'a [i64],
}

/// The matte of `mask` at `frame` of `series` (see the module): its base, mixed with those of the
/// frames about it, times `parts` where they are asked, painted, finessed; none where the frame's
/// item cannot be read.
fn matte_at(
    series: &Series,
    mask: &MagicMask,
    frame: Frame<'_>,
    parts: Option<&Matte>,
) -> Option<Matte> {
    let current = base_at(series, frame.at, mask.refine, frame.size)?;
    let mixed = if frame.near.is_empty() {
        current
    } else {
        let around: Vec<(i64, Matte)> = frame
            .near
            .iter()
            .filter_map(|&offset| {
                base_at(
                    series,
                    frame.at.saturating_add(offset),
                    mask.refine,
                    frame.size,
                )
                .map(|matte| (offset, matte))
            })
            .collect();
        let around: Vec<(i64, &Matte)> = around
            .iter()
            .map(|(offset, matte)| (*offset, matte))
            .collect();
        mask::temporal(
            &current,
            &around,
            mask.finesse.smoothing,
            mask.finesse.consistency,
        )
    };
    let mut matte = match parts {
        Some(parts) => mask::times(&mixed, parts),
        None => mixed,
    };
    let strokes = mask
        .objects
        .iter()
        .flat_map(|object| &object.strokes)
        .filter(|stroke| stroke.frame == frame.at);
    for stroke in strokes {
        mask::paint(&mut matte, stroke);
    }
    Some(mask::finesse(&matte, &mask.finesse))
}

/// The base of the matte of item `frame` of `series`: its objects' union, refined by `refine`,
/// resized to `size`; kept in memory as a plane of its own (`R8`, by its id), so that it is made
/// once for the frame and the frames about it. None where the item is not held or is not one.
fn base_at(series: &Series, frame: i64, refine: f64, size: (u32, u32)) -> Option<Matte> {
    let settings = json!({
        "v": PLANE_VERSION,
        "stage": "base",
        "refine": refine,
        "size": [size.0, size.1],
    });
    let id = planes::plane_id(series.id().key, frame, &settings);
    if let Some(kept) = planes::kept(id) {
        return matte_of_bitmap(&kept);
    }
    let item = series.get(frame).ok().flatten()?;
    let mattes: Vec<Matte> = objects_of(&item)?
        .into_iter()
        .map(|(_, matte)| matte)
        .collect();
    let mut united = mask::union(&mattes).unwrap_or_else(|| Matte::new(size.0, size.1, 0.0));
    mask::refine(&mut united, refine);
    let made = Arc::new(bitmap_of(id, &mask::resized(&united, size.0, size.1)));
    planes::keep(&made);
    matte_of_bitmap(&made)
}

/// `matte` as a plane of `id`, `R8`.
fn bitmap_of(id: u64, matte: &Matte) -> Bitmap {
    Bitmap {
        id,
        width: matte.width,
        height: matte.height,
        format: PlaneFormat::R8,
        bytes: matte.to_bytes().into(),
    }
}

/// The matte of an `R8` plane; none of another format, or of one that is not whole.
fn matte_of_bitmap(bitmap: &Bitmap) -> Option<Matte> {
    if bitmap.format != PlaneFormat::R8 {
        return None;
    }
    Matte::of_bytes(bitmap.width, bitmap.height, &bitmap.bytes)
}

/// The matte of the parts `asked` of the people of the frame that `ask` asks for, of `size`, and
/// the key of their series (in the id of the plane): `Ready` where the series of parts holds the
/// frame (made there and then in an export where it does not), `Pending` in a preview where it
/// does not (the job asked as the engine's own), `Off` where it cannot be had.
fn parts_at(
    parts: &VideoParts,
    ask: &PlaneAsk<'_>,
    asked: &[PersonPart],
    size: (u32, u32),
) -> Found<(Matte, String)> {
    let id = parts_series(&parts.ai, ask.project, ask.media);
    let Ok(series) = Series::open(&parts.stores, &id, CHUNK, ENCODING) else {
        return Found::Off;
    };
    if !series.has(ask.frame) {
        match lacking(ask.wanted, parts_ready(&parts.ai)) {
            Lacking::Off => return Found::Off,
            Lacking::Ask => {
                let _ = parts
                    .jobs
                    .ask_own(json!({"kind": PARTS_KIND, "target": target_of(ask)}));
                return Found::Pending;
            }
            Lacking::Make => {
                if made_now(parts, ask, &series).is_none() {
                    return Found::Off;
                }
            }
        }
    }
    let Some(item) = series.get(ask.frame).ok().flatten() else {
        return Found::Off;
    };
    let Some(found) = parts_of_bytes(&item) else {
        return Found::Off;
    };
    Found::Ready((
        mask::parts_matte(&found, asked, size.0, size.1),
        id.key.hex(),
    ))
}

thread_local! {
    /// The pictures of the media whose parts an export made last on this thread, by its id and
    /// digest: an export draws its frames one after another, so that its reader reads on.
    static READER: RefCell<Option<(String, Frames)>> = const { RefCell::new(None) };
}

/// The picture of `frame` of `media` of `project`, as the jobs read it, by the reader of this
/// thread.
fn read_now(project: &Project, media: &Media, frame: i64) -> Option<Plane<[f32; 3]>> {
    let named = format!("{}:{}", media.id, media.identity.digest);
    READER.with(|cell| {
        let mut reader = cell.borrow_mut();
        let current = reader.as_ref().is_some_and(|(of, _)| *of == named);
        if !current {
            *reader = Frames::open(project, media, frames_want())
                .ok()
                .map(|frames| (named, frames));
        }
        reader
            .as_mut()
            .and_then(|(_, frames)| frames.picture(frame))
    })
}

/// Make the parts of the frame that `ask` asks for there and then (an export's), and keep them in
/// `series`; none where they could not be made or kept.
fn made_now(parts: &VideoParts, ask: &PlaneAsk<'_>, series: &Series) -> Option<()> {
    let item = match read_now(ask.project, ask.media, ask.frame) {
        Some(picture) => {
            let cancel = Cancel::new();
            with_part_runs(&parts.ai, &cancel, |runs| parts_item(&picture, runs)).ok()?
        }
        None => Vec::new(),
    };
    series.put(ask.frame, &item).ok()?;
    series.flush().ok()
}

#[cfg(test)]
#[path = "magic_mask_tests.rs"]
mod tests;
