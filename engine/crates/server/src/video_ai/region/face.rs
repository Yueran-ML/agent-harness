//! Face Refinement (video spec §16.2, Reference Manual 20 pp. 3535–3542): the method
//! `face.detect` (Detect Faces in Frame), the job `face_track`, which follows the face chosen
//! through the source frames that its clip shows and keeps its mesh as the series `face`, and the
//! planes of the effect (`FaceRegions`, `FaceDetail`) made of that mesh at a frame.
//!
//! # Detecting
//!
//! `face.detect {timeline, clip, frame}` finds the faces of the clip's picture at a frame of its
//! timeline (as `video.nr_analyze` takes one: the source frame that the clip shows there is read)
//! by `BlazeFace` (full range) on the whole picture and on 2 × 2 tiles of it, and gives each
//! face's box in shares of the upright picture, the surest first. The face chosen (`FacePick`),
//! the corrections by hand and the job name source frames. `BlazeFace` and Face Mesh are within
//! their cards' scope here: no one is identified (D30).
//!
//! # Tracking
//!
//! The job reads the pictures of the clip's media (at most [`LONG_SIDE`] on their long side,
//! colour managed, of the proxy where there is one: its frames are the original's), and follows
//! the face as `MediaPipe`'s face landmarker follows one in a video (research §3.18; read, not
//! copied):
//!
//! - the face at the frame that the job starts at is the one that the series holds there; else
//!   the one that the detector finds there nearest the face that the series holds beside it, or
//!   nearest the point that chose it (`face`), and its mesh is made of the detector's box;
//! - at each frame after it, the mesh is found in a square of the picture made of the mesh of
//!   the frame before (its box, levelled by the outer corners of the eyes, one and a half times
//!   as large: `face_mesh::landmarks` of a box made of the mesh), and every [`REDETECT`] frames of
//!   the box that the detector finds where the face is, so that it does not drift;
//! - a frame whose mesh finds no face (its presence below a half) keeps the mesh before it to
//!   look in; [`LOST`] such frames running, and the face is lost: the detector looks for it at
//!   each frame, nearest where it was last, until it is found again.
//!
//! The meshes are smoothed of zero phase (`clavilux_ai::vision::mesh::smooth`: the head's pose
//! more than the places about it, so that blinks and the shapes of words are kept, gaps of two
//! frames filled) and written to the series once [`REACH`] frames past them are tracked, each
//! frame once, with the frames held about them as their context; so what a job cancelled or
//! failed has made is kept, and a job asked again goes on from it: `forward`, `reverse` and
//! `both` pass over what the series holds, going on from the last frame held; `one_forward`,
//! `one_reverse` and `frame` make their frames again, `frame` finding the face anew.
//!
//! A frame of the series is `u8` presence × 255 (0 where the face was not found), then the 478
//! points' x, y (shares of the upright picture) and z (shares of its height) as `f32` LE (spec
//! §6.3). Its settings: the models, their versions and the device of the mesh, the size of the
//! pictures, the smoothing's version, the face chosen and the generation.
//!
//! # Planes
//!
//! The plane of a node's Face Refinement at a frame is made of the frame's mesh (where the
//! series holds a face there) with the corrections by hand laid over it
//! (`mesh::keyed`, `mesh::laid`): both planes at once, long side [`PLANE_SIDE`], by
//! `mesh::regions` (the face's region as Skin Isolation's Region Size and Softness draw it), and
//! kept in memory by ids that are digests of the series' key, the frame, the frame's item, the
//! corrections and those settings. A frame that no track reached, or where the face was not found
//! and no correction places every landmark, has none (`Off`, in a preview as in an export: a
//! track is made only when it is asked).

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    reason = "pictures are measured in floats and their samples counted back in whole numbers, far \
              below where a float loses one; the faces, the face and its points are named alike"
)]

use std::collections::VecDeque;
use std::sync::Arc;

use clavilux_ai::ranges::Ranges;
use clavilux_ai::vision::mesh::{self, Limit, Point, POINTS};
use clavilux_compose::grade::effects::PlaneKind;
use clavilux_compose::plane::{Plane as Bitmap, PlaneFormat};
use clavilux_infer::models::{blazeface, face_mesh, FaceBox, Mesh, Run};
use clavilux_infer::{Cancel, InferError, Input, Output, Runtime};
use clavilux_model::grade::ai::{FacePick, FaceRefinement, NodeEffect};
use clavilux_model::grade::{Node, Target};
use clavilux_model::photo_analysis::mesh as landmark;
use clavilux_model::resolve::Content;
use clavilux_model::span;
use clavilux_model::{Clip, Footage, Id, Media, Project, Rate, Timeline};
use clavilux_pixels::Plane;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Kind, Reply};
use crate::video_ai::draw::Found;
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{Frames, FramesWant};
use crate::video_ai::planes::{self, PlaneAsk};
use crate::video_ai::store::{Encoding, Series, SeriesId, SeriesKey, StoreError};
use crate::video_ai::{Hooks, VideoParts};

// ---------------------------------------------------------------------------------------------
// The models, the series and the sizes
// ---------------------------------------------------------------------------------------------

/// A file of a model that runs (spec §8.2): the model's id and the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Model {
    id: &'static str,
    file: &'static str,
}

/// `BlazeFace` of full range: the faces of a picture.
const DETECTOR: Model = Model {
    id: "blazeface_full",
    file: "blaze_face_full_range.onnx",
};

/// The face mesh: the 478 points of a face.
const MESH: Model = Model {
    id: "face_mesh",
    file: "face_landmarks_detector.onnx",
};

/// The kind of the job.
const JOB: &str = "face_track";

/// The kind of the series of a track (spec §6.3).
const KIND: &str = "face";

/// The frames of a chunk of the series, and how its items are kept (spec §6.3).
const CHUNK: u32 = 256;
const ENCODING: Encoding = Encoding::Packed;

/// The method of Detect Faces in Frame.
const DETECT: &str = "face.detect";

/// What `face.detect` takes.
const DETECT_TAKES: &str = r#"{"timeline": "t1", "clip": "c1", "frame": 120}"#;

/// The stage that the progress of a track tells.
const TRACKING: &str = "tracking";

/// The long side of the pictures that the models are given, at most.
const LONG_SIDE: u32 = 960;

/// The long side of the planes of a face (spec §16.2).
const PLANE_SIDE: u32 = 1024;

/// Every how many frames the detector looks for the face that is followed (research §3.18).
const REDETECT: u32 = 10;

/// How many frames running whose mesh finds no face lose it (research §3.18).
const LOST: u32 = 2;

/// How many frames are read at once, forward, by a track going backward: then followed from the
/// last, so that a reader that reads on reads each once.
const BACKWARD: i64 = 8;

/// How many frames past a frame of a track, each way, its smoothing reaches: it is written once
/// as many are tracked past it, and they are its context.
const REACH: usize = 30;

/// How many frames a track makes at least between two writes of what it smoothed.
const FLUSH: usize = 64;

/// The version of the smoothing of tracks, in the settings of their series: raised where
/// `mesh::smooth` or what it is given changes, so that tracks made before are not taken for it.
const SMOOTHING: u32 = 1;

/// The least code of presence of an item that holds a face: a half.
const PRESENT: u8 = 128;

/// The grid of the tiles that the detector also looks at, and how much they overlap.
const TILES: u32 = 2;
const TILE_OVERLAP: f32 = 0.25;

/// The least that the box that the detector finds overlaps the box of the mesh followed (their
/// intersection over their union) to be taken for the face followed.
const MATCHED: f32 = 0.25;

/// What the pictures of a track are read as: at most [`LONG_SIDE`] on their long side, from the
/// proxy where there is one, colour managed.
fn wanted() -> FramesWant {
    FramesWant {
        long_side: LONG_SIDE,
        original: false,
        managed: true,
    }
}

/// The run of `model`'s file on the runtime `ai`, cancelled by `cancel`.
fn run_of<'a>(
    ai: &'a Runtime,
    model: Model,
    cancel: &'a Cancel,
) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + 'a {
    move |inputs| ai.run(model.id, model.file, inputs, cancel)
}

/// The series of the track of the face `pick` of `media`, of the generation `generation` (spec
/// §6.3): the one function that makes it, which the job, `video.series` and the planes ask.
fn series_id(ai: &Runtime, media: &Media, pick: &FacePick, generation: u32) -> SeriesId {
    let version = |model: Model| {
        ai.registry()
            .model(model.id)
            .map_or_else(String::new, |entry| entry.version.clone())
    };
    let settings = json!({
        "model": MESH.id,
        "version": version(MESH),
        "file": MESH.file,
        "detector": DETECTOR.id,
        "detector_version": version(DETECTOR),
        "device": ai.device_of(MESH.id),
        "size": LONG_SIDE,
        "smoothing": SMOOTHING,
        "face": {"frame": pick.frame, "point": pick.point},
        "generation": generation,
    });
    SeriesId::new(KIND, &media.identity.digest, settings)
}

// ---------------------------------------------------------------------------------------------
// Failures
// ---------------------------------------------------------------------------------------------

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of an engine's own job that gives way (spec §7.3; a track is never one, but the
/// context is asked as every kind asks it).
fn yielded() -> JobFailure {
    JobFailure::new("yielded", "the job gives way, and goes on later")
}

/// The failure of a job that names what the project has not (`missing`, as the jobs of Magic
/// Mask and Object Removal fail).
fn gone(what: &str, id: &str) -> JobFailure {
    JobFailure::new("missing", format!("there is no {what} {id}"))
}

/// The failure of a job of a node or a frame that it does not work on (`params`, as the jobs of
/// Magic Mask and Object Removal fail).
fn unusable(message: String) -> JobFailure {
    JobFailure::new("params", message)
}

