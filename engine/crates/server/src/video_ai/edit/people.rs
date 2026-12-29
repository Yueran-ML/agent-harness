//! People (spec §13.2, V2-06): the job `people`, which finds the faces of media, follows them
//! through each media and gives them to the people of the project, and the methods of the People
//! window (pp. 415–417): `people.list`, `people.face`, `people.assign` and `people.reset`.
//!
//! - The job reads two pictures a second of each media asked, at most 1280 on the long side and
//!   colour managed (`media_io::Frames`), finds the faces of each by `YuNet` with their five
//!   points (D30: the model cards of `BlazeFace` and of Face Mesh put the recognition of people
//!   out of their scope, and `OpenCV` pairs `YuNet` with `SFace` for it), and embeds each face by
//!   `SFace` from those points. The detector is reached through a closure of its own ([`Detect`]),
//!   so that another may take its place (VQ3). `clavilux_ai::vision::faces` links the faces into
//!   tracks and the tracks of the whole project into people; the job commits, as one step, the
//!   face library (a `Faces` analysis of the pixel store, the entries of the media analysed
//!   replaced), `set_project_ai {people, faces}` and `set_media_ai {people}` of every media whose
//!   named people changed. What it commits is worked out on the project as it is once the faces
//!   are found, so that naming people meanwhile does not make the long part stale.
//! - It runs only when a client asks (research Q5), never as the engine's own, and it keeps no
//!   series (`series_ids` answers none): a job cancelled or failed is done again whole.
//! - The faces never leave the project folder: no method gives an embedding, and the agent reads
//!   the people's names and counts.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names,
    reason = "pictures are measured in floats and their samples counted back in whole numbers, far \
              below where a float loses one; a face and the faces are named alike"
)]

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use clavilux_ai::vision::faces::{self, Found, Tracker};
use clavilux_infer::models::affine::{cropped, Crop};
use clavilux_infer::models::letterbox::Border;
use clavilux_infer::models::region::sface;
use clavilux_infer::models::region::yunet::{self, Face};
use clavilux_infer::{Cancel, InferError, Input, Output, Runtime};
use clavilux_model::people::{
    FaceSample, FaceTrack, Faces, MediaFaces, Person, FACES_MODEL, FACES_VERSION, LONGEST_NAME,
};
use clavilux_model::time::Rate;
use clavilux_model::{Id, Media, Project};
use clavilux_pixels::{Digest, Plane, Store};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::log::log;
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Kind, Reply, State};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{Frames, FramesWant};
use crate::video_ai::store::{analyses, SeriesId};
use crate::video_ai::VideoParts;

/// The kind of the face library, as its JSON says it (spec §5.3).
const KIND: &str = "faces";

/// A file of a model of the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Model {
    id: &'static str,
    file: &'static str,
}

/// `YuNet` (spec §8.2): the faces of a picture and their five points.
const YUNET: Model = Model {
    id: "yunet",
    file: "face_detection_yunet_2023mar.onnx",
};

/// `SFace` (spec §8.2): the embedding of a face.
const SFACE: Model = Model {
    id: "sface",
    file: "face_recognition_sface_2021dec.onnx",
};

/// The pictures read a second of each media.
const PER_SECOND: u32 = 2;

/// The long side of the pictures read, at most.
const LONG_SIDE: u32 = 1280;

/// The side of the picture of a face that `people.face` gives where it is asked none.
const FACE_SIZE: u32 = 96;

/// The most side of the picture of a face that `people.face` gives.
const MOST_FACE_SIZE: u32 = 256;

/// How much larger than the longer side of a face's box the square of `people.face` is.
const FACE_SCALE: f32 = 1.3;

/// The stage of the job while the faces are found.
const RUNNING: &str = "running_model";

/// The stage of the job while what it found is given to people and committed.
const COMMITTING: &str = "committing";

/// What `people.face` takes.
const FACE_TAKES: &str =
    r#"{"media": "m1", "frame": 120, "rect": [x, y, width, height], "size"?: 96}"#;

/// What `people.assign` takes.
const ASSIGN_TAKES: &str = r#"{"media": "m1", "tracks": [0, 2], "person": "pe-1a2b3c4d" | null | {"new": {"name": "Ada"}}, "revision"?: 12}"#;

/// What `people.reset` takes.
const RESET_TAKES: &str = r#"{"revision"?: 12}"#;

/// The faces of a picture, in shares of it, each with its five points: `YuNet`'s through its run
/// (`yunet::detect`), another detector's in its place (spec VQ3), or a fake in the tests.
type Detect<'a> = &'a dyn Fn(&Plane<[f32; 3]>) -> Result<Vec<Face>, InferError>;

/// The embedding of the face of a picture whose five points (in the picture's pixels) are given:
/// `SFace`'s (`sface::embedding`), or a fake in the tests.
type Embed<'a> = &'a dyn Fn(&Plane<[f32; 3]>, &[[f32; 2]; 5]) -> Result<Vec<f32>, InferError>;

/// What opens the pictures of a media of a project for the job: `media_io::Frames`, or a fake in
/// the tests.
type Open<'a> = &'a mut dyn FnMut(&Project, &Media) -> Result<Box<dyn Pictures>, JobFailure>;

/// What a commit of people checks of the project as it then is (spec §7.5).
type Check = Box<dyn Fn(&Project) -> bool + Send>;

/// What gives a new person of `people.assign` its id, apart from the ids taken.
type NewId<'a> = &'a dyn Fn(&BTreeSet<Id>) -> Id;

/// How many ids of new people `people.assign` made in this process.
static NEW_PEOPLE: AtomicU64 = AtomicU64::new(0);

/// Whether `method` is one of the People window's.
#[must_use]
pub fn is_method(method: &str) -> bool {
    matches!(
        method,
        "people.list" | "people.face" | "people.assign" | "people.reset"
    )
}

/// The lane of a job of people: the processor's, where `YuNet` and `SFace` run (spec §8.2: both
/// run on the processor only).
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The series that a job of people makes: none, as it keeps no partial results (spec §7.9).
///
/// # Errors
/// None: the signature is that of every kind.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of every kind's series_ids (spec §7.9), of which People makes none"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// The fields of the job `people`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// `people`, which the queue ran it by.
    #[serde(default, rename = "kind")]
    _kind: serde::de::IgnoredAny,
    /// The media whose faces are found.
    media: Vec<Id>,
}

