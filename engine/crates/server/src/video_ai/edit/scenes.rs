//! Scene cuts (spec §13.1, V2.1 and V2.2): where the shots of media begin, found by `TransNetV2`
//! or, without it, by the classic detection of content ([`clavilux_ai::vision::scenes`]), and
//! kept as the media's `scene` series in the derived cache (spec §6); the clips of a timeline cut
//! there (Detect Scene Cuts, Reference Manual 20, pp. 458, 816); and the shots of media added to
//! the media pool (Add Cuts to Media Pool, p. 463).
//!
//! # The series
//!
//! Item `f` of the `scene` series of media, a source frame of its original, holds the
//! probability, an `f32` in little-endian order, that frame `f` begins a shot: that a cut lies
//! between frames `f − 1` and `f`. Item 0 holds 0, since no frame is before it. `TransNetV2` marks
//! the last frame of a shot that ends (as its `predictions_to_scenes` reads what it gives): its
//! probability of frame `f − 1` is kept as item `f`. The classic method compares frame `f − 1`
//! with frame `f`.
//!
//! A series is made a chunk of [`CHUNK`] frames at a time, whole, and each chunk is read with
//! frames of the chunks beside it: [`CONTEXT`] and one more for the model (the 25 frames that each
//! of its windows sees about the 50 that it keeps), two seconds and one more for the classic
//! method (the reach of its median). So a chunk is the same however its job went, and a job that
//! was cancelled, failed or gave way goes on, asked again, from the chunks that are missing (spec
//! §7.4). The pictures are read from the proxy where there is one (its frames are those of the
//! media), not colour managed, at most [`READ_LONG_SIDE`] pixels long, and stretched to the 48 ×
//! 27 of the model or the 64 × 36 of the classic method, whatever their shape.
//!
//! What decides the results of a series is in its settings ([`settings`]): its method, the
//! model's id, version, file and device class or the version of the classic method, and the
//! sizes that it reads and compares. The model is used where it is asked, as it is by default, and
//! installed; else the classic method: a job never fails for want of the model. One function
//! chooses the series of a job ([`chosen_series`]), for the job that makes it and for what
//! `video.series` asks of it alike.
//!
//! # The jobs and the calls
//!
//! - `scene_cuts {media, frames?, method?}` ([`run_scene_cuts`]): the series of the media made
//!   where it is missing, over `frames`, inclusive source frames, or all of them: `{done, method}`.
//! - `detect_cuts {timeline, tracks?, from?, to?, threshold?, method?}` ([`run_detect_cuts`]):
//!   each clip of media with a moving picture on the tracks of picture given (every one where none
//!   is), those locked left as they are, has its media's series made where it is missing over
//!   what the clip shows; the source frames at the threshold or above that are the greatest within
//!   one frame are cuts ([`clavilux_ai::vision::scenes::prune`]); and the clip is cut, on its own
//!   track and with the clips linked to it, at each frame of the timeline within `from..to` where
//!   it shows a frame of another shot than the frame before it does. One step: `{cuts}`, the frames
//!   of the timeline cut, and `unread`, the media whose files could not be read, where there are
//!   some (their clips are left as they are).
//! - `scene.probabilities {media, from?, to?}` → `{media, method, from, values, done}`, of the
//!   source frames `from..to`.
//! - `scene.add_to_pool {media, cuts, bin?, revision?}` → `{revision, added}`: a media of each
//!   shot, of the same file, named by its number and marked In and Out at the shot; one step.
//! - [`series_of`]: the series of media, made where it is missing, for the jobs of other kinds
//!   (Smart Reframe's shots, spec §13.6), which read it by [`values_of`] or [`cuts_of`].

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use clavilux_ai::ranges::Ranges;
use clavilux_ai::vision::scenes as classic;
use clavilux_infer::models::frames::transnet;
use clavilux_infer::models::Run;
use clavilux_infer::tensor::resized;
use clavilux_infer::{Cancel, Device, InferError, Input, Runtime};
use clavilux_model::footage::footage;
use clavilux_model::span::{self, Reading};
use clavilux_model::{
    Clip, Edit, EditError, Footage, Id, Media, Op, Project, Shared, Time, Timeline, Track,
    TrackKind,
};
use clavilux_pixels::Plane;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{Frames, FramesWant};
use crate::video_ai::store::{Encoding, Series, SeriesId, StoreError, Stores};
use crate::video_ai::VideoParts;

/// The kind of the series of scene cuts (spec §6.3).
const KIND: &str = "scene";

/// The frames of a chunk of the series.
const CHUNK: u32 = 1024;

/// How the items of a chunk are kept.
const ENCODING: Encoding = Encoding::Packed;

/// The model that finds scene cuts (spec §8.2).
const MODEL: &str = "transnetv2";

/// The file of the model that runs.
const FILE: &str = "transnetv2.onnx";

/// The width of the pictures that the model takes, in pixels.
const MODEL_WIDTH: u32 = 48;

/// The height of the pictures that the model takes, in pixels.
const MODEL_HEIGHT: u32 = 27;

/// The bytes of a picture that the model takes: red, green and blue, pixel after pixel, row after
/// row.
const MODEL_BYTES: usize = 48 * 27 * 3;

/// The frames read before the frame of the first probability of the model that a chunk needs,
/// and after that of its last: the 25 that a window of the model sees on each side of the 50 that
/// it keeps (`transnet::WINDOW`, `transnet::STEP`), so that each probability kept was found with
/// the frames about it.
const CONTEXT: i64 = 25;

/// The width of the pictures that the classic method compares ([`classic::WIDTH`]).
const CLASSIC_WIDTH: u32 = 64;

/// The height of the pictures that the classic method compares ([`classic::HEIGHT`]).
const CLASSIC_HEIGHT: u32 = 36;

/// The version of the classic method, which the key of its series holds: raised whenever what it
/// finds changes.
const CLASSIC_VERSION: &str = "1";

/// The long side of the pictures read for a series, at most: a picture of the size compared, or
/// a few times it, is read faster than one of the media's size.
const READ_LONG_SIDE: u32 = 128;

/// The probability at which a frame is a cut where a job gives no threshold.
const THRESHOLD: f32 = 0.5;

/// The most probabilities that `scene.probabilities` answers at once (more than nine hours at 60
/// frames a second): their base64 fits within a line of the protocol.
const MOST_VALUES: i64 = 1 << 21;

/// The most shots that `scene.add_to_pool` adds at once.
const MOST_SHOTS: usize = 4096;

/// How many frames are read between two looks at whether the job was cancelled.
const LOOK_EVERY: usize = 32;

/// The stage of reading the frames of media for the classic method, as the progress of a job
/// tells it.
const READING: &str = "reading_frames";

/// The stage of running the model over the frames of media.
const RUNNING: &str = "running_model";

/// The kind of the job whose progress tells the runs that the series holds: the series is what it
/// makes.
const SCENE_CUTS: &str = "scene_cuts";

/// The methods of this module.
const PROBABILITIES: &str = "scene.probabilities";
const ADD_TO_POOL: &str = "scene.add_to_pool";

/// How `scene.probabilities` is called, as an error says it.
const PROBABILITIES_TAKES: &str = r#"{"media": "m1", "from"?: 0, "to"?: 1000}"#;

/// How `scene.add_to_pool` is called, as an error says it.
const ADD_TAKES: &str = r#"{"media": "m1", "cuts": [120, 348], "bin"?: "b1", "revision"?: 12}"#;

/// How the cuts of media are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// By `TransNetV2`, where it is installed; else by the classic method.
    Model,
    /// By the classic detection of content, which needs no model.
    Classic,
}

impl Method {
    /// Its name, as jobs and answers write it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Model => "model",
            Method::Classic => "classic",
        }
    }

    /// The other method.
    fn other(self) -> Method {
        match self {
            Method::Model => Method::Classic,
            Method::Classic => Method::Model,
        }
    }
}

/// The fields of a job `scene_cuts`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneCuts {
    /// The media.
    media: Id,
    /// The source frames whose probabilities are made, first and last; all where none.
    #[serde(default)]
    frames: Option<[i64; 2]>,
    /// The method: the model where none is given.
    #[serde(default)]
    method: Option<Method>,
}

/// The fields of a job `detect_cuts`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DetectCuts {
    /// The timeline.
    timeline: Id,
    /// The tracks whose clips are cut: those of picture among them; every track of picture where
    /// none is given. Those locked are left as they are.
    #[serde(default)]
    tracks: Option<Vec<Id>>,
    /// The first frame of the timeline of the range cut: a cut is made only between two frames of
    /// it. From the start where none is given.
    #[serde(default)]
    from: Option<i64>,
    /// The frame after the last of the range cut; to the end where none is given.
    #[serde(default)]
    to: Option<i64>,
    /// The least probability of a cut, from 0 to 1: one half where none is given.
    #[serde(default)]
    threshold: Option<f32>,
    /// The method of the series made where they are missing: the model where none is given.
    #[serde(default)]
    method: Option<Method>,
}

/// The params of `scene.probabilities`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probabilities {
    media: Id,
    method: Option<Method>,
    /// The first source frame answered; 0 where none is given.
    #[serde(default)]
    from: Option<i64>,
    /// The source frame after the last answered; the end of the media where none is given.
    #[serde(default)]
    to: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Subclip {
    from: i64,
    name: String,
}

/// The params of `scene.add_to_pool`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddToPool {
    media: Id,
    /// Keep just the shot beginning here, with its requested name. No other media enter history.
    #[serde(default)]
    subclip: Option<Subclip>,
    /// The source frames where shots begin.
    cuts: Vec<i64>,
    /// The bin of the media made; the bin of the media where none is given.
    #[serde(default)]
    bin: Option<Id>,
    /// The revision that the client saw.
    #[serde(default)]
    revision: Option<u64>,
}

/// The fields of the job `params`, its `kind` left out, as `T`.
///
/// # Errors
/// They are not an object, or not the fields of `T` (a field that it does not take among them).
fn fields_of<T: DeserializeOwned>(params: &Value) -> Result<T, String> {
    let mut fields = params
        .as_object()
        .cloned()
        .ok_or_else(|| "a job is an object of its fields".to_owned())?;
    fields.remove("kind");
    serde_json::from_value(Value::Object(fields)).map_err(|error| error.to_string())
}