/// The failure of a job whose pictures cannot be read (`failed`).
fn unread(message: String) -> JobFailure {
    JobFailure::new("failed", message)
}

/// The failure of a job of fields that it does not take.
fn refused_fields(message: String) -> JobFailure {
    JobFailure::new("job_fields", message)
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
fn inferred(error: &InferError) -> JobFailure {
    JobFailure::new(error.reason(), error.to_string())
}

/// The failure of a job that needs `model`, which is not installed for the device that it runs
/// on: the page offers to download it (spec §7.1).
fn missing_model(model: &str) -> JobFailure {
    JobFailure {
        reason: "model",
        message: format!("the model {model} is not installed"),
        result: Some(json!({ "model": model })),
    }
}

/// The failure of a track of a node whose face is not chosen yet.
fn no_pick() -> JobFailure {
    JobFailure::new(
        "no_face",
        "no face is chosen: Detect Faces in Frame, and choose one, before it is tracked",
    )
}

/// The failure of a track that finds no face where it starts.
fn no_face(frame: i64) -> JobFailure {
    JobFailure {
        reason: "no_face",
        message: format!("no face is found at frame {frame}"),
        result: Some(json!({ "frame": frame })),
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

/// A failure of a job's fields as `video.series` refuses them: `-32602` with its reason.
fn fault_of(failure: &JobFailure) -> Fault {
    Fault::params(failure.message.clone()).with_data(json!({ "reason": failure.reason }))
}

// ---------------------------------------------------------------------------------------------
// What a track is of
// ---------------------------------------------------------------------------------------------

/// The fields of a job `face_track` (spec §7.2).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    /// The node: `{"grade": <a clip's grade>, "node": id}`.
    target: Value,
    direction: Direction,
    /// The source frame that it starts at.
    frame: i64,
}

/// Which way a track goes (the tracking controls, p. 3536).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    /// Track Forward: to the last frame that the clip shows.
    Forward,
    /// Track Reverse: to the first.
    Reverse,
    /// Track Forward then Reverse.
    Both,
    /// Track Forward 1 Frame.
    OneForward,
    /// Track Reverse 1 Frame.
    OneReverse,
    /// Find in Frame: the face found anew at the frame alone.
    Frame,
}

/// A node of a clip's grade, as a job names it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GradeNode {
    grade: Target,
    node: Id,
}

/// The node of Face Refinement that a track is of: the clip and its timeline, its media, and the
/// effect's settings.
struct Effect<'p> {
    timeline: &'p Timeline,
    clip: &'p Clip,
    media: &'p Media,
    face: &'p FaceRefinement,
}

/// The timeline `id` of `project`.
fn timeline_in<'p>(project: &'p Project, id: &str) -> Option<&'p Timeline> {
    project
        .timelines
        .iter()
        .find(|timeline| timeline.id == id)
        .map(|timeline| &**timeline)
}

/// The clip `id` of `timeline`.
fn clip_in<'t>(timeline: &'t Timeline, id: &str) -> Option<&'t Clip> {
    timeline
        .tracks
        .iter()
        .flat_map(|track| track.clips.iter())
        .find(|clip| clip.id == id)
        .map(|clip| &**clip)
}

/// The media `id` of `project`.
fn media_in<'p>(project: &'p Project, id: &str) -> Option<&'p Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// The node of Face Refinement of `project` that `target` names.
///
/// # Errors
/// `target` is not of the shape of a node of a grade (`job_fields`); its timeline, clip or node
/// is not there (`missing`); it is not of a clip's grade, the node has no Face Refinement, or its
/// clip is not of media with a picture (`params`).
fn effect_of<'p>(project: &'p Project, target: &Value) -> Result<Effect<'p>, JobFailure> {
    let asked: GradeNode = serde_json::from_value(target.clone()).map_err(|error| {
        refused_fields(format!(
            "the target of a job {JOB} is a node of a clip's grade, {{\"grade\": {{\"level\": \
             \"clip\", \"timeline\", \"clip\"}}, \"node\"}}: {error}"
        ))
    })?;
    let Target::Clip { timeline, clip } = &asked.grade else {
        return Err(unusable(
            "Face Refinement is of a node of a clip's grade".to_owned(),
        ));
    };
    let timeline = timeline_in(project, timeline).ok_or_else(|| gone("timeline", timeline))?;
    let clip = clip_in(timeline, clip).ok_or_else(|| gone("clip", clip))?;
    let corrector = clip
        .grade
        .nodes
        .iter()
        .find(|node| node.id == asked.node)
        .and_then(Node::as_corrector)
        .ok_or_else(|| gone("corrector", &asked.node))?;
    let Some(NodeEffect::FaceRefinement(face)) = &corrector.effect else {
        return Err(unusable(format!(
            "the node {} holds no Face Refinement",
            asked.node
        )));
    };
    let face: &FaceRefinement = face;
    let media = clip
        .media()
        .and_then(|id| media_in(project, id))
        .filter(|media| media.facts.video.is_some())
        .ok_or_else(|| unusable(format!("clip {} shows no picture of media", clip.id)))?;
    Ok(Effect {
        timeline,
        clip,
        media,
        face,
    })
}

/// The source span needed by the actual layers, including transition handles and the second
/// frame of a blend. Tracking visits the intervening source frames too, to follow the face
/// continuously across fast or nonmonotonic retimes; a still needs only its one frame.
fn shown(project: &Project, timeline: &Timeline, clip: &Clip, media: &Media) -> Option<[i64; 2]> {
    let frames = super::shown_frames(project, timeline, clip, media);
    Some([frames.runs().first()?[0], frames.runs().last()?[1]])
}

/// The frames a second of `rate`.
fn per_second(rate: Rate) -> f64 {
    f64::from(rate.num) / f64::from(rate.den.max(1))
}

// ---------------------------------------------------------------------------------------------
// The items of the series
// ---------------------------------------------------------------------------------------------

/// What a frame of a track holds (spec §6.3): how sure the mesh is that a face is there (0 to
/// 255; at least [`PRESENT`] where it is), and its points, x and y in shares of the upright
/// picture and z in shares of its height.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    presence: u8,
    points: Vec<Point>,
}

/// The bytes of an item: its presence, then x, y and z of each of the [`POINTS`] as `f32` LE (0
/// where there are none).
fn item_bytes(presence: u8, points: Option<&[Point]>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(1 + POINTS * 12);
    bytes.push(presence);
    for at in 0..POINTS {
        let point = points
            .and_then(|points| points.get(at))
            .copied()
            .unwrap_or([0.0; 3]);
        for value in point {
            bytes.extend_from_slice(&(value as f32).to_le_bytes());
        }
    }
    bytes
}

/// The item of `bytes`; none of bytes of another length.
fn item_of(bytes: &[u8]) -> Option<Item> {
    let (&presence, rest) = bytes.split_first()?;
    if rest.len() != POINTS * 12 {
        return None;
    }
    let points = rest
        .as_chunks::<12>()
        .0
        .iter()
        .map(|point| {
            [0, 4, 8].map(|at| {
                let value = [point[at], point[at + 1], point[at + 2], point[at + 3]];
                f64::from(f32::from_le_bytes(value))
            })
        })
        .collect();
    Some(Item { presence, points })
}

/// The item that `series` holds of `frame`, where it holds a face there.
fn held_item(series: &Series, frame: i64) -> Option<Item> {
    let bytes = series.get(frame).ok().flatten()?;
    item_of(&bytes).filter(|item| item.presence >= PRESENT)
}

/// Points kept (x a share of the width) made the same across and down: x in shares of the height
/// too, the picture being `aspect` times as wide as it is high.
fn as_level(points: &[Point], aspect: f64) -> Vec<Point> {
    points
        .iter()
        .map(|point| [point[0] * aspect, point[1], point[2]])
        .collect()
}

/// Points of the same units across and down (shares of the height) made as they are kept.
fn as_kept(points: &[Point], aspect: f64) -> Vec<Point> {
    points
        .iter()
        .map(|point| [point[0] / aspect, point[1], point[2]])
        .collect()
}

/// The points of `mesh`, found in pixels of a picture `height` high, in shares of its height.
fn shares_of(mesh: &Mesh, height: u32) -> Vec<Point> {
    let unit = f64::from(height.max(1));
    mesh.points
        .iter()
        .map(|point| point.map(|value| f64::from(value) / unit))
        .collect()
}

/// The code of the presence of a mesh found: at least [`PRESENT`].
fn presence_of(found: &Mesh) -> u8 {
    mesh::unsigned(f64::from(found.presence)).max(PRESENT)
}

/// The mesh of an item, in pixels of pictures of `size`, as a track follows it.
fn mesh_of(item: &Item, size: (u32, u32)) -> Mesh {
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    Mesh {
        points: item
            .points
            .iter()
            .map(|point| {
                [
                    (point[0] * width) as f32,
                    (point[1] * height) as f32,
                    (point[2] * height) as f32,
                ]
            })
            .collect(),
        presence: f32::from(item.presence) / 255.0,
    }
}

// ---------------------------------------------------------------------------------------------
// Following a face
// ---------------------------------------------------------------------------------------------

/// What a track looks with: the models, or fakes in the tests.
trait Finder {
    /// The faces of `picture` (of source frame `frame`), in its pixels.
    ///
    /// # Errors
    /// The detector's.
    fn faces(&mut self, picture: &Plane<[f32; 3]>, frame: i64) -> Result<Vec<FaceBox>, InferError>;

    /// The mesh of the face in `face` (a box that the detector found, or one made of a mesh) in
    /// `picture`, in its pixels; none where it finds no face there.
    ///
    /// # Errors
    /// The mesh's.
    fn mesh(
        &mut self,
        picture: &Plane<[f32; 3]>,
        frame: i64,
        face: &FaceBox,
    ) -> Result<Option<Mesh>, InferError>;
}

