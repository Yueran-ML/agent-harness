//! The jobs `subject`, `people`, `object` and `sky` (photo spec §11, §12.6): the selections that
//! models make. A stub of W2-01 with the signature of the spec, which W3-06 writes whole.

use serde_json::Value;

use super::{JobContext, JobFailure, JobOutcome};

/// Run the job on photo `photo`: not built yet.
///
/// # Errors
/// Always, with the reason `not_yet`.
pub fn run(
    _context: &mut JobContext<'_>,
    _photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    Err(JobFailure::not_yet(
        params
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("subject"),
    ))
}