/// The kind of the job `params`.
fn kind_of(params: &Value) -> &str {
    params
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The media `id` of `project`.
fn media_in<'p>(project: &'p Project, id: &str) -> Option<&'p Shared<Media>> {
    project.media.iter().find(|media| media.id == id)
}

/// The timeline `id` of `project`.
fn timeline_in<'p>(project: &'p Project, id: &str) -> Option<&'p Shared<Timeline>> {
    project.timelines.iter().find(|timeline| timeline.id == id)
}

/// How many frames the picture of `media` has, as its facts say: none of media without a picture
/// that moves (sound alone, or a still), or of no length.
fn frames_of(media: &Media) -> Option<i64> {
    let facts = Footage::of_media(media);
    let picture = facts.picture.filter(|picture| !picture.still)?;
    let duration = facts.duration;
    (duration.ticks > 0 && duration.scale > 0)
        .then(|| span::media_frame(duration.ticks - 1, picture.rate, duration) + 1)
}

/// The frames a second of the picture of `media`; 25 for one that it has none of.
fn rate_of(media: &Media) -> f64 {
    Footage::of_media(media).picture.map_or(25.0, |picture| {
        f64::from(picture.rate.num) / f64::from(picture.rate.den)
    })
}

/// Whether the model is installed: its files there and checked.
fn installed(ai: &Runtime) -> bool {
    ai.status(MODEL)
        .is_some_and(|status| status.state.is_present())
}

/// The method that finds the cuts where `asked` is asked: the model only where it is installed.
fn in_force(ai: &Runtime, asked: Method) -> Method {
    if asked == Method::Model && installed(ai) {
        Method::Model
    } else {
        Method::Classic
    }
}

/// What decides the results of a scene series of `method` (spec §6.1): the method, the model's
/// id, version, file and device class or the classic method's version, the size of the pictures
/// compared and the long side of those read.
fn settings(ai: &Runtime, method: Method) -> Value {
    match method {
        Method::Model => json!({
            "method": method.as_str(),
            "model": MODEL,
            "version": ai.registry().model(MODEL).map_or("", |entry| entry.version.as_str()),
            "file": FILE,
            "device": ai.device_of(MODEL),
            "size": [MODEL_WIDTH, MODEL_HEIGHT],
            "read": READ_LONG_SIDE,
        }),
        Method::Classic => json!({
            "method": method.as_str(),
            "version": CLASSIC_VERSION,
            "device": Device::Cpu,
            "size": [CLASSIC_WIDTH, CLASSIC_HEIGHT],
            "read": READ_LONG_SIDE,
        }),
    }
}

/// The scene series of `media` by `method`, whether or not that is in force.
fn series_by(ai: &Runtime, media: &Media, method: Method) -> SeriesId {
    SeriesId::new(KIND, &media.identity.digest, settings(ai, method))
}

/// The series of `media` that a job asking `asked` makes and reads, with its method: that of the
/// method in force ([`in_force`]). The job that makes it and `video.series` both ask this, so that
/// what is told of a job is what the job opens.
fn chosen_series(ai: &Runtime, media: &Media, asked: Method) -> (Method, SeriesId) {
    let method = in_force(ai, asked);
    (method, series_by(ai, media, method))
}

/// The part asked of media of `count` frames: `frames` within them, or all of them; none where
/// nothing of them is asked.
fn wanted(frames: Option<[i64; 2]>, count: i64) -> Option<[i64; 2]> {
    let [first, last] = frames.unwrap_or([0, count - 1]);
    let (first, last) = (first.max(0), last.min(count - 1));
    (first <= last).then_some([first, last])
}

/// The chunks, by their numbers, that hold an item of `first..=last` that `done` does not: those
/// to make.
fn missing_chunks(done: &Ranges, [first, last]: [i64; 2]) -> Vec<i64> {
    let chunk = i64::from(CHUNK);
    let mut chunks: Vec<i64> = Vec::new();
    for [from, to] in done.gaps(first, last) {
        for index in from.div_euclid(chunk)..=to.div_euclid(chunk) {
            if chunks.last() != Some(&index) {
                chunks.push(index);
            }
        }
    }
    chunks
}

/// The probability that an item of a scene series holds; 0 of one too short to hold one.
fn probability_of(bytes: &[u8]) -> f32 {
    bytes
        .first_chunk::<4>()
        .map_or(0.0, |le| f32::from_le_bytes(*le))
}

/// The probabilities of the frames `first..=last` of `series`, a scene series: 0 of one that it
/// does not hold, and none where `last` is before `first`.
///
/// # Errors
/// A chunk of it cannot be read.
pub(crate) fn values_of(series: &Series, first: i64, last: i64) -> Result<Vec<f32>, StoreError> {
    let count = usize::try_from(last.saturating_sub(first).saturating_add(1)).unwrap_or(0);
    let mut values = Vec::with_capacity(count);
    for item in first..=last {
        let held = series.get(item)?;
        values.push(held.map_or(0.0, |bytes| probability_of(&bytes)));
    }
    Ok(values)
}

/// The cuts of `series`, a scene series, within `first..=last` at `threshold`: the source frames
/// that begin a shot, at the threshold or above and pruned to the greatest within one frame
/// ([`classic::prune`]), in order.
///
/// # Errors
/// A chunk of it cannot be read.
pub(crate) fn cuts_of(
    series: &Series,
    [first, last]: [i64; 2],
    threshold: f32,
) -> Result<Vec<i64>, StoreError> {
    let first = first.max(0);
    if last < first {
        return Ok(Vec::new());
    }
    let values = values_of(series, first, last)?;
    Ok(classic::prune(&values, threshold)
        .into_iter()
        .map(|index| first.saturating_add(i64::try_from(index).unwrap_or(i64::MAX)))
        .collect())
}

/// The runs of `done` within `first..=last`.
fn runs_within(done: &Ranges, first: i64, last: i64) -> Vec<[i64; 2]> {
    done.runs()
        .iter()
        .filter_map(|&[from, to]| {
            let (from, to) = (from.max(first), to.min(last));
            (from <= to).then_some([from, to])
        })
        .collect()
}

/// The share of `total` that `done` is, 0 to 1.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of chunks and of clips, far below 2^52"
)]
fn share(done: usize, total: usize) -> f64 {
    if total == 0 {
        1.0
    } else {
        done as f64 / total as f64
    }
}

/// About how many seconds are left of `total` parts of work of which `done` took the time since
/// `started`; none where nothing or everything is done.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of chunks, far below 2^52"
)]
fn eta(started: Instant, done: usize, total: usize) -> Option<f64> {
    (done > 0 && total > done)
        .then(|| started.elapsed().as_secs_f64() / done as f64 * (total - done) as f64)
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of an engine's own job that gives way (spec §7.3).
fn yielded() -> JobFailure {
    JobFailure::new("yielded", "the job gives way, and goes on later")
}

/// The failure of a job that names what the project has not.
fn gone(what: &str, id: &str) -> JobFailure {
    JobFailure::new("stale", format!("there is no {what} {id} in the project"))
}

/// The failure of a job of media without a picture that moves.
fn no_picture(media: &str) -> JobFailure {
    JobFailure::new(
        "no_media",
        format!("media {media} has no moving picture, in which shots could be cut"),
    )
}

/// What is said of media none of whose pictures could be read.
fn unreadable(media: &str) -> String {
    format!("none of the pictures of media {media} could be read")
}

/// The failure of a job whose series could not be read or written.
fn store_failure(error: &StoreError) -> JobFailure {
    let reason = if matches!(error, StoreError::Full) {
        "disk_space"
    } else {
        "failed"
    };
    JobFailure::new(reason, error.to_string())
}

/// The failure of a job whose model could not run: `model` (with the model, for the page to offer
/// it) or `cancelled`.
fn model_failure(error: &InferError) -> JobFailure {
    let reason = error.reason();
    JobFailure {
        reason,
        message: error.to_string(),
        result: (reason != "cancelled").then(|| json!({ "model": MODEL })),
    }
}

/// The refusal of a call or of the series of a job that names media that the project has not.
fn missing_media(id: &str) -> Fault {
    Fault::params(format!("there is no media {id} in the project"))
        .with_data(json!({"reason": "missing", "media": id}))
}

/// The refusal of a call of media without a picture that moves.
fn no_picture_fault(id: &str) -> Fault {
    Fault::params(format!(
        "media {id} has no moving picture, in which shots could be cut"
    ))
    .with_data(json!({"reason": "no_media", "media": id}))
}

/// The refusal of a call whose series could not be read.
fn store_fault(error: &StoreError) -> Fault {
    Fault::new(rpc::CANNOT_READ, error.to_string())
}

/// The refusal of the series of a job of fields that it does not take.
fn fields_fault(message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": "job_fields"}))
}

/// The pictures of media by their source frames, upright, display sRGB 0..1: none past the end
/// or where one cannot be read.
type Pictures<'p> = &'p mut dyn FnMut(i64) -> Option<Plane<[f32; 3]>>;

/// The pictures of media as a series is made of them: each stretched to the size compared, kept
/// while a chunk beside it may read it again, and where one cannot be read, the one before it.
struct Reader<'p> {
    pictures: Pictures<'p>,
    size: (u32, u32),
    kept: BTreeMap<i64, Vec<[f32; 3]>>,
    /// How many pictures were read: none says that the media could not be read at all.
    readable: usize,
}

