//! Video jobs (video spec §7): the heavy work of the AI features of video, done in two lanes of
//! their own ([`VideoJobs`], `queue.rs`), one job at a time on the graphics card and one on the
//! processor. A job is asked by a client (`video.job`, or an export that waits for one) or by the
//! engine itself, to fill what the project asks for (`crate::video_ai::fill`). It belongs to the
//! project, not to the connection that asked it: how it goes and how it ended are told to every
//! connection (`video.job.progress`, `video.job.finished`), and only the engine's end cancels it.
//!
//! Each kind is run by the module of its feature (video spec §7.9), whose `run` reads what it
//! needs through a [`VideoJobContext`] and gives what it changes as a `JobOutcome` (the photo
//! jobs' type, reused: `crate::photo::jobs`), or why it could not as a `JobFailure`. What it
//! changes is applied once it is done, as the photo jobs apply theirs: one transaction of the
//! client that asked (the desktop's, of the engine's own), one step to undo, once its `check`
//! found the project as it read it; else it fails as `stale`. Changes of the engine's own that are
//! no step (`unrecorded`) are applied as the engine's own (`State::apply_engine_own`). The fields
//! of a job as asked, its `kind` among them, are what its `run` is given (`params`).

pub mod calls;
mod queue;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use clavilux_model::{Id, Project};
use serde::Serialize;
use serde_json::{json, Map, Value};

pub use queue::VideoJobs;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::Kind;
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;
use crate::video_ai::{edit, made, region, sound, speech};

/// The kinds of jobs that `video.job` takes (video spec §7.2), each run by the module of its
/// feature (§7.9).
pub const KINDS: [&str; 28] = [
    "transcribe",
    "speakers",
    "subtitles",
    "intelliscript",
    "remove_silence",
    "checkerboard",
    "scene_cuts",
    "detect_cuts",
    "people",
    "classify_sound",
    "beats",
    "reframe",
    "smart_switch",
    "speed_warp",
    "smooth_cut",
    "super_scale",
    "ultra_nr",
    "magic_mask",
    "parts",
    "depth",
    "normals",
    "object_removal",
    "face_track",
    "stems",
    "leveler",
    "audio_assistant",
    "music_edit",
    "audio_pan",
];

/// Where a job runs (video spec §7.3): each lane runs one job at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    /// The jobs whose main model's sessions run on the graphics card.
    Gpu,
    /// The jobs whose main model runs on the processor, and every job that runs none.
    Cpu,
}

/// What a video job runs with (video spec §7.7).
#[allow(
    dead_code,
    reason = "each kind of job reads the parts of its context that it needs, from wave 2 on"
)]
pub struct VideoJobContext<'a> {
    /// Its id: `vj` and a number.
    pub job: &'a str,
    /// Its kind.
    pub kind: &'a str,
    pub parts: Arc<VideoParts>,
    /// The kind of client that asked, as it began; none for the engine's own.
    pub asker: Option<Kind>,
    /// Tell how far it has come: told to every connection, at most every 250 ms of one stage.
    pub progress: &'a mut dyn FnMut(Progress),
    /// Set by `video.job.cancel` and by the engine's end: given to every `Runtime::run` and
    /// stepper, so that a running inference is terminated.
    pub cancel: clavilux_infer::Cancel,
    /// Whether an engine's own job is to give way now (video spec §7.3).
    should_yield: &'a dyn Fn() -> bool,
}

impl VideoJobContext<'_> {
    /// Fold a dependency's local progress into one interval of this job.
    pub(crate) fn portion<T>(
        &mut self,
        start: f64,
        end: f64,
        work: impl FnOnce(&mut VideoJobContext<'_>) -> T,
    ) -> T {
        let mut high = start;
        let mut report = |mut progress: Progress| {
            high = high.max(start + (end - start) * progress.share.clamp(0.0, 1.0));
            progress.share = high;
            progress.eta = None;
            (self.progress)(progress);
        };
        work(&mut VideoJobContext {
            job: self.job,
            kind: self.kind,
            parts: Arc::clone(&self.parts),
            asker: self.asker,
            cancel: self.cancel.clone(),
            progress: &mut report,
            should_yield: self.should_yield,
        })
    }

    /// Whether the job was cancelled.
    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Whether an engine's own job is asked to give way (the background permit says to stop, or
    /// a monitor plays): the kind stops at its next chunk, keeps what it made, and fails as
    /// `yielded`, and the queue puts it back at the end of its lane. Never of a client's job.
    #[allow(
        dead_code,
        reason = "asked by the kinds that the engine fills, from wave 2 on"
    )]
    #[must_use]
    pub fn should_yield(&self) -> bool {
        (self.should_yield)()
    }
}

