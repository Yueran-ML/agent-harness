//! Stems (video spec §15.1): the job `stems`, which processes the sound of media at 48 kHz into
//! its stems, kept in blocks of the derived cache that the mixer reads. A stub of V1-10 with the
//! signatures of the spec (§7.9), which V2-12 writes whole: the job is not built yet, it is put in
//! the lane of the processor, nothing is wanted of it, and it makes no series yet.

use columbina_model::{Id, Project};
use serde_json::Value;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `stems`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run(_context: &mut VideoJobContext<'_>, _params: &Value) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new("not_yet", "the job stems is not built yet"))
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
    reason = "the signature of the spec, which V2-12 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}
