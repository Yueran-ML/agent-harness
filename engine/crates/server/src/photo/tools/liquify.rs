//! The `liquify` tool, which pushes, twirls, puckers, bloats, smooths and reconstructs the field of
//! a liquify layer (spec §10).
//!
//! Written by W3-04; until then binding it is refused (`not_yet`).

use super::{Tool, ToolContext, ToolRefusal, ToolSpec};

/// The `liquify` tool of `spec`.
///
/// # Errors
/// It is not written yet (`not_yet`).
pub fn make(spec: &ToolSpec, _context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    Err(ToolRefusal::not_yet(&spec.kind))
}
