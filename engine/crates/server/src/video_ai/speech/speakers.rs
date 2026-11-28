//! Speaker Detection and the editing of transcripts (video spec §12.2, §12.3): the job
//! `speakers`, which finds and names the speakers of the project's transcripts, and the method
//! `transcript.edit`. A stub of V1-10 with the signatures of the spec (§7.9), which V2-02 writes
//! whole: the job is not built yet, it is put in the lane of the processor, it makes no series,
//! and its method is refused as not built yet.

use columbina_model::{Id, Project};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `speakers`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run(_context: &mut VideoJobContext<'_>, _params: &Value) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job speakers is not built yet",
    ))
}

/// The lane of a job of this module: the processor.
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The series that a job of `params` makes, by media id: none.
///
/// # Errors
/// None in the stub.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the spec, which V2-02 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// Whether `method` is one of this module's: `transcript.edit`.
pub fn is_method(method: &str) -> bool {
    method == "transcript.edit"
}

/// `transcript.edit`: not built yet.
#[allow(
    clippy::unused_async,
    reason = "the signature of the spec, which V2-02 fills"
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
