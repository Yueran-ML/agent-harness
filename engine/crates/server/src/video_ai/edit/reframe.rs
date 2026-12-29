//! Smart Reframe and Multicam `SmartSwitch` (video spec §13.6, §13.7; requirements V2.6 and
//! V2.7): the job `reframe`, which keys the place of clips on what they show, so that a picture
//! of another shape than the timeline's fills it and keeps its subject in view, and the job
//! `smart_switch`, which cuts a clip of a multicam clip to the angle of whoever speaks. Neither
//! makes a series of its own ([`series_ids`] answers none): `reframe` reads the shots of each
//! clip's media from the media's `scene` series ([`scenes::series_of`], which makes what is
//! missing), and `smart_switch` the speech of each angle's media from its `vad` series
//! ([`vad_of`], likewise). What they find is the one step that they commit, which can be undone
//! and changed by hand, as the research's design has it (§3.7, §3.8).
//!
//! # Smart Reframe
//!
//! `reframe {timeline, clips, object}` (Reference Manual 20, pp. 599, 635–636, 811–812), of
//! clips of media with a moving picture on tracks of picture. Of each clip:
//!
//! 1. The window: the largest of the timeline's shape that fits in the clip's upright picture,
//!    and the scale that makes it fill the timeline, as the compositor fits a picture to the
//!    timeline and then makes it larger about its middle (`compose/src/geometry.rs`,
//!    [`reframe::Window`]). A clip whose picture has the timeline's shape is left as it is.
//! 2. Its shots: the frames of its media that it shows, cut where the `scene` series of the
//!    media says that a shot begins ([`reframe::shots`]), by `TransNetV2` where it is installed,
//!    else by the classic method.
//! 3. Each shot looked at [`reframe::PER_SECOND`] times a second, in pictures of [`LONG_SIDE`]
//!    pixels on their long side, colour managed. Auto: the things found there (objects by
//!    D-FINE-N, else people by the pose, else the salient part of the picture by
//!    `BiRefNet_lite`; and faces by `BlazeFace` where it is installed), made tracks, and the
//!    track of most weight the shot's subject ([`reframe::subject`]). Reference Point (a box drawn
//!    at a source frame): that box followed from its frame to both ends of the clip, by
//!    `VitTrack`, else by the predictor of `EdgeTAM` given the box by its corners, else by
//!    the point tracker of `clavilux-track` on the box's corners ([`Follower`]).
//! 4. Each shot's path, still, a pan or a follow, held within the picture ([`reframe::path`]),
//!    made keys ([`reframe::keys`]): `transform.scale` the fill, once; `transform.x` and
//!    `transform.y` at the samples that each path needs, in the widths and heights of the
//!    timeline that `catalog.rs` counts them in, the last of each shot held to the cut. They are
//!    set by `set_clip_keys`, every clip's in one step.
//!
//! # `SmartSwitch`
//!
//! `smart_switch {timeline, clip, settings}` (pp. 900–902), of a clip of a multicam clip (its
//! picture, or the clip of picture linked to it): each 100 ms of it, what each angle with a
//! track of picture hears (the speech of its `vad` series times its level, measured here from
//! its sound) and, unless the analysis is fast, what it shows (the faces that `BlazeFace` finds
//! and the lips of the largest by the face mesh), and the speakers of the transcripts of the
//! angles' media where they name them; the angle of each block chosen by the dynamic programme
//! of [`switch::plan`]; and the cut worked out on the project as the job read it ([`worked_out`],
//! D27): `switch_angle` of the clip to the first piece's angle, then `cut_angle` at each change,
//! each naming the clip that the edits before it made there, which the commit makes again with
//! the same ids, as its check holds the project to the one read. One step.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::similar_names,
    reason = "frames, blocks and samples are counted in floats and back, the boxes of shares \
              made the floats that the models take, and a start and its starts, a frame and \
              its frames, are named alike"
)]

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;

use clavilux_ai::vision::reframe::{self, Class, Found, Planned, Sample, Window};
use clavilux_ai::vision::switch::{self, Heard, Measured, Seen, Segment, Settings};
use clavilux_infer::models::region::video_seg::{self, Geometry, Graphs};
use clavilux_infer::models::region::{dfine, vittrack};
use clavilux_infer::models::{birefnet, blazeface, face_mesh, pose, FaceBox, Mesh, Run};
use clavilux_infer::{Cancel, Device, InferError, Input, Output, Runtime};
use clavilux_model::edit::{expand, EditError};
use clavilux_model::keyframes::KeyClock;
use clavilux_model::transcript::{Transcript, Word};
use clavilux_model::{
    Clip, Edit, Footage, Id, Interp, Key, Media, Multicam, Op, Param, Project, Rate, Source, Speed,
    Timeline, Track, TrackKind, Transform, Which,
};
use clavilux_pixels::Plane;
use clavilux_track::{Luma, PointOptions, PointTracker};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::edit::scenes::{self, Method};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{Frames, FramesWant, Sound};
use crate::video_ai::speech::transcribe::vad_of;
use crate::video_ai::store::{analyses, Series, SeriesId, StoreError};
use crate::video_ai::VideoParts;

// ---------------------------------------------------------------------------------------------
// The models, the stages and the sizes
// ---------------------------------------------------------------------------------------------

/// A file of a model that runs (spec §8.2): the model's id and the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Model {
    id: &'static str,
    file: &'static str,
}

/// D-FINE-N of COCO: the objects of Auto.
const OBJECTS: Model = Model {
    id: "dfine_n",
    file: "dfine_n_coco.onnx",
};

/// `BlazeFace` of full range: the faces of Auto and of `SmartSwitch`.
const FACES: Model = Model {
    id: "blazeface_full",
    file: "blaze_face_full_range.onnx",
};

/// The face mesh: the lips of `SmartSwitch`.
const MESH: Model = Model {
    id: "face_mesh",
    file: "face_landmarks_detector.onnx",
};

/// The detector and the landmarks of the pose: the people of Auto without D-FINE-N.
const POSE_DETECTOR: Model = Model {
    id: "pose_full",
    file: "pose_detector.onnx",
};
const POSE_LANDMARKS: Model = Model {
    id: "pose_full",
    file: "pose_landmarks_detector.onnx",
};

/// `BiRefNet_lite`: the salient part of the picture, of Auto without either.
const SALIENCY: Model = Model {
    id: "birefnet_lite",
    file: "birefnet_lite.onnx",
};

/// `VitTrack`: the box of Reference Point followed from frame to frame.
const BOX_TRACKER: Model = Model {
    id: "vittrack",
    file: "object_tracking_vittrack_2023sep.onnx",
};

/// The predictor of `EdgeTAM`, which follows the box of Reference Point without `VitTrack`: its
/// id, its four graphs in the order of [`Graphs`] (vision, attention, decoder, memory), and the
/// file of the geometry of its memory.
const PREDICTOR: &str = "edgetam_video";
const PREDICTOR_GRAPHS: [&str; 4] = [
    "vision_encoder.onnx",
    "memory_attention.onnx",
    "mask_decoder.onnx",
    "memory_encoder.onnx",
];
const PREDICTOR_CONSTANTS: &str = "constants.json";

/// The kind of the job of Smart Reframe, whose lane is that of D-FINE-N.
const REFRAME: &str = "reframe";

/// The stages that the progress of these jobs tells, beside those that the series they read
/// tell as they are made (`edit::scenes`, `speech::transcribe`).
const RUNNING: &str = "running_model";
const TRACKING: &str = "tracking";
const HEARING: &str = "reading_sound";

/// The long side of the pictures that the models are given, at most (§13.6).
const LONG_SIDE: u32 = 640;

/// The frames that are read at once where the box of Reference Point is followed backward:
/// read forward, then followed from the last, so that a reader that reads on reads each once.
const BACKWARD_RUN: usize = 16;

/// The rate that the sound of the angles of `SmartSwitch` is heard at, one channel (as the `vad`
/// series is made of it).
const HEARD_RATE: u32 = 16_000;

/// The microseconds of a block of `SmartSwitch` ([`switch::BLOCK_S`]).
const BLOCK_US: i64 = 100_000;

/// The microseconds of an item of the `vad` series: 512 samples at 16 kHz (spec §6.3).
const VAD_US: i64 = 32_000;

/// The blocks of an angle whose sound is read at once: a minute.
const READ_BLOCKS: usize = 600;

/// Every how many blocks an angle is looked at: five times a second (the research's 4 to 6).
const LOOK_EVERY: usize = 2;

/// The points of the face mesh between the lips: the middle of the inner edge of the upper lip
/// and of the lower's (`MediaPipe`'s 13 and 14).
const LIPS: [usize; 2] = [13, 14];

// ---------------------------------------------------------------------------------------------
// What both jobs share
// ---------------------------------------------------------------------------------------------

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of an engine's own job that gives way (spec §7.3; neither job of this module is
/// one, but the context is asked as every kind asks it).
fn yielded() -> JobFailure {
    JobFailure::new("yielded", "the job gives way, and goes on later")
}

/// The failure of a job that names what the project has not.
fn gone(what: &str, id: &str) -> JobFailure {
    JobFailure::new("stale", format!("there is no {what} {id} in the project"))
}

/// The failure of a job of a clip that it cannot work on.
fn unusable(message: String) -> JobFailure {
    JobFailure::new("no_media", message)
}

/// The failure of a job of fields that it does not take.
fn refused_fields(message: String) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// A failure of no reason of its own.
fn failed(message: impl Into<String>) -> JobFailure {
    JobFailure::new("failed", message)
}

/// The failure of a job whose series could not be read or written.
fn stored(error: &StoreError) -> JobFailure {
    let reason = if matches!(error, StoreError::Full) {
        "disk_space"
    } else {
        "failed"
    };
    JobFailure::new(reason, error.to_string())
}

/// The failure of a job whose model could not run: `cancelled`, or `model`.
fn inferred(model: &str, error: &InferError) -> JobFailure {
    JobFailure {
        reason: error.reason(),
        message: format!("{model}: {error}"),
        result: Some(json!({"model":model})),
    }
}

/// The failure of a job that needs `model`, or one of `or`, none of which is installed: the page
/// offers to download it (spec §7.1).
fn missing_model(model: &str, or: &[&str]) -> JobFailure {
    let mut result = json!({ "model": model });
    if !or.is_empty() {
        result["or"] = json!(or);
    }
    JobFailure {
        reason: "model",
        message: format!("the model {model} is not installed"),
        result: Some(result),
    }
}

/// The fields of the job `params`, its `kind` left out, as `T`.
///
/// # Errors
/// They are not an object, or not the fields of `T` (`job_fields`).
fn fields_of<T: DeserializeOwned>(params: &Value) -> Result<T, JobFailure> {
    let mut fields = params
        .as_object()
        .cloned()
        .ok_or_else(|| refused_fields("a job is an object of its fields".to_owned()))?;
    fields.remove("kind");
    serde_json::from_value(Value::Object(fields)).map_err(|error| refused_fields(error.to_string()))
}

/// `value` as the wire writes it.
///
/// # Errors
/// It cannot be written (`failed`).
fn value_of<T: Serialize>(value: &T) -> Result<Value, JobFailure> {
    serde_json::to_value(value)
        .map_err(|error| failed(format!("a change could not be written: {error}")))
}

/// The timeline `id` of `project`.
fn timeline_in<'p>(project: &'p Project, id: &str) -> Option<&'p Timeline> {
    project
        .timelines
        .iter()
        .find(|timeline| timeline.id == id)
        .map(|timeline| &**timeline)
}

/// The media `id` of `project`.
fn media_in<'p>(project: &'p Project, id: &str) -> Option<&'p Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// The clip `id` of `timeline`, and the track that it is on.
fn clip_in<'t>(timeline: &'t Timeline, id: &str) -> Option<(&'t Track, &'t Clip)> {
    timeline.tracks.iter().find_map(|track| {
        track
            .clips
            .iter()
            .find(|clip| clip.id == id)
            .map(|clip| (&**track, &**clip))
    })
}

/// Whether the model `id` is installed: its files there and checked.
fn installed(ai: &Runtime, id: &str) -> bool {
    ai.status(id)
        .is_some_and(|status| status.state.is_present())
}

/// The run of `model`'s file on the runtime `ai`, cancelled by `cancel`.
fn run_of<'a>(
    ai: &'a Runtime,
    model: Model,
    cancel: &'a Cancel,
) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + 'a {
    move |inputs| ai.run(model.id, model.file, inputs, cancel)
}

/// The share of `total` that `done` is, 0 to 1.
fn share(done: usize, total: usize) -> f64 {
    if total == 0 {
        1.0
    } else {
        done as f64 / total as f64
    }
}

/// The frames a second of `rate`.
fn per_second(rate: Rate) -> f64 {
    f64::from(rate.num) / f64::from(rate.den.max(1))
}

/// The pictures of media by their source frames, upright, display sRGB 0..1: none past the end
/// or where one cannot be read.
type Pictures<'p> = &'p mut dyn FnMut(i64) -> Option<Plane<[f32; 3]>>;

/// What the frames of media are read as for the models of this module: at most [`LONG_SIDE`] on
/// their long side, from the proxy where there is one (its frames are the original's), colour
/// managed.
fn wanted_frames() -> FramesWant {
    FramesWant {
        long_side: LONG_SIDE,
        original: false,
        managed: true,
    }
}

/// What the work of a job asks of it and tells it.
trait Watch {
    /// Whether the work is to stop now: why, where it is to.
    ///
    /// # Errors
    /// The job was cancelled, or gives way.
    fn check(&self) -> Result<(), JobFailure>;

    /// Tell that `share` of `stage` is done, 0 to 1.
    fn tell(&mut self, stage: &'static str, share: f64);
}

/// A job as the work of this module sees it.
struct Job<'c, 'a> {
    context: &'c mut VideoJobContext<'a>,
}

impl Watch for Job<'_, '_> {
    fn check(&self) -> Result<(), JobFailure> {
        if self.context.cancelled() {
            Err(cancelled())
        } else if self.context.should_yield() {
            Err(yielded())
        } else {
            Ok(())
        }
    }

