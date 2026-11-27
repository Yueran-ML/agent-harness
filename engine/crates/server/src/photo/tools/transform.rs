//! The `transform` tool, which scales, turns and moves a pixel layer by its handles (spec §7.7).
//!
//! Written by W3-01; until then binding it is refused (`not_yet`).

use super::{Tool, ToolContext, ToolRefusal, ToolSpec};

/// The `transform` tool of `spec`.
///
/// # Errors
/// It is not written yet (`not_yet`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Err(ToolRefusal::not_yet(&spec.kind))
}