impl<'p> Reader<'p> {
    /// The reader of `pictures`, stretched to `size`.
    fn new(pictures: Pictures<'p>, size: (u32, u32)) -> Reader<'p> {
        Reader {
            pictures,
            size,
            kept: BTreeMap::new(),
            readable: 0,
        }
    }

    /// The picture of source frame `frame`, stretched, pixel after pixel, row after row: that of
    /// the nearest frame before it that was read where it cannot be read, and black where none
    /// was.
    fn picture(&mut self, frame: i64) -> Vec<[f32; 3]> {
        if let Some(kept) = self.kept.get(&frame) {
            return kept.clone();
        }
        let (width, height) = self.size;
        let made = if let Some(picture) = (self.pictures)(frame) {
            self.readable += 1;
            resized(&picture, width, height).data
        } else {
            self.kept.range(..frame).next_back().map_or_else(
                || vec![[0.0; 3]; width as usize * height as usize],
                |(_, before)| before.clone(),
            )
        };
        self.kept.insert(frame, made.clone());
        made
    }

    /// Let go of the pictures of the frames before `frame`.
    fn forget_before(&mut self, frame: i64) {
        self.kept = self.kept.split_off(&frame);
    }
}

/// How the probabilities of a chunk are found.
enum Analysis<'r> {
    /// By the classic method, its median taken over `reach` differences on each side.
    Classic { reach: usize },
    /// By the model, run by `run`.
    Model { run: Run<'r> },
}

impl Analysis<'_> {
    /// The stage that the progress of making a series tells.
    fn stage(&self) -> &'static str {
        match self {
            Analysis::Classic { .. } => READING,
            Analysis::Model { .. } => RUNNING,
        }
    }

    /// The size that the pictures are stretched to.
    fn size(&self) -> (u32, u32) {
        match self {
            Analysis::Classic { .. } => (CLASSIC_WIDTH, CLASSIC_HEIGHT),
            Analysis::Model { .. } => (MODEL_WIDTH, MODEL_HEIGHT),
        }
    }

    /// How many frames before its first a chunk reads.
    fn context(&self) -> i64 {
        match self {
            Analysis::Classic { reach } => {
                i64::try_from(*reach).unwrap_or(i64::MAX).saturating_add(1)
            }
            Analysis::Model { .. } => CONTEXT + 1,
        }
    }

    /// The probabilities of the items `first..=last` of the series of media of `count` frames.
    ///
    /// # Errors
    /// The job was cancelled (`cancelled`), or the model could not run (`model`).
    fn chunk(
        &self,
        reader: &mut Reader<'_>,
        items: [i64; 2],
        count: i64,
        cancel: &Cancel,
    ) -> Result<Vec<f32>, JobFailure> {
        match self {
            Analysis::Classic { reach } => classic_chunk(reader, items, count, *reach, cancel),
            Analysis::Model { run } => model_chunk(reader, items, count, *run, cancel),
        }
    }
}

/// The probabilities of the items `first..=last` by the classic method: of each frame, its
/// difference from the frame before it weighed against those within `reach` of it, which are read
/// from the frames about the chunk, as far as the media goes.
///
/// # Errors
/// The job was cancelled.
fn classic_chunk(
    reader: &mut Reader<'_>,
    [first, last]: [i64; 2],
    count: i64,
    reach: usize,
    cancel: &Cancel,
) -> Result<Vec<f32>, JobFailure> {
    let around = i64::try_from(reach).unwrap_or(i64::MAX);
    let start = first.saturating_sub(around).saturating_sub(1).max(0);
    let end = last.saturating_add(around).min(count - 1);
    let mut before: Option<Vec<[f32; 3]>> = None;
    let mut differences: Vec<f32> = Vec::new();
    for (read, frame) in (start..=end).enumerate() {
        if read % LOOK_EVERY == 0 && cancel.is_cancelled() {
            return Err(cancelled());
        }
        let hsv = classic::to_hsv(&reader.picture(frame));
        if let Some(previous) = &before {
            differences.push(classic::difference(previous, &hsv));
        }
        before = Some(hsv);
    }
    let probabilities = classic::classic(&differences, reach);
    // The difference of frame `f` from the one before it is the (f - start - 1)th: the first
    // frame read has none.
    Ok((first..=last)
        .map(|frame| {
            usize::try_from(frame - start - 1)
                .ok()
                .and_then(|at| probabilities.get(at).copied())
                .unwrap_or(0.0)
        })
        .collect())
}

/// The bytes that the model takes of a picture stretched to its size.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a value held to 0..255 and rounded is a byte"
)]
fn bytes_of(pixels: &[[f32; 3]]) -> [u8; MODEL_BYTES] {
    let mut bytes = [0_u8; MODEL_BYTES];
    for (byte, value) in bytes.iter_mut().zip(pixels.iter().flatten()) {
        *byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    bytes
}

/// The probabilities of the items `first..=last` by the model: item `f` is the model's
/// probability of frame `f - 1`, the last of the shot before a cut, found in windows that see the
/// frames about the chunk, as far as the media goes.
///
/// # Errors
/// The job was cancelled (`cancelled`), or the model could not run (`model`).
fn model_chunk(
    reader: &mut Reader<'_>,
    [first, last]: [i64; 2],
    count: i64,
    run: Run<'_>,
    cancel: &Cancel,
) -> Result<Vec<f32>, JobFailure> {
    let start = first.saturating_sub(1).saturating_sub(CONTEXT).max(0);
    let end = last
        .saturating_sub(1)
        .saturating_add(CONTEXT)
        .min(count - 1);
    let mut frames: Vec<[u8; MODEL_BYTES]> = Vec::new();
    for (read, frame) in (start..=end).enumerate() {
        if read % LOOK_EVERY == 0 && cancel.is_cancelled() {
            return Err(cancelled());
        }
        frames.push(bytes_of(&reader.picture(frame)));
    }
    let probabilities = if frames.is_empty() {
        Vec::new()
    } else {
        transnet::probabilities(&frames, run, cancel).map_err(|error| model_failure(&error))?
    };
    Ok((first..=last)
        .map(|frame| {
            usize::try_from(frame - 1 - start)
                .ok()
                .and_then(|at| probabilities.get(at).copied())
                .unwrap_or(0.0)
        })
        .collect())
}

/// What the making of a series tells and asks of the job that it is done in.
trait Watch {
    /// Why the work is to stop now, where it is to: the job was cancelled, or gives way.
    fn stopped(&self) -> Option<JobFailure>;

    /// What a run of the model is cancelled by.
    fn cancel(&self) -> Cancel;

    /// Tell that `share` of the work (0 to 1) is done, in `stage`, the series holding `done`,
    /// and about `eta` seconds left.
    fn tell(&mut self, stage: &'static str, share: f64, done: Ranges, eta: Option<f64>);
}

/// A job as the making of a series sees it: the share of the series' work is told as that share
/// of `span`, a part of the job's; and the runs that the series holds are told only where
/// `tells_done`, by the job whose series it is (`scene_cuts`), since a page draws them as what is
/// analysed of the subject of the job.
struct Job<'c, 'a> {
    context: &'c mut VideoJobContext<'a>,
    span: [f64; 2],
    tells_done: bool,
}

impl Watch for Job<'_, '_> {
    fn stopped(&self) -> Option<JobFailure> {
        if self.context.cancelled() {
            Some(cancelled())
        } else if self.context.should_yield() {
            Some(yielded())
        } else {
            None
        }
    }

    fn cancel(&self) -> Cancel {
        self.context.cancel.clone()
    }

    fn tell(&mut self, stage: &'static str, share: f64, done: Ranges, eta: Option<f64>) {
        let [from, to] = self.span;
        (self.context.progress)(Progress {
            stage,
            share: from + share * (to - from),
            done: self.tells_done.then_some(done),
            eta,
        });
    }
}

/// How the chunks of a series were filled.
#[derive(Debug, PartialEq, Eq)]
enum Filled {
    /// Each was made, put and written.
    Made,
    /// None of the pictures of the media could be read, and nothing was put.
    Unread,
}

/// Make the chunks `chunks` of `series`, of media of `count` frames, by `analysis` from the
/// pictures of `reader`: each chunk put and written whole, and told, before the next is begun.
/// Where no picture of the media could be read by the end of a chunk, it is put nowhere and the
/// media is told unread.
///
/// # Errors
/// The job was cancelled or gives way (what was made before is kept), the model could not run, or
/// the series could not be written.
fn fill(
    series: &Series,
    analysis: &Analysis<'_>,
    reader: &mut Reader<'_>,
    chunks: &[i64],
    count: i64,
    watch: &mut dyn Watch,
) -> Result<Filled, JobFailure> {
    let cancel = watch.cancel();
    let started = Instant::now();
    let chunk = i64::from(CHUNK);
    for (finished, &index) in chunks.iter().enumerate() {
        if let Some(stop) = watch.stopped() {
            return Err(stop);
        }
        let first = index.saturating_mul(chunk);
        let last = first.saturating_add(chunk - 1).min(count - 1);
        if last < first {
            continue;
        }
        let values = analysis.chunk(reader, [first, last], count, &cancel)?;
        if reader.readable == 0 {
            return Ok(Filled::Unread);
        }
        for (item, value) in (first..=last).zip(values) {
            series
                .put(item, &value.to_le_bytes())
                .map_err(|error| store_failure(&error))?;
        }
        series.flush().map_err(|error| store_failure(&error))?;
        reader.forget_before(last.saturating_add(1).saturating_sub(analysis.context()));
        let done = finished + 1;
        watch.tell(
            analysis.stage(),
            share(done, chunks.len()),
            series.done(),
            eta(started, done, chunks.len()),
        );
    }
    Ok(Filled::Made)
}

/// What making the series of media came to, where the job goes on.
enum Made {
    /// The series, holding what was asked.
    Held(Series),
    /// The file of the media could not be opened, or none of its pictures read: what was said.
    Unread(String),
}

/// The scene series of `media`, made where it is missing over `frames` (all of it where none), by
/// the method in force where `method` is asked; the progress told within the span of `job`.
///
/// # Errors
/// The media has no moving picture (`no_media`), the job was cancelled or gives way, the model
/// could not run (`model`), or the series could not be read or written.
fn ensure(
    job: &mut Job<'_, '_>,
    media: &Media,
    frames: Option<[i64; 2]>,
    method: Method,
) -> Result<Made, JobFailure> {
    let parts = Arc::clone(&job.context.parts);
    let count = frames_of(media).ok_or_else(|| no_picture(&media.id))?;
    let (method, id) = chosen_series(&parts.ai, media, method);
    let series =
        Series::open(&parts.stores, &id, CHUNK, ENCODING).map_err(|error| store_failure(&error))?;
    let chunks =
        wanted(frames, count).map_or_else(Vec::new, |range| missing_chunks(&series.done(), range));
    if chunks.is_empty() {
        return Ok(Made::Held(series));
    }
    let project = parts.state.blocking_lock().snapshot();
    let want = FramesWant {
        long_side: READ_LONG_SIDE,
        original: false,
        managed: false,
    };
    let mut source = match Frames::open(&project, media, want) {
        Ok(source) => source,
        Err(fault) => return Ok(Made::Unread(fault.message)),
    };
    let mut read = |frame: i64| source.picture(frame);
    let cancel = job.cancel();
    let run = |inputs: Vec<Input>| parts.ai.run(MODEL, FILE, inputs, &cancel);
    let analysis = match method {
        Method::Model => Analysis::Model { run: &run },
        Method::Classic => Analysis::Classic {
            reach: classic::reach(rate_of(media)),
        },
    };
    let mut reader = Reader::new(&mut read, analysis.size());
    match fill(&series, &analysis, &mut reader, &chunks, count, job)? {
        Filled::Made => Ok(Made::Held(series)),
        Filled::Unread => Ok(Made::Unread(unreadable(&media.id))),
    }
}

/// The scene series of `media`, made where it is missing over `frames` (inclusive source frames;
/// all of them where none), by the model where `method` is [`Method::Model`] and the model is
/// installed, else by the classic method: what other kinds of jobs read the shots of media from
/// (Smart Reframe, spec §13.6), by [`values_of`] or [`cuts_of`]. Its progress is told as the
/// job's, in the stage `reading_frames` or `running_model`; the runs held are told only by a job
/// `scene_cuts`, whose subject the series is.
///
/// # Errors
/// The media has no moving picture (`no_media`) or cannot be read (`failed`), the job was
/// cancelled (`cancelled`) or gives way (`yielded`), the model could not run (`model`, with
/// `{"model": "transnetv2"}`), or the series could not be read or written (`failed`,
/// `disk_space`).
pub fn series_of(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    frames: Option<[i64; 2]>,
    method: Method,
) -> Result<Series, JobFailure> {
    let tells_done = context.kind == SCENE_CUTS;
    let mut job = Job {
        context,
        span: [0.0, 1.0],
        tells_done,
    };
    match ensure(&mut job, media, frames, method)? {
        Made::Held(series) => Ok(series),
        Made::Unread(message) => Err(JobFailure::new("unreadable", message)),
    }
}

/// The job `scene_cuts {media, frames?, method?}`: the media's series made where it is missing.
/// It changes nothing of the project: `{done, method}`, the runs held and the method of the
/// series.
///
/// # Errors
/// Fields that it does not take (`job_fields`); the media is not there (`stale`); and those of
/// [`series_of`].
pub fn run_scene_cuts(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: SceneCuts =
        fields_of(params).map_err(|message| JobFailure::new("job_fields", message))?;
    let project = context.parts.state.blocking_lock().snapshot();
    let media = media_in(&project, &asked.media).ok_or_else(|| gone("media", &asked.media))?;
    let method = asked.method.unwrap_or(Method::Model);
    let series = series_of(context, media, asked.frames, method)?;
    let made = series
        .id()
        .settings
        .get("method")
        .cloned()
        .unwrap_or(Value::Null);
    Ok(JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result: json!({"done": series.done(), "method": made}),
        unrecorded: false,
    })
}

/// A clip whose cuts a job `detect_cuts` finds: its track, the frame of the timeline from which
/// on it is in the range cut, its media, and the frame of its media that each of its frames shows
/// from there, in order.
struct Chosen {
    track: Id,
    from: i64,
    media: Shared<Media>,
    shown: Vec<i64>,
}

impl Chosen {
    /// The lowest frame of its media that it shows.
    fn lowest(&self) -> i64 {
        self.shown.iter().copied().min().unwrap_or(0)
    }

    /// The highest frame of its media that it shows.
    fn highest(&self) -> i64 {
        self.shown.iter().copied().max().unwrap_or(0)
    }

    /// The frames of the timeline at which it shows a frame of its media of another shot than the
    /// frame before shows, the shots beginning at `cuts` (sorted): where it is to be cut. Forward
    /// that is the first frame of a shot, backward the last.
    fn blades(&self, cuts: &[i64]) -> Vec<i64> {
        (self.from.saturating_add(1)..)
            .zip(self.shown.windows(2))
            .filter(|(_, pair)| crosses(cuts, pair[0], pair[1]))
            .map(|(frame, _)| frame)
            .collect()
    }
}

/// Whether a shot begins between the frames `one` and `next` of media, which two frames of a clip
/// show one after the other: whether a cut of `cuts` (sorted) lies above the lower of them and
/// at or below the higher.
fn crosses(cuts: &[i64], one: i64, next: i64) -> bool {
    let (low, high) = (one.min(next), one.max(next));
    let above = cuts.partition_point(|&cut| cut <= low);
    cuts.get(above).is_some_and(|&cut| cut <= high)
}

/// The tracks of `timeline` whose clips a job `detect_cuts` cuts: those of picture among those
/// `named`, or among all where none are, that are not locked.
///
/// # Errors
/// A track named is not there (`stale`).
fn tracks_of<'t>(
    timeline: &'t Timeline,
    named: Option<&[Id]>,
) -> Result<Vec<&'t Track>, JobFailure> {
    let tracks: Vec<&Track> = match named {
        None => timeline.tracks.iter().map(Shared::as_ref).collect(),
        Some(ids) => ids
            .iter()
            .map(|id| {
                timeline
                    .tracks
                    .iter()
                    .find(|track| track.id == *id)
                    .map(Shared::as_ref)
                    .ok_or_else(|| gone("track", id))
            })
            .collect::<Result<_, _>>()?,
    };
    Ok(tracks
        .into_iter()
        .filter(|track| track.kind == TrackKind::Video && !track.locked)
        .collect())
}

