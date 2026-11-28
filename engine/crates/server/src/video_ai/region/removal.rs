//! Object Removal (video spec §16.1): the job `object_removal`, which fills what a node's key
//! takes away of its picture at each source frame, kept as a series of the derived cache. A stub of
//! V1-10 with the signatures of the spec (§7.9), which V4-01 writes whole (V2-11 adds its `plane`
//! first): the job is not built yet, it is put in the lane of the processor, and it makes no series
//! yet.

use columbina_model::{Id, Project};
use serde_json::Value;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `object_removal`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run(_context: &mut VideoJobContext<'_>, _params: &Value) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job object_removal is not built yet",
    ))
}

/// The lane of a job of this module: the processor, in the stub.
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The series that a job of `params` makes, by media id: none in the stub.
///
/// # Errors
/// None in the stub.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the spec, which V4-01 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

// The plane of Object Removal (video spec §11.4), which V2-11 adds to this file of V1-10 (this
// base has no video wave, so the file holds only it here: at the merge it goes after V1-10's
// functions) and V4-01 rewrites whole. Until then a node's Object Removal has no plane, and does
// nothing.

/// The fill of the hole of `removal` at the source frame that `ask` asks for (video spec §16.1).
/// `Off` until V4-01 makes it.
#[must_use]
pub fn plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _removal: &columbina_model::grade::ai::ObjectRemoval,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