/// The fields of the job of `params`.
///
/// # Errors
/// `job_fields` where they are not `{"media": [ids]}`.
fn asked_of(params: &Value) -> Result<Asked, JobFailure> {
    Asked::deserialize(params).map_err(|error| {
        JobFailure::new(
            "job_fields",
            format!("the job people takes {{\"media\": [ids]}}: {error}"),
        )
    })
}

/// Run the job `people {media}` (spec §13.2): find the faces of each media asked, track them,
/// give the tracks of the project to its people, and commit what that changes as one step.
///
/// # Errors
/// `failed` of a job that no client asked, which the engine never asks (research Q5); `model` at
/// once where `YuNet` or `SFace` is not installed (`{"model": id}`), and where a run of one
/// fails; and those of [`job`].
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    if context.asker.is_none() {
        return Err(JobFailure::new(
            "failed",
            "the faces of media are analysed only when a client asks for it",
        ));
    }
    let ai = Arc::clone(&context.parts.ai);
    ready(&ai)?;
    let cancel = context.cancel.clone();
    let detector = run_of(&ai, YUNET, &cancel);
    let embedder = run_of(&ai, SFACE, &cancel);
    let detect = |picture: &Plane<[f32; 3]>| yunet::detect(picture, faces::LOW, &detector);
    let embed = |picture: &Plane<[f32; 3]>, points: &[[f32; 2]; 5]| {
        sface::embedding(picture, points, &embedder)
    };
    let models = Models {
        detector: YUNET.id,
        detect: &detect,
        embedder: SFACE.id,
        embed: &embed,
    };
    let mut open = |project: &Project, media: &Media| -> Result<Box<dyn Pictures>, JobFailure> {
        let frames = Frames::open(project, media, frames_wanted())
            .map_err(|fault| JobFailure::new("failed", fault.message))?;
        Ok(Box::new(frames))
    };
    job(context, params, &mut open, &models)
}

/// The job `people` once its models are reached through `models` and the pictures of a media are
/// opened by `open` (what the tests give fakes of): the media asked chosen from the project as it
/// is, their faces found ([`analyse`]), and what that changes worked out on the project as it is
/// once they are found ([`outcome_of`]).
///
/// # Errors
/// `job_fields` where its fields are not the kind's; `no_media` where it names no media, one
/// that is not there or one without a picture; `model` where a run of a model fails (`{"model":
/// id}`); `failed` where a media cannot be read or the library cannot be written; `cancelled`;
/// `stale` where a media whose faces were found is no longer of the file that they were found in.
fn job(
    context: &mut VideoJobContext<'_>,
    params: &Value,
    open: Open<'_>,
    models: &Models<'_>,
) -> Result<JobOutcome, JobFailure> {
    let asked = asked_of(params)?;
    let parts = Arc::clone(&context.parts);
    let read = parts.state.blocking_lock().snapshot();
    let media = chosen(&read, &asked.media)?;
    let (mut analysed, unread) = {
        let mut steps = Steps::new(&mut *context.progress, &context.cancel);
        let analysed = analyse(&read, &media, open, models, &mut steps)?;
        (analysed, steps.unread)
    };
    (context.progress)(Progress {
        stage: COMMITTING,
        share: 0.0,
        done: None,
        eta: None,
    });
    let project = parts.state.blocking_lock().snapshot();
    let mut skipped = Vec::new();
    analysed.retain(|entry| {
        if project
            .media
            .iter()
            .any(|m| m.identity.digest == entry.media)
        {
            return true;
        }
        if let Some(old) = media.iter().find(|m| m.identity.digest == entry.media) {
            skipped.push(old.id.clone());
        }
        false
    });
    if analysed.is_empty() {
        return Err(JobFailure::new("stale", "all analysed sources changed"));
    }
    let mut outcome = outcome_of(&parts.pixels, &project, analysed)?;
    if !unread.is_empty() {
        outcome.result["unread"] = json!(unread);
    }
    if !skipped.is_empty() {
        outcome.result["skipped"] = json!(skipped);
    }
    Ok(outcome)
}

/// What the job commits of the faces `analysed` on `project` (spec §7.5): the face library made of
/// them and of the one that the project names ([`made_of`]), put in `pixels`; the changes that
/// name it and the people ([`changes_of`]); what the commit checks of the project as it then is
/// ([`unchanged`]); and what the job tells it made ([`result_of`]).
///
/// # Errors
/// `stale` where no media of `project` is of a file whose faces were found any more; `failed`
/// where the library cannot be written.
fn outcome_of(
    pixels: &Store,
    project: &Project,
    analysed: Vec<MediaFaces>,
) -> Result<JobOutcome, JobFailure> {
    let digests: Vec<String> = analysed.iter().map(|entry| entry.media.clone()).collect();
    let made = made_of(project, library_of(pixels, project), analysed)?;
    let digest = analyses::put(pixels, &made.faces)
        .map_err(|fault| JobFailure::new("failed", fault.message))?;
    Ok(JobOutcome {
        changes: changes_of(&made, &digest),
        check: unchanged(project, &made, &digests),
        result: result_of(&made, &digests),
        unrecorded: false,
    })
}

/// The models that the job runs, each named where it fails.
struct Models<'a> {
    /// The id of the model that `detect` runs.
    detector: &'static str,
    detect: Detect<'a>,
    /// The id of the model that `embed` runs.
    embedder: &'static str,
    embed: Embed<'a>,
}

/// What the job reads the pictures of a media through.
trait Pictures {
    /// The upright picture of source frame `frame`, display sRGB 0..1; none where it cannot be
    /// read or is past the end.
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>>;
    /// How many source frames the media has.
    fn frames(&self) -> i64;
    /// The rate of its frames.
    fn rate(&self) -> Rate;
}

impl Pictures for Frames {
    fn picture(&mut self, frame: i64) -> Option<Plane<[f32; 3]>> {
        Frames::picture(self, frame)
    }

    fn frames(&self) -> i64 {
        Frames::frames(self)
    }

    fn rate(&self) -> Rate {
        Frames::rate(self)
    }
}

/// The pictures that faces are found in (spec §13.2): at most 1280 on the long side, of a proxy
/// where there is one (the numbers of its frames are the original's), colour managed.
fn frames_wanted() -> FramesWant {
    FramesWant {
        long_side: LONG_SIDE,
        original: false,
        managed: true,
    }
}