#[cfg(test)]
impl<'a> VideoJobContext<'a> {
    /// A context of the tests, of a kind run by itself (not through the queue): asked by the
    /// desktop, never cancelled unless its `cancel` is set, yielding where `should_yield` says.
    pub(crate) fn for_tests(
        job: &'a str,
        kind: &'a str,
        parts: Arc<VideoParts>,
        progress: &'a mut dyn FnMut(Progress),
        should_yield: &'a dyn Fn() -> bool,
    ) -> VideoJobContext<'a> {
        VideoJobContext {
            job,
            kind,
            parts,
            asker: Some(Kind::Desktop),
            progress,
            cancel: clavilux_infer::Cancel::new(),
            should_yield,
        }
    }
}

/// How far a job has come (`video.job.progress`).
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// Its stage: `queued` as it waits; then the kind's own (`reading`, `transcribing`, …).
    pub stage: &'static str,
    /// From 0 to 1, within the stage.
    pub share: f64,
    /// The items made so far, as runs (source frames, or blocks of sound), of a kind that makes a
    /// series: what a page draws as analysed.
    pub done: Option<clavilux_ai::ranges::Ranges>,
    /// The seconds left, as the kind estimates them.
    pub eta: Option<f64>,
}

/// Why a job is refused before it waits (video spec §7.1): a kind that there is not or fields
/// that it does not know (`-32602`, `job_kind`, `job_fields`), or the engine ending (`-32001`,
/// `stopping`).
pub(crate) struct Refusal {
    code: i64,
    reason: &'static str,
    message: String,
    /// What the fault says of it, its `reason` among it.
    data: Value,
}

impl Refusal {
    /// A refusal of the params of a job, of `reason`, of the kind `kind`.
    fn params(reason: &'static str, message: String, data: Value) -> Refusal {
        Refusal {
            code: rpc::INVALID_PARAMS,
            reason,
            message,
            data,
        }
    }

    /// A job asked while the engine ends.
    pub(crate) fn stopping() -> Refusal {
        Refusal {
            code: rpc::REFUSED,
            reason: "stopping",
            message: "the engine is ending, and takes no more jobs".to_owned(),
            data: json!({"reason": "stopping"}),
        }
    }

    /// As a fault, as `video.job` answers it.
    pub(crate) fn fault(self) -> Fault {
        Fault::new(self.code, self.message).with_data(self.data)
    }

    /// As the failure of a job that was waited for (`VideoJobs::ask_and_wait`).
    pub(crate) fn failure(self) -> JobFailure {
        JobFailure {
            reason: self.reason,
            message: self.message,
            result: Some(self.data),
        }
    }

    /// Why it was refused (`job_kind`, `job_fields`, `stopping`).
    pub(crate) fn reason(&self) -> &'static str {
        self.reason
    }

    /// What it says.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

/// The kind of the job of `params`; empty where it names none.
fn kind_of(params: &Value) -> &str {
    params
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The fields that each kind of job takes beside its `kind` (video spec §7.2); none of a kind
/// that there is not.
fn fields_of(kind: &str) -> Option<&'static [&'static str]> {
    let fields: &'static [&'static str] = match kind {
        "transcribe" => &["media", "language", "speakers", "again"],
        "speakers" => &["media", "count", "reset"],
        "subtitles" => &[
            "timeline",
            "from",
            "to",
            "track",
            "language",
            "max_line",
            "lines",
            "gap_frames",
        ],
        "intelliscript" => &["media", "script", "name"],
        "remove_silence" => &[
            "timeline",
            "clips",
            "tracks",
            "from",
            "to",
            "by",
            "threshold_db",
            "pre_head_ms",
            "post_tail_ms",
            "minimum_ms",
            "fades",
            "ripple",
        ],
        "checkerboard" => &["timeline", "clips", "track", "from", "to"],
        "scene_cuts" => &["media", "frames", "method"],
        "detect_cuts" => &["timeline", "tracks", "from", "to", "threshold", "method"],
        "people" | "classify_sound" | "beats" | "super_scale" => &["media"],
        "reframe" => &["timeline", "clips", "object"],
        "smart_switch" => &["timeline", "clip", "settings"],
        "speed_warp" | "ultra_nr" => &["timeline", "clip", "frames"],
        "smooth_cut" => &["timeline", "transition"],
        "magic_mask" | "face_track" => &["target", "direction", "frame"],
        "parts" | "depth" | "normals" => &["target", "frames"],
        region::removal::KIND => &["target"],
        "stems" => &["media", "process", "strong", "rate", "layout"],
        "leveler" => &["media", "settings", "rate"],
        "audio_assistant" => &["timeline", "standard"],
        "music_edit" => &["timeline", "clip", "length"],
        "audio_pan" => &["timeline", "track", "from", "to", "axis", "point"],
        _ => return None,
    };
    Some(fields)
}

