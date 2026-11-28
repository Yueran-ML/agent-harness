//! The AI Audio Assistant and the AI Music Editor (video spec §15.6, §15.7): the jobs
//! `audio_assistant`, which mixes a timeline to a standard of loudness, and `music_edit`, which
//! finds where to cut a piece of music to a length. A stub of V1-10 with the signatures of the spec
//! (§7.9), which V3-12b writes whole: the jobs are not built yet, they are put in the lane of the
//! processor, and they make no series.

use columbina_model::{Id, Project};
use serde_json::Value;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, VideoJobContext};
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// Run the job `audio_assistant`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_audio_assistant(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job audio_assistant is not built yet",
    ))
}

/// Run the job `music_edit`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run_music_edit(
    _context: &mut VideoJobContext<'_>,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::new(
        "not_yet",
        "the job music_edit is not built yet",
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
    reason = "the signature of the spec, which V3-12b fills"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}