/// How the job tells how far it has come, and whether it is to stop.
struct Steps<'a> {
    progress: &'a mut dyn FnMut(Progress),
    cancel: &'a Cancel,
    /// About how many pictures are read of every media together (of their durations).
    total: usize,
    /// How many are read.
    done: usize,
    unread: Vec<Id>,
    began: Instant,
}

impl<'a> Steps<'a> {
    fn new(progress: &'a mut dyn FnMut(Progress), cancel: &'a Cancel) -> Steps<'a> {
        Steps {
            progress,
            cancel,
            total: 1,
            done: 0,
            unread: Vec::new(),
            began: Instant::now(),
        }
    }

    /// Nothing where the job goes on.
    ///
    /// # Errors
    /// `cancelled` where it was cancelled.
    fn check(&self) -> Result<(), JobFailure> {
        if self.cancel.is_cancelled() {
            Err(cancelled())
        } else {
            Ok(())
        }
    }

    /// One more picture read: told, with the time that the rest is expected to take.
    fn advance(&mut self) {
        self.done += 1;
        let share = (self.done as f64 / self.total.max(1) as f64).min(1.0);
        let eta = if share > 0.0 && share < 1.0 {
            Some(self.began.elapsed().as_secs_f64() * (1.0 - share) / share)
        } else {
            None
        };
        (self.progress)(Progress {
            stage: RUNNING,
            share,
            done: None,
            eta,
        });
    }
}

/// The failure of a job of people that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the analysis of people was cancelled")
}

/// The failure of a job of people whose model `model` is not installed: at once, before anything
/// is read (spec §7.1).
fn missing_model(model: &'static str) -> JobFailure {
    JobFailure {
        reason: "model",
        message: format!("{model} is not installed"),
        result: Some(json!({ "model": model })),
    }
}

/// Why a job of people failed where a run of `model` failed with `error`: `cancelled` where it
/// was cancelled, else `model` (`{"model": id}`).
fn failure_of(model: &'static str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

/// Nothing where `YuNet` and `SFace` are both installed.
///
/// # Errors
/// `model` (`{"model": id}`) of the first that is not.
fn ready(ai: &Runtime) -> Result<(), JobFailure> {
    let mut missing = Vec::new();
    for model in [YUNET, SFACE] {
        let present = ai
            .status(model.id)
            .is_some_and(|status| status.state.is_present());
        if !present {
            missing.push(model.id);
        }
    }
    if let Some(first) = missing.first() {
        let mut problem = missing_model(first);
        problem.result = Some(json!({ "model": first, "models": missing }));
        return Err(problem);
    }
    Ok(())
}

/// The run of `model`'s file on `ai`, cancelled by `cancel`.
fn run_of<'a>(
    ai: &'a Runtime,
    model: Model,
    cancel: &'a Cancel,
) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + 'a {
    move |inputs| ai.run(model.id, model.file, inputs, cancel)
}

/// The media of `ids` in `project`, in the order asked, those of one file once (by its
/// identity).
///
/// # Errors
/// `no_media` where `ids` is empty, where one is not there, or where one has no picture.
fn chosen<'p>(project: &'p Project, ids: &[Id]) -> Result<Vec<&'p Media>, JobFailure> {
    if ids.is_empty() {
        return Err(JobFailure::new("no_media", "the job people names no media"));
    }
    let mut chosen: Vec<&Media> = Vec::new();
    for id in ids {
        let Some(media) = project
            .media
            .iter()
            .map(|media| &**media)
            .find(|media| media.id == *id)
        else {
            return Err(JobFailure::new(
                "no_media",
                format!("there is no media {id}"),
            ));
        };
        if media.facts.video.is_none() {
            return Err(JobFailure::new(
                "no_media",
                format!("media {id} has no picture to find faces in"),
            ));
        }
        if !chosen
            .iter()
            .any(|other| other.identity.digest == media.identity.digest)
        {
            chosen.push(media);
        }
    }
    Ok(chosen)
}

/// About how many pictures of `media` the job reads: [`PER_SECOND`] a second of its duration, at
/// least one.
fn samples_about(media: &Media) -> usize {
    let duration = &media.facts.duration;
    let seconds = duration.ticks.max(0) as f64 / f64::from(duration.scale.max(1));
    (seconds * f64::from(PER_SECOND)).ceil().max(1.0) as usize
}

/// The source frames read of media of `frames` frames at `rate`: [`PER_SECOND`] a second, the
/// frame nearest to each time from 0 (a half rounded up), each once; frame 0 alone of media of
/// one frame or of none told.
fn sample_frames(frames: i64, rate: Rate) -> Vec<i64> {
    if frames <= 1 {
        return vec![0];
    }
    let num = i64::from(rate.num.max(1));
    let den = i64::from(rate.den.max(1));
    let per = i64::from(PER_SECOND);
    let mut sampled: Vec<i64> = Vec::new();
    let mut sample = 0_i64;
    loop {
        let frame = (2 * sample * num + per * den) / (2 * per * den);
        if frame >= frames {
            return sampled;
        }
        if sampled.last().is_none_or(|&last| frame > last) {
            sampled.push(frame);
        }
        sample += 1;
    }
}

/// The faces of each media of `chosen` (of `project`), read through what `open` gives of it and
/// run through `models`: its tracks, by the identity of its file, at the rate of its pictures.
///
/// # Errors
/// What opening a media, a run of a model or cancelling fails with.
fn analyse(
    project: &Project,
    chosen: &[&Media],
    open: Open<'_>,
    models: &Models<'_>,
    steps: &mut Steps<'_>,
) -> Result<Vec<MediaFaces>, JobFailure> {
    steps.total = chosen
        .iter()
        .map(|&media| samples_about(media))
        .sum::<usize>()
        .max(1);
    let mut analysed = Vec::with_capacity(chosen.len());
    let mut first_error = None;
    for &media in chosen {
        steps.check()?;
        let mut pictures = match open(project, media) {
            Ok(reader) => reader,
            Err(error) if error.reason == "cancelled" => return Err(error),
            Err(error) => {
                steps.unread.push(media.id.clone());
                first_error.get_or_insert(error);
                continue;
            }
        };
        let frames = sample_frames(pictures.frames(), pictures.rate());
        let Some(tracks) = tracks_of(&mut *pictures, &frames, models, steps)? else {
            steps.unread.push(media.id.clone());
            first_error.get_or_insert_with(|| {
                JobFailure::new(
                    "failed",
                    format!("too many unreadable frames in {}", media.path),
                )
            });
            continue;
        };
        analysed.push(MediaFaces {
            media: media.identity.digest.clone(),
            rate: pictures.rate(),
            tracks,
        });
    }
    if analysed.is_empty() {
        if let Some(error) = first_error {
            return Err(error);
        }
    }
    Ok(analysed)
}