    fn tell(&mut self, stage: &'static str, share: f64) {
        (self.context.progress)(Progress {
            stage,
            share: share.clamp(0.0, 1.0),
            done: None,
            eta: None,
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Smart Reframe: what is asked
// ---------------------------------------------------------------------------------------------

/// The fields of a job `reframe`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReframeFields {
    /// The timeline.
    timeline: Id,
    /// The clips, each of media with a moving picture on a track of picture.
    clips: Vec<Id>,
    /// What they are reframed on: `{"auto": {}}` or `{"box": [x, y, w, h], "frame": n}`.
    object: Value,
}

/// What the clips are reframed on (Object of Interest, p. 811).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Object {
    /// Auto: what each shot is about, as the detectors find it.
    Auto,
    /// Reference Point: the thing in `rect` (x, y, width, height in shares of the upright
    /// picture) at source frame `frame`, followed.
    Reference { rect: [f64; 4], frame: i64 },
}

/// A Reference Point as a job writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drawn {
    #[serde(rename = "box")]
    rect: [f64; 4],
    frame: i64,
}

/// How the object of a job `reframe` is written, as an error says it.
const OBJECT_TAKES: &str = r#"{"auto": {}} or {"box": [x, y, width, height], "frame": n}"#;

/// The object of a job `reframe`, its box cut to the picture.
///
/// # Errors
/// It is of neither shape, or its box holds nothing of the picture (`job_fields`).
fn object_of(value: &Value) -> Result<Object, JobFailure> {
    if let Some(auto) = value.get("auto") {
        let alone = value.as_object().is_some_and(|fields| fields.len() == 1);
        let empty = auto.as_object().is_some_and(serde_json::Map::is_empty);
        return if alone && empty {
            Ok(Object::Auto)
        } else {
            Err(refused_fields(format!("object is {OBJECT_TAKES}")))
        };
    }
    let drawn: Drawn = serde_json::from_value(value.clone())
        .map_err(|error| refused_fields(format!("object is {OBJECT_TAKES}: {error}")))?;
    let rect = held_rect(drawn.rect).ok_or_else(|| {
        refused_fields(format!(
            "the box {:?} holds nothing of the picture",
            drawn.rect
        ))
    })?;
    Ok(Object::Reference {
        rect,
        frame: drawn.frame,
    })
}

/// A box (x, y, width, height in shares) cut to the picture; none where it is not of numbers or
/// holds nothing of it.
fn held_rect(rect: [f64; 4]) -> Option<[f64; 4]> {
    if !rect.iter().all(|value| value.is_finite()) {
        return None;
    }
    let left = rect[0].max(0.0);
    let top = rect[1].max(0.0);
    let right = (rect[0] + rect[2]).min(1.0);
    let bottom = (rect[1] + rect[3]).min(1.0);
    (left < right && top < bottom).then_some([left, top, right - left, bottom - top])
}

/// A clip that Smart Reframe keys, as the job read it.
struct Target<'p> {
    clip: &'p Clip,
    media: &'p Media,
    /// The window of its picture on the timeline.
    window: Window,
    /// The first and the last source frame of its media that it shows.
    shown: [i64; 2],
    /// The frames a second of its media's picture.
    rate: f64,
}

/// The clips `ids` of `timeline` of `project` that Smart Reframe keys, each once, in the order
/// asked; those whose picture has the timeline's shape are left out, as nothing would move.
///
/// # Errors
/// A clip is not there (`stale`), or is not of media with a moving picture on a track of picture
/// (`no_media`).
fn targets<'p>(
    project: &'p Project,
    timeline: &'p Timeline,
    ids: &[Id],
) -> Result<Vec<Target<'p>>, JobFailure> {
    let canvas = (f64::from(timeline.width), f64::from(timeline.height));
    let mut targets: Vec<Target<'p>> = Vec::new();
    for id in ids {
        if targets.iter().any(|target| target.clip.id == *id) {
            continue;
        }
        let (track, clip) = clip_in(timeline, id).ok_or_else(|| gone("clip", id))?;
        if track.locked {
            return Err(JobFailure::new(
                "locked",
                format!("clip {id} is on locked track {}", track.id),
            ));
        }
        if track.kind != TrackKind::Video {
            return Err(unusable(format!(
                "clip {id} is not on a track of picture, whose place Smart Reframe keys"
            )));
        }
        let Source::Media { media, .. } = &clip.source else {
            return Err(unusable(format!(
                "clip {id} is not of media, whose picture Smart Reframe follows"
            )));
        };
        let media = media_in(project, media).ok_or_else(|| gone("media", media))?;
        let picture = Footage::of_media(media)
            .picture
            .filter(|picture| !picture.still)
            .ok_or_else(|| unusable(format!("clip {id} has no moving picture")))?;
        let (first, last) = KeyClock::of(clip, project, timeline.rate)
            .shown()
            .ok_or_else(|| unusable(format!("clip {id} shows no frame of its media")))?;
        let shown = (f64::from(picture.size.0), f64::from(picture.size.1));
        let window = Window::of(canvas, shown)
            .ok_or_else(|| unusable(format!("clip {id} or its timeline has no pixels")))?;
        if window.is_whole() {
            continue;
        }
        targets.push(Target {
            clip,
            media,
            window,
            shown: [first, last],
            rate: per_second(picture.rate),
        });
    }
    Ok(targets)
}

// ---------------------------------------------------------------------------------------------
// Smart Reframe: what runs
// ---------------------------------------------------------------------------------------------

/// The runs of the models' files that Smart Reframe may use: in the engine closures over
/// `Runtime::run` with the job's cancel, in the tests fakes.
#[derive(Clone, Copy)]
struct Runs<'r> {
    objects: Run<'r>,
    faces: Run<'r>,
    pose_detector: Run<'r>,
    pose_landmarks: Run<'r>,
    salient: Run<'r>,
    boxes: Run<'r>,
    predictor: Graphs<'r>,
}

/// What finds the things of a picture of Auto (§13.6).
#[derive(Clone, Copy)]
enum Things<'r> {
    /// D-FINE-N: people, and every other class of COCO.
    Objects(Run<'r>),
    /// Without D-FINE-N: the people that the pose finds.
    People {
        detector: Run<'r>,
        landmarks: Run<'r>,
    },
    /// Without either: the salient part of the picture that `BiRefNet_lite` finds.
    Salient(Run<'r>),
}

/// The detectors of Auto: what finds the things of a picture, and `BlazeFace` for its faces
/// where it is installed.
#[derive(Clone, Copy)]
struct Detectors<'r> {
    things: Things<'r>,
    faces: Option<Run<'r>>,
}

/// The detectors of Auto of the models that `installed` says are installed: D-FINE-N, else the
/// pose, else `BiRefNet_lite`; `BlazeFace` beside them where it is.
///
/// # Errors
/// None of the three is installed (`model`, with the other two as `or`).
fn detectors_of<'r>(
    installed: &dyn Fn(&str) -> bool,
    runs: Runs<'r>,
) -> Result<Detectors<'r>, JobFailure> {
    let things = if installed(OBJECTS.id) {
        Things::Objects(runs.objects)
    } else if installed(POSE_DETECTOR.id) {
        Things::People {
            detector: runs.pose_detector,
            landmarks: runs.pose_landmarks,
        }
    } else if installed(SALIENCY.id) {
        Things::Salient(runs.salient)
    } else {
        return Err(missing_model(OBJECTS.id, &[POSE_DETECTOR.id, SALIENCY.id]));
    };
    Ok(Detectors {
        things,
        faces: installed(FACES.id).then_some(runs.faces),
    })
}

/// A box of a picture of `size` pixels (x, y, width, height in its pixels) in shares of it.
fn in_shares(rect: [f32; 4], size: (f64, f64)) -> [f64; 4] {
    let [x, y, width, height] = rect.map(f64::from);
    [x / size.0, y / size.1, width / size.0, height / size.1]
}

/// What an object of D-FINE-N is to Auto: a person (COCO's class 0) or another thing.
fn object_found(object: &dfine::Object) -> Found {
    Found {
        class: if object.class == dfine::PERSON {
            Class::Person
        } else {
            Class::Other
        },
        rect: object.rect.map(f64::from),
        score: f64::from(object.score),
    }
}

impl Detectors<'_> {
    /// The things found in `picture`, each in shares of it.
    ///
    /// # Errors
    /// A model could not run.
    fn found(&self, picture: &Plane<[f32; 3]>) -> Result<Vec<Found>, JobFailure> {
        let size = (f64::from(picture.width), f64::from(picture.height));
        let mut found: Vec<Found> = match self.things {
            Things::Objects(run) => dfine::detect(picture, dfine::LEAST, run)
                .map_err(|e| inferred(OBJECTS.id, &e))?
                .iter()
                .map(object_found)
                .collect(),
            Things::People {
                detector,
                landmarks,
            } => pose::people(picture, detector, landmarks)
                .map_err(|e| inferred(POSE_DETECTOR.id, &e))?
                .iter()
                .map(|person| Found {
                    class: Class::Person,
                    rect: in_shares(person.rect, size),
                    score: f64::from(person.score),
                })
                .collect(),
            Things::Salient(run) => {
                let mask =
                    birefnet::subject(picture, run).map_err(|e| inferred(SALIENCY.id, &e))?;
                let width = usize::try_from(mask.width).unwrap_or(0);
                let height = usize::try_from(mask.height).unwrap_or(0);
                reframe::salient(&mask.data, width, height)
                    .map(|rect| Found {
                        class: Class::Other,
                        rect,
                        score: 1.0,
                    })
                    .into_iter()
                    .collect()
            }
        };
        if let Some(run) = self.faces {
            found.extend(
                blazeface::detect(picture, run)
                    .map_err(|e| inferred(FACES.id, &e))?
                    .iter()
                    .map(|face| Found {
                        class: Class::Face,
                        rect: in_shares(face.rect, size),
                        score: f64::from(face.score),
                    }),
            );
        }
        Ok(found)
    }
}

/// How the box of Reference Point is followed (§13.6).
#[derive(Clone, Copy)]
enum Follower<'r> {
    /// By `VitTrack`, from frame to frame.
    Boxes(Run<'r>),
    /// By the predictor of `EdgeTAM`, from sample to sample: its graphs, and the geometry of its
    /// memory.
    Predictor(Graphs<'r>, Geometry),
    /// By the point tracker of `clavilux-track` on the box's corners, from frame to frame.
    Corners,
}

/// The follower of Reference Point of the models that `installed` says are installed:
/// `VitTrack`, else the predictor of `EdgeTAM` (its geometry read from its constants), else the
/// point tracker, which needs no model.
///
/// # Errors
/// The predictor's constants cannot be read (`model`).
fn follower_of<'r>(
    ai: &Runtime,
    installed: &dyn Fn(&str) -> bool,
    runs: Runs<'r>,
) -> Result<Follower<'r>, JobFailure> {
    if installed(BOX_TRACKER.id) {
        return Ok(Follower::Boxes(runs.boxes));
    }
    if installed(PREDICTOR) {
        let constants = ai
            .data_file(PREDICTOR, PREDICTOR_CONSTANTS)
            .map_err(|error| inferred(PREDICTOR, &error))?;
        let geometry = Geometry::read(&constants).map_err(|error| inferred(PREDICTOR, &error))?;
        return Ok(Follower::Predictor(runs.predictor, geometry));
    }
    Ok(Follower::Corners)
}

/// A follower begun at the frame of the box drawn, stepped one way from it.
enum Following<'r> {
    Boxes {
        run: Run<'r>,
        template: vittrack::Template,
        /// The box found last, in shares.
        previous: [f32; 4],
    },
    Predictor {
        graphs: Graphs<'r>,
        geometry: Geometry,
        track: Box<video_seg::Track>,
    },
    Corners {
        tracker: Box<PointTracker>,
        /// The corners where they began, in pixels.
        start: Vec<[f64; 2]>,
        /// The box drawn, in shares.
        rect: [f64; 4],
        /// The size of the pictures, in pixels.
        size: (f64, f64),
    },
}

impl<'r> Follower<'r> {
    /// Whether it steps from frame to frame (every frame read), or from sample to sample.
    fn every_frame(&self) -> bool {
        !matches!(self, Follower::Predictor(..))
    }

    /// It begun at `picture`, of source frame `frame`, on the thing in `rect` (shares) there.
    ///
    /// # Errors
    /// A model could not run, or the corners could not be followed.
    fn begin(
        self,
        frame: i64,
        picture: &Plane<[f32; 3]>,
        rect: [f64; 4],
    ) -> Result<Following<'r>, JobFailure> {
        let narrow = rect.map(|value| value as f32);
        match self {
            Follower::Boxes(run) => Ok(Following::Boxes {
                run,
                template: vittrack::template(picture, narrow),
                previous: narrow,
            }),
            Follower::Predictor(graphs, geometry) => {
                let mut track = Box::new(video_seg::Track::new("subject"));
                let encoded = video_seg::encode(picture, &graphs)
                    .map_err(|error| inferred(PREDICTOR, &error))?;
                video_seg::step_box(&encoded, &mut track, frame, narrow, &graphs, &geometry)
                    .map_err(|error| inferred(PREDICTOR, &error))?;
                Ok(Following::Predictor {
                    graphs,
                    geometry,
                    track,
                })
            }
            Follower::Corners => {
                let size = (f64::from(picture.width), f64::from(picture.height));
                let start = corners(rect, size);
                let tracker =
                    PointTracker::new(&luma_of(picture)?, &start, PointOptions::default())
                        .map_err(|error| failed(format!("the corners of the box: {error}")))?;
                Ok(Following::Corners {
                    tracker: Box::new(tracker),
                    start,
                    rect,
                    size,
                })
            }
        }
    }
}