/// The job of `params` as it is queued: its kind, and its fields with the kind among them.
///
/// # Errors
/// They are not an object or name no kind that there is (`job_kind`), or name a field that the
/// kind does not take (`job_fields`, with the fields that it does not take).
pub(crate) fn checked(params: Value) -> Result<(String, Value), Refusal> {
    let kind = kind_of(&params).to_owned();
    let (Value::Object(fields), Some(taken)) = (params, fields_of(&kind)) else {
        return Err(Refusal::params(
            "job_kind",
            format!(
                "there is no video job of kind {kind:?}: a job is an object whose kind is one of {}",
                KINDS.join(", ")
            ),
            json!({"reason": "job_kind", "kind": kind}),
        ));
    };
    let unknown: Vec<&str> = fields
        .keys()
        .map(String::as_str)
        .filter(|field| *field != "kind" && !taken.contains(field))
        .collect();
    if !unknown.is_empty() {
        return Err(Refusal::params(
            "job_fields",
            format!(
                "a job {kind} takes none of {}: it takes {}",
                unknown.join(", "),
                taken.join(", ")
            ),
            json!({"reason": "job_fields", "kind": kind, "fields": unknown}),
        ));
    }
    Ok((kind, Value::Object(fields)))
}

/// Run the job of `params` (its `kind` among them) by the module of its kind (video spec §7.9).
///
/// # Errors
/// Why the job could not be done; `job_kind` where it is of no kind that there is.
pub(crate) fn run_kind(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    match kind_of(params) {
        "transcribe" => speech::transcribe::run(context, params),
        "speakers" => speech::speakers::run(context, params),
        "subtitles" => speech::subtitles::run(context, params),
        "intelliscript" => speech::text_edit::run_intelliscript(context, params),
        "remove_silence" => speech::text_edit::run_remove_silence(context, params),
        "checkerboard" => speech::text_edit::run_checkerboard(context, params),
        "scene_cuts" => edit::scenes::run_scene_cuts(context, params),
        "detect_cuts" => edit::scenes::run_detect_cuts(context, params),
        "people" => edit::people::run(context, params),
        "classify_sound" => edit::bins::run_classify_sound(context, params),
        "beats" => edit::bins::run_beats(context, params),
        "reframe" => edit::reframe::run_reframe(context, params),
        "smart_switch" => edit::reframe::run_smart_switch(context, params),
        "speed_warp" => made::speed_warp::run_speed_warp(context, params),
        "smooth_cut" => made::speed_warp::run_smooth_cut(context, params),
        "super_scale" => made::super_scale::run(context, params),
        "ultra_nr" => made::ultra_nr::run(context, params),
        "magic_mask" => region::magic_mask::run_magic_mask(context, params),
        "parts" => region::magic_mask::run_parts(context, params),
        "depth" => region::depth::run_depth(context, params),
        "normals" => region::depth::run_normals(context, params),
        region::removal::KIND => region::removal::run(context, params),
        "face_track" => region::face::run(context, params),
        "audio_pan" => region::pan::run(context, params),
        "stems" => sound::stems::run(context, params),
        "leveler" => sound::dialogue::run_leveler(context, params),
        "audio_assistant" => sound::mixing::run_audio_assistant(context, params),
        "music_edit" => sound::mixing::run_music_edit(context, params),
        other => Err(JobFailure::new(
            "job_kind",
            format!("there is no video job of kind {other}"),
        )),
    }
}