/// `clip` of `track` as a job `detect_cuts` cuts it within the frames `from..to` of `timeline`:
/// none where it is of no media with a moving picture (a still, a title, a colour, a clip of
/// another timeline), or where fewer than two of its frames are in the range.
fn chosen_of(
    project: &Project,
    timeline: &Timeline,
    track: &Track,
    clip: &Clip,
    [from, to]: [i64; 2],
) -> Option<Chosen> {
    let media = media_in(project, clip.media()?)?;
    frames_of(media)?;
    let cut_from = footage(project, clip)?;
    let picture = cut_from.picture.filter(|picture| !picture.still)?;
    let first = from.saturating_sub(clip.start).max(0);
    let end = to.saturating_sub(clip.start).min(clip.length);
    if end.saturating_sub(first) < 2 {
        return None;
    }
    let reading = Reading::of(clip);
    let scale = cut_from.duration.scale;
    let shown = (first..end)
        .map(|k| {
            let tick = reading.tick(k, timeline.rate, scale);
            span::media_frame(tick, picture.rate, cut_from.duration)
        })
        .collect();
    Some(Chosen {
        track: track.id.clone(),
        from: clip.start.saturating_add(first),
        media: Shared::clone(media),
        shown,
    })
}

/// The clips that a job `detect_cuts` cuts, track by track in the order of the timeline, each
/// track's in its order.
///
/// # Errors
/// The timeline, or a track named, is not there (`stale`).
fn chosen_clips(project: &Project, asked: &DetectCuts) -> Result<Vec<Chosen>, JobFailure> {
    let timeline =
        timeline_in(project, &asked.timeline).ok_or_else(|| gone("timeline", &asked.timeline))?;
    let range = [asked.from.unwrap_or(0), asked.to.unwrap_or(i64::MAX)];
    let mut chosen = Vec::new();
    for track in tracks_of(timeline, asked.tracks.as_deref())? {
        for clip in &track.clips {
            chosen.extend(chosen_of(project, timeline, track, clip, range));
        }
    }
    Ok(chosen)
}

/// The blade of `track` of `timeline` at `at` that cuts `work`, done to it: with the clips linked
/// to the one cut (but those on tracks that are locked, which a blade leaves as they are), or,
/// where those cannot be cut with it, without them. None where nothing is across `at` there any
/// more: the clip was cut there already, as one linked to a clip cut before.
fn blade_on(work: &mut Project, timeline: &str, track: &str, at: i64) -> Option<Edit> {
    for linked in [true, false] {
        let edit = Edit::Blade {
            timeline: timeline.to_owned(),
            at,
            tracks: Some(vec![track.to_owned()]),
            linked,
            grouped: false,
        };
        match clavilux_model::expand(work, edit.clone()) {
            Ok(_) => return Some(edit),
            Err(EditError::NothingAt { .. }) => return None,
            Err(_) => {}
        }
    }
    None
}

/// The blades of `blades` (a track and a frame each) worked out on `project` one after another,
/// as one transaction does them: each that cuts, with the frame that it cuts at.
fn blade_edits(project: &Project, timeline: &str, blades: &[(Id, i64)]) -> Vec<(i64, Edit)> {
    let mut work = Project::clone(project);
    blades
        .iter()
        .filter_map(|(track, at)| blade_on(&mut work, timeline, track, *at).map(|edit| (*at, edit)))
        .collect()
}

/// What a job `detect_cuts` read of a project, which is to be as it was when its cuts are made:
/// the timeline, and the file of each media whose cuts it found.
struct Read {
    timeline: Shared<Timeline>,
    media: Vec<(Id, String)>,
}

impl Read {
    /// Whether `project` is as it was read.
    fn holds(&self, project: &Project) -> bool {
        let timeline =
            timeline_in(project, &self.timeline.id).is_some_and(|now| *now == self.timeline);
        timeline
            && self.media.iter().all(|(id, digest)| {
                media_in(project, id).is_some_and(|media| media.identity.digest == *digest)
            })
    }
}

