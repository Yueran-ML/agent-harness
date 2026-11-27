//! The job `analyze` (photo spec §11, §13.2): the analysis of the faces and the people of the
//! current version. A stub of W2-01 with the signature of the spec, which W3-08 writes whole.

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
    Err(JobFailure::not_yet("analyze"))
}