impl Following<'_> {
    /// The box (shares) at `picture`, of source frame `frame`, the next one way from the frame
    /// stepped to last; none where the thing is lost there.
    ///
    /// # Errors
    /// A model could not run, or the corners could not be followed.
    fn step(
        &mut self,
        frame: i64,
        picture: &Plane<[f32; 3]>,
    ) -> Result<Option<[f64; 4]>, JobFailure> {
        match self {
            Following::Boxes {
                run,
                template,
                previous,
            } => {
                let (found, score) = vittrack::track(picture, template, *previous, *run)
                    .map_err(|error| inferred(BOX_TRACKER.id, &error))?;
                if score >= vittrack::THRESHOLD {
                    *previous = found;
                    Ok(Some(found.map(f64::from)))
                } else {
                    Ok(None)
                }
            }
            Following::Predictor {
                graphs,
                geometry,
                track,
            } => {
                let encoded = video_seg::encode(picture, graphs)
                    .map_err(|error| inferred(PREDICTOR, &error))?;
                let (mask, seen) = video_seg::step(&encoded, track, frame, &[], graphs, geometry)
                    .map_err(|error| inferred(PREDICTOR, &error))?;
                Ok(if seen {
                    reframe::extent(&mask, video_seg::MASK, video_seg::MASK, 0.0)
                } else {
                    None
                })
            }
            Following::Corners {
                tracker,
                start,
                rect,
                size,
            } => {
                let step = tracker
                    .step_owned(luma_of(picture)?)
                    .map_err(|error| failed(format!("the corners of the box: {error}")))?;
                Ok(shifted(*rect, start, &step.points, *size))
            }
        }
    }
}

/// The corners of `rect` (shares) in pixels of a picture of `size`, each held within it: top
/// left, top right, bottom left, bottom right.
fn corners(rect: [f64; 4], size: (f64, f64)) -> Vec<[f64; 2]> {
    let x = |share: f64| (share * size.0).clamp(0.0, (size.0 - 1.0).max(0.0));
    let y = |share: f64| (share * size.1).clamp(0.0, (size.1 - 1.0).max(0.0));
    let (left, top) = (rect[0], rect[1]);
    let (right, bottom) = (rect[0] + rect[2], rect[1] + rect[3]);
    vec![
        [x(left), y(top)],
        [x(right), y(top)],
        [x(left), y(bottom)],
        [x(right), y(bottom)],
    ]
}

/// `rect` (shares) moved as far as the corners still followed moved on average, from `start` to
/// `now` (pixels of a picture of `size`); none where every corner is lost.
fn shifted(
    rect: [f64; 4],
    start: &[[f64; 2]],
    now: &[Option<[f64; 2]>],
    size: (f64, f64),
) -> Option<[f64; 4]> {
    let moved: Vec<[f64; 2]> = start
        .iter()
        .zip(now)
        .filter_map(|(from, to)| to.map(|to| [to[0] - from[0], to[1] - from[1]]))
        .collect();
    if moved.is_empty() || size.0 <= 0.0 || size.1 <= 0.0 {
        return None;
    }
    let count = moved.len() as f64;
    let across = moved.iter().map(|step| step[0]).sum::<f64>() / count / size.0;
    let down = moved.iter().map(|step| step[1]).sum::<f64>() / count / size.1;
    Some([rect[0] + across, rect[1] + down, rect[2], rect[3]])
}

/// The luma of `picture` (Rec. 709's weights), as the point tracker takes it.
///
/// # Errors
/// The picture has no pixels.
fn luma_of(picture: &Plane<[f32; 3]>) -> Result<Luma, JobFailure> {
    let data: Vec<f32> = picture
        .data
        .iter()
        .map(|[red, green, blue]| 0.2126 * red + 0.7152 * green + 0.0722 * blue)
        .collect();
    let width = usize::try_from(picture.width).unwrap_or(0);
    let height = usize::try_from(picture.height).unwrap_or(0);
    Luma::new(width, height, data).map_err(|error| failed(format!("a picture: {error}")))
}

// ---------------------------------------------------------------------------------------------
// Smart Reframe: the plans of the shots
// ---------------------------------------------------------------------------------------------

/// What Smart Reframe runs on each clip: the detectors of Auto, or the follower of Reference
/// Point and the box drawn (shares, at a source frame).
#[derive(Clone, Copy)]
enum Means<'r> {
    Auto(Detectors<'r>),
    Reference {
        follower: Follower<'r>,
        rect: [f64; 4],
        frame: i64,
    },
}

/// The probabilities that the source frames `first..=last` begin a shot, of the `scene` series
/// of their media: 0 of one that it does not hold.
///
/// # Errors
/// A chunk of it cannot be read.
fn probabilities_of(series: &Series, [first, last]: [i64; 2]) -> Result<Vec<f32>, JobFailure> {
    (first..=last)
        .map(|item| {
            let held = series.get(item).map_err(|error| stored(&error))?;
            Ok(held
                .and_then(|bytes| bytes.first_chunk::<4>().map(|le| f32::from_le_bytes(*le)))
                .unwrap_or(0.0))
        })
        .collect()
}

/// The frames that each of `shots` is looked at, of a picture of `rate` frames a second.
fn sampled(shots: &[[i64; 2]], rate: f64) -> Vec<Vec<i64>> {
    shots
        .iter()
        .map(|&shot| reframe::sample_frames(shot, rate, reframe::PER_SECOND))
        .collect()
}

/// The plans of the shots of `target` by Auto: each shot's samples looked at by `detectors`,
/// the things found there made tracks, and the track of most weight its subject. The progress
/// is told as `running_model`.
///
/// # Errors
/// The job was cancelled, or a model could not run.
fn auto_plans(
    target: &Target<'_>,
    shots: &[[i64; 2]],
    detectors: Detectors<'_>,
    pictures: Pictures<'_>,
    watch: &mut dyn Watch,
) -> Result<Vec<Planned>, JobFailure> {
    let sampled = sampled(shots, target.rate);
    let total: usize = sampled.iter().map(Vec::len).sum();
    let mut done = 0;
    let mut plans = Vec::with_capacity(sampled.len());
    for frames in &sampled {
        let mut samples = Vec::with_capacity(frames.len());
        for &frame in frames {
            watch.check()?;
            let found = if let Some(picture) = pictures(frame) {
                detectors.found(&picture)?
            } else {
                Vec::new()
            };
            samples.push(Sample { frame, found });
            done += 1;
            watch.tell(RUNNING, share(done, total));
        }
        let boxes = reframe::subject(&samples);
        plans.push(reframe::planned(
            &target.window,
            frames,
            &boxes,
            target.rate,
        ));
    }
    Ok(plans)
}

/// The plans of the shots of `target` by Reference Point: the box drawn followed through the
/// clip ([`followed`]), its middle at each sample the window's.
///
/// # Errors
/// The job was cancelled, a model could not run, or the picture of the box cannot be read.
fn reference_plans(
    target: &Target<'_>,
    shots: &[[i64; 2]],
    follower: Follower<'_>,
    drawn: ([f64; 4], i64),
    pictures: Pictures<'_>,
    watch: &mut dyn Watch,
) -> Result<Vec<Planned>, JobFailure> {
    let sampled = sampled(shots, target.rate);
    let wanted: Vec<i64> = sampled.iter().flatten().copied().collect();
    let found = followed(follower, drawn, target.shown, &wanted, pictures, watch)?;
    Ok(sampled
        .iter()
        .map(|frames| {
            let boxes: Vec<Option<[f64; 4]>> = frames
                .iter()
                .map(|frame| found.get(frame).copied())
                .collect();
            reframe::planned(&target.window, frames, &boxes, target.rate)
        })
        .collect())
}

/// The frames that a follower steps to one way from `at` (forward or backward) within `span`
/// (the first and the last source frame), going away from `at`: every frame where it follows
/// from frame to frame (`every`), else those of `wanted` (in order).
fn way_frames(forward: bool, at: i64, span: [i64; 2], wanted: &[i64], every: bool) -> Vec<i64> {
    match (every, forward) {
        (true, true) => (at + 1..=span[1]).collect(),
        (true, false) => (span[0]..at).rev().collect(),
        (false, true) => wanted.iter().copied().filter(|&frame| frame > at).collect(),
        (false, false) => wanted
            .iter()
            .rev()
            .copied()
            .filter(|&frame| frame < at)
            .collect(),
    }
}

/// The runs of `frames` (going backward) that are read at once: frames one before another, at
/// most [`BACKWARD_RUN`] of them.
fn backward_runs(frames: &[i64]) -> Vec<&[i64]> {
    let mut runs = Vec::new();
    let mut begin = 0;
    for index in 1..=frames.len() {
        let ends = index == frames.len()
            || frames[index] != frames[index - 1] - 1
            || index - begin >= BACKWARD_RUN;
        if ends {
            runs.push(&frames[begin..index]);
            begin = index;
        }
    }
    runs
}

/// The box of the thing drawn (`rect`, shares, at source frame `at`) at each of `wanted` (source
/// frames in order) where it was found: followed by `follower` from `at` forward to the last
/// frame of `span` and from `at` backward to its first, a follower begun at `at` for each way.
/// Backward, the frames are read forward in runs and followed from the last of each. The
/// progress is told as `tracking`.
///
/// # Errors
/// The job was cancelled, a model could not run, or the picture of `at` cannot be read.
fn followed(
    follower: Follower<'_>,
    (rect, at): ([f64; 4], i64),
    span: [i64; 2],
    wanted: &[i64],
    pictures: Pictures<'_>,
    watch: &mut dyn Watch,
) -> Result<BTreeMap<i64, [f64; 4]>, JobFailure> {
    let first = pictures(at).ok_or_else(|| {
        failed(format!(
            "the picture of frame {at}, where the box was drawn, cannot be read"
        ))
    })?;
    let mut found = BTreeMap::new();
    if wanted.binary_search(&at).is_ok() {
        found.insert(at, rect);
    }
    let every = follower.every_frame();
    let ways = [true, false].map(|forward| way_frames(forward, at, span, wanted, every));
    let total: usize = ways.iter().map(Vec::len).sum();
    let mut done = 0;
    for (forward, frames) in [true, false].into_iter().zip(&ways) {
        let mut following = follower.begin(at, &first, rect)?;
        let runs: Vec<&[i64]> = if forward {
            frames.iter().map(std::slice::from_ref).collect()
        } else {
            backward_runs(frames)
        };
        for run in runs {
            watch.check()?;
            let read: Vec<Option<Plane<[f32; 3]>>> =
                run.iter().rev().map(|&frame| pictures(frame)).collect();
            for (&frame, picture) in run.iter().zip(read.iter().rev()) {
                done += 1;
                let Some(picture) = picture else {
                    continue;
                };
                let Some(boxed) = following.step(frame, picture)? else {
                    continue;
                };
                if wanted.binary_search(&frame).is_ok() {
                    found.insert(frame, boxed);
                }
            }
            watch.tell(TRACKING, share(done, total));
        }
    }
    Ok(found)
}

/// The plans of the shots of `target` by `means`: its shots read from its media's `scene` series
/// (made where it is missing over what the clip shows), its pictures read as
/// [`wanted_frames`] says.
///
/// # Errors
/// Those of [`scenes::series_of`], of the pictures, and of the plans.
fn planned_of(
    job: &mut Job<'_, '_>,
    project: &Project,
    target: &Target<'_>,
    means: Means<'_>,
) -> Result<Vec<Planned>, JobFailure> {
    let series = scenes::series_of(job.context, target.media, Some(target.shown), Method::Model)?;
    let probabilities = probabilities_of(&series, target.shown)?;
    let shots = reframe::shots(
        target.shown[0],
        target.shown[1],
        &probabilities,
        reframe::CUT,
    );
    let mut frames = Frames::open(project, target.media, wanted_frames())
        .map_err(|fault| JobFailure::new("unreadable", fault.message))?;
    let mut tried = false;
    let mut read = false;
    let mut pictures = |frame: i64| {
        tried = true;
        let picture = frames.picture(frame);
        read |= picture.is_some();
        picture
    };
    let result = match means {
        Means::Auto(detectors) => auto_plans(target, &shots, detectors, &mut pictures, job),
        Means::Reference {
            follower,
            rect,
            frame,
        } => reference_plans(target, &shots, follower, (rect, frame), &mut pictures, job),
    };
    if tried && !read {
        job.check()?;
        return Err(JobFailure::new(
            "unreadable",
            format!("clip {}: cannot read {}", target.clip.id, target.media.path),
        ));
    }
    result
}

// ---------------------------------------------------------------------------------------------
// Smart Reframe: the keys and the commit
// ---------------------------------------------------------------------------------------------

/// The setting of `keys` that `value` reads (`transform.x` or `transform.y`): the number of all
/// of them where they are all one (an axis along which the window cannot move, or a shot that
/// stays still), else keys at their frames, on a line from each to the next but where held.
fn param_of(keys: &[reframe::Place], value: fn(&reframe::Place) -> f64) -> Param {
    let Some(first) = keys.first() else {
        return Param::Fixed(0.0);
    };
    let start = value(first);
    if keys.iter().all(|key| (value(key) - start).abs() <= 1e-12) {
        return Param::Fixed(start);
    }
    Param::Keys(
        keys.iter()
            .map(|key| Key {
                frame: key.frame,
                value: value(key),
                interp: if key.hold {
                    Interp::Hold
                } else {
                    Interp::Linear
                },
            })
            .collect(),
    )
}

/// The settings `transform.x` and `transform.y` that `keys` make ([`param_of`]).
fn params_of(keys: &[reframe::Place]) -> (Param, Param) {
    (param_of(keys, |key| key.x), param_of(keys, |key| key.y))
}