/// The tracks of the faces of the pictures of `frames`, read through `pictures`: a picture that
/// cannot be read is one in which no face is found, and counts as a sample that every track
/// missed.
///
/// # Errors
/// What a run of a model or cancelling fails with.
fn tracks_of(
    pictures: &mut dyn Pictures,
    frames: &[i64],
    models: &Models<'_>,
    steps: &mut Steps<'_>,
) -> Result<Option<Vec<FaceTrack>>, JobFailure> {
    let mut tracker = Tracker::new();
    let mut unread = 0;
    for (sample, &frame) in (0_i64..).zip(frames) {
        steps.check()?;
        if let Some(picture) = pictures.picture(frame) {
            tracker.push(sample, faces_in(&picture, frame, models)?);
        } else {
            unread += 1;
        }
        steps.advance();
    }
    // Never replace the existing tracks by a spurious empty analysis.
    Ok((unread * 2 < frames.len()).then(|| tracker.finish()))
}

/// The faces of `picture`, source frame `frame`, that score at least `faces::LOW` (the second
/// stage of the tracks' association takes them), each with its embedding and its quality.
///
/// # Errors
/// What a run of the detector or of the embedder fails with (`model` and its id, or `cancelled`).
fn faces_in(
    picture: &Plane<[f32; 3]>,
    frame: i64,
    models: &Models<'_>,
) -> Result<Vec<Found>, JobFailure> {
    let detected = (models.detect)(picture).map_err(|error| failure_of(models.detector, &error))?;
    let mut found = Vec::with_capacity(detected.len());
    for face in detected.iter().filter(|face| face.score >= faces::LOW) {
        let points = in_pixels(face.points, picture);
        let embedding = (models.embed)(picture, &points)
            .map_err(|error| failure_of(models.embedder, &error))?;
        found.push(found_of(picture, frame, face, &points, embedding));
    }
    Ok(found)
}

/// Points in shares of `picture` made points in its pixels.
fn in_pixels(points: [[f32; 2]; 5], picture: &Plane<[f32; 3]>) -> [[f32; 2]; 5] {
    let (width, height) = (picture.width as f32, picture.height as f32);
    points.map(|[x, y]| [x * width, y * height])
}

/// The face `face` of `picture` (source frame `frame`) as it is tracked, its five points in the
/// picture's pixels: its quality the score times the sharpness of the crop of its box times the
/// distance of its eyes over its width (spec §13.2).
fn found_of(
    picture: &Plane<[f32; 3]>,
    frame: i64,
    face: &Face,
    points: &[[f32; 2]; 5],
    embedding: Vec<f32>,
) -> Found {
    let (width, height) = (picture.width as f32, picture.height as f32);
    let rect = [
        face.rect[0] * width,
        face.rect[1] * height,
        face.rect[2] * width,
        face.rect[3] * height,
    ];
    let sharpness = faces::sharpness(&luma_crop(picture, rect), faces::CROP);
    let frontality = faces::frontality(points[0], points[1], rect[2]);
    Found {
        frame,
        rect: face.rect,
        score: face.score,
        quality: faces::quality(face.score, sharpness, frontality),
        embedding,
    }
}

/// The luma of the square about the box `rect` (the picture's pixels: x, y, width, height),
/// sampled at `faces::CROP` × `faces::CROP` as `SFace` is shown a face, what lies off the
/// picture its edge (so that a face at the edge of the picture is not made sharp by a border).
/// None of a box of no size.
fn luma_crop(picture: &Plane<[f32; 3]>, rect: [f32; 4]) -> Vec<f32> {
    let crop = Crop::around(rect, 1.0, 0.0);
    if !crop.is_usable() || picture.width == 0 || picture.height == 0 {
        return Vec::new();
    }
    cropped(picture, crop, faces::CROP as u32, Border::Edge)
        .data
        .iter()
        .map(|&[red, green, blue]| 0.2126 * red + 0.7152 * green + 0.0722 * blue)
        .collect()
}

/// The face library of `project` where it names one that can be read; none where it names none.
/// One that cannot be read, or that is of another kind or version, is told in the log and taken
/// for none, so that the faces can be analysed again.
fn library_of(pixels: &Store, project: &Project) -> Option<Faces> {
    let digest = project.ai.faces.as_deref()?;
    match analyses::get_of::<Faces>(pixels, digest, KIND, FACES_VERSION) {
        Ok(faces) => Some(faces),
        Err(fault) => {
            log(
                "people_library",
                &json!({"digest": digest, "message": fault.message}),
            );
            None
        }
    }
}

/// A face library of no faces yet.
fn empty_library() -> Faces {
    Faces {
        version: FACES_VERSION,
        kind: KIND.to_owned(),
        model: FACES_MODEL.to_owned(),
        media: Vec::new(),
        people: Vec::new(),
    }
}

/// What a commit of people makes of a project: the face library, the people, and the named people
/// of every media whose `ai.people` changes.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    faces: Faces,
    people: Vec<Person>,
    media: Vec<(Id, Vec<Id>)>,
}

/// What the job commits of the faces `analysed` (by the identities of their files) on `project`
/// and its library: each entry put in the place of the media's own (what was assigned by hand
/// in it kept, `faces::carry_manual`), the entries of files that no media of the project is of
/// let go, the tracks of the project given to people again (`faces::cluster`).
///
/// # Errors
/// `stale` where no media of `project` is of a file whose faces were found any more.
fn made_of(
    project: &Project,
    library: Option<Faces>,
    analysed: Vec<MediaFaces>,
) -> Result<Made, JobFailure> {
    let mut faces = library.unwrap_or_else(empty_library);
    FACES_MODEL.clone_into(&mut faces.model);
    for mut entry in analysed {
        if !project
            .media
            .iter()
            .any(|media| media.identity.digest == entry.media)
        {
            return Err(JobFailure::new(
                "stale",
                "a media whose faces were found is no longer of the file that they were found in",
            ));
        }
        if let Some(old) = faces.media.iter().find(|old| old.media == entry.media) {
            faces::carry_manual(old, &mut entry);
        }
        faces::replace(&mut faces, entry);
    }
    prune(&mut faces, project);
    let people = faces::cluster(&mut faces, &project.ai.people, &person_of_centroid);
    let media = named_changes(project, &faces, &people);
    Ok(Made {
        faces,
        people,
        media,
    })
}

