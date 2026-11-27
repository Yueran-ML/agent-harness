//! Jobs on photos (photo spec §11): the heavy work of the Photo page (merging and flattening
//! layers, content-aware fill, selections and removal by AI, Super Resolution, the analysis of
//! faces, one-click beauty, Upright), done one job at a time on a thread of its own ([`Jobs`],
//! `queue.rs`), in the order asked. A job is asked by a client (`photo.job`, or a tool for the
//! connection that bound it), or by the engine itself (the analyses that beauty and reshape layers
//! need, asked by none and told to nobody). Whoever asked is told how it goes
//! (`photo.job.progress`, from the stage `queued`) and how it ended (`photo.job.finished`); it is
//! cancelled by `photo.job.cancel`, and as the connection that asked ends.
//!
//! Each kind is a module of its own whose `run` reads what it needs through a [`JobContext`] and
//! gives what it changes as a [`JobOutcome`], or why it could not as a [`JobFailure`]. What it
//! changes is applied once it is done: as one transaction of the one who asked, one step to undo
//! (none where it changes nothing), once its `check` found the project as it read it, else it
//! fails as `stale` and nothing is applied; or, of the engine's own analyses, as a change of the
//! engine's own that is no step (`unrecorded`). The fields of a job as asked, its `kind` among
//! them, are what its `run` is given (`params`).

pub mod analyze;
pub mod beauty;
pub mod blemishes;
pub mod fill;
pub mod flatten;
pub mod merge;
mod queue;
pub mod remove;
pub mod select_ai;
pub mod skin;
pub mod upright;
pub mod upscale;

use std::path::PathBuf;
use std::sync::Arc;

use columbina_model::Project;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

pub use queue::Jobs;

use crate::rpc;
use crate::session::{Connection, Engine, Kind, Reply, State};

/// The kinds of jobs that `photo.job` takes, each run by the module of its name (`subject`,
/// `people`, `object` and `sky` by `select_ai`).
pub const KINDS: [&str; 14] = [
    "merge",
    "flatten",
    "fill",
    "subject",
    "people",
    "object",
    "sky",
    "remove",
    "upscale",
    "analyze",
    "beauty",
    "skin",
    "blemishes",
    "upright",
];

/// What of the engine a job and a tool hold, so that they hold no `&Engine` (photo spec §11.1):
/// made once by `Engine::parts`, within the runtime of the engine.
#[allow(
    dead_code,
    reason = "the tools and each kind of job read the parts that they need of it"
)]
pub struct EngineParts {
    /// The project, its history and who is told of its changes: `state.blocking_lock()` from a
    /// thread that is none of the runtime's (a job's).
    pub state: Arc<tokio::sync::Mutex<State>>,
    /// The project's pixel store.
    pub pixels: Arc<columbina_pixels::Store>,
    /// What runs the models.
    pub ai: Arc<columbina_infer::Runtime>,
    /// What draws photos apart from the monitors: `prober.with(|drawer| …)` for a drawer.
    pub prober: Arc<crate::photo::Prober>,
    /// The jobs on photos, which a tool asks its jobs of.
    pub jobs: Arc<Jobs>,
    /// The folder of the project.
    pub project: PathBuf,
    /// The runtime of the engine, which a thread that is none of its own hands work to.
    pub runtime: tokio::runtime::Handle,
}

/// What a job runs with (photo spec §11).
#[allow(
    dead_code,
    reason = "each kind of job reads the parts of its context that it needs"
)]
pub struct JobContext<'a> {
    /// Its id: `pj` and a number.
    pub job: &'a str,
    pub parts: Arc<EngineParts>,
    /// The kind of client that asked: what the job changes is applied as that client's.
    pub asker: Kind,
    /// The connection that asked; none for the engine's own (the analyses, §13.2.5).
    pub connection: Option<u64>,
    /// The name of a layer that it makes, in the language of the one who asked.
    pub name: Option<String>,
    /// Tell how far it has come: its stage, and a share of 0 to 1 (`photo.job.progress`, at most
    /// every 100 ms of one stage).
    pub progress: &'a mut dyn FnMut(&str, f64),
    /// Set by `photo.job.cancel` and by the asker's connection ending: read at least every
    /// 100 ms, and given to every `Runtime::run`, so that a running inference is terminated.
    pub cancel: columbina_infer::Cancel,
}

impl JobContext<'_> {
    /// Whether the job was cancelled.
    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