/// What a job `detect_cuts` changes, of the blades `blades` found in the clips `chosen` of
/// `timeline` as `project` holds it: the blades that cut, worked out in order, as one step; its
/// result `{cuts}`, the frames of the timeline cut, in order, with `unread`, the media whose
/// files could not be read, where there are some; and the check that the timeline and the media
/// read are as they were.
///
/// # Errors
/// A blade cannot be written as JSON (`failed`).
fn cut_outcome(
    project: &Project,
    timeline: Shared<Timeline>,
    chosen: &[Chosen],
    blades: &[(Id, i64)],
    unread: &[Id],
) -> Result<JobOutcome, JobFailure> {
    let kept = blade_edits(project, &timeline.id, blades);
    let mut cuts: Vec<i64> = kept.iter().map(|(at, _)| *at).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let changes = kept
        .iter()
        .map(|(_, edit)| serde_json::to_value(edit))
        .collect::<Result<Vec<Value>, _>>()
        .map_err(|error| JobFailure::new("failed", error.to_string()))?;
    let mut media: Vec<(Id, String)> = Vec::new();
    for clip in chosen {
        if !media.iter().any(|(id, _)| *id == clip.media.id) {
            media.push((clip.media.id.clone(), clip.media.identity.digest.clone()));
        }
    }
    let mut result = json!({ "cuts": cuts });
    if !unread.is_empty() {
        result["unread"] = json!(unread);
    }
    let read = Read { timeline, media };
    Ok(JobOutcome {
        changes,
        check: Box::new(move |now: &Project| read.holds(now)),
        result,
        unrecorded: false,
    })
}

/// The job `detect_cuts {timeline, tracks?, from?, to?, threshold?, method?}` (see the head of
/// this module): the series of the media of the clips made where they are missing, and the clips
/// cut, in one step. Its result is `{cuts}`, the frames of the timeline cut, in order, with
/// `unread`, the media whose files could not be read (their clips are left as they are), where
/// there are some.
///
/// # Errors
/// Fields that it does not take, or a threshold outside 0..1 (`job_fields`); the timeline or a
/// track is not there (`stale`); and those of [`series_of`] of a clip's media but `failed` of a
/// file that cannot be read.
pub fn run_detect_cuts(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: DetectCuts =
        fields_of(params).map_err(|message| JobFailure::new("job_fields", message))?;
    let threshold = asked.threshold.unwrap_or(THRESHOLD);
    if !(0.0..=1.0).contains(&threshold) {
        return Err(JobFailure::new(
            "job_fields",
            "the threshold of a cut is from 0 to 1",
        ));
    }
    let project = context.parts.state.blocking_lock().snapshot();
    let chosen = chosen_clips(&project, &asked)?;
    let timeline = timeline_in(&project, &asked.timeline)
        .cloned()
        .ok_or_else(|| gone("timeline", &asked.timeline))?;
    let method = asked.method.unwrap_or(Method::Model);
    let mut blades: Vec<(Id, i64)> = Vec::new();
    let mut unread: Vec<Id> = Vec::new();
    for (index, clip) in chosen.iter().enumerate() {
        if unread.contains(&clip.media.id) {
            continue;
        }
        let span = [share(index, chosen.len()), share(index + 1, chosen.len())];
        let mut job = Job {
            context: &mut *context,
            span,
            tells_done: false,
        };
        let range = [
            clip.lowest().saturating_sub(1),
            clip.highest().saturating_add(1),
        ];
        match ensure(&mut job, &clip.media, Some(range), method)? {
            Made::Held(series) => {
                let cuts =
                    cuts_of(&series, range, threshold).map_err(|error| store_failure(&error))?;
                blades.extend(
                    clip.blades(&cuts)
                        .into_iter()
                        .map(|at| (clip.track.clone(), at)),
                );
            }
            Made::Unread(_) => unread.push(clip.media.id.clone()),
        }
    }
    cut_outcome(&project, timeline, &chosen, &blades, &unread)
}

/// The lane of a job of this module (spec §7.3): the card's where the model's sessions run on it
/// and the model may be used, else the processor's (the classic method has no model).
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    let by_content = params.get("method").and_then(Value::as_str) == Some(Method::Classic.as_str());
    if !by_content && parts.ai.device_of(MODEL) == Device::Gpu {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// The series that a job of `params` makes, as [`series_ids`] answers them, the model's state
/// read of `ai`.
///
/// # Errors
/// Fields that the job does not take (`job_fields`); its media, timeline or a track is not there.
fn series_ids_with(
    ai: &Runtime,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    match kind_of(params) {
        SCENE_CUTS => {
            let asked: SceneCuts = fields_of(params).map_err(fields_fault)?;
            let media =
                media_in(project, &asked.media).ok_or_else(|| missing_media(&asked.media))?;
            if frames_of(media).is_none() {
                return Ok(Vec::new());
            }
            let (_, id) = chosen_series(ai, media, asked.method.unwrap_or(Method::Model));
            Ok(vec![(media.id.clone(), id)])
        }
        "detect_cuts" => {
            let asked: DetectCuts = fields_of(params).map_err(fields_fault)?;
            let chosen = chosen_clips(project, &asked).map_err(|failure| {
                Fault::params(failure.message).with_data(json!({ "reason": failure.reason }))
            })?;
            let method = asked.method.unwrap_or(Method::Model);
            let mut named: Vec<(Id, SeriesId)> = Vec::new();
            for clip in &chosen {
                if !named.iter().any(|(id, _)| *id == clip.media.id) {
                    let (_, id) = chosen_series(ai, &clip.media, method);
                    named.push((clip.media.id.clone(), id));
                }
            }
            Ok(named)
        }
        _ => Ok(Vec::new()),
    }
}

/// The series that a job of `params` makes (spec §6.2, §7.9): by media id, each as the job opens
/// it; what `video.series` answers from. A job of `scene_cuts` makes the series of its media, one
/// of `detect_cuts` those of the media of the clips that it cuts, each once.
///
/// # Errors
/// Fields that the job does not take (`-32602`, `job_fields`); its media, timeline or a track is
/// not there (`-32602`).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    series_ids_with(&parts.ai, project, params)
}

/// Whether `method` is one of this module's: `scene.probabilities` and `scene.add_to_pool`.
#[must_use]
pub fn is_method(method: &str) -> bool {
    matches!(method, PROBABILITIES | ADD_TO_POOL)
}

/// The scene series of `media` that `scene.probabilities` reads: that of the method that a job
/// uses by default; or, where that holds nothing and the series of the other method something,
/// that one. With its method.
///
/// # Errors
/// A series cannot be opened.
fn held_series(ai: &Runtime, stores: &Stores, media: &Media) -> Result<(Method, Series), Fault> {
    let open = |method: Method| {
        Series::open(stores, &series_by(ai, media, method), CHUNK, ENCODING)
            .map_err(|error| store_fault(&error))
    };
    let first = in_force(ai, Method::Model);
    let series = open(first)?;
    if !series.done().runs().is_empty() {
        return Ok((first, series));
    }
    let other = open(first.other())?;
    if other.done().runs().is_empty() {
        Ok((first, series))
    } else {
        Ok((first.other(), other))
    }
}

/// What `scene.probabilities` answers of `media`: `{media, method, from, values, done}`, the
/// probabilities of the frames `from..to` (`to` not among them; as many as [`MOST_VALUES`] at
/// most, and none of frames past the end of the media) as the base64 of their `f32` in
/// little-endian order, 0 of a frame not held, and the runs held among them.
///
/// # Errors
/// The media has no moving picture (`-32602`, `no_media`), or its series cannot be read
/// (`-32002`).
#[cfg(test)]
fn read_probabilities(
    ai: &Runtime,
    stores: &Stores,
    media: &Media,
    from: Option<i64>,
    to: Option<i64>,
) -> Result<Value, Fault> {
    probabilities_by(ai, stores, media, None, from, to)
}

fn probabilities_by(
    ai: &Runtime,
    stores: &Stores,
    media: &Media,
    requested: Option<Method>,
    from: Option<i64>,
    to: Option<i64>,
) -> Result<Value, Fault> {
    let count = frames_of(media).ok_or_else(|| no_picture_fault(&media.id))?;
    let first = from.unwrap_or(0).clamp(0, count);
    let end = to
        .unwrap_or(count)
        .clamp(first, count)
        .min(first.saturating_add(MOST_VALUES));
    let last = end - 1;
    let (method, series) = if let Some(method) = requested {
        let series = Series::open(stores, &series_by(ai, media, method), CHUNK, ENCODING)
            .map_err(|error| store_fault(&error))?;
        (method, series)
    } else {
        held_series(ai, stores, media)?
    };
    let values = values_of(&series, first, last).map_err(|error| store_fault(&error))?;
    let mut bytes: Vec<u8> = Vec::with_capacity(values.len() * 4);
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    Ok(json!({
        "media": media.id,
        "method": method.as_str(),
        "from": first,
        "values": STANDARD.encode(&bytes),
        "done": runs_within(&series.done(), first, last),
    }))
}