/// The faces of `picture` by `BlazeFace`'s `run`: on the whole picture and on its tiles, made
/// one where they overlap, the surest first.
///
/// # Errors
/// The detector's.
fn faces_in(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Vec<FaceBox>, InferError> {
    let mut found = blazeface::detect(picture, run)?;
    found.extend(blazeface::detect_tiled(picture, run, TILES, TILE_OVERLAP)?);
    Ok(blazeface::merged(&found))
}

/// The models of a track, through their runs.
struct Models<'r> {
    detector: Run<'r>,
    mesh: Run<'r>,
}

impl Finder for Models<'_> {
    fn faces(
        &mut self,
        picture: &Plane<[f32; 3]>,
        _frame: i64,
    ) -> Result<Vec<FaceBox>, InferError> {
        faces_in(picture, self.detector)
    }

    fn mesh(
        &mut self,
        picture: &Plane<[f32; 3]>,
        _frame: i64,
        face: &FaceBox,
    ) -> Result<Option<Mesh>, InferError> {
        face_mesh::landmarks(picture, face, self.mesh)
    }
}

/// The box of a mesh, as a detection of it: the bounds of its points; its first two points the
/// outer corners of its eyes (the line that a crop of it is levelled by), then the tip of its
/// nose, the middle of its mouth and its sides, as `BlazeFace` orders its points.
fn box_of(mesh: &Mesh) -> FaceBox {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for point in &mesh.points {
        low = [low[0].min(point[0]), low[1].min(point[1])];
        high = [high[0].max(point[0]), high[1].max(point[1])];
    }
    let at = |index: usize| {
        mesh.points
            .get(index)
            .map_or([0.0; 2], |point| [point[0], point[1]])
    };
    FaceBox {
        rect: [low[0], low[1], high[0] - low[0], high[1] - low[1]],
        score: mesh.presence,
        points: [
            at(landmark::RIGHT_EYE[0]),
            at(landmark::LEFT_EYE[0]),
            at(landmark::NOSE_TIP),
            at(landmark::UPPER_LIP_MID),
            at(landmark::RIGHT_SIDE),
            at(landmark::LEFT_SIDE),
        ],
    }
}

/// The middle of a box.
fn middle(rect: [f32; 4]) -> [f32; 2] {
    [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0]
}

/// How much two boxes overlap: the area of their intersection over that of their union.
fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let across = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let down = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if across <= 0.0 || down <= 0.0 {
        return 0.0;
    }
    let shared = across * down;
    let union = a[2] * a[3] + b[2] * b[3] - shared;
    if union > 0.0 {
        shared / union
    } else {
        0.0
    }
}

/// The face of `faces` that is the face followed, whose box was `was`: the one that overlaps it
/// most, by [`MATCHED`] at least.
fn matching(faces: &[FaceBox], was: [f32; 4]) -> Option<FaceBox> {
    faces
        .iter()
        .map(|face| (face, overlap(face.rect, was)))
        .filter(|(_, shared)| *shared >= MATCHED)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(face, _)| *face)
}

/// The face of `faces` at `point`: the surest whose box holds it, else the one whose middle is
/// nearest it, within `reach`.
fn nearest(faces: &[FaceBox], point: [f32; 2], reach: f32) -> Option<FaceBox> {
    let holds = |rect: [f32; 4]| {
        (rect[0]..=rect[0] + rect[2]).contains(&point[0])
            && (rect[1]..=rect[1] + rect[3]).contains(&point[1])
    };
    if let Some(face) = faces
        .iter()
        .filter(|face| holds(face.rect))
        .max_by(|a, b| a.score.total_cmp(&b.score))
    {
        return Some(*face);
    }
    faces
        .iter()
        .map(|face| {
            let [x, y] = middle(face.rect);
            (face, (x - point[0]).hypot(y - point[1]))
        })
        .filter(|(_, far)| *far <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(face, _)| *face)
}

/// The face that a track follows from frame to frame (module, research §3.18).
#[derive(Clone, Debug)]
struct Follow {
    /// The mesh found last, in pixels of the pictures.
    last: Option<Mesh>,
    /// How many frames running the mesh has not found the face.
    misses: u32,
    /// How many frames have passed since the detector last looked.
    since: u32,
    /// Whether the face is lost: the detector looks for it at each frame until it is found.
    lost: bool,
    /// Where the face is looked for while there is no mesh found before: the point that chose
    /// it, or the face that the series holds beside the frame, in pixels.
    anchor: [f32; 2],
}

impl Follow {
    /// A face to be found about `anchor` (pixels), nothing followed yet.
    fn new(anchor: [f32; 2]) -> Follow {
        Follow {
            last: None,
            misses: 0,
            since: 0,
            lost: true,
            anchor,
        }
    }

    /// The face of `mesh` followed on from it, as one that the detector found there.
    fn seeded(mesh: Mesh) -> Follow {
        let anchor = middle(box_of(&mesh).rect);
        Follow {
            last: Some(mesh),
            misses: 0,
            since: 0,
            lost: false,
            anchor,
        }
    }

    /// A frame that could not be read: a miss, as one whose mesh finds no face is.
    fn missed(&mut self) {
        self.misses += 1;
        if self.misses >= LOST {
            self.lost = true;
        }
    }

    /// The mesh of the face followed in `picture` (of source frame `frame`), in its pixels: in
    /// the box of the mesh before it, or every [`REDETECT`] frames in the box that the detector
    /// finds of the face; where the face is lost, found by the detector again. None where it is
    /// not found.
    ///
    /// # Errors
    /// The models'.
    fn step(
        &mut self,
        finder: &mut dyn Finder,
        picture: &Plane<[f32; 3]>,
        frame: i64,
    ) -> Result<Option<Mesh>, InferError> {
        let was = self.last.as_ref().map(box_of);
        if let (false, Some(was)) = (self.lost, was) {
            self.since += 1;
            let mut found = None;
            if self.since >= REDETECT {
                self.since = 0;
                if let Some(face) = matching(&finder.faces(picture, frame)?, was.rect) {
                    found = finder.mesh(picture, frame, &face)?;
                }
            }
            if found.is_none() {
                found = finder.mesh(picture, frame, &was)?;
            }
            if let Some(mesh) = found {
                self.misses = 0;
                self.last = Some(mesh.clone());
                return Ok(Some(mesh));
            }
            self.misses += 1;
            if self.misses < LOST {
                return Ok(None);
            }
            self.lost = true;
        }
        self.find(finder, picture, frame)
    }

    /// The face found by the detector in `picture` and its mesh: nearest where it was last
    /// (within twice its size), or nearest the anchor where there is no mesh before; none where
    /// there is none.
    ///
    /// # Errors
    /// The models'.
    fn find(
        &mut self,
        finder: &mut dyn Finder,
        picture: &Plane<[f32; 3]>,
        frame: i64,
    ) -> Result<Option<Mesh>, InferError> {
        let faces = finder.faces(picture, frame)?;
        self.since = 0;
        let (anchor, reach) = self.last.as_ref().map_or(
            (self.anchor, picture.width.min(picture.height) as f32 * 0.2),
            |last| {
                let rect = box_of(last).rect;
                (middle(rect), 2.0 * rect[2].max(rect[3]))
            },
        );
        let Some(face) = nearest(&faces, anchor, reach) else {
            return Ok(None);
        };
        let Some(mesh) = finder.mesh(picture, frame, &face)? else {
            return Ok(None);
        };
        self.lost = false;
        self.misses = 0;
        self.last = Some(mesh.clone());
        Ok(Some(mesh))
    }
}

// ---------------------------------------------------------------------------------------------
// The pictures of a track
// ---------------------------------------------------------------------------------------------

/// What gives the pictures of a media in order: `media_io::Frames`, or a fake in the tests.
trait Forward {
    /// The picture of source frame `frame`, upright, display sRGB 0..1; none where it cannot be
    /// read.
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>>;
    /// The width and the height of its pictures.
    fn size(&self) -> (u32, u32);
}

impl Forward for Frames {
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        Frames::picture(self, frame)
    }

    fn size(&self) -> (u32, u32) {
        Frames::size(self)
    }
}

/// What gives a track its pictures, either way.
trait Pictures {
    /// The picture of source frame `frame`, the track going `step` (1 or −1) a frame; none where
    /// it cannot be read.
    fn picture(&mut self, frame: i64, step: i64) -> Option<Plane<[f32; 3]>>;
    /// The width and the height of the pictures.
    fn size(&self) -> (u32, u32);
}

/// Pictures read forward, and backward [`BACKWARD`] at a time, each block read forward first.
struct Reader<'s> {
    source: &'s mut dyn Forward,
    /// The pictures read ahead of a track going backward, by frame.
    kept: VecDeque<(i64, Plane<[f32; 3]>)>,
    /// The first frame that the track may read: a block read backward begins no earlier.
    first: i64,
}

impl Pictures for Reader<'_> {
    fn picture(&mut self, frame: i64, step: i64) -> Option<Plane<[f32; 3]>> {
        if step >= 0 {
            return self.source.picture(frame);
        }
        if let Some(at) = self.kept.iter().position(|(kept, _)| *kept == frame) {
            return self.kept.remove(at).map(|(_, picture)| picture);
        }
        self.kept.clear();
        for at in (frame - (BACKWARD - 1)).max(self.first)..frame {
            if let Some(picture) = self.source.picture(at) {
                self.kept.push_back((at, picture));
            }
        }
        self.source.picture(frame)
    }

    fn size(&self) -> (u32, u32) {
        self.source.size()
    }
}

// ---------------------------------------------------------------------------------------------
// The passes of a track, and what they write
// ---------------------------------------------------------------------------------------------