/// What a job changes, once it is done.
pub struct JobOutcome {
    /// Operations and edits, as the wire writes them, applied as one transaction: one step,
    /// none where there are none or where they change nothing. A layer that they add with a
    /// `$name` may be named so in `result` too: the id that the engine gave it is told there.
    pub changes: Vec<Value>,
    /// Whether what the job read is as it was (the version, the selection, the layer that it
    /// changes), asked while the state is locked, before `changes` are applied: where it is not,
    /// the job fails as `stale` and nothing is applied.
    pub check: Box<dyn Fn(&Project) -> bool + Send>,
    /// What it made, as `photo.job.finished` tells it (`result`); `null` for nothing.
    pub result: Value,
    /// Whether `changes` are the engine's own (the analyses): operations applied as a change
    /// that is no step (`State::apply_engine_own`), as the streams of media are filled in.
    pub unrecorded: bool,
}

/// Why a job could not be done: the reason of `photo.job.finished` (`model`, `too_large`,
/// `not_yet`, `cancelled`, …), what to say of it, and what it found (`{"model": id}`).
#[derive(Clone, Debug, PartialEq)]
pub struct JobFailure {
    pub reason: &'static str,
    pub message: String,
    pub result: Option<Value>,
}

impl JobFailure {
    /// A failure of `reason`, saying `message`, of no result.
    #[must_use]
    pub fn new(reason: &'static str, message: impl Into<String>) -> JobFailure {
        JobFailure {
            reason,
            message: message.into(),
            result: None,
        }
    }

    /// The failure of a kind of job that is not built yet (`not_yet`).
    #[must_use]
    pub fn not_yet(kind: &str) -> JobFailure {
        JobFailure::new("not_yet", format!("the job {kind} is not built yet"))
    }
}

/// Run the job whose fields are `params` on photo `photo`: by the module of its kind.
///
/// # Errors
/// Why the job could not be done; `job_kind` where it is of no kind that there is.
pub(crate) fn run_kind(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    match params
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "merge" => merge::run(context, photo, params),
        "flatten" => flatten::run(context, photo, params),
        "fill" => fill::run(context, photo, params),
        "subject" | "people" | "object" | "sky" => select_ai::run(context, photo, params),
        "remove" => remove::run(context, photo, params),
        "upscale" => upscale::run(context, photo, params),
        "analyze" => analyze::run(context, photo, params),
        "beauty" => beauty::run(context, photo, params),
        "skin" => skin::run(context, photo, params),
        "blemishes" => blemishes::run(context, photo, params),
        "upright" => upright::run(context, photo, params),
        other => Err(JobFailure::new(
            "job_kind",
            format!("there is no job of kind {other}"),
        )),
    }
}

/// Whether `method` is one of this module's: `photo.job` and `photo.job.cancel`.
pub fn is_method(method: &str) -> bool {
    matches!(method, "photo.job" | "photo.job.cancel")
}

/// The params of `photo.job`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    photo: String,
    /// The job, by its `kind`, with its fields: an object, else refused as of no kind
    /// (`job_kind`) by [`Jobs::ask`].
    job: Value,
    /// The revision that it was asked at: refused as stale where the project is at another.
    #[serde(default)]
    revision: Option<u64>,
    /// The name of a layer that it makes, in the language of the one who asks.
    #[serde(default)]
    name: Option<String>,
}

/// The params of `photo.job.cancel`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cancelled {
    job: String,
}

/// `photo.job` and `photo.job.cancel` (photo spec §11): a job asked of the queue and answered with
/// its id, or cancelled.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if method == "photo.job.cancel" {
        let asked: Cancelled = rpc::params(method, r#"{"job": "pj3"}"#, params)?;
        engine.photo_jobs().cancel(&asked.job)?;
        return Ok(answer(connection, id, &json!({})));
    }
    let asked: Asked = rpc::params(
        method,
        r#"{"photo": "p1", "job": {"kind": "subject", ...}, "revision"?: 12, "name"?: "Layer"}"#,
        params,
    )?;
    let job_kind = asked
        .job
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    // Made where they are not yet: the queue then runs.
    let parts = engine.parts();
    let state = engine.state.lock().await;
    let now = state.revision();
    if let Some(expected) = asked.revision.filter(|expected| *expected != now) {
        return Err(crate::session::stale_revision(expected, now).into());
    }
    crate::photo::draw::photo_of(&state.snapshot(), &asked.photo)?;
    let job = parts.jobs.ask(
        kind,
        connection.id,
        &asked.photo,
        &job_kind,
        asked.job,
        asked.name,
    )?;
    // Answered while the state is held: what is told of the job, which is told while it is held
    // too, comes after the answer.
    let reply = answer(connection, id, &json!({ "job": job }));
    drop(state);
    Ok(reply)
}

/// Cancel the jobs that the connection `connection` asked, as it ends (photo spec §11.1): the one
/// that runs is cancelled, and those that wait are let go.
pub fn left(engine: &Engine, connection: u64) {
    engine.photo_jobs().cancel_of(connection);
}

fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}
