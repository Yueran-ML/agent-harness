//! The job `blemishes` (photo spec §11, §13.5.6): the blemishes of the faces found, into the beauty
//! layer. A stub of W2-01 with the signature of the spec, which W3-09 writes whole.

use serde_json::Value;

use super::{JobContext, JobFailure, JobOutcome};

/// Run the job on photo `photo`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run(
    _context: &mut JobContext<'_>,
    _photo: &str,
    _params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::not_yet("blemishes"))
}
