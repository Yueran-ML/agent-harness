//! The analysis of the faces and the people of a photo (photo spec §13.2, BE1): `photo.analysis`,
//! what every revision asks of the jobs for the beauty and reshape layers that need an analysis
//! ([`after`]), and the analysis that the jobs of beauty and skin start from ([`ensure`]). A stub
//! of W2-01 with the signatures of the spec, which W3-08 writes whole: `photo.analysis` is no
//! method yet, nothing is asked at a revision, and nothing is analysed.

use std::sync::Arc;

use columbina_model::layers::Hash;
use columbina_model::photo_analysis::Analysis;
use columbina_model::{Op, Project};
use serde_json::json;
use serde_json::value::RawValue;

use super::jobs::{JobContext, JobFailure};
use super::Hooks;
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};

/// Whether `method` is one of this module's: none yet (`photo.analysis` once it is built).
pub fn is_method(_method: &str) -> bool {
    false
}

/// `photo.analysis` (photo spec §13.2.6): not built yet.
#[allow(
    clippy::unused_async,
    reason = "the signature of the spec, which W3-08 fills"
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

/// What a revision of `project`, which `done` made, asks of the jobs (photo spec §13.2.5): the
/// analyses of the beauty and reshape layers of the photos that it names, whose analysis is none
/// or of another picture. It never waits and never takes the state. Nothing yet.
pub fn after(_hooks: &Hooks, _project: &Arc<Project>, _done: &[Op]) {}

/// The analysis of the current version of `photo` (photo spec §13.2.7): the one kept of its key,
/// else analysed now. Not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
#[allow(
    dead_code,
    reason = "called by the jobs of beauty and skin, which wave 3 writes"
)]
pub fn ensure(
    _context: &mut JobContext<'_>,
    _photo: &str,
) -> Result<(Hash, Arc<Analysis>), JobFailure> {
    Err(JobFailure::not_yet("analyze"))
}

/// The outlines of the faces of `analysis` (`mesh::OVAL`), in pixels of the picture: what the
/// tool `faces` draws (photo spec §13.2.7). None yet.
#[allow(dead_code, reason = "called by the tool faces, which W3-09 writes")]
#[must_use]
pub fn outlines(_analysis: &Analysis) -> Vec<Vec<[f64; 2]>> {
    Vec::new()
}
