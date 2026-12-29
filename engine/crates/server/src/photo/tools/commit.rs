//! The commit of a stroke (spec §7.6 step 3), which the tool session's sink runs on a blocking
//! task of the engine's runtime, never on the photo monitor's thread: the stroke's `finish` (its
//! final work: healing's Poisson, a patch, liquify's last dabs; the sets it names persisted, so
//! that every file an op names is on the disk before the op is applied), then, under the lock of
//! the engine's state, its check against the project as it is there (the version and the target
//! layer as the stroke read them, else `stale`, and nothing applied), and its ops applied as one
//! transaction of the desktop: one step to undo. What it staged is let go of, whatever came of
//! it.

use serde_json::Value;

use super::{Commit, ToolRefusal};
use crate::photo::jobs::EngineParts;
use crate::rpc::Fault;
use crate::session::Kind;

/// The reasons of a transaction's refusal that a refused commit names as they are; any other is
/// told as `apply`.
const KNOWN: [&str; 9] = [
    "layer_hidden",
    "layer_kind",
    "too_large",
    "missing_pixels",
    "pixels_format",
    "pixels_size",
    "stale",
    "layer_locked",
    "layer_media",
];

/// Run `commit` (on a blocking thread): see the module. The revision that its transaction made,
/// or, where it had nothing to apply, the project's revision as it was.
///
/// # Errors
/// Its `finish` refused; the project is no longer as the stroke read it (`stale`); or the
/// transaction was refused (its reason, or `apply`).
pub fn run(parts: &EngineParts, commit: Commit) -> Result<u64, ToolRefusal> {
    let Commit {
        finish,
        check,
        staged,
    } = commit;
    let landed = finish(parts).and_then(|ops| {
        let mut state = parts.state.blocking_lock();
        let project = state.snapshot();
        if !check(project.as_ref()) {
            return Err(ToolRefusal::stale());
        }
        if ops.is_empty() {
            return Ok(state.revision());
        }
        state
            .apply_for(Kind::Desktop, ops)
            .map_err(|fault| refusal_of(&fault))
    });
    parts.pixels.unstage(&staged);
    landed
}

/// A commit refused for what refused its transaction.
#[must_use]
pub fn refusal_of(fault: &Fault) -> ToolRefusal {
    let named = fault
        .data
        .as_ref()
        .and_then(|data| {
            if data.get("reason").and_then(Value::as_str) == Some("out_of_range") {
                data.get("what")
            } else {
                data.get("reason")
            }
        })
        .and_then(Value::as_str);
    let reason = named
        .and_then(|named| KNOWN.into_iter().find(|known| *known == named))
        .unwrap_or("apply");
    ToolRefusal::new(reason, fault.message.clone())
}