/// `faces` without the entries of files that no media of `project` is of.
fn prune(faces: &mut Faces, project: &Project) {
    let digests: BTreeSet<&str> = project
        .media
        .iter()
        .map(|media| media.identity.digest.as_str())
        .collect();
    faces
        .media
        .retain(|entry| digests.contains(entry.media.as_str()));
}

/// The media of `project` whose named people (`faces::named_in`) are not what their `ai.people`
/// holds: each with what it is to hold.
fn named_changes(project: &Project, faces: &Faces, people: &[Person]) -> Vec<(Id, Vec<Id>)> {
    project
        .media
        .iter()
        .filter_map(|media| {
            let named = faces::named_in(faces, people, &media.identity.digest);
            (named != media.ai.people).then(|| (media.id.clone(), named))
        })
        .collect()
}

/// The changes of a commit of people, as the wire writes them: the people and the library named
/// by `digest` first, so that a person that media comes to name is there (and a named person is
/// never let go, so that none that media names leaves the list), then the named people of each
/// media.
fn changes_of(made: &Made, digest: &str) -> Vec<Value> {
    let mut changes = vec![json!({
        "op": "set_project_ai",
        "people": made.people,
        "faces": digest,
    })];
    changes.extend(made.media.iter().map(|(id, people)| {
        json!({
            "op": "set_media_ai",
            "id": id,
            "people": people,
        })
    }));
    changes
}

/// What a commit of `made`, worked out on `project`, checks of the project as it then is: its
/// people and its face library as they were, and every media that it names, or whose faces
/// (`digests`) it found, of the same file and naming the same people.
fn unchanged(project: &Project, made: &Made, digests: &[String]) -> Check {
    let people = project.ai.people.clone();
    let faces = project.ai.faces.clone();
    let watched: Vec<Watched> = project
        .media
        .iter()
        .filter(|media| {
            digests.contains(&media.identity.digest)
                || made.media.iter().any(|(id, _)| *id == media.id)
        })
        .map(|media| Watched {
            id: media.id.clone(),
            digest: media.identity.digest.clone(),
            people: media.ai.people.clone(),
        })
        .collect();
    Box::new(move |now: &Project| {
        now.ai.people == people
            && now.ai.faces == faces
            && watched.iter().all(|was| {
                now.media.iter().any(|media| {
                    media.id == was.id
                        && media.identity.digest == was.digest
                        && media.ai.people == was.people
                })
            })
    })
}

/// A media as a commit of people read it.
struct Watched {
    id: Id,
    digest: String,
    people: Vec<Id>,
}

/// What the job tells it made (spec §7.2): how many people the tracks of the media analysed
/// (`digests`) are of, and how many tracks it found.
fn result_of(made: &Made, digests: &[String]) -> Value {
    let tracks: Vec<&FaceTrack> = made
        .faces
        .media
        .iter()
        .filter(|entry| digests.contains(&entry.media))
        .flat_map(|entry| &entry.tracks)
        .collect();
    let people: BTreeSet<&str> = tracks
        .iter()
        .filter_map(|track| track.person.as_deref())
        .collect();
    json!({"people": people.len(), "tracks": tracks.len()})
}

/// The id of a new person that the job found (spec §13.2): `pe-` and 8 hexadecimal digits of the
/// digest of its centroid (its floats, little-endian), with the number of tries after the first.
fn person_of_centroid(centroid: &[f32], attempt: u32) -> Id {
    let mut seed: Vec<u8> = centroid
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    if attempt > 0 {
        seed.extend_from_slice(&attempt.to_le_bytes());
    }
    person_id(&seed)
}

/// The id of a new person of `people.assign` (New Person, spec §13.2): `pe-` and 8 hexadecimal
/// digits of the digest of the clock and of a count, none of `taken`.
fn new_person(taken: &BTreeSet<Id>) -> Id {
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros();
    loop {
        let count = NEW_PEOPLE.fetch_add(1, Ordering::Relaxed);
        let mut seed = clock.to_le_bytes().to_vec();
        seed.extend_from_slice(&count.to_le_bytes());
        let id = person_id(&seed);
        if !taken.contains(&id) {
            return id;
        }
    }
}

/// `pe-` and the first 8 hexadecimal digits of the SHA-256 of `seed`.
fn person_id(seed: &[u8]) -> Id {
    let hex = Digest::of(seed).hex();
    format!("pe-{}", hex.get(..8).unwrap_or_default())
}

/// The methods of the People window (spec §13.2, §19): answered with what each gives, or refused.
///
/// # Errors
/// The refusal of the method asked (`-32602` with a `reason`, `-32001` where the project changed),
/// and `-32601` of a method that is none of them.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let result = match method {
        "people.list" => list(engine, params).await?,
        "people.face" => face(engine, params).await?,
        "people.assign" => assign(engine, kind, params).await?,
        "people.reset" => reset(engine, kind, params).await?,
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    Ok(answer(connection, id, &result))
}

/// Answer the request `id` with `result`, after what was told of the change that it made.
fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}

/// `work` done on a thread where it may wait (it reads the face library, and pictures).
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// A refusal of the params of a method of people (`-32602`), of `reason`.
fn refused(reason: &str, message: impl Into<String>) -> Fault {
    Fault::params(message).with_data(json!({ "reason": reason }))
}

/// The refusal of a change worked out on a project whose people or faces changed before it was
/// applied (`-32001` `stale`).
fn stale() -> Fault {
    Fault::new(
        rpc::REFUSED,
        "the people or the faces of the project changed while this was worked out",
    )
    .with_data(json!({"reason": "stale"}))
}