/// A pass of a track: from a frame to another, a frame at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pass {
    from: i64,
    to: i64,
    /// 1 forward, −1 backward.
    step: i64,
    /// Whether frames that the series holds are made again, else passed over.
    again: bool,
    /// Whether the face is found anew at `from`, even where the series holds it there.
    find: bool,
}

impl Pass {
    /// How many frames it goes through.
    fn length(self) -> usize {
        (self.to - self.from).unsigned_abs() as usize + 1
    }
}

/// The passes of a track `direction` from `frame`, within the frames `first` to `last` that the
/// clip shows.
fn passes(direction: Direction, frame: i64, [first, last]: [i64; 2]) -> Vec<Pass> {
    let forward = Pass {
        from: frame,
        to: last,
        step: 1,
        again: false,
        find: false,
    };
    let reverse = Pass {
        from: frame,
        to: first,
        step: -1,
        ..forward
    };
    match direction {
        Direction::Forward => vec![forward],
        Direction::Reverse => vec![reverse],
        Direction::Both => vec![forward, reverse],
        Direction::OneForward => vec![Pass {
            to: (frame + 1).min(last),
            again: true,
            ..forward
        }],
        Direction::OneReverse => vec![Pass {
            to: (frame - 1).max(first),
            again: true,
            ..reverse
        }],
        Direction::Frame => vec![Pass {
            to: frame,
            again: true,
            find: true,
            ..forward
        }],
    }
}

/// What writes the item of a frame (its bytes) into the series.
type Write<'w> = &'w mut dyn FnMut(i64, &[u8]) -> Result<(), JobFailure>;

/// A frame of a run of a track: its mesh, in shares of the picture's height across and down
/// (none where the face was not found), the code of its presence, and whether the track made it
/// (else it is one that the series held, about the frames made: smoothed with, never written
/// again).
#[derive(Clone, Debug)]
struct Entry {
    frame: i64,
    points: Option<Vec<Point>>,
    presence: u8,
    made: bool,
}

impl Entry {
    /// A frame that the series holds, as the context of those made.
    fn held(frame: i64, item: &Item, aspect: f64) -> Entry {
        Entry {
            frame,
            points: Some(as_level(&item.points, aspect)),
            presence: item.presence,
            made: false,
        }
    }
}

/// The frames of a run of a track in the order tracked: those that it made, and those about them
/// that the series held; the first `written` of them are written, or held.
#[derive(Debug, Default)]
struct Segment {
    entries: Vec<Entry>,
    written: usize,
}

impl Segment {
    /// How many of its frames are not written yet.
    fn unwritten(&self) -> usize {
        self.entries.len() - self.written
    }

    /// Its frames made and not written, smoothed with the [`REACH`] about them, written by
    /// `write`: all of them where `all`, else those [`REACH`] frames or more before its last.
    /// A frame where the smoothing left no face is written of no presence, and added to `lost`.
    ///
    /// # Errors
    /// An item cannot be written.
    fn flush(
        &mut self,
        all: bool,
        aspect: f64,
        rate: f64,
        write: Write<'_>,
        lost: &mut Ranges,
    ) -> Result<(), JobFailure> {
        let start = self.written;
        let end = if all {
            self.entries.len()
        } else {
            self.entries.len().saturating_sub(REACH)
        };
        if end <= start {
            return Ok(());
        }
        let from = start.saturating_sub(REACH);
        let to = (end + REACH).min(self.entries.len());
        let window: Vec<Option<Vec<Point>>> = self.entries[from..to]
            .iter()
            .map(|entry| entry.points.clone())
            .collect();
        let smoothed = mesh::smooth(&window, rate, &mesh::SMOOTHING);
        for (at, entry) in self.entries[start..end].iter().enumerate() {
            if !entry.made {
                continue;
            }
            let points = smoothed[start - from + at].as_ref();
            let presence = match points {
                Some(_) if entry.points.is_some() => entry.presence.max(PRESENT),
                Some(_) => PRESENT,
                None => 0,
            };
            let points = points.map(|points| as_kept(points, aspect));
            write(entry.frame, &item_bytes(presence, points.as_deref()))?;
            if presence < PRESENT {
                lost.add(entry.frame, entry.frame);
            }
        }
        self.written = end;
        Ok(())
    }
}

/// What the work of a track asks of its job and tells it.
trait Watch {
    /// Whether the work is to stop now: why, where it is to.
    ///
    /// # Errors
    /// The job was cancelled, or gives way.
    fn check(&self) -> Result<(), JobFailure>;

    /// Tell that `share` of the track is done, 0 to 1; `written` where something was written
    /// since it was told last.
    fn tell(&mut self, share: f64, written: bool);
}

/// A job as a track sees it.
struct Job<'c, 'a> {
    context: &'c mut VideoJobContext<'a>,
    /// Its series, whose runs held it tells once something is written.
    series: &'c Series,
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

    fn tell(&mut self, share: f64, _written: bool) {
        let done = Some(self.series.done());
        (self.context.progress)(Progress {
            stage: TRACKING,
            share: share.clamp(0.0, 1.0),
            done,
            eta: None,
        });
    }
}

/// A track at work: its pictures, its models, the series that it reads and writes, its job, the
/// point that chose its face, the rate of its frames, how far it is, and the frames written where
/// the face was not found.
struct Track<'t> {
    pictures: &'t mut dyn Pictures,
    finder: &'t mut dyn Finder,
    /// What the series holds of a frame, where it holds a face there.
    held: &'t dyn Fn(i64) -> Option<Item>,
    write: Write<'t>,
    watch: &'t mut dyn Watch,
    /// The point that chose the face, in shares of the upright picture.
    pick: [f64; 2],
    /// The frames a second of the media.
    rate: f64,
    /// The frames of all its passes, and how many of them it has gone through.
    total: usize,
    done: usize,
    lost: Ranges,
}