/// `scene.probabilities`: the series of the media read on a thread that may wait on files.
///
/// # Errors
/// The media is not there, or has no moving picture (`-32602`); its series cannot be read
/// (`-32002`).
async fn probabilities(engine: &Engine, asked: &Probabilities) -> Result<Value, Fault> {
    let media = {
        let state = engine.state.lock().await;
        let project = state.snapshot();
        media_in(&project, &asked.media)
            .cloned()
            .ok_or_else(|| missing_media(&asked.media))?
    };
    let parts = engine.video_parts();
    let (ai, stores) = (Arc::clone(&parts.ai), Arc::clone(&parts.stores));
    let (method, from, to) = (asked.method, asked.from, asked.to);
    tokio::task::spawn_blocking(move || probabilities_by(&ai, &stores, &media, method, from, to))
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// The shots of media of `count` frames that begin at `cuts`: from frame 0, each `[first, last]`
/// to the frame before the next begins, the last to the last frame; the second of two alike left
/// out. None where a cut is not within `1..count`: no shot begins at the first frame, nor at or
/// past the end.
fn shots(count: i64, cuts: &[i64]) -> Option<Vec<[i64; 2]>> {
    if cuts.iter().any(|&cut| cut <= 0 || cut >= count) {
        return None;
    }
    let mut starts = cuts.to_vec();
    starts.sort_unstable();
    starts.dedup();
    let mut shots = Vec::with_capacity(starts.len() + 1);
    let mut first = 0;
    for start in starts {
        shots.push([first, start - 1]);
        first = start;
    }
    if count > 0 {
        shots.push([first, count - 1]);
    }
    Some(shots)
}

/// A media of each of `shots` of `media` (Add Cuts to Media Pool, p. 463: Clavilux has no
/// subclips): its file, identity and facts, its proxy and its settings, and what its analyses of
/// AI found of the file (its transcript, people, sound class and beats, and its Super Scale), in
/// `bin`, named by its name and the shot's number from 1 (`talk.mp4 2`), and marked In at the
/// shot's first frame and Out after its last. The file that Super Scale made of the media is not
/// theirs: it is named by the media's id. Each has an id of the transaction (`$shot<number>`),
/// which the engine gives an id of its own. A shot too short for the ticks of the media to tell
/// its ends apart is left out.
fn shot_media(media: &Media, shots: &[[i64; 2]], bin: Option<&Id>) -> Vec<Media> {
    let Some(picture) = Footage::of_media(media).picture else {
        return Vec::new();
    };
    let duration = media.facts.duration;
    let mut made = Vec::with_capacity(shots.len());
    for (at, &[first, last]) in shots.iter().enumerate() {
        let number = at + 1;
        let mark_in = picture.rate.ticks_of(first, duration.scale);
        let mark_out = picture
            .rate
            .ticks_of(last.saturating_add(1), duration.scale)
            .min(duration.ticks);
        if mark_in >= mark_out {
            continue;
        }
        made.push(Media {
            id: format!("$shot{number}"),
            name: format!("{} {number}", media.name),
            bin: bin.cloned(),
            mark_in: Some(Time {
                ticks: mark_in,
                scale: duration.scale,
            }),
            mark_out: Some(Time {
                ticks: mark_out,
                scale: duration.scale,
            }),
            ai: clavilux_model::ai::MediaAi {
                scaled: None,
                ..media.ai.clone()
            },
            ..Media::clone(media)
        });
    }
    made
}

/// The operations that add `made` to the media of the project, one after another after the media
/// at `place` in its list.
///
/// # Errors
/// One cannot be written as JSON.
fn added(made: Vec<Media>, place: usize) -> Result<Vec<Value>, Fault> {
    made.into_iter()
        .enumerate()
        .map(|(at, media)| {
            serde_json::to_value(Op::AddMedia {
                media,
                index: Some(place + 1 + at),
            })
            .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()))
        })
        .collect()
}

/// Answer the request `id` with `result`.
fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}

/// `scene.add_to_pool`: the shots of the media between `cuts` added as media, in one transaction
/// of the client: `{revision, added}`, the ids of the media made in the order of their shots.
///
/// # Errors
/// The project is at another revision than the one given (`stale_revision`); the media is not
/// there or has no moving picture, a cut is not within it, or the cuts make more than
/// [`MOST_SHOTS`] shots (`-32602`); the transaction is refused.
async fn add_to_pool(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    asked: &AddToPool,
) -> Result<Reply, Reply> {
    let mut state = engine.state.lock().await;
    let now = state.revision();
    if let Some(expected) = asked.revision.filter(|expected| *expected != now) {
        return Err(crate::session::stale_revision(expected, now).into());
    }
    let project = state.snapshot();
    let (place, media) = project
        .media
        .iter()
        .enumerate()
        .find(|(_, media)| media.id == asked.media)
        .ok_or_else(|| missing_media(&asked.media))?;
    let count = frames_of(media).ok_or_else(|| no_picture_fault(&media.id))?;
    let Some(shots) = shots(count, &asked.cuts) else {
        let fault = Fault::params(format!(
            "a cut lies outside media {}: each is a frame of it from 1 to {}",
            media.id,
            count - 1
        ));
        let data = json!({"reason": "out_of_range", "what": "cuts", "frames": count});
        return Err(fault.with_data(data).into());
    };
    if shots.len() > MOST_SHOTS {
        let fault = Fault::params(format!(
            "the cuts make {} shots, of the {MOST_SHOTS} that are added at once at most",
            shots.len()
        ));
        let data = json!({"reason": "out_of_range", "what": "shots", "most": MOST_SHOTS});
        return Err(fault.with_data(data).into());
    }
    let bin = asked.bin.as_ref().or(media.bin.as_ref());
    let made = if let Some(subclip) = &asked.subclip {
        let Some(shot) = shots.iter().find(|shot| shot[0] == subclip.from) else {
            return Err(Fault::params("the subclip must start at a cut or frame zero").into());
        };
        let mut made = shot_media(media, std::slice::from_ref(shot), bin);
        let Some(item) = made.first_mut() else {
            return Err(Fault::params("the subclip has no frames").into());
        };
        if !subclip.name.trim().is_empty() {
            subclip.name.trim().clone_into(&mut item.name);
        }
        made
    } else {
        shot_media(media, &shots, bin)
    };
    let names: Vec<Id> = made.iter().map(|shot| shot.id.clone()).collect();
    let changes = added(made, place)?;
    let (revision, given) = state.apply_for_named(kind, changes)?;
    let added: Vec<&String> = names.iter().filter_map(|name| given.get(name)).collect();
    // Answered while the state is held, after what the transaction told.
    let reply = answer(
        connection,
        id,
        &json!({"revision": revision, "added": added}),
    );
    drop(state);
    Ok(reply)
}

/// `scene.probabilities` and `scene.add_to_pool` (spec §13.1, §19).
///
/// # Errors
/// The params are not those of the method, or what they name is not there (`-32602`); a series
/// cannot be read (`-32002`); the transaction is refused; and a method that is not of this module
/// (`-32601`).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    match method {
        PROBABILITIES => {
            let asked: Probabilities = rpc::params(method, PROBABILITIES_TAKES, params)?;
            let result = probabilities(engine, &asked).await?;
            Ok(answer(connection, id, &result))
        }
        ADD_TO_POOL => {
            let asked: AddToPool = rpc::params(method, ADD_TAKES, params)?;
            add_to_pool(engine, connection, kind, id, &asked).await
        }
        other => {
            Err(Fault::new(rpc::METHOD_NOT_FOUND, format!("there is no method {other}")).into())
        }
    }
}

#[cfg(test)]
mod tests {
    //! Bounds that are worked out by hand, not run yet:
    //!
    //! | test | bound | worked out |
    //! |---|---|---|
    //! | classic series read back | cuts at 1024 and 1500 only, at 0.5 | a change of flat colour is a difference of 0.274 against `4 × LEAST_MEDIAN` = 0.212: a probability of 1; none elsewhere |
    //! | the model's cut | a cut at 60 only, at 0.5 | the fake gives logits of ±10: sigmoid 0.99995 and 0.00005 |
    //! | a clip at twice its speed | blades at 18 and 38 | frame `k` shows frame `25 + 2k`: 59 then 61 about 60, 99 then 101 about 100 |
    //! | a clip played backward | a blade at 40 | frame `k` shows frame `99 - k`: 60 then 59 |
    //! | marks of shots | ticks 30 720, 61 440, 153 600 | 50 and 100 frames of 614.4 ticks, and the 10 s of the media |

    use clavilux_infer::{Output, OutputData, Paths};
    use clavilux_model::Speed;

    use super::*;

    /// Red and blue, as the frames of media are read for a series.
    const RED: [f32; 3] = [0.8, 0.1, 0.1];
    const BLUE: [f32; 3] = [0.1, 0.2, 0.9];

    /// A picture of one colour, of the size that media is read at for a series.
    fn flat(colour: [f32; 3]) -> Plane<[f32; 3]> {
        Plane::new(128, 72, colour)
    }

    /// What a job of the tests tells and is asked: it stops, as cancelled, once it was told
    /// `stop_after` times, where that is given.
    #[derive(Default)]
    struct Watched {
        cancel: Cancel,
        stop_after: Option<usize>,
        told: Vec<f64>,
    }

    impl Watch for Watched {
        fn stopped(&self) -> Option<JobFailure> {
            let due = self
                .stop_after
                .is_some_and(|after| self.told.len() >= after);
            (due || self.cancel.is_cancelled()).then(cancelled)
        }

        fn cancel(&self) -> Cancel {
            self.cancel.clone()
        }

        fn tell(&mut self, _stage: &'static str, share: f64, _done: Ranges, _eta: Option<f64>) {
            self.told.push(share);
        }
    }

    /// A scene series of `method` in `stores`, of media of no file.
    fn series_in(stores: &Stores, method: Method) -> Series {
        let settings = json!({"method": method.as_str(), "test": true});
        let id = SeriesId::new(KIND, &"0".repeat(64), settings);
        Series::open(stores, &id, CHUNK, ENCODING).unwrap()
    }

    /// The outputs of a fake of the model: the logits of `single` and `many` of each frame of a
    /// window, 10 for one that the next frame of the window is unlike, as `TransNetV2` marks the
    /// last frame of a shot, and -10 for every other.
    fn marking(inputs: &[Input]) -> Vec<Output> {
        let Some(Input::U8 { shape, data }) = inputs.first() else {
            return Vec::new();
        };
        let frames = data.as_chunks::<MODEL_BYTES>().0;
        let logits: Vec<f32> = (0..frames.len())
            .map(|at| {
                let unlike = frames.get(at + 1).is_some_and(|next| *next != frames[at]);
                if unlike {
                    10.0
                } else {
                    -10.0
                }
            })
            .collect();
        let length = i64::try_from(shape.get(1).copied().unwrap_or(frames.len())).unwrap();
        ["single", "many"]
            .map(|name| Output {
                name: name.to_owned(),
                shape: vec![1, length, 1],
                data: OutputData::F32(logits.clone()),
            })
            .into()
    }

