//! Magic Mask (video spec §14.1, §14.2): the jobs `magic_mask`, which tracks the objects clicked
//! on a node's picture, and `parts`, which finds the parts of the people of it, both kept as
//! series of the derived cache. A stub of V1-10 with the signatures of the spec (§7.9), which
//! V3-07 writes whole (V2-11 adds its `plane` first): the jobs are not built yet, they are put in
//! the lane of the processor, and they make no series yet.

use columbina_model::{Id, Project};
use serde_json::Value;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `magic_mask`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_magic_mask(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job magic_mask is not built yet",
    ))
}

/// Run the job `parts`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_parts(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new("not_yet", "the job parts is not built yet"))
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
    reason = "the signature of the spec, which V3-07 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

// The plane of Magic Mask (video spec §11.4), which V2-11 adds to this file of V1-10 (this base
// has no video wave, so the file holds only it here: at the merge it goes after V1-10's
// functions) and V3-07 rewrites whole. Until then a node's Magic Mask has no plane, and keys
// nothing.

/// The plane of `mask`, the Magic Mask of the node that `ask` names, at the source frame that
/// it asks for: the matte of its objects (video spec §14.1). `Off` until V3-07 makes it.
#[must_use]
pub fn plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _mask: &columbina_model::grade::ai::MagicMask,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