impl Track<'_> {
    /// One pass of the track: what it made written, whatever ended it.
    ///
    /// # Errors
    /// The job was cancelled or gives way; no face is found where the pass starts; a model
    /// failed; an item could not be written.
    fn run(&mut self, pass: Pass) -> Result<(), JobFailure> {
        let (width, height) = self.pictures.size();
        let aspect = f64::from(width) / f64::from(height.max(1));
        let mut segment = Segment::default();
        let went = self.went(pass, &mut segment, aspect);
        let flushed = segment.flush(true, aspect, self.rate, &mut *self.write, &mut self.lost);
        let share = self.share();
        self.watch.tell(share, true);
        went.and(flushed)
    }

    /// The share of the track done.
    fn share(&self) -> f64 {
        if self.total == 0 {
            1.0
        } else {
            self.done as f64 / self.total as f64
        }
    }

    /// A frame gone through: told.
    fn ticked(&mut self, written: bool) {
        self.done += 1;
        let share = self.share();
        self.watch.tell(share, written);
    }

    /// The frames before `frame` in the way of `pass` that the series holds, the nearest
    /// [`REACH`] of them, the farthest first: the context of what is made after them.
    fn held_before(&self, frame: i64, pass: Pass, aspect: f64) -> Vec<Entry> {
        let mut before = Vec::new();
        let mut at = frame;
        while before.len() < REACH {
            at -= pass.step;
            let Some(item) = (self.held)(at) else {
                break;
            };
            before.push(Entry::held(at, &item, aspect));
        }
        before.reverse();
        before
    }

    /// Where the face is looked for at `frame`, in pixels of pictures of `size`: the middle of the
    /// face that the series holds there or a frame beside it, else the point that chose it.
    fn anchor_at(&self, frame: i64, size: (u32, u32)) -> [f32; 2] {
        for at in [frame, frame - 1, frame + 1] {
            if let Some(item) = (self.held)(at) {
                return middle(box_of(&mesh_of(&item, size)).rect);
            }
        }
        [
            (self.pick[0] * f64::from(size.0)) as f32,
            (self.pick[1] * f64::from(size.1)) as f32,
        ]
    }

    /// The face at the frame where `pass` starts, followed from: the one that the series holds
    /// there (`segment` given the frames held before it as its context), else the one found there
    /// (and made, first in `segment`).
    ///
    /// # Errors
    /// No face is found there, or its picture cannot be read; the models'.
    fn started(
        &mut self,
        pass: Pass,
        segment: &mut Segment,
        aspect: f64,
    ) -> Result<Follow, JobFailure> {
        let size = self.pictures.size();
        let held = if pass.find {
            None
        } else {
            (self.held)(pass.from)
        };
        segment.entries = self.held_before(pass.from, pass, aspect);
        if let Some(item) = held {
            segment.entries.push(Entry::held(pass.from, &item, aspect));
            segment.written = segment.entries.len();
            return Ok(Follow::seeded(mesh_of(&item, size)));
        }
        segment.written = segment.entries.len();
        self.watch.check()?;
        let mut follow = Follow::new(self.anchor_at(pass.from, size));
        let picture = self
            .pictures
            .picture(pass.from, pass.step)
            .ok_or_else(|| unread(format!("frame {} of the media cannot be read", pass.from)))?;
        let found = follow
            .find(&mut *self.finder, &picture, pass.from)
            .map_err(|error| inferred(&error))?;
        let mesh = found.ok_or_else(|| no_face(pass.from))?;
        segment.entries.push(Entry {
            frame: pass.from,
            points: Some(shares_of(&mesh, size.1)),
            presence: presence_of(&mesh),
            made: true,
        });
        Ok(follow)
    }

    /// The frames from `frame` on in the way of `pass` that the series holds (`item` of the
    /// first): the first [`REACH`] of them given to `segment` as its context after it, and it
    /// written; then a new segment begun with the last [`REACH`] of them as its context. The last
    /// of them, and the face followed on from it.
    ///
    /// # Errors
    /// The job was cancelled or gives way; an item could not be written.
    fn passed_over(
        &mut self,
        segment: &mut Segment,
        frame: i64,
        item: Item,
        pass: Pass,
        aspect: f64,
    ) -> Result<(i64, Follow), JobFailure> {
        let mut run: VecDeque<(i64, Item)> = VecDeque::new();
        let mut after = 0;
        let (mut at, mut item) = (frame, item);
        loop {
            if after < REACH {
                segment.entries.push(Entry::held(at, &item, aspect));
                after += 1;
            }
            run.push_back((at, item));
            if run.len() > REACH {
                run.pop_front();
            }
            if at == pass.to {
                break;
            }
            let Some(next) = (self.held)(at + pass.step) else {
                break;
            };
            self.watch.check()?;
            self.ticked(false);
            at += pass.step;
            item = next;
        }
        segment.flush(true, aspect, self.rate, &mut *self.write, &mut self.lost)?;
        *segment = Segment::default();
        segment.entries = run
            .iter()
            .map(|(held, item)| Entry::held(*held, item, aspect))
            .collect();
        segment.written = segment.entries.len();
        let size = self.pictures.size();
        let follow = run.back().map_or_else(
            || Follow::new([0.0; 2]),
            |(_, item)| Follow::seeded(mesh_of(item, size)),
        );
        Ok((at, follow))
    }

    /// The frames of `pass`, each made of its picture by the face followed (or passed over where
    /// the series holds it and the pass does not make it again), into `segment`, written as they
    /// are smoothed.
    ///
    /// # Errors
    /// As [`Track::run`].
    fn went(&mut self, pass: Pass, segment: &mut Segment, aspect: f64) -> Result<(), JobFailure> {
        let mut follow = self.started(pass, segment, aspect)?;
        self.ticked(false);
        let height = self.pictures.size().1;
        let mut frame = pass.from;
        while frame != pass.to {
            frame += pass.step;
            self.watch.check()?;
            if !pass.again {
                if let Some(item) = (self.held)(frame) {
                    self.ticked(false);
                    let (last, then) = self.passed_over(segment, frame, item, pass, aspect)?;
                    frame = last;
                    follow = then;
                    continue;
                }
            }
            let found = if let Some(picture) = self.pictures.picture(frame, pass.step) {
                follow
                    .step(&mut *self.finder, &picture, frame)
                    .map_err(|error| inferred(&error))?
            } else {
                follow.missed();
                None
            };
            segment.entries.push(Entry {
                frame,
                points: found.as_ref().map(|mesh| shares_of(mesh, height)),
                presence: found.as_ref().map_or(0, presence_of),
                made: true,
            });
            let written = segment.unwritten() >= FLUSH + REACH;
            if written {
                segment.flush(false, aspect, self.rate, &mut *self.write, &mut self.lost)?;
            }
            self.ticked(written);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The job
// ---------------------------------------------------------------------------------------------

/// Run the job `face_track {target, direction, frame}` (module, spec §16.2): the face chosen of
/// the node `target` followed from source frame `frame` as `direction` says, within the frames
/// that the clip shows, into the series `face`. It commits nothing; its result is the runs that
/// the series holds (`done`) and the frames of this job where no face was found (`lost`).
///
/// # Errors
/// Fields that it does not take (`job_fields`); a timeline, clip or node that is not there
/// (`missing`); a node that is not of a clip's grade or holds no Face Refinement, a clip not of
/// media with a picture or with a composition of its own (whose grade's effects have no planes),
/// or a frame that the clip does not show (`params`); no face chosen, or none found where it
/// starts (`no_face`); a model that is not installed (`model`); pictures that cannot be read
/// (`failed`); a cancel (`cancelled`); and those of the series and the models.
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let parts = Arc::clone(&context.parts);
    let cancel = context.cancel.clone();
    let detector = run_of(&parts.ai, DETECTOR, &cancel);
    let mesher = run_of(&parts.ai, MESH, &cancel);
    let mut finder = Models {
        detector: &detector,
        mesh: &mesher,
    };
    run_with(context, params, &mut finder, |model| {
        parts.ai.ready(model.id)
    })
}

/// The production job with only model inference and availability supplied separately, so a
/// queued request can exercise decoding, tracking, storage and drawing with fake models.
fn run_with(
    context: &mut VideoJobContext<'_>,
    params: &Value,
    finder: &mut dyn Finder,
    ready: impl Fn(Model) -> bool,
) -> Result<JobOutcome, JobFailure> {
    let asked: Fields = fields_of(params)?;
    let parts = Arc::clone(&context.parts);
    let project = parts.state.blocking_lock().snapshot();
    let effect = effect_of(&project, &asked.target)?;
    let pick = effect.face.face.clone().ok_or_else(no_pick)?;
    if effect.clip.fusion.is_some() {
        return Err(unusable(format!(
            "clip {} has a composition of its own: the effects of its grade have no planes, and \
             the Fusion page's nodes serve it",
            effect.clip.id
        )));
    }
    let span = shown(&project, effect.timeline, effect.clip, effect.media).ok_or_else(|| {
        unusable(format!(
            "clip {} shows no frame of its media",
            effect.clip.id
        ))
    })?;
    if !(span[0]..=span[1]).contains(&asked.frame) {
        return Err(unusable(format!(
            "clip {} shows source frames {} to {}, not {}",
            effect.clip.id, span[0], span[1], asked.frame
        )));
    }
    for model in [MESH, DETECTOR] {
        if !ready(model) {
            return Err(missing_model(model.id));
        }
    }
    let id = series_id(&parts.ai, effect.media, &pick, effect.face.generation);
    let series =
        Series::open(&parts.stores, &id, CHUNK, ENCODING).map_err(|error| stored(&error))?;
    let mut frames =
        Frames::open(&project, effect.media, wanted()).map_err(|fault| unread(fault.message))?;
    let rate = per_second(frames.rate());
    let mut pictures = Reader {
        source: &mut frames,
        kept: VecDeque::new(),
        first: span[0],
    };
    let held = |frame: i64| held_item(&series, frame);
    let mut write =
        |frame: i64, bytes: &[u8]| series.put(frame, bytes).map_err(|error| stored(&error));
    let mut watch = Job {
        context,
        series: &series,
    };
    let plan = passes(asked.direction, asked.frame, span);
    let mut track = Track {
        pictures: &mut pictures,
        finder,
        held: &held,
        write: &mut write,
        watch: &mut watch,
        pick: pick.point,
        rate,
        total: plan.iter().map(|pass| pass.length()).sum(),
        done: 0,
        lost: Ranges::new(),
    };
    for pass in plan {
        track.run(pass)?;
    }
    let lost = track.lost;
    series.flush().map_err(|error| stored(&error))?;
    Ok(JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result: json!({"done": series.done(), "lost": lost}),
        unrecorded: false,
    })
}

/// The lane of a job of this module: the processor's (spec §7.2), where the two small models of
/// a face run as fast as anywhere.
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The series that a job of `params` makes, by media id (spec §6.2, §7.9): the one of the face
/// chosen of its node, as the job opens it; none where no face is chosen yet.
///
/// # Errors
/// Fields that the job does not take, or a node that is not there (`-32602`, with the reason of
/// the job's failure).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let asked: Fields = fields_of(params).map_err(|failure| fault_of(&failure))?;
    let effect = effect_of(project, &asked.target).map_err(|failure| fault_of(&failure))?;
    Ok(effect
        .face
        .face
        .as_ref()
        .map(|pick| {
            let id = series_id(&parts.ai, effect.media, pick, effect.face.generation);
            (effect.media.id.clone(), id)
        })
        .into_iter()
        .collect())
}

// ---------------------------------------------------------------------------------------------
// The planes
// ---------------------------------------------------------------------------------------------

/// The width and the height of the planes of `media`'s faces: its upright picture made
/// [`PLANE_SIDE`] on its long side ([`fitted`]); none of media of no picture.
fn plane_size(media: &Media) -> Option<(u32, u32)> {
    fitted(Footage::of_media(media).picture?.size)
}

/// A picture of `width × height` made [`PLANE_SIDE`] on its long side; none of one of no pixels.
fn fitted((width, height): (u32, u32)) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let scale = f64::from(PLANE_SIDE) / f64::from(width.max(height));
    let side = |length: u32| (f64::from(length) * scale).round().max(1.0) as u32;
    Some((side(width), side(height)))
}

/// The first eight bytes of the SHA-256 of `bytes`, as a number.
fn digest(bytes: &[u8]) -> u64 {
    let hash = Sha256::digest(bytes);
    let mut word = [0_u8; 8];
    word.copy_from_slice(&hash[..8]);
    u64::from_le_bytes(word)
}

/// A plane of 8 bits of four channels, of `size`, of the pixels `pixels`, by its id.
fn bitmap(id: u64, size: (u32, u32), pixels: &[[u8; 4]]) -> Bitmap {
    let bytes: Vec<u8> = pixels.iter().flatten().copied().collect();
    Bitmap {
        id,
        width: size.0,
        height: size.1,
        format: PlaneFormat::Rgba8,
        bytes: bytes.into(),
    }
}

