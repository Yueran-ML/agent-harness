//! The `heal` tool, which paints what is sampled from a source into the Retouch layer, blended into
//! its place (spec §9.2).
//!
//! Written by W3-03; until then binding it is refused (`not_yet`).

use super::{Tool, ToolContext, ToolRefusal, ToolSpec};

/// The `heal` tool of `spec`.
///
/// # Errors
/// It is not written yet (`not_yet`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Err(ToolRefusal::not_yet(&spec.kind))
}