/// `people.list {}` (spec §13.2): the people of the project and the tracks of nobody.
async fn list(engine: &Engine, params: Option<&RawValue>) -> Result<Value, Fault> {
    rpc::no_params("people.list", params)?;
    let project = session::snapshot(engine).await;
    let pixels = Arc::clone(engine.pixels());
    blocking(move || Ok(listed(&project, library_of(&pixels, &project).as_ref()))).await
}

/// A track of the library as `people.list` tells it: of the first media of the project of its
/// file.
struct Listed<'a> {
    media: &'a str,
    digest: &'a str,
    track: &'a FaceTrack,
}

impl Listed<'_> {
    /// The sample that the page shows of it: its best, else its first.
    fn best(&self) -> Option<&FaceSample> {
        usize::try_from(self.track.best)
            .ok()
            .and_then(|best| self.track.samples.get(best))
            .or_else(|| self.track.samples.first())
    }

    /// Its face as `people.list` tells it: `{"media", "frame", "rect"}`; none of no sample.
    fn sample(&self) -> Option<Value> {
        self.best().map(|best| {
            json!({
                "media": self.media,
                "frame": best.frame,
                "rect": best.rect,
            })
        })
    }

    /// The track as `people.list` tells it: `{"media", "track", "frame", "rect", "manual"}`, the
    /// frame and the box those of its best sample: what `people.face` and `people.assign` are
    /// asked of it.
    fn json(&self) -> Value {
        let (frame, rect) = self
            .best()
            .map_or((0, [0.0; 4]), |best| (best.frame, best.rect));
        json!({
            "media": self.media,
            "track": self.track.track,
            "frame": frame,
            "rect": rect,
            "manual": self.track.manual,
        })
    }
}

/// The tracks of `faces` that `people.list` tells, in the library's order: each of the first media
/// of `project` of its file; those of files that no media of the project is of left out.
fn listed_tracks<'a>(project: &'a Project, faces: &'a Faces) -> Vec<Listed<'a>> {
    let mut first: HashMap<&str, &str> = HashMap::new();
    for media in &project.media {
        first
            .entry(media.identity.digest.as_str())
            .or_insert(media.id.as_str());
    }
    let mut listed = Vec::new();
    for entry in &faces.media {
        let Some(&media) = first.get(entry.media.as_str()) else {
            continue;
        };
        listed.extend(entry.tracks.iter().map(|track| Listed {
            media,
            digest: entry.media.as_str(),
            track,
        }));
    }
    listed
}

/// What `people.list` answers of `project` and its face library (spec §13.2): each person of the
/// project in its order; how many tracks are of nobody (`unassigned`); and those tracks
/// (`others`, the faces of Other People, which the page shows and gives to people).
fn listed(project: &Project, faces: Option<&Faces>) -> Value {
    let tracks = faces.map_or_else(Vec::new, |faces| listed_tracks(project, faces));
    let people: Vec<Value> = project
        .ai
        .people
        .iter()
        .map(|person| person_listed(project, &tracks, person))
        .collect();
    let others: Vec<Value> = tracks
        .iter()
        .filter(|listed| listed.track.person.is_none())
        .map(Listed::json)
        .collect();
    let unassigned = others.len();
    json!({"people": people, "unassigned": unassigned, "others": others})
}

/// `person` as `people.list` tells it: its id, name and role; the media whose files hold a track
/// of it, in the project's order; how many tracks are its; its face (`sample`: the best sample of
/// its longest track, the first of equals; left out where it has none); and each of its tracks
/// (`faces`).
fn person_listed(project: &Project, tracks: &[Listed<'_>], person: &Person) -> Value {
    let own: Vec<&Listed<'_>> = tracks
        .iter()
        .filter(|listed| listed.track.person.as_deref() == Some(person.id.as_str()))
        .collect();
    let digests: BTreeSet<&str> = own.iter().map(|listed| listed.digest).collect();
    let media: Vec<&str> = project
        .media
        .iter()
        .filter(|media| digests.contains(media.identity.digest.as_str()))
        .map(|media| media.id.as_str())
        .collect();
    let faces: Vec<Value> = own.iter().map(|&listed| listed.json()).collect();
    let mut told = json!({
        "id": person.id,
        "name": person.name,
        "role": person.role,
        "media": media,
        "tracks": own.len(),
        "faces": faces,
    });
    let sample = own
        .iter()
        .rev()
        .max_by_key(|listed| listed.track.samples.len())
        .and_then(|listed| listed.sample());
    if let Some(sample) = sample {
        told["sample"] = sample;
    }
    told
}

/// The params of `people.face`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FaceAsked {
    media: Id,
    /// A source frame of the media.
    frame: i64,
    /// The face's box: x, y, width and height, in shares of the upright picture.
    rect: [f32; 4],
    #[serde(default)]
    size: Option<u32>,
}

/// `people.face {media, frame, rect, size?}` (spec §13.2): the square of `size` pixels (96 where
/// none, at most 256) about the face of `rect` at `frame`, [`FACE_SCALE`] × its box, of the
/// picture as the job reads it, as a PNG (R'G'B'A of 8 bits, base64).
async fn face(engine: &Engine, params: Option<&RawValue>) -> Result<Value, Fault> {
    let asked: FaceAsked = rpc::params("people.face", FACE_TAKES, params)?;
    let size = face_size(asked.size)?;
    check_rect(asked.rect)?;
    let project = session::snapshot(engine).await;
    blocking(move || {
        let media = media_in(&project, &asked.media)?;
        // Hold one decoder per blocking worker, never across projects or edits.
        thread_local! {
            static LAST: std::cell::RefCell<Option<(std::sync::Weak<Project>, Id, Frames)>> =
                const { std::cell::RefCell::new(None) };
        }
        let picture = LAST
            .with(|last| -> Result<_, Fault> {
                let mut cached = last.borrow_mut();
                if let Some((previous, id, frames)) = cached.as_mut() {
                    if *id == media.id && previous.ptr_eq(&Arc::downgrade(&project)) {
                        if let Some(frame) = frames.picture(asked.frame) {
                            return Ok(Some(frame));
                        }
                    }
                }
                *cached = None;
                let mut frames = Frames::open(&project, media, frames_wanted())?;
                let picture = frames.picture(asked.frame);
                if picture.is_some() {
                    *cached = Some((Arc::downgrade(&project), media.id.clone(), frames));
                }
                Ok(picture)
            })?
            .ok_or_else(|| {
                refused(
                    "frame",
                    format!(
                        "frame {} of media {} cannot be read",
                        asked.frame, asked.media
                    ),
                )
            })?;
        let png = face_png(&picture, asked.rect, size)?;
        Ok(json!({"png": STANDARD.encode(png), "width": size, "height": size}))
    })
    .await
}