/// The two planes of the face of `face` at source frame `frame` of the series `series`
/// (`item`, what it holds there), of `size`: `FaceRegions` and `FaceDetail` (module), kept in
/// memory by their ids and found there; none where the frame has no face, and no correction by
/// hand places every landmark.
fn planes_at(
    series: SeriesKey,
    frame: i64,
    face: &FaceRefinement,
    item: Option<&[u8]>,
    size: (u32, u32),
) -> Option<(Arc<Bitmap>, Arc<Bitmap>)> {
    let corrections = serde_json::to_vec(&face.corrections).unwrap_or_default();
    let settings = json!({
        "size": [size.0, size.1],
        "region": [face.skin.region_size, face.skin.region_softness],
        "interpolate": face.interpolate,
        "corrections": digest(&corrections),
        "item": item.map(digest),
    });
    let ids = [PlaneKind::FaceRegions, PlaneKind::FaceDetail].map(|kind| {
        planes::plane_id(
            series,
            frame,
            &json!({"plane": kind.name(), "of": settings}),
        )
    });
    if let (Some(regions), Some(detail)) = (planes::kept(ids[0]), planes::kept(ids[1])) {
        return Some((regions, detail));
    }
    let tracked: Option<Vec<[f64; 2]>> = item
        .and_then(item_of)
        .filter(|item| item.presence >= PRESENT)
        .map(|item| {
            item.points
                .iter()
                .map(|point| [point[0], point[1]])
                .collect()
        });
    let keyed = mesh::keyed(&face.corrections, face.interpolate, frame);
    let points = mesh::laid(tracked.as_deref(), &keyed)?;
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let pixels: Vec<[f64; 2]> = points
        .iter()
        .map(|point| [point[0] * width, point[1] * height])
        .collect();
    let limit = Limit {
        size: face.skin.region_size,
        softness: face.skin.region_softness,
    };
    let made = mesh::regions(&pixels, size.0, size.1, limit)?;
    let regions = Arc::new(bitmap(ids[0], size, &made.regions));
    let detail = Arc::new(bitmap(ids[1], size, &made.detail));
    planes::keep(&regions);
    planes::keep(&detail);
    Some((regions, detail))
}

/// The regions (`ask.kind` `FaceRegions`) or the details (`FaceDetail`) of the face that `face`
/// chose, at the source frame that `ask` asks for (video spec §11.4, §16.2): made of the track's
/// mesh there and the corrections by hand. `Pending` while the hooks are off; `Off` of another
/// kind, where no face is chosen, and where the frame has no face (no track reached it, or the
/// face was not found there), in a preview as in an export.
#[must_use]
pub fn plane(hooks: &Hooks, ask: &PlaneAsk<'_>, face: &FaceRefinement) -> Found<Arc<Bitmap>> {
    if !matches!(ask.kind, PlaneKind::FaceRegions | PlaneKind::FaceDetail) {
        return Found::Off;
    }
    let Some(parts) = hooks.parts() else {
        return Found::Pending;
    };
    let (Some(pick), Some(size)) = (&face.face, plane_size(ask.media)) else {
        return Found::Off;
    };
    let id = series_id(&parts.ai, ask.media, pick, face.generation);
    let Ok(series) = Series::open(&parts.stores, &id, CHUNK, ENCODING) else {
        return Found::Off;
    };
    let item = series.get(ask.frame).ok().flatten();
    let made = planes_at(
        id.key,
        ask.frame,
        face,
        item.as_deref().map(Vec::as_slice),
        size,
    );
    match made {
        Some((regions, _)) if ask.kind == PlaneKind::FaceRegions => Found::Ready(regions),
        Some((_, detail)) => Found::Ready(detail),
        None => Found::Off,
    }
}

// ---------------------------------------------------------------------------------------------
// Detect Faces in Frame
// ---------------------------------------------------------------------------------------------

/// The params of `face.detect`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DetectAsked {
    timeline: Id,
    clip: Id,
    /// A frame of the timeline that the clip is seen at, as `video.nr_analyze` takes it.
    frame: i64,
}

/// A refusal of the params of `face.detect` (`-32602`), of `reason`.
fn refused(reason: &str, message: impl Into<String>) -> Fault {
    Fault::params(message).with_data(json!({ "reason": reason }))
}

/// The source frame of `media` that `clip` of `timeline` shows at frame `frame` of the timeline
/// (as its track shows it, were the track on), as the layer of the clip reads it there: of a
/// still, its one; none where the clip is not seen at the frame.
fn source_at(
    project: &Project,
    timeline: &Timeline,
    clip: &Clip,
    media: &Media,
    frame: i64,
) -> Option<i64> {
    let video = media.facts.video.as_ref()?;
    let tick = crate::render::clip_layers(project, timeline, &clip.id, frame)
        .into_iter()
        .find_map(|layer| match layer.content {
            Content::Media { media: of, tick } if of == media.id => Some(tick),
            _ => None,
        })?;
    Some(if video.still {
        0
    } else {
        span::media_frame(tick, video.rate, media.facts.duration)
    })
}

/// The faces of the clip that `asked` names at its frame of the timeline (module): `{"faces":
/// [{"rect", "score"}, …]}`, of the source frame that the clip shows there, each box in shares of
/// the upright picture, the surest first.
///
/// # Errors
/// The timeline or the clip is not there (`missing`), the clip shows no picture of media
/// (`no_media`) or is not seen at the frame (`out_of_range`); `BlazeFace` is not installed
/// (`-32001`, `model`); the picture cannot be read, or the model fails (`-32002`).
fn detected(project: &Project, ai: &Runtime, asked: &DetectAsked) -> Result<Value, Fault> {
    let timeline = timeline_in(project, &asked.timeline).ok_or_else(|| {
        refused(
            "missing",
            format!("there is no timeline {}", asked.timeline),
        )
    })?;
    let clip = clip_in(timeline, &asked.clip)
        .ok_or_else(|| refused("missing", format!("there is no clip {}", asked.clip)))?;
    let media = clip
        .media()
        .and_then(|id| media_in(project, id))
        .filter(|media| media.facts.video.is_some())
        .ok_or_else(|| {
            refused(
                "no_media",
                format!("clip {} shows no picture of media", clip.id),
            )
        })?;
    let frame = source_at(project, timeline, clip, media, asked.frame).ok_or_else(|| {
        refused(
            "out_of_range",
            format!(
                "clip {} is not seen at frame {} of its timeline",
                clip.id, asked.frame
            ),
        )
    })?;
    if !ai.ready(DETECTOR.id) {
        return Err(Fault::new(
            rpc::REFUSED,
            format!("the model {} is not installed", DETECTOR.id),
        )
        .with_data(json!({"reason": "model", "model": DETECTOR.id})));
    }
    let picture = Frames::open(project, media, wanted())?
        .picture(frame)
        .ok_or_else(|| {
            Fault::new(
                rpc::CANNOT_READ,
                format!("frame {frame} of media {} cannot be read", media.id),
            )
            .with_data(json!({"reason": "frame"}))
        })?;
    let cancel = Cancel::new();
    let run = run_of(ai, DETECTOR, &cancel);
    let faces = faces_in(&picture, &run).map_err(|error| {
        Fault::new(rpc::CANNOT_READ, error.to_string()).with_data(json!({"reason": error.reason()}))
    })?;
    let (width, height) = (picture.width.max(1) as f32, picture.height.max(1) as f32);
    let told: Vec<Value> = faces
        .iter()
        .map(|face| {
            let [x, y, w, h] = face.rect;
            json!({"rect": [x / width, y / height, w / width, h / height], "score": face.score})
        })
        .collect();
    Ok(json!({ "faces": told }))
}

/// Whether `method` is one of this module's: `face.detect`.
#[must_use]
pub fn is_method(method: &str) -> bool {
    method == DETECT
}