    /// The fields of a job `detect_cuts`.
    fn asked_of(fields: Value) -> DetectCuts {
        serde_json::from_value(fields).unwrap()
    }

    /// The clip `clip` of the track `track` of the first timeline of `project`, to be changed.
    fn clip_of(project: &mut Project, track: usize, clip: usize) -> &mut Clip {
        let timeline = Shared::make_mut(&mut project.timelines[0]);
        let track = Shared::make_mut(&mut timeline.tracks[track]);
        Shared::make_mut(&mut track.clips[clip])
    }

    /// The sample, with a second track of picture `V2` that holds a clip `c9` of its media as
    /// `c1` is, and a `next_id` above the ids given by hand.
    fn with_second_track() -> Project {
        let mut project = Project::sample();
        project.next_id = 10;
        let begins = Time {
            ticks: 0,
            scale: 15_360,
        };
        let other = Clip::of_media("c9", "m1", begins, 0, 100);
        let track = Track::new("V2", TrackKind::Video).with_clips(vec![other]);
        Shared::make_mut(&mut project.timelines[0])
            .tracks
            .push(Shared::new(track));
        project
    }

    /// The tracks of the clips chosen, in order.
    fn tracks_chosen(chosen: &[Chosen]) -> Vec<&str> {
        chosen.iter().map(|clip| clip.track.as_str()).collect()
    }

    /// `project` with `edits` done to it, one after another.
    fn applied(project: &Project, edits: &[(i64, Edit)]) -> Project {
        let mut cut = Project::clone(project);
        for (_, edit) in edits {
            clavilux_model::expand(&mut cut, edit.clone()).unwrap();
        }
        cut
    }

    /// Where the clips of the track `track` of the first timeline of `project` start.
    fn starts(project: &Project, track: usize) -> Vec<i64> {
        project.timelines[0].tracks[track]
            .clips
            .iter()
            .map(|clip| clip.start)
            .collect()
    }

    /// A runtime of AI in `dir`, in which no model is installed.
    fn runtime_in(dir: &std::path::Path) -> Runtime {
        Runtime::new(Paths::new(dir.join("ai"), None))
    }

