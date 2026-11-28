//! Depth Map and Relight (video spec §14.3, §14.4): the jobs `depth`, which makes the depth of a
//! node's picture at each source frame, and `normals`, which makes its surface, both kept as
//! series of the derived cache. A stub of V1-10 with the signatures of the spec (§7.9), which V3-09
//! writes whole (V2-11 adds its planes first): the jobs are not built yet, they are put in the lane
//! of the processor, nothing is wanted of them, and they make no series yet.

use columbina_model::{Id, Project};
use serde_json::Value;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `depth`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_depth(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new("not_yet", "the job depth is not built yet"))
}

/// Run the job `normals`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_normals(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job normals is not built yet",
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
    reason = "the signature of the spec, which V3-09 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

// The planes of Depth Map and Relight (video spec §11.4), which V2-11 adds to this file of V1-10
// (this base has no video wave, so the file holds only them here: at the merge they go after
// V1-10's functions) and V3-09 rewrites whole. Until then a node's Depth Map or Relight has no
// plane, and does nothing.

/// The depth of the picture at the source frame that `ask` asks for, of `quality`: the plane of
/// Depth Map, and of Relight for the distance of its point and spot lights (video spec §14.3).
/// `Off` until V3-09 makes it.
#[must_use]
pub fn depth_plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _quality: columbina_model::grade::ai::Quality,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}

/// The normals of the surfaces of the picture at the source frame that `ask` asks for, as
/// `relight` makes them: the plane of Relight (video spec §14.4). `Off` until V3-09 makes it.
#[must_use]
pub fn normals_plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _relight: &columbina_model::grade::ai::Relight,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
