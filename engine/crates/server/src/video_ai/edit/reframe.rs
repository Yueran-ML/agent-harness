//! Smart Reframe and `SmartSwitch` (video spec §13.6, §13.7): the jobs `reframe`, which keys the
//! position of clips on their subject, and `smart_switch`, which cuts the angles of a multicam
//! clip. A stub of V1-10 with the signatures of the spec (§7.9), which V2-08 writes whole: the jobs
//! are not built yet, they are put in the lane of the processor, and they make no series.

use columbina_model::{Id, Project};
use serde_json::Value;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `reframe`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_reframe(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job reframe is not built yet",
    ))
}

/// Run the job `smart_switch`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_smart_switch(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job smart_switch is not built yet",
    ))
}

/// The lane of a job of this module: the processor, in the stub.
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
    reason = "the signature of the spec, which V2-08 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}
