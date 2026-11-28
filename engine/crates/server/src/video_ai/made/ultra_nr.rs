//! `UltraNR` (video spec §10.5): the job `ultra_nr`, which makes the denoised pictures of a
//! clip's source, kept as made pictures in the derived cache, and the method `video.nr_analyze`. A
//! stub of V1-10 with the signatures of the spec (§7.9), which V2-10 writes whole: the job is not
//! built yet, it is put in the lane of the processor, nothing is wanted of it, it makes no series
//! yet, and its method is refused as not built yet.

use columbina_model::{Id, Project};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `ultra_nr`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run(_context: &mut VideoJobContext<'_>, _params: &Value) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job ultra_nr is not built yet",
    ))
}

/// The lane of a job of this module: the processor, in the stub.
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The jobs that `project` asks of this module's kind, which the engine fills as its own (video
/// spec §7.6): none in the stub.
#[must_use]
pub fn wanted(_project: &Project) -> Vec<Value> {
    Vec::new()
}

/// The series that a job of `params` makes, by media id: none in the stub.
///
/// # Errors
/// None in the stub.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the spec, which V2-10 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// Whether `method` is one of this module's: `video.nr_analyze`.
pub fn is_method(method: &str) -> bool {
    method == "video.nr_analyze"
}

/// `video.nr_analyze`: not built yet.
#[allow(
    clippy::unused_async,
    reason = "the signature of the spec, which V2-10 fills"
)]
pub async fn call(
    _engine: &Engine,
    _connection: &mut Connection,
    _kind: Kind,
    _id: &RawValue,
    method: &str,
    _params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    Err(
        Fault::new(rpc::METHOD_NOT_FOUND, format!("{method} is not built yet"))
            .with_data(json!({"reason": "not_yet"}))
            .into(),
    )
}