/// The changes that key the place of clip `clip` of `timeline` on its window: `set_clip_keys`
/// of `transform.scale` (the fill), `transform.x` and `transform.y`.
///
/// # Errors
/// A change cannot be written (`failed`).
fn keyed_changes(
    timeline: &str,
    clip: &str,
    window: &Window,
    keys: &[reframe::Place],
) -> Result<Vec<Value>, JobFailure> {
    let (x, y) = params_of(keys);
    [
        ("transform.scale", Param::Fixed(window.scale)),
        ("transform.x", x),
        ("transform.y", y),
    ]
    .into_iter()
    .map(|(path, param)| {
        value_of(&Op::SetClipKeys {
            timeline: timeline.to_owned(),
            id: clip.to_owned(),
            path: path.to_owned(),
            param,
        })
    })
    .collect()
}

/// A clip as Smart Reframe read it: its id, its source and its transform.
type ReadClip = (Id, Source, Transform);

/// Whether `timeline` of `project` is of `size` and holds each clip of `read` with the source and
/// the transform that it was read with: the commit's check of `reframe`.
fn still_as_read(project: &Project, timeline: &str, size: (u32, u32), read: &[ReadClip]) -> bool {
    timeline_in(project, timeline).is_some_and(|found| {
        (found.width, found.height) == size
            && read.iter().all(|(id, source, transform)| {
                clip_in(found, id).is_some_and(|(track, clip)| {
                    !track.locked && clip.source == *source && clip.transform == *transform
                })
            })
    })
}

/// The job `reframe {timeline, clips, object}` (spec §7.2, §13.6): the place of each clip keyed
/// on what it shows, so that its picture fills the timeline and keeps its subject in view; one
/// step of `set_clip_keys` for all of them. `{clips}`: the clips keyed (one whose picture has the
/// timeline's shape is not).
///
/// # Errors
/// Fields that it does not take, an object of another shape, a box that holds nothing of the
/// picture, a Reference Point of several clips or at a frame that the clip does not show
/// (`job_fields`); a timeline or a clip that is not there (`stale`); a clip that is not of media
/// with a moving picture on a track of picture (`no_media`); none of D-FINE-N, the pose and
/// `BiRefNet_lite` installed for Auto (`model`); and those of the scene series, the pictures and
/// the models.
#[allow(
    clippy::too_many_lines,
    reason = "the runs of every model that it may use are made here, where they live"
)]
pub fn run_reframe(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: ReframeFields = fields_of(params)?;
    let object = object_of(&asked.object)?;
    if asked.clips.is_empty() {
        return Err(refused_fields(
            "a job reframe names one clip at least".to_owned(),
        ));
    }
    if matches!(object, Object::Reference { .. }) && asked.clips.len() > 1 {
        return Err(refused_fields(
            "a Reference Point is drawn on one clip: of several, only Auto is taken".to_owned(),
        ));
    }
    let project = context.parts.state.blocking_lock().snapshot();
    let timeline =
        timeline_in(&project, &asked.timeline).ok_or_else(|| gone("timeline", &asked.timeline))?;
    let targets = targets(&project, timeline, &asked.clips)?;
    if let (Object::Reference { frame, .. }, Some(target)) = (object, targets.first()) {
        if !(target.shown[0]..=target.shown[1]).contains(&frame) {
            return Err(refused_fields(format!(
                "the box was drawn at frame {frame}, which clip {} does not show: it shows \
                 frames {} to {}",
                target.clip.id, target.shown[0], target.shown[1]
            )));
        }
    }
    let ai = Arc::clone(&context.parts.ai);
    let cancel = context.cancel.clone();
    let objects = run_of(&ai, OBJECTS, &cancel);
    let faces = run_of(&ai, FACES, &cancel);
    let pose_detector = run_of(&ai, POSE_DETECTOR, &cancel);
    let pose_landmarks = run_of(&ai, POSE_LANDMARKS, &cancel);
    let salient = run_of(&ai, SALIENCY, &cancel);
    let boxes = run_of(&ai, BOX_TRACKER, &cancel);
    let [vision, attention, decoder, memory] = PREDICTOR_GRAPHS.map(|file| {
        run_of(
            &ai,
            Model {
                id: PREDICTOR,
                file,
            },
            &cancel,
        )
    });
    let runs = Runs {
        objects: &objects,
        faces: &faces,
        pose_detector: &pose_detector,
        pose_landmarks: &pose_landmarks,
        salient: &salient,
        boxes: &boxes,
        predictor: Graphs {
            vision: &vision,
            attention: &attention,
            decoder: &decoder,
            memory: &memory,
        },
    };
    let is_installed = |model: &str| installed(&ai, model);
    let means = match object {
        Object::Auto => Means::Auto(detectors_of(&is_installed, runs)?),
        Object::Reference { rect, frame } => Means::Reference {
            follower: follower_of(&ai, &is_installed, runs)?,
            rect,
            frame,
        },
    };
    let mut job = Job { context };
    let mut changes = Vec::new();
    let mut keyed = Vec::new();
    let mut unread = Vec::new();
    for target in &targets {
        let plans = match planned_of(&mut job, &project, target, means) {
            Ok(plans) => plans,
            Err(error) if error.reason == "unreadable" => {
                unread.push(target.clip.id.clone());
                continue;
            }
            Err(error) => return Err(error),
        };
        let keys = reframe::keys(&target.window, &plans);
        changes.extend(keyed_changes(
            &asked.timeline,
            &target.clip.id,
            &target.window,
            &keys,
        )?);
        keyed.push(target.clip.id.clone());
    }
    if keyed.is_empty() && !unread.is_empty() {
        return Err(JobFailure::new(
            "unreadable",
            format!("no readable clip in {unread:?}"),
        ));
    }
    let read: Vec<ReadClip> = targets
        .iter()
        .filter(|target| !unread.contains(&target.clip.id))
        .map(|target| {
            (
                target.clip.id.clone(),
                target.clip.source.clone(),
                target.clip.transform.clone(),
            )
        })
        .collect();
    let size = (timeline.width, timeline.height);
    let timeline_id = asked.timeline.clone();
    Ok(JobOutcome {
        changes,
        check: Box::new(move |now: &Project| still_as_read(now, &timeline_id, size, &read)),
        result: json!({ "clips": keyed, "unread": unread }),
        unrecorded: false,
    })
}

// ---------------------------------------------------------------------------------------------
// SmartSwitch: what is asked
// ---------------------------------------------------------------------------------------------

/// The fields of a job `smart_switch`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SwitchFields {
    /// The timeline.
    timeline: Id,
    /// A clip of a multicam clip: its picture, or a clip of its sound linked to it.
    clip: Id,
    /// The settings of the dialog (§13.7), each its default where it is left out.
    #[serde(default)]
    settings: Settings,
}

/// The clip of a multicam clip that `smart_switch` cuts, as the job read it.
struct Switched<'p> {
    /// The piece of picture: the clip asked, or the clip of picture linked to it.
    clip: &'p Clip,
    /// The track of the timeline that it is on.
    track: &'p Id,
    /// The multicam clip: the timeline that it is cut from, and its table of angles.
    container: &'p Timeline,
    multicam: &'p Multicam,
}

/// The failure of a job of a clip that is not of a multicam clip.
fn not_multicam(id: &str) -> JobFailure {
    unusable(format!("clip {id} is not a clip of a multicam clip"))
}

/// The clip of picture of `timeline` that is linked to `clip`, and its track.
fn linked_picture<'t>(timeline: &'t Timeline, clip: &Clip) -> Option<(&'t Track, &'t Clip)> {
    let group = clip.link.as_ref()?;
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video)
        .find_map(|track| {
            track
                .clips
                .iter()
                .find(|other| other.link.as_ref() == Some(group))
                .map(|other| (&**track, &**other))
        })
}

/// The clip `id` of `timeline` of `project` that `smart_switch` cuts.
///
/// # Errors
/// It is not there (`stale`), is of no multicam clip or has no picture (`no_media`), or plays
/// backward or along speed points (`failed`).
fn switched<'p>(
    project: &'p Project,
    timeline: &'p Timeline,
    id: &str,
) -> Result<Switched<'p>, JobFailure> {
    let (track, clip) = clip_in(timeline, id).ok_or_else(|| gone("clip", id))?;
    let (track, clip) = if track.kind == TrackKind::Video {
        (track, clip)
    } else {
        linked_picture(timeline, clip).ok_or_else(|| {
            unusable(format!(
                "clip {id} has no clip of picture linked to it, whose angle SmartSwitch cuts"
            ))
        })?
    };
    if track.locked {
        return Err(JobFailure::new(
            "locked",
            format!("multicam picture track {} is locked", track.id),
        ));
    }
    let (other, _) = clip.nested().ok_or_else(|| not_multicam(&clip.id))?;
    let container = timeline_in(project, other).ok_or_else(|| gone("timeline", other))?;
    let multicam = container
        .multicam
        .as_ref()
        .ok_or_else(|| not_multicam(&clip.id))?;
    if clip.reverse || clip.retime.is_some() {
        return Err(failed(format!(
            "clip {} plays backward or along speed points: SmartSwitch cuts a multicam clip \
             that plays forward at one speed",
            clip.id
        )));
    }
    Ok(Switched {
        clip,
        track: &track.id,
        container,
        multicam,
    })
}

/// The angles of `multicam` that a clip of it may be cut to, by their place in its table: those
/// with a track of picture.
fn picture_angles(multicam: &Multicam) -> Vec<usize> {
    multicam
        .angles
        .iter()
        .enumerate()
        .filter(|(_, angle)| angle.video.is_some())
        .map(|(index, _)| index)
        .collect()
}

/// `settings` with the wide angles that it names by their place in the table of angles named by
/// their place among the angles of `table`; those not among them are left out.
fn for_table(settings: &Settings, table: &[usize]) -> Settings {
    Settings {
        wide: settings
            .wide
            .iter()
            .filter_map(|angle| table.iter().position(|one| one == angle))
            .collect(),
        ..settings.clone()
    }
}

/// The tracks of an angle in the multicam clip: of its sound and of its picture, where it has
/// them.
#[derive(Clone, Copy)]
struct AngleTracks<'p> {
    sound: Option<&'p Track>,
    picture: Option<&'p Track>,
}

/// The track `id` of `timeline`, where it is named and there.
fn track_in<'t>(timeline: &'t Timeline, id: Option<&Id>) -> Option<&'t Track> {
    let id = id?;
    timeline
        .tracks
        .iter()
        .find(|track| track.id == *id)
        .map(|track| &**track)
}