    #[test]
    fn a_series_made_by_the_classic_method_is_read_back_with_its_cuts_and_its_runs() {
        let stores = Stores::in_memory();
        let series = series_in(&stores, Method::Classic);
        let mut source = |frame: i64| {
            Some(flat(if (1024..1500).contains(&frame) {
                BLUE
            } else {
                RED
            }))
        };
        let analysis = Analysis::Classic {
            reach: classic::reach(25.0),
        };
        let mut reader = Reader::new(&mut source, analysis.size());
        let mut watched = Watched::default();
        let chunks = missing_chunks(&series.done(), [0, 1999]);
        assert_eq!(chunks, [0, 1]);
        let filled = fill(&series, &analysis, &mut reader, &chunks, 2000, &mut watched);
        assert_eq!(filled, Ok(Filled::Made));
        assert_eq!(series.done().runs(), [[0, 1999]]);
        // A cut at the first frame of a chunk is found from the frames of the chunk before it.
        assert_eq!(cuts_of(&series, [0, 1999], 0.5).unwrap(), [1024, 1500]);
        assert_eq!(watched.told.len(), 2);
        assert_eq!(missing_chunks(&series.done(), [0, 1999]), [] as [i64; 0]);
        // What a reader of the series reads: 0 of the first frame, which follows none.
        let values = values_of(&series, 0, 2).unwrap();
        assert_eq!(values.len(), 3);
        assert_eq!(values[0].to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_job_cancelled_between_chunks_keeps_those_made_and_goes_on_from_the_others() {
        let stores = Stores::in_memory();
        let series = series_in(&stores, Method::Classic);
        let mut source = |frame: i64| Some(flat(if frame < 1500 { RED } else { BLUE }));
        let analysis = Analysis::Classic {
            reach: classic::reach(25.0),
        };
        let mut reader = Reader::new(&mut source, analysis.size());
        let mut watched = Watched {
            stop_after: Some(1),
            ..Watched::default()
        };
        let chunks = missing_chunks(&series.done(), [0, 2999]);
        assert_eq!(chunks, [0, 1, 2]);
        let stopped = fill(&series, &analysis, &mut reader, &chunks, 3000, &mut watched);
        assert_eq!(stopped.map_err(|failure| failure.reason), Err("cancelled"));
        assert_eq!(series.done().runs(), [[0, 1023]]);
        assert_eq!(missing_chunks(&series.done(), [0, 2999]), [1, 2]);
        // Asked again, it makes the chunks that are missing, and finds what one run finds.
        let mut again = Watched::default();
        let filled = fill(&series, &analysis, &mut reader, &[1, 2], 3000, &mut again);
        assert_eq!(filled, Ok(Filled::Made));
        assert_eq!(cuts_of(&series, [0, 2999], 0.5).unwrap(), [1500]);
        assert_eq!(series.done().runs(), [[0, 2999]]);
    }

    #[test]
    fn the_model_marks_the_first_frame_of_a_shot_by_the_last_frame_of_the_shot_before() {
        let stores = Stores::in_memory();
        let series = series_in(&stores, Method::Model);
        let run = |inputs: Vec<Input>| -> Result<Vec<Output>, InferError> { Ok(marking(&inputs)) };
        let analysis = Analysis::Model { run: &run };
        let mut source = |frame: i64| Some(flat(if frame < 60 { RED } else { BLUE }));
        let mut reader = Reader::new(&mut source, analysis.size());
        let filled = fill(
            &series,
            &analysis,
            &mut reader,
            &[0],
            120,
            &mut Watched::default(),
        );
        assert_eq!(filled, Ok(Filled::Made));
        assert_eq!(series.done().runs(), [[0, 119]]);
        assert_eq!(cuts_of(&series, [0, 119], 0.5).unwrap(), [60]);
    }

    #[test]
    fn a_model_that_fails_fails_the_job_with_the_model_for_the_page_to_offer() {
        let stores = Stores::in_memory();
        let series = series_in(&stores, Method::Model);
        let run = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            Err(InferError::Missing("transnetv2".to_owned()))
        };
        let analysis = Analysis::Model { run: &run };
        let mut source = |_: i64| Some(flat(RED));
        let mut reader = Reader::new(&mut source, analysis.size());
        let failed = fill(
            &series,
            &analysis,
            &mut reader,
            &[0],
            120,
            &mut Watched::default(),
        );
        let failure = failed.unwrap_err();
        assert_eq!(
            (failure.reason, failure.result),
            ("model", Some(json!({"model": "transnetv2"})))
        );
        assert_eq!(series.done().runs(), [] as [[i64; 2]; 0]);
    }

    #[test]
    fn media_that_cannot_be_read_at_all_makes_no_series() {
        let stores = Stores::in_memory();
        let series = series_in(&stores, Method::Classic);
        let mut source = |_: i64| None;
        let analysis = Analysis::Classic { reach: 50 };
        let mut reader = Reader::new(&mut source, analysis.size());
        let filled = fill(
            &series,
            &analysis,
            &mut reader,
            &[0],
            100,
            &mut Watched::default(),
        );
        assert_eq!(filled, Ok(Filled::Unread));
        assert_eq!(series.done().runs(), [] as [[i64; 2]; 0]);
    }

    #[test]
    fn detect_cuts_blades_a_clip_slipped_and_sped_up_where_it_shows_a_shot_begin_on_its_track_only()
    {
        let mut project = with_second_track();
        let clip = clip_of(&mut project, 0, 0);
        clip.speed = Speed { num: 2, den: 1 };
        *clip.source_in_mut().unwrap() = Time {
            ticks: 15_360,
            scale: 15_360,
        };
        clip.link = Some("k1".into());
        clip_of(&mut project, 1, 0).link = Some("k1".into());
        // A1 is of sound and V2 is not asked: only c1 of V1 is cut.
        let asked = asked_of(json!({"timeline": "t1", "tracks": ["V1", "A1"]}));
        let chosen = chosen_clips(&project, &asked).unwrap();
        assert_eq!(tracks_chosen(&chosen), ["V1"]);
        assert_eq!((chosen[0].lowest(), chosen[0].highest()), (25, 223));
        // Shots of the media begin at its frames 60 and 100.
        let blades = chosen[0].blades(&[60, 100]);
        assert_eq!(blades, [18, 38]);
        let on_v1: Vec<(Id, i64)> = blades.iter().map(|at| ("V1".to_owned(), *at)).collect();
        let edits = blade_edits(&project, "t1", &on_v1);
        let first = serde_json::to_value(&edits[0].1).unwrap();
        assert_eq!(
            first,
            json!({"edit": "blade", "timeline": "t1", "at": 18, "tracks": ["V1"], "linked": true})
        );
        let cut = applied(&project, &edits);
        assert_eq!(starts(&cut, 0), [0, 18, 38]);
        // c2 of A1 is linked to c1, and cut with it; c9 of V2 is not.
        assert_eq!(starts(&cut, 1), [0, 18, 38]);
        assert_eq!(starts(&cut, 2), [0]);
    }

    #[test]
    fn a_clip_played_backward_is_cut_where_it_shows_the_last_frame_of_a_shot_after_the_next() {
        let mut project = Project::sample();
        clip_of(&mut project, 0, 0).reverse = true;
        let chosen = chosen_clips(&project, &asked_of(json!({"timeline": "t1"}))).unwrap();
        // Frame k of c1 shows frame 99 - k of its media, in which a shot begins at frame 60.
        assert_eq!(chosen[0].blades(&[60]), [40]);
    }

    #[test]
    fn detect_cuts_cuts_only_between_frames_of_its_range_and_never_a_locked_track() {
        let mut project = Project::sample();
        // Frame k of c1 shows frame k of its media.
        let within = asked_of(json!({"timeline": "t1", "from": 10, "to": 30}));
        let chosen = chosen_clips(&project, &within).unwrap();
        assert_eq!(chosen[0].blades(&[18, 38]), [18]);
        // A cut at the first frame of the range would part it from a frame before it.
        let edge = asked_of(json!({"timeline": "t1", "from": 18}));
        let chosen = chosen_clips(&project, &edge).unwrap();
        assert_eq!(chosen[0].blades(&[18, 38]), [38]);
        let timeline = Shared::make_mut(&mut project.timelines[0]);
        Shared::make_mut(&mut timeline.tracks[0]).locked = true;
        let locked = asked_of(json!({"timeline": "t1", "tracks": ["V1"]}));
        let chosen = chosen_clips(&project, &locked).unwrap();
        assert_eq!(tracks_chosen(&chosen), [] as [&str; 0]);
        let gone = asked_of(json!({"timeline": "t1", "tracks": ["V7"]}));
        let refused = chosen_clips(&project, &gone).map(|chosen| chosen.len());
        assert_eq!(refused.map_err(|failure| failure.reason), Err("stale"));
    }

    #[test]
    fn a_blade_of_a_clip_that_one_linked_to_it_cut_already_is_left_out() {
        let mut project = with_second_track();
        clip_of(&mut project, 0, 0).link = Some("k1".into());
        clip_of(&mut project, 2, 0).link = Some("k1".into());
        let chosen = chosen_clips(&project, &asked_of(json!({"timeline": "t1"}))).unwrap();
        assert_eq!(tracks_chosen(&chosen), ["V1", "V2"]);
        let blades: Vec<(Id, i64)> = chosen
            .iter()
            .flat_map(|clip| {
                clip.blades(&[50])
                    .into_iter()
                    .map(move |at| (clip.track.clone(), at))
            })
            .collect();
        assert_eq!(blades, [("V1".to_owned(), 50), ("V2".to_owned(), 50)]);
        // The blade of V1 cuts c9 of V2 with c1: that of V2 would find nothing across its frame.
        let edits = blade_edits(&project, "t1", &blades);
        let tracks: Vec<Value> = edits
            .iter()
            .map(|(_, edit)| serde_json::to_value(edit).unwrap()["tracks"].clone())
            .collect();
        assert_eq!(tracks, [json!(["V1"])]);
        let cut = applied(&project, &edits);
        assert_eq!(
            (starts(&cut, 0), starts(&cut, 2)),
            (vec![0, 50], vec![0, 50])
        );
    }

    #[test]
    fn the_cuts_of_a_job_are_one_step_of_blades_refused_once_the_timeline_changed() {
        let project = Project::sample();
        let chosen = chosen_clips(&project, &asked_of(json!({"timeline": "t1"}))).unwrap();
        let timeline = Shared::clone(&project.timelines[0]);
        let blades = [("V1".to_owned(), 40), ("V1".to_owned(), 20)];
        let outcome =
            cut_outcome(&project, timeline, &chosen, &blades, &["m7".to_owned()]).unwrap();
        assert_eq!(outcome.result, json!({"cuts": [20, 40], "unread": ["m7"]}));
        let at: Vec<Value> = outcome
            .changes
            .iter()
            .map(|change| change["at"].clone())
            .collect();
        assert_eq!(at, [json!(40), json!(20)]);
        assert_eq!(outcome.changes[0]["edit"], "blade");
        assert!((outcome.check)(&project));
        let mut moved = Project::clone(&project);
        clip_of(&mut moved, 0, 0).start = 5;
        assert!(!(outcome.check)(&moved));
        // Where every file was read, nothing is said of one that was not.
        let timeline = Shared::clone(&project.timelines[0]);
        let read = cut_outcome(&project, timeline, &chosen, &[], &[]).unwrap();
        assert_eq!(
            (read.result, read.changes.len()),
            (json!({ "cuts": [] }), 0)
        );
    }

    #[test]
    fn the_shots_of_media_are_media_of_its_file_named_by_their_number_and_marked_at_the_shot() {
        let project = Project::sample();
        let media = &project.media[0];
        // 250 frames: a cut twice over is one; none may be at the first frame, or past the end.
        let shots = shots(250, &[100, 50, 50]).unwrap();
        assert_eq!(shots, [[0, 49], [50, 99], [100, 249]]);
        assert_eq!(super::shots(250, &[100, 300]), None);
        assert_eq!(super::shots(250, &[0, 100]), None);
        let made = shot_media(media, &shots, None);
        let names: Vec<&str> = made.iter().map(|shot| shot.name.as_str()).collect();
        assert_eq!(names, ["talk.mp4 1", "talk.mp4 2", "talk.mp4 3"]);
        let at = |ticks| {
            Some(Time {
                ticks,
                scale: 15_360,
            })
        };
        let marks: Vec<(Option<Time>, Option<Time>)> = made
            .iter()
            .map(|shot| (shot.mark_in, shot.mark_out))
            .collect();
        assert_eq!(
            marks,
            [
                (at(0), at(30_720)),
                (at(30_720), at(61_440)),
                (at(61_440), at(153_600))
            ]
        );
        for (number, shot) in made.iter().enumerate() {
            assert_eq!(shot.id, format!("$shot{}", number + 1));
            assert_eq!(
                (&shot.path, &shot.identity, &shot.facts, &shot.bin),
                (&media.path, &media.identity, &media.facts, &media.bin)
            );
            assert_eq!(shot.ai.scaled, None);
        }
        let ops = added(made, 0).unwrap();
        let indices: Vec<Value> = ops.iter().map(|op| op["index"].clone()).collect();
        assert_eq!(indices, [json!(1), json!(2), json!(3)]);
        assert_eq!(ops[0]["op"], "add_media");
        assert_eq!(ops[1]["media"]["name"], "talk.mp4 2");
        // Without a cut, the media is one shot.
        assert_eq!(super::shots(250, &[]), Some(vec![[0, 249]]));
    }

    #[test]
    fn the_series_that_a_job_of_scene_cuts_names_is_the_one_that_it_makes() {
        let dir = tempfile::tempdir().unwrap();
        let ai = runtime_in(dir.path());
        let project = Project::sample();
        let media = &project.media[0];
        let job = json!({"kind": "scene_cuts", "media": "m1"});
        let named = series_ids_with(&ai, &project, &job).unwrap();
        // What the job makes and reads: the model is not installed, so the classic method's.
        let (method, made) = chosen_series(&ai, media, Method::Model);
        assert_eq!(method, Method::Classic);
        assert_eq!(named, [("m1".to_owned(), made.clone())]);
        assert_eq!(made.settings["method"], "classic");
        assert_eq!(
            (made.kind, made.media.as_str()),
            (KIND, media.identity.digest.as_str())
        );
        assert_ne!(made, series_by(&ai, media, Method::Model));
        // Asked for the classic method, it names the same series; one of detect_cuts names the
        // media of its clips once.
        let by_content = json!({"kind": "scene_cuts", "media": "m1", "method": "classic"});
        assert_eq!(series_ids_with(&ai, &project, &by_content).unwrap(), named);
        let cuts = json!({"kind": "detect_cuts", "timeline": "t1"});
        assert_eq!(series_ids_with(&ai, &project, &cuts).unwrap(), named);
        // A field that a job does not take is refused.
        let wrong = json!({"kind": "scene_cuts", "media": "m1", "speed": 2});
        let refused = series_ids_with(&ai, &project, &wrong).map_err(|fault| fault.data);
        assert_eq!(refused, Err(Some(json!({"reason": "job_fields"}))));
    }

    #[test]
    fn the_probabilities_of_media_are_read_back_from_the_series_that_its_job_made() {
        let dir = tempfile::tempdir().unwrap();
        let ai = runtime_in(dir.path());
        let stores = Stores::in_memory();
        let project = Project::sample();
        let media = &project.media[0];
        let (_, id) = chosen_series(&ai, media, Method::Model);
        let series = Series::open(&stores, &id, CHUNK, ENCODING).unwrap();
        let mut source = |frame: i64| Some(flat(if frame < 100 { RED } else { BLUE }));
        let analysis = Analysis::Classic {
            reach: classic::reach(25.0),
        };
        let mut reader = Reader::new(&mut source, analysis.size());
        let filled = fill(
            &series,
            &analysis,
            &mut reader,
            &[0],
            250,
            &mut Watched::default(),
        );
        assert_eq!(filled, Ok(Filled::Made));
        // The frames 95 to 104: `to` is the frame after the last.
        let answer = read_probabilities(&ai, &stores, media, Some(95), Some(105)).unwrap();
        assert_eq!(answer["method"], "classic");
        assert_eq!(
            (answer["media"].clone(), answer["from"].clone()),
            (json!("m1"), json!(95))
        );
        assert_eq!(answer["done"], json!([[95, 104]]));
        let bytes = STANDARD.decode(answer["values"].as_str().unwrap()).unwrap();
        let values: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|le| f32::from_le_bytes(*le))
            .collect();
        assert_eq!(values.len(), 10);
        assert_eq!(classic::prune(&values, 0.5), [5]);
        // Beyond the media, nothing is answered.
        let tail = read_probabilities(&ai, &stores, media, Some(240), Some(9999)).unwrap();
        assert_eq!(tail["done"], json!([[240, 249]]));
        let past = read_probabilities(&ai, &stores, media, Some(400), None).unwrap();
        assert_eq!(
            (
                past["from"].clone(),
                past["values"].clone(),
                past["done"].clone()
            ),
            (json!(250), json!(""), json!([]))
        );
    }

    #[test]
    fn the_pictures_are_stretched_to_the_sizes_that_the_methods_take() {
        assert_eq!(
            (CLASSIC_WIDTH as usize, CLASSIC_HEIGHT as usize),
            (classic::WIDTH, classic::HEIGHT)
        );
        assert_eq!((MODEL_WIDTH * MODEL_HEIGHT * 3) as usize, MODEL_BYTES);
        assert_eq!(
            Ok(CONTEXT),
            i64::try_from((transnet::WINDOW - transnet::STEP) / 2)
        );
        // The first pixel made bytes, those of no pixel left black.
        let bytes = bytes_of(&[[0.5, 0.0, 1.0]]);
        assert_eq!(bytes[..6], [128, 0, 255, 0, 0, 0]);
    }
}