/// The side of the picture of a face asked: [`FACE_SIZE`] where none is.
///
/// # Errors
/// `size` where it is not 1 to [`MOST_FACE_SIZE`].
fn face_size(size: Option<u32>) -> Result<u32, Fault> {
    match size {
        None => Ok(FACE_SIZE),
        Some(size) if (1..=MOST_FACE_SIZE).contains(&size) => Ok(size),
        Some(size) => Err(refused(
            "size",
            format!(
                "the side of the picture of a face is 1 to {MOST_FACE_SIZE} pixels, not {size}"
            ),
        )),
    }
}

/// Nothing where `rect` is a box: four finite numbers, of a width and a height above 0.
///
/// # Errors
/// `rect` where it is not.
fn check_rect(rect: [f32; 4]) -> Result<(), Fault> {
    if rect.into_iter().all(f32::is_finite) && rect[2] > 0.0 && rect[3] > 0.0 {
        Ok(())
    } else {
        Err(refused(
            "rect",
            "the box of a face is [x, y, width, height] in shares of the picture, of a width and a height above 0",
        ))
    }
}

/// The media `id` of `project`.
///
/// # Errors
/// `media` where there is none, or where it has no picture.
fn media_in<'p>(project: &'p Project, id: &str) -> Result<&'p Media, Fault> {
    let media = project
        .media
        .iter()
        .map(|media| &**media)
        .find(|media| media.id == id)
        .ok_or_else(|| refused("media", format!("there is no media {id}")))?;
    if media.facts.video.is_none() {
        return Err(refused("media", format!("media {id} has no picture")));
    }
    Ok(media)
}

/// The square that `people.face` crops for a face of box `rect` (shares) of a picture of `width`
/// × `height`: [`FACE_SCALE`] × the longer side of the box, about its centre, no larger than the
/// shorter side of the picture, moved within the picture where it lies across an edge.
fn face_square(rect: [f32; 4], width: u32, height: u32) -> Crop {
    let (wide, high) = (width as f32, height as f32);
    let side = ((rect[2] * wide).max(rect[3] * high) * FACE_SCALE)
        .min(wide.min(high))
        .max(1.0);
    let half = side / 2.0;
    let within = |middle: f32, length: f32| middle.clamp(half, (length - half).max(half));
    Crop {
        centre: [
            within((rect[0] + rect[2] / 2.0) * wide, wide),
            within((rect[1] + rect[3] / 2.0) * high, high),
        ],
        side,
        angle: 0.0,
    }
}

/// The PNG (R'G'B'A of 8 bits) of the square that `people.face` crops of `picture` for a face of
/// box `rect`, sampled at `size` × `size`.
///
/// # Errors
/// `-32002` where the PNG cannot be made.
fn face_png(picture: &Plane<[f32; 3]>, rect: [f32; 4], size: u32) -> Result<Vec<u8>, Fault> {
    let crop = face_square(rect, picture.width, picture.height);
    let square = cropped(picture, crop, size, Border::Edge);
    let mut rgba = Vec::with_capacity(square.data.len() * 4);
    for pixel in &square.data {
        rgba.extend(pixel.map(byte_of));
        rgba.push(u8::MAX);
    }
    png_of(size, size, &rgba)
}

/// A value of 0..1 as a byte, rounded (a NaN: 0).
fn byte_of(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// A PNG of `width` × `height` R'G'B'A samples of 8 bits.
///
/// # Errors
/// `-32002` where it cannot be made.
fn png_of(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, Fault> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(rgba))
        .map_err(|error| {
            Fault::new(
                rpc::CANNOT_READ,
                format!("the picture of a face cannot be made a PNG: {error}"),
            )
        })?;
    Ok(bytes)
}

/// The params of `people.assign`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignAsked {
    media: Id,
    /// The numbers of tracks of the media's faces.
    tracks: Vec<u32>,
    /// An id, `null` (Untag) or `{"new": {"name"}}` (New Person).
    person: Value,
    #[serde(default)]
    revision: Option<u64>,
}

/// `{"new": {"name"?}}` of `people.assign`: New Person.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPerson {
    new: NewName,
}

/// The name of a new person: empty where none is given.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewName {
    #[serde(default)]
    name: String,
}

/// Who `people.assign` gives tracks to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Assignee {
    /// A person of the project, by id.
    Person(Id),
    /// Nobody (Untag).
    Untag,
    /// A new person of this name (New Person).
    New(String),
}

/// Who the `person` of `people.assign` is.
///
/// # Errors
/// `person` where it is neither an id, nor `null`, nor `{"new": {"name"}}` of a name of at most
/// 100 characters.
fn assignee_of(person: &Value) -> Result<Assignee, Fault> {
    match person {
        Value::Null => Ok(Assignee::Untag),
        Value::String(id) => Ok(Assignee::Person(id.clone())),
        Value::Object(_) => {
            let asked = NewPerson::deserialize(person).map_err(|error| {
                refused(
                    "person",
                    format!("a new person is {{\"new\": {{\"name\": \"Ada\"}}}}: {error}"),
                )
            })?;
            if asked.new.name.chars().count() > LONGEST_NAME {
                return Err(refused(
                    "person",
                    format!("the name of a person is at most {LONGEST_NAME} characters"),
                ));
            }
            Ok(Assignee::New(asked.new.name))
        }
        _ => Err(refused(
            "person",
            "the person given tracks is an id, null (Untag), or {\"new\": {\"name\"}} (New Person)",
        )),
    }
}