/// The tracks of each angle of `table` of the multicam clip `container`.
fn angle_tracks<'p>(
    container: &'p Timeline,
    multicam: &Multicam,
    table: &[usize],
) -> Vec<AngleTracks<'p>> {
    table
        .iter()
        .filter_map(|&index| multicam.angles.get(index))
        .map(|angle| AngleTracks {
            sound: track_in(container, angle.audio.as_ref()),
            picture: track_in(container, angle.video.as_ref()),
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// SmartSwitch: the clock of the blocks
// ---------------------------------------------------------------------------------------------

/// `ticks` of `scale` in microseconds, rounded down.
fn micros(ticks: i64, scale: u32) -> i64 {
    let us = i128::from(ticks) * 1_000_000 / i128::from(scale.max(1));
    i64::try_from(us).unwrap_or(if us < 0 { i64::MIN } else { i64::MAX })
}

/// `us` at `speed`: `us × num / den`.
fn scaled(us: i64, speed: Speed) -> i64 {
    let at = i128::from(us) * i128::from(speed.num) / i128::from(speed.den.max(1));
    i64::try_from(at).unwrap_or(if at < 0 { i64::MIN } else { i64::MAX })
}

/// How many blocks of 100 ms a clip of `length` frames of a timeline of `rate` lasts: as many
/// as begin within it.
fn blocks_in(length: i64, rate: Rate) -> usize {
    let tenths = i128::from(length.max(0)) * i128::from(rate.den) * 10;
    let num = i128::from(rate.num.max(1));
    usize::try_from((tenths + num - 1) / num).unwrap_or(0)
}

/// The frames of a timeline of `rate` that `blocks` blocks of 100 ms come to, to the nearest
/// (a half up).
fn frames_of_blocks(blocks: usize, rate: Rate) -> i64 {
    let tenths = i128::try_from(blocks).unwrap_or(i128::MAX / 64);
    let num = i128::from(rate.num);
    let den = i128::from(rate.den.max(1));
    i64::try_from((2 * tenths * num + 10 * den) / (20 * den)).unwrap_or(i64::MAX)
}

/// The frame of a timeline of `rate` that the microsecond `us` of it is in.
fn frame_at(us: i64, rate: Rate) -> i64 {
    let over = i128::from(us) * i128::from(rate.num);
    let under = 1_000_000 * i128::from(rate.den.max(1));
    i64::try_from(over.div_euclid(under)).unwrap_or(if us < 0 { i64::MIN } else { i64::MAX })
}

/// The microseconds of the multicam clip (of its own timeline, from its origin) that each of
/// `blocks` blocks of `clip` begins at: where the clip begins in the multicam clip, and as far
/// on as the block is into it, at its speed.
fn container_times(clip: &Clip, blocks: usize) -> Vec<i64> {
    let begins = clip
        .source_in()
        .map_or(0, |time| micros(time.ticks, time.scale));
    (0..blocks)
        .map(|block| {
            let into = BLOCK_US.saturating_mul(i64::try_from(block).unwrap_or(i64::MAX));
            begins.saturating_add(scaled(into, clip.speed))
        })
        .collect()
}

/// The time of the media of `clip`, of a timeline of `rate`, at the microsecond `at_us` of that
/// timeline, in microseconds of the media; none of a clip that is not of media, or plays
/// backward or along speed points.
fn media_time(clip: &Clip, rate: Rate, at_us: i64) -> Option<i64> {
    if clip.reverse || clip.retime.is_some() {
        return None;
    }
    let Source::Media { source_in, .. } = &clip.source else {
        return None;
    };
    let start =
        i128::from(clip.start) * 1_000_000 * i128::from(rate.den) / i128::from(rate.num.max(1));
    let into = i128::from(at_us) - start;
    let along = into * i128::from(clip.speed.num) / i128::from(clip.speed.den.max(1));
    let begins = i128::from(micros(source_in.ticks, source_in.scale));
    i64::try_from(begins + along).ok()
}

/// Where `track` of the multicam clip (whose timeline is of `rate`) is at each of `times`
/// (microseconds of that timeline): the place in the track of the clip of media there, and the
/// time of its media, in microseconds; none where there is none, or one that plays backward or
/// along speed points.
fn places(track: &Track, rate: Rate, times: &[i64]) -> Vec<Option<(usize, i64)>> {
    times
        .iter()
        .map(|&at| {
            let frame = frame_at(at, rate);
            let (index, clip) = track
                .clips
                .iter()
                .enumerate()
                .find(|(_, clip)| clip.start <= frame && frame < clip.end())?;
            media_time(clip, rate, at).map(|media_us| (index, media_us))
        })
        .collect()
}

/// The runs of `places` of one clip each: the clip's place in its track, the first block of the
/// run, and how many blocks it has.
fn runs_of(places: &[Option<(usize, i64)>]) -> Vec<(usize, usize, usize)> {
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    for (block, place) in places.iter().enumerate() {
        let Some((clip, _)) = place else {
            continue;
        };
        let goes_on = runs
            .last()
            .is_some_and(|&(last, first, count)| last == *clip && first + count == block);
        if goes_on {
            if let Some(run) = runs.last_mut() {
                run.2 += 1;
            }
        } else {
            runs.push((*clip, block, 1));
        }
    }
    runs
}

/// The clock of the blocks of a clip of a multicam clip: the rate of the multicam clip's own
/// timeline, the microsecond of it that each block begins at, and how many of its microseconds a
/// block lasts.
struct Blocks {
    rate: Rate,
    times: Vec<i64>,
    step_us: i64,
}

// ---------------------------------------------------------------------------------------------
// SmartSwitch: what each angle hears and shows
// ---------------------------------------------------------------------------------------------

/// The sound of media heard for `SmartSwitch`: `media_io::Sound`, and fakes in the tests.
trait Hearing {
    /// Its samples from `from_us` to `to_us` of its media, at 16 kHz, one channel.
    ///
    /// # Errors
    /// It cannot be read.
    fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure>;
}

impl Hearing for Sound {
    fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure> {
        self.read(from_us, to_us).map_err(|fault| {
            JobFailure::new(
                "unreadable",
                format!("the sound of an angle: {}", fault.message),
            )
        })
    }
}

/// The level of `samples`: their RMS in dB, no lower than [`switch::FLOOR_DB`].
fn level_db(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return switch::FLOOR_DB;
    }
    let power = samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / samples.len() as f64;
    if power > 0.0 {
        (10.0 * power.log10()).max(switch::FLOOR_DB)
    } else {
        switch::FLOOR_DB
    }
}

/// The samples of [`HEARD_RATE`] that the microseconds from `from_us` to `to_us` hold, rounded
/// down; none before.
fn samples_between(from_us: i64, to_us: i64) -> usize {
    let samples = i128::from(to_us.saturating_sub(from_us)) * i128::from(HEARD_RATE) / 1_000_000;
    usize::try_from(samples).unwrap_or(0)
}

/// The level of each block of a run of one angle's sound, the blocks beginning at `starts`
/// (microseconds of the media, in order) and each lasting `span_us` of it: read from `sound` a
/// minute at a time.
///
/// # Errors
/// The sound cannot be read.
#[cfg(test)]
fn levels_of(
    sound: &mut dyn Hearing,
    starts: &[i64],
    span_us: i64,
) -> Result<Vec<f64>, JobFailure> {
    levels_checked(sound, starts, span_us, || Ok(()))
}

fn levels_checked(
    sound: &mut dyn Hearing,
    starts: &[i64],
    span_us: i64,
    check: impl Fn() -> Result<(), JobFailure>,
) -> Result<Vec<f64>, JobFailure> {
    let mut levels = Vec::with_capacity(starts.len());
    for piece in starts.chunks(READ_BLOCKS) {
        check()?;
        let (Some(&from), Some(&last)) = (piece.first(), piece.last()) else {
            continue;
        };
        let samples = sound.samples(from, last.saturating_add(span_us))?;
        for &start in piece {
            let begin = samples_between(from, start).min(samples.len());
            let end = samples_between(from, start.saturating_add(span_us))
                .min(samples.len())
                .max(begin);
            levels.push(level_db(&samples[begin..end]));
        }
    }
    Ok(levels)
}

/// The items of the `vad` series that the `span_us` microseconds of media from `from_us` lie in.
fn vad_items(from_us: i64, span_us: i64) -> std::ops::RangeInclusive<i64> {
    let first = from_us.div_euclid(VAD_US);
    let last = from_us
        .saturating_add(span_us.max(1) - 1)
        .div_euclid(VAD_US);
    first..=last
}

/// The speech of a block: the mean of the probabilities of the items of the `vad` series over it
/// (each a byte, the probability × 255); 0 of none.
fn mean_speech(items: &[u8]) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    items
        .iter()
        .map(|&item| f64::from(item) / 255.0)
        .sum::<f64>()
        / items.len() as f64
}

/// The speech of the `span_us` microseconds of media from `from_us`, of its `vad` series: none
/// held is silence.
///
/// # Errors
/// A chunk of the series cannot be read.
fn speech_at(series: &Series, from_us: i64, span_us: i64) -> Result<f64, JobFailure> {
    let mut items = Vec::new();
    for item in vad_items(from_us, span_us) {
        let held = series.get(item).map_err(|error| stored(&error))?;
        items.push(held.and_then(|bytes| bytes.first().copied()).unwrap_or(0));
    }
    Ok(mean_speech(&items))
}

/// What the measures of the angles read, each opened once for its media: its `vad` series, its
/// sound and its pictures.
#[derive(Default)]
struct Readers {
    vads: BTreeMap<Id, Series>,
    sounds: BTreeMap<Id, Sound>,
    frames: BTreeMap<Id, Frames>,
}

/// What the angle whose sound is on `track` hears at each block of `blocks`: the speech of its
/// media's `vad` series (made where it is missing) and the level of its sound; nothing where the
/// track has no clip of media with sound.
///
/// # Errors
/// Those of [`vad_of`] and of the sound.
fn heard_of(
    job: &mut Job<'_, '_>,
    project: &Project,
    track: &Track,
    blocks: &Blocks,
    readers: &mut Readers,
) -> Result<Vec<Heard>, JobFailure> {
    let places = places(track, blocks.rate, &blocks.times);
    let mut heard = vec![Heard::default(); places.len()];
    for (index, first, count) in runs_of(&places) {
        let clip = &track.clips[index];
        let Some(media) = clip.media().and_then(|id| media_in(project, id)) else {
            continue;
        };
        if media.facts.audio.is_none() {
            continue;
        }
        let span_us = scaled(blocks.step_us, clip.speed);
        let starts: Vec<i64> = places[first..first + count]
            .iter()
            .map(|place| place.map_or(0, |(_, at)| at))
            .collect();
        let series = match readers.vads.entry(media.id.clone()) {
            Entry::Occupied(found) => found.into_mut(),
            Entry::Vacant(slot) => slot.insert(vad_of(job.context, media)?),
        };
        let speech = starts
            .iter()
            .map(|&start| speech_at(series, start, span_us))
            .collect::<Result<Vec<f64>, JobFailure>>()?;
        let sound = match readers.sounds.entry(media.id.clone()) {
            Entry::Occupied(found) => found.into_mut(),
            Entry::Vacant(slot) => {
                slot.insert(Sound::open(media, HEARD_RATE, 1).map_err(|fault| {
                    JobFailure::new(
                        "unreadable",
                        format!("the sound of an angle: {}", fault.message),
                    )
                })?)
            }
        };
        let levels = levels_checked(sound, &starts, span_us, || job.check())?;
        for (offset, (speech, level_db)) in speech.into_iter().zip(levels).enumerate() {
            heard[first + offset] = Heard { speech, level_db };
        }
    }
    Ok(heard)
}

/// The gap of the lips of `mesh` (points 13 and 14) over the height of its face, `face_height`
/// pixels; none of a mesh that has not those points or a face of no height.
fn lips_gap(mesh: &Mesh, face_height: f32) -> Option<f64> {
    let upper = mesh.points.get(LIPS[0])?;
    let lower = mesh.points.get(LIPS[1])?;
    let gap = f64::from(upper[0] - lower[0]).hypot(f64::from(upper[1] - lower[1]));
    (face_height > 0.0).then(|| gap / f64::from(face_height))
}

/// What a picture `height` pixels high shows, whose faces are `faces` and the mesh of whose
/// largest face is `mesh`: how many faces, the height of the largest as a share of the
/// picture's, and the gap of its lips over its height.
fn seen_of(height: u32, faces: &[FaceBox], mesh: Option<&Mesh>) -> Seen {
    let largest = faces
        .iter()
        .map(|face| face.rect[3])
        .fold(0.0_f32, f32::max);
    Seen {
        faces: u32::try_from(faces.len()).unwrap_or(u32::MAX),
        largest: f64::from(largest) / f64::from(height.max(1)),
        gap: mesh.and_then(|mesh| lips_gap(mesh, largest)),
    }
}

/// What `picture` shows: its faces by `BlazeFace` (`faces`), and the lips of the largest by the
/// face mesh (`mesh`).
///
/// # Errors
/// A model could not run.
fn look(picture: &Plane<[f32; 3]>, (faces, mesh): (Run<'_>, Run<'_>)) -> Result<Seen, JobFailure> {
    let found = blazeface::detect(picture, faces).map_err(|error| inferred(FACES.id, &error))?;
    let largest = found.iter().max_by(|a, b| a.rect[3].total_cmp(&b.rect[3]));
    let lips = if let Some(face) = largest {
        face_mesh::landmarks(picture, face, mesh).map_err(|error| inferred(MESH.id, &error))?
    } else {
        None
    };
    Ok(seen_of(picture.height, &found, lips.as_ref()))
}

/// What the angle whose picture is on `track` shows at every [`LOOK_EVERY`]th block of `blocks`,
/// put into `seen`, by `runs` (`BlazeFace` and the face mesh).
///
/// # Errors
/// The job was cancelled, the pictures cannot be read, or a model could not run.
fn seen_by(
    job: &mut Job<'_, '_>,
    (project, track): (&Project, &Track),
    blocks: &Blocks,
    readers: &mut Readers,
    runs: (Run<'_>, Run<'_>),
    seen: &mut [Option<Seen>],
    (angle_index, angles): (usize, usize),
) -> Result<(), JobFailure> {
    let looked: Vec<usize> = (0..blocks.times.len()).step_by(LOOK_EVERY).collect();
    let at: Vec<i64> = looked.iter().map(|&block| blocks.times[block]).collect();
    for (&block, place) in looked.iter().zip(places(track, blocks.rate, &at)) {
        job.check()?;
        job.tell(
            RUNNING,
            share(
                angle_index * blocks.times.len() + block,
                angles * blocks.times.len(),
            ),
        );
        let Some((index, _)) = place else {
            continue;
        };
        let clip = &track.clips[index];
        let Some(media) = clip.media().and_then(|id| media_in(project, id)) else {
            continue;
        };
        let frame =
            KeyClock::of(clip, project, blocks.rate).at(frame_at(blocks.times[block], blocks.rate));
        let reader = match readers.frames.entry(media.id.clone()) {
            Entry::Occupied(found) => found.into_mut(),
            Entry::Vacant(slot) => slot.insert(
                Frames::open(project, media, wanted_frames()).map_err(|fault| {
                    JobFailure::new(
                        "unreadable",
                        format!("the picture of an angle: {}", fault.message),
                    )
                })?,
            ),
        };
        let Some(picture) = reader.picture(frame) else {
            continue;
        };
        if let Some(slot) = seen.get_mut(block) {
            *slot = Some(look(&picture, runs)?);
        }
    }
    Ok(())
}

