//! The `spot_heal` tool, which fills what it is painted over from what is about it (spec §9.3).
//!
//! Written by W3-03; until then binding it is refused (`not_yet`).

use super::{Tool, ToolContext, ToolRefusal, ToolSpec};

/// The `spot_heal` tool of `spec`.
///
/// # Errors
/// It is not written yet (`not_yet`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Err(ToolRefusal::not_yet(&spec.kind))
}