/// The lane of the job of `params`, by the module of its kind (`lane`, video spec §7.3): the
/// card where its main model's sessions run there, else the processor.
pub(crate) fn lane_of(parts: &VideoParts, params: &Value) -> Lane {
    match kind_of(params) {
        "transcribe" => speech::transcribe::lane(parts, params),
        "speakers" => speech::speakers::lane(parts, params),
        "subtitles" => speech::subtitles::lane(parts, params),
        "intelliscript" | "remove_silence" | "checkerboard" => {
            speech::text_edit::lane(parts, params)
        }
        "scene_cuts" | "detect_cuts" => edit::scenes::lane(parts, params),
        "people" => edit::people::lane(parts, params),
        "classify_sound" | "beats" => edit::bins::lane(parts, params),
        "reframe" | "smart_switch" => edit::reframe::lane(parts, params),
        "speed_warp" | "smooth_cut" => made::speed_warp::lane(parts, params),
        "super_scale" => made::super_scale::lane(parts, params),
        "ultra_nr" => made::ultra_nr::lane(parts, params),
        "magic_mask" | "parts" => region::magic_mask::lane(parts, params),
        "depth" | "normals" => region::depth::lane(parts, params),
        region::removal::KIND => region::removal::lane(parts, params),
        "face_track" => region::face::lane(parts, params),
        "audio_pan" => region::pan::lane(parts, params),
        "stems" => sound::stems::lane(parts, params),
        "leveler" => sound::dialogue::lane(parts, params),
        "audio_assistant" | "music_edit" => sound::mixing::lane(parts, params),
        _ => Lane::Cpu,
    }
}

/// The fields of a job that name what it is of, as `subject` (video spec §7.1).
const SUBJECT: [&str; 5] = ["media", "timeline", "clip", "transition", "track"];

/// What the job of `params` is of, as its notes and `video.jobs` tell it: its `media` (one or
/// several), or its `timeline` with the `clip`, `transition` or `track` that it names; of a job
/// on a node (`target`), the timeline and the clip of the node's grade or composition, and the
/// node.
pub(crate) fn subject_of(params: &Value) -> Value {
    let mut subject = Map::new();
    for field in SUBJECT {
        if let Some(value) = params.get(field) {
            subject.insert(field.to_owned(), value.clone());
        }
    }
    if let Some(target) = params.get("target") {
        let place = target
            .get("fusion")
            .or_else(|| target.get("grade"))
            .unwrap_or(target);
        for field in ["timeline", "clip"] {
            if let Some(value) = place.get(field) {
                subject.insert(field.to_owned(), value.clone());
            }
        }
        if let Some(node) = target.get("node").or_else(|| place.get("node")) {
            subject.insert("node".to_owned(), node.clone());
        }
    }
    Value::Object(subject)
}

/// The series that a job of `params` makes, by media id, by the module of its kind
/// (`series_ids`, video spec §7.9): empty for a kind that makes none. What `video.series`
/// answers from (§6.2).
///
/// # Errors
/// The job names no kind that there is (`-32602`, `job_kind`), or the module of its kind refuses
/// its fields.
pub(crate) fn series_of_kind(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    match kind_of(params) {
        "transcribe" => speech::transcribe::series_ids(parts, project, params),
        "speakers" => speech::speakers::series_ids(parts, project, params),
        "subtitles" => speech::subtitles::series_ids(parts, project, params),
        "intelliscript" | "remove_silence" | "checkerboard" => {
            speech::text_edit::series_ids(parts, project, params)
        }
        "scene_cuts" | "detect_cuts" => edit::scenes::series_ids(parts, project, params),
        "people" => edit::people::series_ids(parts, project, params),
        "classify_sound" | "beats" => edit::bins::series_ids(parts, project, params),
        "reframe" | "smart_switch" => edit::reframe::series_ids(parts, project, params),
        "speed_warp" | "smooth_cut" => made::speed_warp::series_ids(parts, project, params),
        "super_scale" => made::super_scale::series_ids(parts, project, params),
        "ultra_nr" => made::ultra_nr::series_ids(parts, project, params),
        "magic_mask" | "parts" => region::magic_mask::series_ids(parts, project, params),
        "depth" | "normals" => region::depth::series_ids(parts, project, params),
        region::removal::KIND => region::removal::series_ids(parts, project, params),
        "face_track" => region::face::series_ids(parts, project, params),
        "audio_pan" => region::pan::series_ids(parts, project, params),
        "stems" => sound::stems::series_ids(parts, project, params),
        "leveler" => sound::dialogue::series_ids(parts, project, params),
        "audio_assistant" | "music_edit" => sound::mixing::series_ids(parts, project, params),
        other => Err(Fault::params(format!(
            "there is no video job of kind {other:?}: a job is one of {}",
            KINDS.join(", ")
        ))
        .with_data(json!({"reason": "job_kind", "kind": other}))),
    }
}