/// What each angle of `tracks` hears at each block of `blocks` and, where `looks` gives
/// `BlazeFace` and the face mesh, what it shows at every [`LOOK_EVERY`]th. The progress is told
/// as `reading_sound`, then as `running_model`.
///
/// # Errors
/// Those of [`heard_of`] and [`seen_by`].
fn measured_of(
    job: &mut Job<'_, '_>,
    project: &Project,
    tracks: &[AngleTracks<'_>],
    blocks: &Blocks,
    looks: Option<(Run<'_>, Run<'_>)>,
) -> Result<Vec<Measured>, JobFailure> {
    let count = blocks.times.len();
    let mut readers = Readers::default();
    let mut measured = Vec::with_capacity(tracks.len());
    for (done, angle) in tracks.iter().enumerate() {
        let heard = if let Some(track) = angle.sound {
            heard_of(job, project, track, blocks, &mut readers)?
        } else {
            vec![Heard::default(); count]
        };
        measured.push(Measured {
            heard,
            seen: vec![None; count],
        });
        job.tell(HEARING, share(done + 1, tracks.len()));
    }
    if let Some(runs) = looks {
        for (done, (angle, one)) in tracks.iter().zip(&mut measured).enumerate() {
            if let Some(track) = angle.picture {
                seen_by(
                    job,
                    (project, track),
                    blocks,
                    &mut readers,
                    runs,
                    &mut one.seen,
                    (done, tracks.len()),
                )?;
            }
            job.tell(RUNNING, share(done + 1, tracks.len()));
        }
    }
    Ok(measured)
}

// ---------------------------------------------------------------------------------------------
// SmartSwitch: the speakers of the transcripts
// ---------------------------------------------------------------------------------------------

/// The words of the transcript of media `id` of `project`, where it has one of its own file
/// whose words were given speakers; none else, or where it cannot be read.
fn words_of(pixels: &clavilux_pixels::Store, project: &Project, id: &str) -> Option<Vec<Word>> {
    let media = media_in(project, id)?;
    let reference = media
        .ai
        .transcript
        .as_ref()
        .filter(|reference| reference.speakers && reference.of == media.identity.digest)?;
    analyses::get::<Transcript>(pixels, &reference.digest)
        .ok()
        .map(|transcript| transcript.words)
}

/// The speaker of the word of `words` (in the order said) that the microsecond `at_us` of their
/// media lies in; none where it lies in none, or the word has none.
fn speaker_at(words: &[Word], at_us: i64) -> Option<&Id> {
    let index = words.partition_point(|word| word.end_us <= at_us);
    words
        .get(index)
        .filter(|word| word.start_us <= at_us)
        .and_then(|word| word.speaker.as_ref())
}

/// The speakers of `heard` (one or none at each block) by numbers, in the order that each is
/// first heard.
fn numbered(heard: &[Option<Id>]) -> Vec<Option<usize>> {
    let mut known: Vec<&Id> = Vec::new();
    heard
        .iter()
        .map(|speaker| {
            let speaker = speaker.as_ref()?;
            let found = known.iter().position(|one| *one == speaker);
            Some(found.unwrap_or_else(|| {
                known.push(speaker);
                known.len() - 1
            }))
        })
        .collect()
}

/// The speaker of each block of `blocks`, numbered in the order first heard: of the word at the
/// block's middle in the transcript of the media of the first angle (of `tracks`) whose sound is
/// there and whose transcript names one.
fn speakers_of(
    pixels: &clavilux_pixels::Store,
    project: &Project,
    tracks: &[AngleTracks<'_>],
    blocks: &Blocks,
) -> Vec<Option<usize>> {
    let mut said: BTreeMap<Id, Option<Vec<Word>>> = BTreeMap::new();
    let mut heard: Vec<Option<Id>> = vec![None; blocks.times.len()];
    for angle in tracks {
        let Some(track) = angle.sound else {
            continue;
        };
        for (block, place) in places(track, blocks.rate, &blocks.times)
            .into_iter()
            .enumerate()
        {
            if heard[block].is_some() {
                continue;
            }
            let Some((index, media_us)) = place else {
                continue;
            };
            let Some(media) = track.clips[index].media() else {
                continue;
            };
            let words = said
                .entry(media.clone())
                .or_insert_with(|| words_of(pixels, project, media));
            if let Some(words) = words {
                let middle =
                    media_us.saturating_add(scaled(blocks.step_us, track.clips[index].speed) / 2);
                heard[block] = speaker_at(words, middle).cloned();
            }
        }
    }
    numbered(&heard)
}

// ---------------------------------------------------------------------------------------------
// SmartSwitch: the cut
// ---------------------------------------------------------------------------------------------

/// The pieces that `segments` (runs of blocks of the angles of the cut, by their place in
/// `table`) make of `clip`, of a timeline of `rate`: the frame of the timeline that each begins
/// at and its angle, by its place in the table of the multicam clip. A run that begins at the
/// frame that the piece before it begins at takes its place; one of the angle of the piece
/// before it adds nothing; one that would begin at or past the clip's end is left out. The first
/// piece begins at the clip's first frame.
fn pieces_of(segments: &[Segment], table: &[usize], clip: &Clip, rate: Rate) -> Vec<(i64, usize)> {
    let mut pieces: Vec<(i64, usize)> = Vec::new();
    for segment in segments {
        let Some(&angle) = table.get(segment.angle) else {
            continue;
        };
        let frame = clip
            .start
            .saturating_add(frames_of_blocks(segment.from, rate));
        if pieces.is_empty() {
            pieces.push((clip.start, angle));
            continue;
        }
        if frame >= clip.end() {
            continue;
        }
        let last = pieces.len() - 1;
        if pieces[last].0 == frame {
            pieces[last].1 = angle;
        } else if pieces[last].1 != angle {
            pieces.push((frame, angle));
        }
    }
    pieces.dedup_by(|later, earlier| later.1 == earlier.1);
    pieces
}

/// The clip of `track` of `timeline` of `project` that lies across frame `at` or begins there.
fn clip_across(project: &Project, timeline: &str, track: &str, at: i64) -> Option<Id> {
    let timeline = timeline_in(project, timeline)?;
    let track = timeline.tracks.iter().find(|found| found.id == track)?;
    track
        .clips
        .iter()
        .find(|clip| clip.start <= at && at < clip.end())
        .map(|clip| clip.id.clone())
}

/// Keep the edit unless the selected angle is already active. Other refusals, including
/// an unavailable track for that angle, must still stop the job.
///
/// # Errors
/// The edit is refused (`failed`).
fn made(project: &mut Project, edit: Edit, edits: &mut Vec<Edit>) -> Result<(), JobFailure> {
    match expand(project, edit.clone()) {
        Ok(_) => {
            edits.push(edit);
            Ok(())
        }
        Err(EditError::Op(clavilux_model::OpError::OutOfRange {
            what: "angle_unchanged",
        })) => Ok(()),
        Err(error) => Err(failed(format!("the cut could not be made: {error}"))),
    }
}

/// The edits that cut clip `clip` of a multicam clip, on `track` of `timeline`, into `pieces`
/// (the frame of the timeline that each begins at and its angle), worked out on a copy of
/// `project` as the session works edits out (D27): the clip switched to the first piece's angle
/// where it shows another, then a `cut_angle` at each later piece, of the clip that lies across
/// its frame once the edits before it are made; `which` and the clips linked to them as the
/// edits take them. Each edit names the clips that those before it made, which the commit makes
/// again with the same ids, as its check holds the project to `project`.
///
/// # Errors
/// An edit is refused (a track locked, a clip in the way), or no clip lies across a cut.
fn worked_out(
    project: &Project,
    timeline: &str,
    track: &str,
    clip: &str,
    pieces: &[(i64, usize)],
    which: Which,
) -> Result<Vec<Edit>, JobFailure> {
    let mut copy = project.clone();
    let mut edits = Vec::new();
    let mut pieces = pieces.iter();
    if let Some(&(_, angle)) = pieces.next() {
        let edit = Edit::SwitchAngle {
            timeline: timeline.to_owned(),
            clips: vec![clip.to_owned()],
            angle,
            which,
            linked: true,
        };
        made(&mut copy, edit, &mut edits)?;
    }
    for &(at, angle) in pieces {
        let across = clip_across(&copy, timeline, track, at).ok_or_else(|| {
            failed(format!(
                "no clip of the multicam clip lies across frame {at} once the cuts before it \
                 are made"
            ))
        })?;
        let edit = Edit::CutAngle {
            timeline: timeline.to_owned(),
            clips: vec![across],
            at,
            angle,
            which,
            linked: true,
        };
        made(&mut copy, edit, &mut edits)?;
    }
    Ok(edits)
}

/// The job `smart_switch {timeline, clip, settings}` (spec §7.2, §13.7): the clip of a multicam
/// clip cut to the angle of whoever speaks, by `switch_angle` and `cut_angle` edits worked out on
/// the project as the job read it, one step. `{cuts, angles}`: the frames of the timeline cut
/// at, and the angle of each piece from the clip's first frame, by its place in the table of
/// angles.
///
/// # Errors
/// Fields that it does not take or settings out of their bounds (`job_fields`); a timeline or a
/// clip that is not there (`stale`); a clip of no multicam clip, or of one of fewer than two
/// angles of picture (`no_media`); one that plays backward or along speed points (`failed`);
/// `BlazeFace` or the face mesh not installed where the analysis is not fast (`model`); and
/// those of the `vad` series, the sound, the pictures and the edits.
pub fn run_smart_switch(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: SwitchFields = fields_of(params)?;
    let project = context.parts.state.blocking_lock().snapshot();
    let timeline =
        timeline_in(&project, &asked.timeline).ok_or_else(|| gone("timeline", &asked.timeline))?;
    let switched = switched(&project, timeline, &asked.clip).map_err(|mut failure| {
        if failure.reason == "failed" {
            failure.reason = "retimed";
        }
        failure
    })?;
    asked
        .settings
        .check(switched.multicam.angles.len())
        .map_err(refused_fields)?;
    let table = picture_angles(switched.multicam);
    if table.len() < 2 {
        return Err(JobFailure::new(
            "angles",
            format!(
                "the multicam clip of clip {} has fewer than two angles of picture to cut between",
                switched.clip.id
            ),
        ));
    }
    let settings = for_table(&asked.settings, &table);
    let ai = Arc::clone(&context.parts.ai);
    let pixels = Arc::clone(&context.parts.pixels);
    if !settings.fast {
        if let Some(model) = [FACES, MESH]
            .into_iter()
            .find(|model| !installed(&ai, model.id))
        {
            return Err(missing_model(model.id, &[]));
        }
    }
    let blocks = Blocks {
        rate: switched.container.rate,
        times: container_times(
            switched.clip,
            blocks_in(switched.clip.length, timeline.rate),
        ),
        step_us: scaled(BLOCK_US, switched.clip.speed),
    };
    let tracks = angle_tracks(switched.container, switched.multicam, &table);
    let cancel = context.cancel.clone();
    let faces = run_of(&ai, FACES, &cancel);
    let mesh = run_of(&ai, MESH, &cancel);
    let (faces_run, mesh_run): (Run<'_>, Run<'_>) = (&faces, &mesh);
    let looks = (!settings.fast).then_some((faces_run, mesh_run));
    let mut job = Job { context };
    let mut measured = measured_of(&mut job, &project, &tracks, &blocks, looks)?;
    share_speech(&mut job, &project, &switched, &blocks, &mut measured)?;
    let speakers = speakers_of(&pixels, &project, &tracks, &blocks);
    let pictures = available_pictures(&tracks, &blocks);
    let segments = switch::plan_available(&measured, &speakers, &settings, &pictures);
    let pieces = pieces_of(&segments, &table, switched.clip, timeline.rate);
    let which = match settings.switch {
        switch::Which::Video => Which::Video,
        switch::Which::Both => Which::Both,
    };
    let edits = worked_out(
        &project,
        &asked.timeline,
        switched.track,
        &switched.clip.id,
        &pieces,
        which,
    )?;
    let changes = edits
        .iter()
        .map(value_of)
        .collect::<Result<Vec<Value>, JobFailure>>()?;
    let cuts: Vec<i64> = pieces.iter().skip(1).map(|piece| piece.0).collect();
    let angles: Vec<usize> = pieces.iter().map(|piece| piece.1).collect();
    let read = Arc::clone(&project);
    let affected = [asked.timeline.clone(), switched.container.id.clone()];
    Ok(JobOutcome {
        changes,
        check: Box::new(move |now: &Project| {
            now.next_id == read.next_id
                && affected.iter().all(|id| {
                    now.timelines.iter().find(|t| t.id == *id)
                        == read.timelines.iter().find(|t| t.id == *id)
                })
        }),
        result: json!({ "cuts": cuts, "angles": angles }),
        unrecorded: false,
    })
}

fn share_speech(
    job: &mut Job<'_, '_>,
    project: &Project,
    switched: &Switched<'_>,
    blocks: &Blocks,
    measured: &mut [Measured],
) -> Result<(), JobFailure> {
    // Share a time-aligned speech bed only with cameras without usable audio.
    let mut shared = vec![Heard::default(); blocks.times.len()];
    let mut combine = |heard: &[Heard]| {
        for (best, item) in shared.iter_mut().zip(heard) {
            if item.speech > best.speech {
                *best = *item;
            }
        }
    };
    for camera in measured.iter() {
        combine(&camera.heard);
    }
    if measured
        .iter()
        .any(|camera| !camera.heard.iter().any(|h| h.speech >= switch::SURE))
    {
        let mut readers = Readers::default();
        for angle in &switched.multicam.angles {
            if angle.video.is_some() {
                continue;
            }
            if let Some(track) = track_in(switched.container, angle.audio.as_ref()) {
                combine(&heard_of(job, project, track, blocks, &mut readers)?);
            }
        }
    }
    if !shared.iter().any(|item| item.speech >= switch::SURE) {
        return Err(JobFailure::new(
            "no_speech",
            "No usable speech was found on any multicam track.",
        ));
    }
    for camera in measured {
        if !camera.heard.iter().any(|h| h.speech >= switch::SURE) {
            camera.heard.clone_from(&shared);
        }
    }
    Ok(())
}

fn available_pictures(tracks: &[AngleTracks<'_>], blocks: &Blocks) -> Vec<Vec<bool>> {
    tracks
        .iter()
        .map(|angle| {
            angle.picture.map_or_else(
                || vec![false; blocks.times.len()],
                |track| {
                    places(track, blocks.rate, &blocks.times)
                        .iter()
                        .map(Option::is_some)
                        .collect()
                },
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The lanes and the series
// ---------------------------------------------------------------------------------------------

/// The lane of a job of this module (spec §7.3): `reframe` runs where D-FINE-N runs (the card
/// where its sessions run there), `smart_switch` on the processor.
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    let reframe = params.get("kind").and_then(Value::as_str) == Some(REFRAME);
    if reframe && parts.ai.device_of(OBJECTS.id) == Device::Gpu {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// The series that a job of `params` makes, by media id: none. Smart Reframe reads the `scene`
/// series of its clips' media and `SmartSwitch` the `vad` series of its angles' media, which
/// the jobs `scene_cuts` and `transcribe` make and tell.
///
/// # Errors
/// None.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of every kind's series_ids (spec §7.9)"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    //! Bounds worked out by hand, not run yet:
    //!
    //! | test | bound | worked out |
    //! |---|---|---|
    //! | the subject in the middle | within half a pixel of the middle of the timeline | the subject goes on a line, which the pan's keys hold at every frame between them |
    //! | the subject at the edge | the picture's left edge within 1e-6 of the timeline's | the window held at half its width from the edge |
    //! | the levels | within 0.01 dB of −9.03 dB | a sine of amplitude 0.5: RMS 0.5 / √2 |

    #![allow(
        clippy::float_cmp,
        reason = "shares, levels and probabilities that floats hold exactly, compared to the bit"
    )]

    use clavilux_compose::geometry;
    use clavilux_model::shared::shared;
    use clavilux_model::{Angle, Shared, SyncBy, Time};

    use super::*;

    /// The window of a picture of 16:9 on a timeline of 9:16.
    const CANVAS: (f64, f64) = (1080.0, 1920.0);
    const SHOWN: (f64, f64) = (1920.0, 1080.0);

    /// A person whose middle is at `middle` across and in the middle down.
    fn person(middle: f64) -> Found {
        Found {
            class: Class::Person,
            rect: [middle - 0.05, 0.25, 0.1, 0.5],
            score: 0.9,
        }
    }

    /// Where the compositor puts the point `point` (shares of the picture) of a clip placed by
    /// `x`, `y` and `scale` at source frame `frame`, on the timeline of [`CANVAS`].
    fn on_timeline(x: &Param, y: &Param, scale: f64, frame: i64, point: [f64; 2]) -> (f64, f64) {
        let fitted = geometry::fit(CANVAS, SHOWN);
        let at = frame as f64;
        let placed = geometry::Transform {
            x: x.value_at(at),
            y: y.value_at(at),
            scale,
            rotation: 0.0,
        };
        geometry::placement(CANVAS, fitted, &placed)
            .apply((point[0] * fitted.0, point[1] * fitted.1))
    }

    #[test]
    fn a_wide_clip_on_an_upright_timeline_keeps_a_moving_subject_in_the_middle_of_the_timeline() {
        let window = Window::of(CANVAS, SHOWN).expect("a window");
        let frames = reframe::sample_frames([0, 99], 25.0, reframe::PER_SECOND);
        // A person walking right, its middle from a quarter to three quarters of the width.
        let middle_at = |frame: i64| 0.25 + 0.5 * frame as f64 / 99.0;
        let samples: Vec<Sample> = frames
            .iter()
            .map(|&frame| Sample {
                frame,
                found: vec![person(middle_at(frame))],
            })
            .collect();
        let plan = reframe::planned(&window, &frames, &reframe::subject(&samples), 25.0);
        assert_eq!(plan.path, reframe::Path::Pan);
        let keys = reframe::keys(&window, std::slice::from_ref(&plan));
        let (x, y) = params_of(&keys);
        // The height is the whole picture's: the window cannot go up or down.
        assert_eq!(y, Param::Fixed(0.0));
        for frame in 0..=93 {
            let (across, down) = on_timeline(&x, &y, window.scale, frame, [middle_at(frame), 0.5]);
            assert!((across - CANVAS.0 / 2.0).abs() < 0.5, "{across} at {frame}");
            assert!((down - CANVAS.1 / 2.0).abs() < 0.5, "{down} at {frame}");
        }
    }

    #[test]
    fn a_subject_at_the_edge_holds_the_window_at_the_edge_and_the_picture_covers_the_timeline() {
        let window = Window::of(CANVAS, SHOWN).expect("a window");
        let frames = reframe::sample_frames([0, 49], 25.0, reframe::PER_SECOND);
        let samples: Vec<Sample> = frames
            .iter()
            .map(|&frame| Sample {
                frame,
                found: vec![person(0.06)],
            })
            .collect();
        let plan = reframe::planned(&window, &frames, &reframe::subject(&samples), 25.0);
        assert_eq!(plan.path, reframe::Path::Still);
        let keys = reframe::keys(&window, std::slice::from_ref(&plan));
        assert_eq!(keys.len(), 1);
        let (x, y) = params_of(&keys);
        let (left, top) = on_timeline(&x, &y, window.scale, 0, [0.0, 0.0]);
        let (right, bottom) = on_timeline(&x, &y, window.scale, 0, [1.0, 1.0]);
        assert!(left.abs() < 1e-6, "{left}");
        assert!(right >= CANVAS.0 && top <= 1e-6 && bottom >= CANVAS.1 - 1e-6);
        // The subject is left of the middle, as far as the window can go.
        let (subject, _) = on_timeline(&x, &y, window.scale, 0, [0.06, 0.5]);
        assert!(subject < CANVAS.0 / 2.0);
    }

    #[test]
    fn the_keys_are_set_by_set_clip_keys_the_fill_once_and_an_axis_that_cannot_move_as_a_number() {
        let window = Window::of(CANVAS, SHOWN).expect("a window");
        let keys = [
            reframe::Place {
                frame: 0,
                x: 0.25,
                y: 0.0,
                hold: false,
            },
            reframe::Place {
                frame: 12,
                x: -0.125,
                y: 0.0,
                hold: true,
            },
        ];
        let changes = keyed_changes("t1", "c1", &window, &keys).expect("changes");
        let ops: Vec<Op> = changes
            .into_iter()
            .map(|change| serde_json::from_value(change).expect("an operation"))
            .collect();
        let set = |path: &str, param: Param| Op::SetClipKeys {
            timeline: "t1".into(),
            id: "c1".into(),
            path: path.into(),
            param,
        };
        let keyed = Param::Keys(vec![
            Key {
                frame: 0,
                value: 0.25,
                interp: Interp::Linear,
            },
            Key {
                frame: 12,
                value: -0.125,
                interp: Interp::Hold,
            },
        ]);
        assert_eq!(
            ops,
            [
                set("transform.scale", Param::Fixed(window.scale)),
                set("transform.x", keyed),
                set("transform.y", Param::Fixed(0.0)),
            ]
        );
        assert_eq!(params_of(&[]), (Param::Fixed(0.0), Param::Fixed(0.0)));
    }

    #[test]
    fn an_object_is_auto_or_a_box_cut_to_the_picture_at_a_frame() {
        assert_eq!(object_of(&json!({"auto": {}})), Ok(Object::Auto));
        assert_eq!(
            object_of(&json!({"box": [0.75, -0.25, 0.5, 0.5], "frame": 12})),
            Ok(Object::Reference {
                rect: [0.75, 0.0, 0.25, 0.25],
                frame: 12
            })
        );
        for refused in [
            json!({"auto": {"x": 1}}),
            json!({"auto": {}, "frame": 3}),
            json!({"box": [0.0, 0.0, 0.0, 0.5], "frame": 0}),
            json!({"box": [1.5, 0.0, 0.5, 0.5], "frame": 0}),
            json!({"box": [0.0, 0.0, 1.0, 1.0]}),
            json!("auto"),
        ] {
            let reason = object_of(&refused).map_err(|failure| failure.reason);
            assert_eq!(reason, Err("job_fields"), "{refused}");
        }
    }

    /// A run of a model of the tests: it is never run where these tests reach it.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the signature of a run of a model"
    )]
    fn never(_: Vec<Input>) -> Result<Vec<Output>, InferError> {
        Err(InferError::Run("a run of the tests".to_owned()))
    }

    /// The runs of Smart Reframe, each [`never`].
    fn runs() -> Runs<'static> {
        Runs {
            objects: &never,
            faces: &never,
            pose_detector: &never,
            pose_landmarks: &never,
            salient: &never,
            boxes: &never,
            predictor: Graphs {
                vision: &never,
                attention: &never,
                decoder: &never,
                memory: &never,
            },
        }
    }

    #[test]
    fn auto_finds_things_by_dfine_else_by_the_pose_else_the_salient_part_and_faces_beside() {
        let all = detectors_of(&|_: &str| true, runs()).expect("detectors");
        assert!(matches!(all.things, Things::Objects(_)));
        assert!(all.faces.is_some());
        let pose = detectors_of(&|model: &str| model == "pose_full", runs()).expect("detectors");
        assert!(matches!(pose.things, Things::People { .. }));
        assert!(pose.faces.is_none());
        let salient =
            detectors_of(&|model: &str| model == "birefnet_lite", runs()).expect("detectors");
        assert!(matches!(salient.things, Things::Salient(_)));
        let none = detectors_of(&|model: &str| model == "blazeface_full", runs()).map(|_| ());
        assert_eq!(
            none,
            Err(JobFailure {
                reason: "model",
                message: "the model dfine_n is not installed".to_owned(),
                result: Some(json!({"model": "dfine_n", "or": ["pose_full", "birefnet_lite"]})),
            })
        );
        // A person of COCO is a person; any other class another thing.
        let object = |class| dfine::Object {
            class,
            rect: [0.25, 0.5, 0.25, 0.125],
            score: 0.5,
        };
        assert_eq!(object_found(&object(0)).class, Class::Person);
        assert_eq!(object_found(&object(2)).class, Class::Other);
        assert_eq!(object_found(&object(2)).rect, [0.25, 0.5, 0.25, 0.125]);
        assert_eq!(
            in_shares([64.0, 36.0, 320.0, 180.0], (640.0, 360.0)),
            [0.1, 0.1, 0.5, 0.5]
        );
    }

    #[test]
    fn the_box_is_followed_away_from_its_frame_both_ways_backward_in_runs_read_forward() {
        let wanted = [0, 6, 12];
        assert_eq!(
            way_frames(true, 10, [0, 14], &wanted, true),
            [11, 12, 13, 14]
        );
        assert_eq!(way_frames(false, 3, [0, 14], &wanted, true), [2, 1, 0]);
        assert_eq!(way_frames(true, 10, [0, 14], &wanted, false), [12]);
        assert_eq!(way_frames(false, 10, [0, 14], &wanted, false), [6, 0]);
        let frames: Vec<i64> = (0..40).rev().collect();
        let runs = backward_runs(&frames);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0], &frames[..16]);
        assert_eq!(runs[2], &frames[32..]);
        let (first, second, third): (&[i64], &[i64], &[i64]) = (&[9, 8], &[5, 4], &[2]);
        assert_eq!(backward_runs(&[9, 8, 5, 4, 2]), [first, second, third]);
        assert_eq!(backward_runs(&[]), [] as [&[i64]; 0]);
    }

    #[test]
    fn the_box_follows_the_corners_still_found_and_is_lost_with_them() {
        let rect = [0.25, 0.25, 0.5, 0.5];
        let size = (100.0, 100.0);
        let start = corners(rect, size);
        assert_eq!(
            start,
            [[25.0, 25.0], [75.0, 25.0], [25.0, 75.0], [75.0, 75.0]]
        );
        // Two corners found 25 right and 50 down, two lost.
        let now = [Some([50.0, 75.0]), None, Some([50.0, 125.0]), None];
        assert_eq!(
            shifted(rect, &start, &now, size),
            Some([0.5, 0.75, 0.5, 0.5])
        );
        assert_eq!(shifted(rect, &start, &[None; 4], size), None);
        // A corner at the edge of the picture is held within it.
        assert_eq!(corners([0.5, 0.5, 0.5, 0.5], size)[3], [99.0, 99.0]);
    }

    #[test]
    fn the_blocks_of_a_multicam_clip_find_the_time_of_the_media_of_each_angle() {
        let rate = Rate { num: 25, den: 1 };
        // A piece of a multicam clip of 25 frames a second from two seconds into it.
        let piece = Clip::of_nested(
            "c1",
            "t2",
            "V1",
            Time {
                ticks: 51_200,
                scale: 25_600,
            },
            0,
            10,
        );
        assert_eq!(
            container_times(&piece, 3),
            [2_000_000, 2_100_000, 2_200_000]
        );
        assert_eq!(blocks_in(250, rate), 100);
        assert_eq!(blocks_in(1, Rate { num: 24, den: 1 }), 1);
        // A clip of media from a second into it, on the angle's track from its second second.
        let track = Track::new("A1", TrackKind::Audio).with_clips(vec![Clip::of_media(
            "k1",
            "m1",
            Time {
                ticks: 15_360,
                scale: 15_360,
            },
            25,
            100,
        )]);
        assert_eq!(
            places(&track, rate, &[500_000, 2_000_000, 5_100_000]),
            [None, Some((0, 2_000_000)), None]
        );
        assert_eq!(frames_of_blocks(5, rate), 13);
        assert_eq!(
            frames_of_blocks(
                10,
                Rate {
                    num: 30_000,
                    den: 1001
                }
            ),
            30
        );
        assert_eq!(frame_at(-1, rate), -1);
        let places = [Some((0, 0)), Some((0, 1)), None, Some((0, 3)), Some((1, 4))];
        assert_eq!(runs_of(&places), [(0, 0, 2), (0, 3, 1), (1, 4, 1)]);
    }

    /// A sound of a sine of amplitude a half, of four samples a period, however long asked; it
    /// counts the reads.
    struct Tone {
        reads: usize,
    }

    impl Hearing for Tone {
        fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure> {
            self.reads += 1;
            let period = [0.0, 0.5, 0.0, -0.5];
            Ok((0..samples_between(from_us, to_us))
                .map(|n| period[n % 4])
                .collect())
        }
    }

    #[test]
    fn the_level_of_a_block_is_the_rms_of_its_tenth_of_a_second_in_decibels() {
        let mut tone = Tone { reads: 0 };
        let starts: Vec<i64> = (0..700).map(|block| block * BLOCK_US).collect();
        let levels = levels_of(&mut tone, &starts, BLOCK_US).expect("levels");
        assert_eq!(levels.len(), 700);
        let wanted = 20.0 * (0.5_f64 / 2.0_f64.sqrt()).log10();
        assert!(
            levels.iter().all(|level| (level - wanted).abs() < 0.01),
            "{levels:?}"
        );
        // Read a minute at a time.
        assert_eq!(tone.reads, 2);
        assert_eq!(level_db(&[]), switch::FLOOR_DB);
        assert_eq!(level_db(&[0.0; 1600]), switch::FLOOR_DB);
    }

    #[test]
    fn the_speech_of_a_block_is_the_mean_of_the_vad_items_over_it() {
        assert_eq!(vad_items(0, BLOCK_US), 0..=3);
        assert_eq!(vad_items(100_000, BLOCK_US), 3..=6);
        assert_eq!(vad_items(-40_000, BLOCK_US), -2..=1);
        assert_eq!(mean_speech(&[255, 0, 255, 0]), 0.5);
        assert_eq!(mean_speech(&[]), 0.0);
    }

    /// A face of `BlazeFace` `height` pixels high.
    fn face(height: f32) -> FaceBox {
        FaceBox {
            rect: [10.0, 10.0, height * 0.8, height],
            score: 0.9,
            points: [[0.0; 2]; 6],
        }
    }

    #[test]
    fn what_an_angle_shows_is_its_faces_the_largest_and_the_gap_of_its_lips() {
        let mut points = vec![[0.0_f32; 3]; 478];
        points[13] = [50.0, 10.0, 0.0];
        points[14] = [50.0, 30.0, 0.0];
        let mesh = Mesh {
            points,
            presence: 1.0,
        };
        let seen = seen_of(400, &[face(50.0), face(100.0)], Some(&mesh));
        assert_eq!(
            seen,
            Seen {
                faces: 2,
                largest: 0.25,
                gap: Some(0.2)
            }
        );
        assert_eq!(seen_of(400, &[], None), Seen::default());
        assert_eq!(lips_gap(&mesh, 0.0), None);
    }

    /// A word said from `start_us` to `end_us` by `speaker`.
    fn word(start_us: i64, end_us: i64, speaker: Option<&str>) -> Word {
        Word {
            start_us,
            end_us,
            text: "word".to_owned(),
            confidence: 1.0,
            joined: false,
            silence: false,
            deleted: false,
            speaker: speaker.map(str::to_owned),
        }
    }

    #[test]
    fn speakers_are_those_of_the_word_at_each_block_numbered_in_the_order_first_heard() {
        let words = [
            word(0, 1_000_000, Some("sp-a")),
            word(1_000_000, 2_000_000, Some("sp-b")),
            word(2_000_000, 2_500_000, None),
        ];
        assert_eq!(
            speaker_at(&words, 500_000).map(String::as_str),
            Some("sp-a")
        );
        assert_eq!(
            speaker_at(&words, 1_000_000).map(String::as_str),
            Some("sp-b")
        );
        assert_eq!(speaker_at(&words, 2_200_000), None);
        assert_eq!(speaker_at(&words, 3_000_000), None);
        let heard = [
            Some("sp-b".to_owned()),
            Some("sp-a".to_owned()),
            None,
            Some("sp-b".to_owned()),
        ];
        assert_eq!(numbered(&heard), [Some(0), Some(1), None, Some(0)]);
    }

    #[test]
    fn runs_of_blocks_become_pieces_at_frames_of_the_timeline_merged_where_they_meet() {
        let rate = Rate { num: 25, den: 1 };
        let clip = Clip::of_nested(
            "c1",
            "t2",
            "V1",
            Time {
                ticks: 0,
                scale: 25_600,
            },
            100,
            250,
        );
        let run = |from: usize, to: usize, angle: usize| Segment { from, to, angle };
        // The angles of the cut are the first and the third of the table.
        let table = [0, 2];
        let segments = [run(0, 30, 0), run(30, 31, 1), run(31, 100, 0)];
        assert_eq!(
            pieces_of(&segments, &table, &clip, rate),
            [(100, 0), (175, 2), (178, 0)]
        );
        // At five frames a second two blocks are a frame: runs that begin at one frame merge.
        let slow = Rate { num: 5, den: 1 };
        let segments = [run(0, 3, 0), run(3, 4, 1), run(4, 10, 0)];
        assert_eq!(pieces_of(&segments, &table, &clip, slow), [(100, 0)]);
        // A run that begins past the clip's end is left out.
        let segments = [run(0, 1000, 1), run(1000, 1001, 0)];
        assert_eq!(pieces_of(&segments, &table, &clip, rate), [(100, 2)]);
    }

    /// The sample with a second media `m2` like `m1`; a multicam clip `t2` of two angles, `m1` on
    /// its tracks V1 and A1 and `m2` on V2 and A2, each from its start, and a third angle of sound
    /// alone; and on the sample's timeline a clip of it of 250 frames, its picture `c1` on V1
    /// showing the first angle and its sound `c2` on A1, linked.
    fn multicam_project() -> Project {
        let mut project = Project::sample();
        let mut second = Media::clone(&project.media[0]);
        "m2".clone_into(&mut second.id);
        project.media.push(Shared::new(second));
        let rate = Rate { num: 25, den: 1 };
        let at_start = Time {
            ticks: 0,
            scale: 15_360,
        };
        let of = |id: &str, media: &str| Clip::of_media(id, media, at_start, 0, 250);
        let mut container = Timeline::new("t2", "Interview", rate);
        container.tracks = shared(vec![
            Track::new("V1", TrackKind::Video).with_clips(vec![of("k1", "m1")]),
            Track::new("V2", TrackKind::Video).with_clips(vec![of("k2", "m2")]),
            Track::new("A1", TrackKind::Audio).with_clips(vec![of("k3", "m1")]),
            Track::new("A2", TrackKind::Audio).with_clips(vec![of("k4", "m2")]),
            Track::new("A3", TrackKind::Audio).with_clips(vec![of("k5", "m1")]),
        ]);
        let angle = |name: &str, video: Option<&str>, audio: &str| Angle {
            name: name.to_owned(),
            video: video.map(str::to_owned),
            audio: Some(audio.to_owned()),
        };
        container.multicam = Some(Multicam {
            angles: vec![
                angle("Angle 1", Some("V1"), "A1"),
                angle("Angle 2", Some("V2"), "A2"),
                angle("Recorder", None, "A3"),
            ],
            sync: SyncBy::In,
            bin: None,
        });
        project.timelines.push(Shared::new(container));
        let nested = Time {
            ticks: 0,
            scale: 25 * 1024,
        };
        let mut picture = Clip::of_nested("c1", "t2", "V1", nested, 0, 250);
        picture.link = Some("l1".into());
        let mut sound = Clip::of_nested("c2", "t2", "A1", nested, 0, 250);
        sound.link = Some("l1".into());
        let timeline = Shared::make_mut(&mut project.timelines[0]);
        timeline.tracks = shared(vec![
            Track::new("V1", TrackKind::Video).with_clips(vec![picture]),
            Track::new("A1", TrackKind::Audio).with_clips(vec![sound]),
        ]);
        project.next_id = 10;
        project
    }

    /// The track that each clip of track `at` of the first timeline of `project` shows, by the
    /// frame that it begins at.
    fn shown_on(project: &Project, at: usize) -> Vec<(i64, String)> {
        project.timelines[0].tracks[at]
            .clips
            .iter()
            .map(|clip| {
                let track = clip.nested().map_or("", |(_, track)| track.as_str());
                (clip.start, track.to_owned())
            })
            .collect()
    }

    #[test]
    fn the_cuts_worked_out_on_the_snapshot_name_the_pieces_that_the_cuts_before_them_made() {
        let project = multicam_project();
        let pieces = [(0, 1), (75, 0), (150, 1)];
        let edits = worked_out(&project, "t1", "V1", "c1", &pieces, Which::Video).expect("edits");
        assert_eq!(edits.len(), 3, "{edits:?}");
        let Edit::SwitchAngle { clips, angle, .. } = &edits[0] else {
            panic!("a switch first: {:?}", edits[0]);
        };
        assert_eq!(
            (clips.as_slice(), *angle),
            (["c1".to_owned()].as_slice(), 1)
        );
        let Edit::CutAngle { clips, at, .. } = &edits[1] else {
            panic!("a cut second: {:?}", edits[1]);
        };
        assert_eq!((clips.as_slice(), *at), (["c1".to_owned()].as_slice(), 75));
        let Edit::CutAngle { clips, at, .. } = &edits[2] else {
            panic!("a cut third: {:?}", edits[2]);
        };
        assert_eq!(*at, 150);
        // The third names the piece that the second made, which the project read has not.
        let made = &clips[0];
        assert_ne!(made, "c1");
        assert!(clip_in(&project.timelines[0], made).is_none(), "{made}");
        // Applied as the commit applies them, to the project as it was read.
        let mut applied = project.clone();
        for edit in edits {
            expand(&mut applied, edit).expect("applied");
        }
        let at = |start: i64, track: &str| (start, track.to_owned());
        assert_eq!(
            shown_on(&applied, 0),
            [at(0, "V2"), at(75, "V1"), at(150, "V2")]
        );
        // Video Only: the sound is cut with the picture and keeps its angle.
        assert_eq!(
            shown_on(&applied, 1),
            [at(0, "A1"), at(75, "A1"), at(150, "A1")]
        );
        // Video and Audio: the sound follows.
        let both = worked_out(&project, "t1", "V1", "c1", &pieces, Which::Both).expect("edits");
        let mut applied = project.clone();
        for edit in both {
            expand(&mut applied, edit).expect("applied");
        }
        assert_eq!(
            shown_on(&applied, 1),
            [at(0, "A2"), at(75, "A1"), at(150, "A2")]
        );
    }

    #[test]
    fn a_clip_that_shows_the_first_angle_already_is_cut_without_a_switch() {
        let project = multicam_project();
        let edits = worked_out(
            &project,
            "t1",
            "V1",
            "c1",
            &[(0, 0), (100, 1)],
            Which::Video,
        )
        .expect("edits");
        assert_eq!(edits.len(), 1);
        assert!(matches!(
            edits[0],
            Edit::CutAngle {
                at: 100,
                angle: 1,
                ..
            }
        ));
        let none = worked_out(&project, "t1", "V1", "c1", &[(0, 0)], Which::Video).expect("edits");
        assert_eq!(none, [] as [Edit; 0]);
        // Angle 2 has sound only. Its refusal must not be mistaken for an active angle.
        let failure = worked_out(&project, "t1", "V1", "c1", &[(0, 2)], Which::Video).unwrap_err();
        assert_eq!(failure.reason, "failed");
    }

    /// The reason that `result` failed with, if it did.
    fn reason_of(result: Result<Switched<'_>, JobFailure>) -> Result<(), &'static str> {
        result.map(|_| ()).map_err(|failure| failure.reason)
    }

    #[test]
    fn the_clip_cut_is_the_picture_of_a_multicam_clip_and_its_angles_of_picture_are_the_cut_s() {
        let project = multicam_project();
        let timeline = &project.timelines[0];
        // The sound names the picture linked to it.
        let found = switched(&project, timeline, "c2").expect("switched");
        assert_eq!((found.clip.id.as_str(), found.track.as_str()), ("c1", "V1"));
        assert_eq!(found.container.id, "t2");
        let table = picture_angles(found.multicam);
        assert_eq!(table, [0, 1]);
        let tracks = angle_tracks(found.container, found.multicam, &table);
        let names: Vec<(Option<&str>, Option<&str>)> = tracks
            .iter()
            .map(|one| {
                (
                    one.sound.map(|track| track.id.as_str()),
                    one.picture.map(|track| track.id.as_str()),
                )
            })
            .collect();
        assert_eq!(names, [(Some("A1"), Some("V1")), (Some("A2"), Some("V2"))]);
        let settings = Settings {
            wide: vec![2, 1],
            ..Settings::default()
        };
        assert_eq!(for_table(&settings, &table).wide, [1]);
        assert_eq!(reason_of(switched(&project, timeline, "c9")), Err("stale"));
        // A clip of media is of no multicam clip.
        let plain = Project::sample();
        assert_eq!(
            reason_of(switched(&plain, &plain.timelines[0], "c1")),
            Err("no_media")
        );
    }

    #[test]
    fn a_job_takes_its_fields_and_the_settings_left_out_are_their_defaults() {
        let asked: SwitchFields =
            fields_of(&json!({"kind": "smart_switch", "timeline": "t1", "clip": "c1"}))
                .expect("fields");
        assert_eq!(asked.settings, Settings::default());
        let asked: SwitchFields = fields_of(&json!({
            "kind": "smart_switch", "timeline": "t1", "clip": "c1", "settings": {"fast": true}
        }))
        .expect("fields");
        assert!(asked.settings.fast);
        let refused =
            fields_of::<SwitchFields>(&json!({"timeline": "t1", "clip": "c1", "angle": 2}));
        assert_eq!(
            refused.map(|_| ()).map_err(|failure| failure.reason),
            Err("job_fields")
        );
        let asked: ReframeFields = fields_of(&json!({
            "kind": "reframe", "timeline": "t1", "clips": ["c1"], "object": {"auto": {}}
        }))
        .expect("fields");
        assert_eq!(asked.clips, ["c1"]);
    }

    #[test]
    fn the_reframe_is_applied_where_the_clips_and_the_timeline_are_as_read() {
        let project = Project::sample();
        let clip = &project.timelines[0].tracks[0].clips[0];
        let read = vec![(clip.id.clone(), clip.source.clone(), clip.transform.clone())];
        assert!(still_as_read(&project, "t1", (1920, 1080), &read));
        assert!(!still_as_read(&project, "t1", (1080, 1920), &read));
        let mut moved = project.clone();
        let timeline = Shared::make_mut(&mut moved.timelines[0]);
        let track = Shared::make_mut(&mut timeline.tracks[0]);
        Shared::make_mut(&mut track.clips[0]).transform.x = Param::Fixed(0.25);
        assert!(!still_as_read(&moved, "t1", (1920, 1080), &read));
        assert!(!still_as_read(&project, "t9", (1920, 1080), &read));
    }
}