/// `face.detect {timeline, clip, frame}` → `{faces}` (spec §16.2, §19): read and found on a
/// blocking thread.
///
/// # Errors
/// A method that is not this module's (`-32601`), params that it does not take (`-32602`), and
/// the refusals of [`detected`].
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
    let asked: DetectAsked = rpc::params(method, DETECT_TAKES, params)?;
    let project = session::snapshot(engine).await;
    let ai = Arc::clone(engine.ai());
    let answer = tokio::task::spawn_blocking(move || detected(&project, &ai, &asked))
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
#[path = "face_jobs_tests.rs"]
mod job_tests;

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "the tests tell values that floats hold exactly to the bit"
)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use clavilux_model::grade::ai::FaceKey;

    use super::*;

    // -----------------------------------------------------------------------------------------
    // The bounds of this file, all GUESSES: none of these tests has run yet.
    // -----------------------------------------------------------------------------------------

    /// How far a box of a mesh read back from the series may be from the one it was written of,
    /// in pixels (its points pass through `f32` shares).
    const BOX_PIXELS: f32 = 1e-3;

    /// The side of the fake pictures, in pixels.
    const SIDE: u32 = 200;

    /// The score of the boxes that the fake detector finds: above that of any box of a mesh.
    const DETECTED: f32 = 0.99;

    /// The fake mesh of the face at frame `frame`: its points spread over a square of 40 pixels
    /// about a middle that moves a pixel a frame to the right, sure of the face by 0.8.
    fn mesh_at(frame: i64) -> Mesh {
        let middle = [60.0 + frame as f32, 100.0];
        let points = (0..POINTS)
            .map(|at| {
                let (column, row) = ((at % 22) as f32, (at / 22) as f32);
                [
                    middle[0] - 20.0 + column * 40.0 / 21.0,
                    middle[1] - 20.0 + row * 40.0 / 21.0,
                    0.0,
                ]
            })
            .collect();
        Mesh {
            points,
            presence: 0.8,
        }
    }

    /// The points of `mesh` in shares of the fake pictures, as the series keeps them.
    fn shares(mesh: &Mesh) -> Vec<Point> {
        let side = f64::from(SIDE);
        mesh.points
            .iter()
            .map(|point| point.map(|value| f64::from(value) / side))
            .collect()
    }

    /// A fake of the models: the face of [`mesh_at`] at each frame, found by the detector (a box
    /// surer than any box of a mesh) but at the frames of `hidden`; its mesh found in any box but
    /// at the frames of `hidden`, and at those of `misses` but in a box of the detector. What it
    /// was asked: the frames that the detector looked at, and the box that each mesh was looked
    /// for in.
    #[derive(Default)]
    struct Fake {
        misses: Vec<i64>,
        hidden: Vec<i64>,
        detected: Vec<i64>,
        asked: Vec<(i64, [f32; 4])>,
    }

    impl Finder for Fake {
        fn faces(&mut self, _: &Plane<[f32; 3]>, frame: i64) -> Result<Vec<FaceBox>, InferError> {
            self.detected.push(frame);
            if self.hidden.contains(&frame) {
                return Ok(Vec::new());
            }
            Ok(vec![FaceBox {
                score: DETECTED,
                ..box_of(&mesh_at(frame))
            }])
        }

        fn mesh(
            &mut self,
            _: &Plane<[f32; 3]>,
            frame: i64,
            face: &FaceBox,
        ) -> Result<Option<Mesh>, InferError> {
            self.asked.push((frame, face.rect));
            let detector = face.score >= DETECTED;
            if self.hidden.contains(&frame) || (self.misses.contains(&frame) && !detector) {
                return Ok(None);
            }
            Ok(Some(mesh_at(frame)))
        }
    }

    /// Pictures of `SIDE × SIDE` that the models of the tests do not look at: the frames read, in
    /// order.
    #[derive(Default)]
    struct Blank {
        read: Vec<i64>,
    }

    impl Forward for Blank {
        fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
            self.read.push(frame);
            Some(Plane::new(2, 2, [0.0; 3]))
        }

        fn size(&self) -> (u32, u32) {
            (SIDE, SIDE)
        }
    }

    /// A job cancelled at its `stop`th check (never where none), and the shares it was told, with
    /// whether something was written.
    #[derive(Default)]
    struct Told {
        stop: Option<usize>,
        checks: Cell<usize>,
        shares: Vec<(f64, bool)>,
    }

    impl Watch for Told {
        fn check(&self) -> Result<(), JobFailure> {
            let checks = self.checks.get() + 1;
            self.checks.set(checks);
            if self.stop.is_some_and(|stop| checks >= stop) {
                Err(cancelled())
            } else {
                Ok(())
            }
        }

        fn tell(&mut self, share: f64, written: bool) {
            self.shares.push((share, written));
        }
    }

    /// What a series of the tests holds, by frame; and the frames written, in order.
    #[derive(Default)]
    struct Kept {
        items: RefCell<BTreeMap<i64, Vec<u8>>>,
        order: RefCell<Vec<i64>>,
    }

    impl Kept {
        /// Its item of `frame`, where it holds a face there.
        fn held(&self, frame: i64) -> Option<Item> {
            self.items
                .borrow()
                .get(&frame)
                .and_then(|bytes| item_of(bytes))
                .filter(|item| item.presence >= PRESENT)
        }

        /// The frames that it holds.
        fn frames(&self) -> Vec<i64> {
            self.items.borrow().keys().copied().collect()
        }
    }

    /// The passes `plan` of a track by `fake` over `kept`, the face chosen at the middle of the
    /// first fake mesh, told to `watch`: how it ended, the frames written where no face was
    /// found, and the frames read.
    fn tracked(
        fake: &mut Fake,
        kept: &Kept,
        plan: &[Pass],
        watch: &mut Told,
    ) -> (Result<(), JobFailure>, Ranges, Vec<i64>) {
        let mut blank = Blank::default();
        let mut pictures = Reader {
            source: &mut blank,
            kept: VecDeque::new(),
            first: 0,
        };
        let held = |frame: i64| kept.held(frame);
        let mut write = |frame: i64, bytes: &[u8]| {
            kept.items.borrow_mut().insert(frame, bytes.to_vec());
            kept.order.borrow_mut().push(frame);
            Ok::<(), JobFailure>(())
        };
        let [x, y] = middle(box_of(&mesh_at(0)).rect);
        let side = f64::from(SIDE);
        let mut track = Track {
            pictures: &mut pictures,
            finder: fake,
            held: &held,
            write: &mut write,
            watch,
            pick: [f64::from(x) / side, f64::from(y) / side],
            rate: 25.0,
            total: plan.iter().map(|pass| pass.length()).sum(),
            done: 0,
            lost: Ranges::new(),
        };
        let mut ended = Ok(());
        for pass in plan {
            ended = track.run(*pass);
            if ended.is_err() {
                break;
            }
        }
        let lost = std::mem::take(&mut track.lost);
        drop(track);
        drop(pictures);
        (ended, lost, blank.read)
    }

    /// The box that `fake` was asked to find the mesh of `frame` in first.
    fn first_box_at(fake: &Fake, frame: i64) -> [f32; 4] {
        fake.asked
            .iter()
            .find(|(asked, _)| *asked == frame)
            .map_or_else(
                || panic!("no mesh was looked for at {frame}"),
                |(_, rect)| *rect,
            )
    }

    /// Whether two boxes are the same, within [`BOX_PIXELS`].
    fn same_box(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= BOX_PIXELS)
    }

    #[test]
    fn a_face_is_lost_after_two_frames_without_it_and_the_detector_looks_every_ten_frames() {
        let mut fake = Fake {
            misses: vec![15, 16, 22],
            ..Fake::default()
        };
        let kept = Kept::default();
        let plan = passes(Direction::Forward, 0, [0, 40]);
        let (ended, lost, _) = tracked(&mut fake, &kept, &plan, &mut Told::default());
        assert_eq!(ended, Ok(()));
        // Where it started, every ten frames after it, and at the second of two misses running
        // (16), after which the ten are counted again; not at the single miss of 22.
        assert_eq!(fake.detected, [0, 10, 16, 26, 36]);
        // The mesh of each frame is looked for in the box of the last mesh found: after the miss
        // of 15, the box of 14 again.
        assert!(same_box(first_box_at(&fake, 5), box_of(&mesh_at(4)).rect));
        assert!(same_box(first_box_at(&fake, 15), box_of(&mesh_at(14)).rect));
        assert!(same_box(first_box_at(&fake, 16), box_of(&mesh_at(14)).rect));
        assert!(same_box(first_box_at(&fake, 23), box_of(&mesh_at(21)).rect));
        // Every frame is written once, with a face: the single frames missed are filled between
        // their neighbours.
        assert_eq!(kept.frames(), (0..=40).collect::<Vec<i64>>());
        assert_eq!(*kept.order.borrow(), (0..=40).collect::<Vec<i64>>());
        assert!((0..=40).all(|frame| kept.held(frame).is_some()));
        assert_eq!(lost, Ranges::new());
    }

    #[test]
    fn frames_where_the_face_is_lost_until_it_is_found_again_are_written_without_it() {
        let mut fake = Fake {
            hidden: (20..=30).collect(),
            ..Fake::default()
        };
        let kept = Kept::default();
        let plan = passes(Direction::Forward, 0, [0, 40]);
        let (ended, lost, _) = tracked(&mut fake, &kept, &plan, &mut Told::default());
        assert_eq!(ended, Ok(()));
        // Its tenth frame looked at (20), lost at its second miss (21), then looked for at each
        // frame until it is found (31).
        let mut looked = vec![0, 10];
        looked.extend(20..=31);
        assert_eq!(fake.detected, looked);
        assert_eq!(lost.runs(), [[20, 30]]);
        assert_eq!(kept.frames(), (0..=40).collect::<Vec<i64>>());
        let bytes = kept.items.borrow()[&25].clone();
        assert_eq!(item_of(&bytes).map(|item| item.presence), Some(0));
        assert!(kept.held(19).is_some() && kept.held(31).is_some());
    }

    #[test]
    fn frames_that_the_series_holds_are_passed_over_and_the_track_goes_on_from_the_last() {
        let kept = Kept::default();
        let held_at = |frame: i64| item_bytes(200, Some(shares(&mesh_at(frame)).as_slice()));
        for frame in 5..=10 {
            kept.items.borrow_mut().insert(frame, held_at(frame));
        }
        let mut fake = Fake::default();
        let plan = passes(Direction::Forward, 0, [0, 15]);
        let (ended, lost, read) = tracked(&mut fake, &kept, &plan, &mut Told::default());
        assert_eq!(ended, Ok(()));
        assert_eq!(lost, Ranges::new());
        // None of the frames held is read or made again, nor written: they are as they were.
        assert!(fake
            .asked
            .iter()
            .all(|(frame, _)| !(5..=10).contains(frame)));
        assert!(read.iter().all(|frame| !(5..=10).contains(frame)));
        assert_eq!(kept.items.borrow()[&7], held_at(7));
        let written: Vec<i64> = kept.order.borrow().clone();
        assert_eq!(written, [0, 1, 2, 3, 4, 11, 12, 13, 14, 15]);
        // The frame after them is looked for in the box of the mesh held at the last of them.
        assert!(same_box(first_box_at(&fake, 11), box_of(&mesh_at(10)).rect));
        assert_eq!(fake.detected, [0]);
    }

    #[test]
    fn a_track_going_backward_reads_its_pictures_forward_a_few_at_a_time() {
        let mut fake = Fake::default();
        let kept = Kept::default();
        let plan = passes(Direction::Reverse, 20, [0, 40]);
        let (ended, _, read) = tracked(&mut fake, &kept, &plan, &mut Told::default());
        assert_eq!(ended, Ok(()));
        let mut wanted: Vec<i64> = (13..=20).collect();
        wanted.extend(5..=12);
        wanted.extend(0..=4);
        assert_eq!(read, wanted);
        assert_eq!(kept.frames(), (0..=20).collect::<Vec<i64>>());
        // Found where it starts, and every ten frames after it, going down.
        assert_eq!(fake.detected, [20, 10, 0]);
        assert!(same_box(first_box_at(&fake, 19), box_of(&mesh_at(20)).rect));
    }

    #[test]
    fn a_track_cancelled_keeps_what_it_made() {
        let mut fake = Fake::default();
        let kept = Kept::default();
        let plan = passes(Direction::Forward, 0, [0, 40]);
        // Its start checks once, then each frame after it: the twelfth check is of frame 11.
        let mut watch = Told {
            stop: Some(12),
            ..Told::default()
        };
        let (ended, _, _) = tracked(&mut fake, &kept, &plan, &mut watch);
        assert_eq!(ended, Err(cancelled()));
        assert_eq!(kept.frames(), (0..=10).collect::<Vec<i64>>());
        assert!((0..=10).all(|frame| kept.held(frame).is_some()));
    }

    #[test]
    fn a_long_track_writes_each_frame_once_as_it_goes() {
        let mut fake = Fake::default();
        let kept = Kept::default();
        let plan = passes(Direction::Forward, 0, [0, 200]);
        let mut watch = Told::default();
        let (ended, _, _) = tracked(&mut fake, &kept, &plan, &mut watch);
        assert_eq!(ended, Ok(()));
        assert_eq!(*kept.order.borrow(), (0..=200).collect::<Vec<i64>>());
        // Something was written, and told, well before the end.
        assert!(watch
            .shares
            .iter()
            .any(|(share, written)| *written && *share < 0.6));
        assert_eq!(watch.shares.last().map(|(share, _)| *share), Some(1.0));
        // The steady face is where the fake put it, but for what its smoothing moves of it.
        let item = kept.held(100).unwrap();
        let found = box_of(&mesh_of(&item, (SIDE, SIDE))).rect;
        let wanted = box_of(&mesh_at(100)).rect;
        assert!(
            found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.5),
            "{found:?}"
        );
    }

    #[test]
    fn find_in_frame_finds_the_face_anew_where_the_series_holds_it() {
        let kept = Kept::default();
        kept.items
            .borrow_mut()
            .insert(7, item_bytes(200, Some(shares(&mesh_at(7)).as_slice())));
        let mut fake = Fake::default();
        let plan = passes(Direction::Frame, 7, [0, 40]);
        let (ended, _, read) = tracked(&mut fake, &kept, &plan, &mut Told::default());
        assert_eq!(ended, Ok(()));
        assert_eq!(fake.detected, [7]);
        assert_eq!(read, [7]);
        assert_eq!(*kept.order.borrow(), [7]);
    }

    #[test]
    fn a_track_that_finds_no_face_where_it_starts_fails_and_writes_nothing() {
        let mut fake = Fake {
            hidden: vec![3],
            ..Fake::default()
        };
        let kept = Kept::default();
        let plan = passes(Direction::Forward, 3, [0, 40]);
        let (ended, _, _) = tracked(&mut fake, &kept, &plan, &mut Told::default());
        assert_eq!(ended.map_err(|failure| failure.reason), Err("no_face"));
        assert_eq!(kept.frames(), [] as [i64; 0]);
    }

    #[test]
    fn the_passes_of_each_way_go_over_the_frames_that_it_names_within_the_clip() {
        let span = [10, 50];
        let forward = Pass {
            from: 20,
            to: 50,
            step: 1,
            again: false,
            find: false,
        };
        let reverse = Pass {
            to: 10,
            step: -1,
            ..forward
        };
        assert_eq!(passes(Direction::Forward, 20, span), [forward]);
        assert_eq!(passes(Direction::Reverse, 20, span), [reverse]);
        assert_eq!(passes(Direction::Both, 20, span), [forward, reverse]);
        let one = passes(Direction::OneForward, 20, span);
        assert_eq!(
            one,
            [Pass {
                to: 21,
                again: true,
                ..forward
            }]
        );
        let last = passes(Direction::OneForward, 50, span);
        assert_eq!(last[0].to, 50);
        let back = passes(Direction::OneReverse, 10, span);
        assert_eq!(
            back,
            [Pass {
                from: 10,
                to: 10,
                again: true,
                ..reverse
            }]
        );
        let found = passes(Direction::Frame, 20, span);
        assert_eq!(
            found,
            [Pass {
                to: 20,
                again: true,
                find: true,
                ..forward
            }]
        );
        assert_eq!(forward.length(), 31);
        assert_eq!(reverse.length(), 11);
        assert_eq!(found[0].length(), 1);
    }

    #[test]
    fn an_item_is_read_back_as_it_was_written_and_one_of_another_length_is_not() {
        let points: Vec<Point> = (0..POINTS)
            .map(|at| [at as f64 / 1000.0, 0.5, -0.25])
            .collect();
        let bytes = item_bytes(200, Some(points.as_slice()));
        assert_eq!(bytes.len(), 1 + POINTS * 12);
        let item = item_of(&bytes).unwrap();
        assert_eq!(item.presence, 200);
        let close = item
            .points
            .iter()
            .zip(&points)
            .all(|(a, b)| (0..3).all(|axis| (a[axis] - b[axis]).abs() < 1e-6));
        assert!(close);
        let none = item_of(&item_bytes(0, None)).unwrap();
        assert_eq!(none.presence, 0);
        assert!(none.points.iter().all(|point| *point == [0.0; 3]));
        assert_eq!(item_of(&bytes[..bytes.len() - 1]), None);
        assert_eq!(item_of(&[]), None);
    }

    #[test]
    fn the_face_chosen_is_the_one_under_the_point_or_the_nearest() {
        let face = |x: f32, score: f32| FaceBox {
            rect: [x, 0.0, 10.0, 10.0],
            score,
            points: [[0.0; 2]; 6],
        };
        let faces = [face(0.0, 0.5), face(20.0, 0.9), face(18.0, 0.6)];
        // Two hold the point: the surer.
        assert_eq!(
            nearest(&faces, [22.0, 5.0], f32::INFINITY).map(|face| face.score),
            Some(0.9)
        );
        // None holds it: the nearest middle, within the reach.
        let near = nearest(&faces, [12.0, 5.0], f32::INFINITY);
        assert_eq!(near.map(|face| face.rect[0]), Some(0.0));
        assert_eq!(nearest(&faces, [100.0, 5.0], 10.0), None);
        // The box that overlaps most what was followed, by a quarter at least.
        let matched = matching(&faces, [20.5, 0.0, 10.0, 10.0]);
        assert_eq!(matched.map(|face| face.rect[0]), Some(20.0));
        assert_eq!(matching(&faces, [100.0, 0.0, 10.0, 10.0]), None);
        assert_eq!(
            overlap([0.0, 0.0, 10.0, 10.0], [5.0, 0.0, 10.0, 10.0]),
            50.0 / 150.0
        );
    }

    /// The points of a face in shares of a picture of 16 × 9: those that its axes are made of
    /// placed as a face's are, every other at its middle.
    fn face_in_shares() -> Vec<Point> {
        let mut points = vec![[0.5, 0.5, 0.0]; POINTS];
        points[landmark::RIGHT_EYE[0]] = [0.47, 0.45, 0.0];
        points[landmark::LEFT_EYE[0]] = [0.53, 0.45, 0.0];
        points[landmark::FOREHEAD] = [0.5, 0.3, 0.0];
        points[landmark::CHIN] = [0.5, 0.75, 0.0];
        points[landmark::RIGHT_SIDE] = [0.44, 0.5, 0.0];
        points[landmark::LEFT_SIDE] = [0.56, 0.5, 0.0];
        points
    }

    #[test]
    fn the_planes_of_a_frame_are_made_of_its_item_with_the_corrections_laid_over_it() {
        let points = face_in_shares();
        let bytes = item_bytes(200, Some(points.as_slice()));
        let face = FaceRefinement {
            face: Some(FacePick {
                frame: 3,
                point: [0.5, 0.5],
            }),
            ..FaceRefinement::default()
        };
        let key = SeriesKey([7; 16]);
        let size = (1024, 576);
        let (regions, detail) = planes_at(key, 3, &face, Some(bytes.as_slice()), size).unwrap();
        assert_eq!(
            (regions.width, regions.height, regions.format),
            (1024, 576, PlaneFormat::Rgba8)
        );
        assert!(regions.is_whole() && detail.is_whole());
        assert_ne!(regions.id, detail.id);
        // Asked again, the same are found by their ids.
        let (again, _) = planes_at(key, 3, &face, Some(bytes.as_slice()), size).unwrap();
        assert!(Arc::ptr_eq(&regions, &again));
        // Another item, other corrections or another Region Size make others.
        let moved: Vec<Point> = points.iter().map(|p| [p[0] + 0.01, p[1], p[2]]).collect();
        let other_item = item_bytes(200, Some(moved.as_slice()));
        let (other, _) = planes_at(key, 3, &face, Some(other_item.as_slice()), size).unwrap();
        assert_ne!(other.id, regions.id);
        let mut larger = face.clone();
        larger.skin.region_size = 0.9;
        let (sized, _) = planes_at(key, 3, &larger, Some(bytes.as_slice()), size).unwrap();
        assert_ne!(sized.id, regions.id);
        // A frame of no face has none, unless the corrections place every landmark there.
        assert!(planes_at(key, 3, &face, Some(item_bytes(0, None).as_slice()), size).is_none());
        assert!(planes_at(key, 3, &face, None, size).is_none());
        let corrections: Vec<FaceKey> = points
            .iter()
            .enumerate()
            .map(|(at, point)| FaceKey {
                frame: 3,
                landmark: at as u16,
                at: [point[0], point[1]],
            })
            .collect();
        let by_hand = FaceRefinement {
            corrections,
            ..face.clone()
        };
        let (keyed, _) = planes_at(key, 3, &by_hand, None, size).unwrap();
        assert_ne!(keyed.id, regions.id);
        assert!(planes_at(key, 4, &by_hand, None, size).is_none());
    }

    #[test]
    fn the_planes_of_a_media_are_its_upright_picture_made_1024_on_its_long_side() {
        assert_eq!(fitted((1920, 1080)), Some((1024, 576)));
        assert_eq!(fitted((1080, 1920)), Some((576, 1024)));
        assert_eq!(fitted((640, 480)), Some((1024, 768)));
        assert_eq!(fitted((0, 480)), None);
    }
}
