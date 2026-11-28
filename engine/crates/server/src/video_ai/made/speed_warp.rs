//! Speed Warp and the Smooth Cut (video spec §10.2, §10.3): the jobs `speed_warp`, which makes
//! the in-betweens of a clip drawn by Speed Warp, and `smooth_cut`, which makes the morphs of a
//! Smooth Cut with Speed Warp, both kept as made pictures in the derived cache. A stub of V1-10
//! with the signatures of the spec (§7.9), which V2-09 writes whole: the jobs are not built yet,
//! they are put in the lane of the processor, nothing is wanted of them, and they make no series
//! yet.

use columbina_model::{Id, Project};
use serde_json::Value;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `speed_warp`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_speed_warp(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job speed_warp is not built yet",
    ))
}

/// Run the job `smooth_cut`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_smooth_cut(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job smooth_cut is not built yet",
    ))
}

/// The lane of a job of this module: the processor, in the stub.
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The jobs that `project` asks of this module's kinds, which the engine fills as its own (video
/// spec §7.6), each with its `kind`: none in the stub.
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
    reason = "the signature of the spec, which V2-09 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}