/// `people.assign {media, tracks, person, revision?}` (spec §13.2): the tracks given to a person
/// (or to nobody, or to a new person), marked as assigned by hand, the centroids made again and
/// the names written to media; one step. `{revision, person}`.
async fn assign(engine: &Engine, kind: Kind, params: Option<&RawValue>) -> Result<Value, Fault> {
    let asked: AssignAsked = rpc::params("people.assign", ASSIGN_TAKES, params)?;
    let assignee = assignee_of(&asked.person)?;
    let state = Arc::clone(&engine.state);
    let pixels = Arc::clone(engine.pixels());
    blocking(move || {
        let project = begun(&state, asked.revision)?;
        let library = library_of(&pixels, &project).ok_or_else(|| {
            refused(
                "faces",
                "the project has no faces analysed: analyse media for people first",
            )
        })?;
        let (made, person) = assigned(
            &project,
            library,
            &asked.media,
            &asked.tracks,
            &assignee,
            &new_person,
        )?;
        let check = unchanged(&project, &made, &[]);
        let digest = analyses::put(&pixels, &made.faces)?;
        let mut locked = state.blocking_lock();
        held_at(&locked, asked.revision)?;
        let now = locked.snapshot();
        if !check(now.as_ref()) {
            return Err(stale());
        }
        let revision = applied(&mut locked, kind, changes_of(&made, &digest))?;
        drop(locked);
        Ok(json!({"revision": revision, "person": person}))
    })
    .await
}

/// Nothing where `revision`, if given, is the revision that `state` is at.
///
/// # Errors
/// `-32001` `stale_revision` where it is at another.
fn held_at(state: &State, revision: Option<u64>) -> Result<(), Fault> {
    let now = state.revision();
    match revision {
        Some(expected) if expected != now => Err(session::stale_revision(expected, now)),
        _ => Ok(()),
    }
}

/// The project as a request begins, where `revision`, if given, is its revision.
///
/// # Errors
/// `-32001` `stale_revision` where it is at another.
fn begun(state: &Mutex<State>, revision: Option<u64>) -> Result<Arc<Project>, Fault> {
    let state = state.blocking_lock();
    held_at(&state, revision)?;
    Ok(state.snapshot())
}

/// `changes` applied as one transaction of `kind`: its revision, or the revision that the project
/// is at where they change nothing.
///
/// # Errors
/// The refusal of the transaction.
fn applied(state: &mut State, kind: Kind, changes: Vec<Value>) -> Result<u64, Fault> {
    match state.apply_for(kind, changes) {
        Ok(revision) => Ok(revision),
        Err(fault) if reason_of(&fault) == Some("empty") => Ok(state.revision()),
        Err(fault) => Err(fault),
    }
}

/// The reason of a refusal, where it gives one.
fn reason_of(fault: &Fault) -> Option<&str> {
    fault.data.as_ref()?.get("reason")?.as_str()
}

/// What `people.assign` makes of `project` and its library `faces`: the tracks `tracks` of the
/// media `media` given to `assignee` (a new person named by `new_id`, after the others) and
/// marked as assigned by hand, the entries of files that no media of the project is of let go,
/// the centroids made again (`faces::settle`) and the named people of each media worked out
/// again. With the id of the person given the tracks, none for Untag.
///
/// # Errors
/// `media` where there is no such media or its faces were not analysed; `tracks` where none is
/// given or one is not of the media's faces; `person` where the id given is of no person.
fn assigned(
    project: &Project,
    mut faces: Faces,
    media: &str,
    tracks: &[u32],
    assignee: &Assignee,
    new_id: NewId<'_>,
) -> Result<(Made, Option<Id>), Fault> {
    let Some(of) = project.media.iter().find(|found| found.id == media) else {
        return Err(refused("media", format!("there is no media {media}")));
    };
    if tracks.is_empty() {
        return Err(refused(
            "tracks",
            "people.assign names the tracks of faces that it gives",
        ));
    }
    let mut people = project.ai.people.clone();
    let person = match assignee {
        Assignee::Person(id) => {
            if !people.iter().any(|person| person.id == *id) {
                return Err(refused("person", format!("there is no person {id}")));
            }
            Some(id.clone())
        }
        Assignee::Untag => None,
        Assignee::New(name) => {
            let taken: BTreeSet<Id> = people.iter().map(|person| person.id.clone()).collect();
            let id = new_id(&taken);
            people.push(Person {
                id: id.clone(),
                name: name.clone(),
                role: String::new(),
            });
            Some(id)
        }
    };
    let Some(entry) = faces
        .media
        .iter_mut()
        .find(|entry| entry.media == of.identity.digest)
    else {
        return Err(refused(
            "media",
            format!("the faces of media {media} were not analysed"),
        ));
    };
    for &number in tracks {
        let Some(track) = entry.tracks.iter_mut().find(|track| track.track == number) else {
            return Err(refused(
                "tracks",
                format!("media {media} has no track of faces {number}"),
            ));
        };
        track.person.clone_from(&person);
        track.manual = true;
    }
    prune(&mut faces, project);
    let people = faces::settle(&mut faces, &people);
    let named = named_changes(project, &faces, &people);
    Ok((
        Made {
            faces,
            people,
            media: named,
        },
        person,
    ))
}

/// The params of `people.reset`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResetAsked {
    #[serde(default)]
    revision: Option<u64>,
}

/// `people.reset {revision?}` (spec §13.2, Reset Face Database): no media names a person, and the
/// project has no people and no face library; one step, none where that is so already.
/// `{revision}`.
async fn reset(engine: &Engine, kind: Kind, params: Option<&RawValue>) -> Result<Value, Fault> {
    let asked: ResetAsked = if params.is_some() {
        rpc::params("people.reset", RESET_TAKES, params)?
    } else {
        ResetAsked::default()
    };
    let mut state = engine.state.lock().await;
    held_at(&state, asked.revision)?;
    let changes = reset_changes(&state.snapshot());
    if changes.is_empty() {
        return Ok(json!({ "revision": state.revision() }));
    }
    let revision = applied(&mut state, kind, changes)?;
    drop(state);
    Ok(json!({ "revision": revision }))
}

/// The changes of Reset Face Database: `set_media_ai {people: []}` of every media that names a
/// person, then `set_project_ai {people: [], faces: null}`; none where nothing is to change.
fn reset_changes(project: &Project) -> Vec<Value> {
    let mut changes: Vec<Value> = project
        .media
        .iter()
        .filter(|media| !media.ai.people.is_empty())
        .map(|media| json!({"op": "set_media_ai", "id": media.id, "people": []}))
        .collect();
    if !project.ai.people.is_empty() || project.ai.faces.is_some() {
        changes.push(json!({"op": "set_project_ai", "people": [], "faces": null}));
    }
    changes
}

#[cfg(test)]
#[path = "people_tests.rs"]
mod tests;
