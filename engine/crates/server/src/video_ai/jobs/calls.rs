//! `video.job`, `video.job.cancel` and `video.jobs` (video spec §7.1): a job asked of the video
//! jobs and answered with its id, a job cancelled, and every job that waits or runs.

use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::rpc;
use crate::session::{Connection, Engine, Kind, Reply};

/// Whether `method` is one of this module's.
pub fn is_method(method: &str) -> bool {
    matches!(method, "video.job" | "video.job.cancel" | "video.jobs")
}

/// The params of `video.job`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The job, by its `kind`, with its fields: refused by `VideoJobs::ask` where it is no object
    /// of a kind that there is, or names a field that its kind does not take.
    job: Value,
    /// The revision that it was asked at: refused as stale where the project is at another.
    #[serde(default)]
    revision: Option<u64>,
}

/// The params of `video.job.cancel`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cancelled {
    job: String,
}

/// `video.job`, `video.job.cancel` and `video.jobs`. The parts of the engine are made where they
/// are not yet: the jobs then run.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    match method {
        "video.job.cancel" => {
            let asked: Cancelled = rpc::params(method, r#"{"job": "vj7"}"#, params)?;
            engine.video_parts().jobs.cancel(&asked.job)?;
            Ok(answer(connection, id, &json!({})))
        }
        "video.jobs" => {
            rpc::no_params(method, params)?;
            let jobs = engine.video_parts().jobs.list();
            Ok(answer(connection, id, &json!({ "jobs": jobs })))
        }
        _ => ask(engine, connection, kind, id, method, params).await,
    }
}

/// `video.job`: the job asked as the client of kind `kind`, and answered with its id while the
/// state is held, so that what is told of the job (`queued` first) comes after the answer.
async fn ask(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Asked = rpc::params(
        method,
        r#"{"job": {"kind": "transcribe", "media": "m1", ...}, "revision"?: 12}"#,
        params,
    )?;
    let parts = engine.video_parts();
    let state = engine.state.lock().await;
    let now = state.revision();
    if let Some(expected) = asked.revision.filter(|expected| *expected != now) {
        return Err(crate::session::stale_revision(expected, now).into());
    }
    let job = parts.jobs.ask(kind, asked.job)?;
    let reply = answer(connection, id, &json!({ "job": job }));
    drop(state);
    Ok(reply)
}

fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}
