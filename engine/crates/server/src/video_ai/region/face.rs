//! Face Refinement (video spec §16.2): the job `face_track`, which follows the face chosen on a
//! node's picture, kept as a series of the derived cache, and the method `face.detect`. A stub of
//! V1-10 with the signatures of the spec (§7.9), which V4-03 writes whole (V2-11 adds its `plane`
//! first): the job is not built yet, it is put in the lane of the processor, it makes no series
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

/// Run the job `face_track`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run(_context: &mut VideoJobContext<'_>, _params: &Value) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job face_track is not built yet",
    ))
}

/// The lane of a job of this module: the processor.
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
    reason = "the signature of the spec, which V4-03 fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// Whether `method` is one of this module's: `face.detect`.
pub fn is_method(method: &str) -> bool {
    method == "face.detect"
}

/// `face.detect`: not built yet.
#[allow(
    clippy::unused_async,
    reason = "the signature of the spec, which V4-03 fills"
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

// The planes of Face Refinement (video spec §11.4), which V2-11 adds to this file of V1-10 (this
// base has no video wave, so the file holds only them here: at the merge they go after V1-10's
// functions) and V4-03 rewrites whole. Until then a node's Face Refinement has no plane, and does
// nothing.

/// The regions (`ask.kind` `FaceRegions`) or the details (`FaceDetail`) of the face that `face`
/// chose, at the source frame that `ask` asks for (video spec §16.2). `Off` until V4-03 makes
/// them.
#[must_use]
pub fn plane(
    _hooks: &crate::video_ai::Hooks,
    _ask: &crate::video_ai::planes::PlaneAsk<'_>,
    _face: &columbina_model::grade::ai::FaceRefinement,
) -> crate::video_ai::draw::Found<std::sync::Arc<columbina_compose::plane::Plane>> {
    crate::video_ai::draw::Found::Off
}
