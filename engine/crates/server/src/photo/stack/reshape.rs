//! The reshape layer (photo plan BE2; spec §13.4): the field of the eyes, the face, the chin and
//! the body over the whole picture, made from the analysis of the picture and cached by it and the
//! settings. The legs are not here: they stretch the composite of zone L after its last layer (the
//! legs map of `super::LegsMap`, §6.7).
//!
//! A stub with the signature of §6.4, which W3-09 writes whole: it gives no field, so that a
//! reshape layer warps nothing until then.

use std::sync::Arc;

use super::StackParts;
use crate::rpc::Fault;

/// The field of a reshape layer, and what its checks found (§13.4.4, §13.4.5).
#[derive(Clone, Debug)]
#[allow(
    dead_code,
    reason = "made and read by the reshape layer's work package, which writes this file whole"
)]
pub struct ReshapeField {
    /// The backward map over the whole picture, the corners of cells of `FIELD_CELL` pixels.
    pub field: columbina_warp::Field,
    /// The lines that the warp of the body bends.
    pub bent: u32,
    /// The faces of other people inside the band of the legs.
    pub legs_faces: u32,
}

/// The field of reshape layer `layer` over the whole picture (cell 4, corner samples), and what
/// its checks found (§13.4.4, §13.4.5); none where it has no analysis of this picture or moves
/// nothing. The stub: `Ok(None)`.
///
/// # Errors
/// None in the stub.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the spec, which the reshape layer's work package fills"
)]
pub fn field(
    _parts: &StackParts<'_>,
    _layer: &columbina_model::beauty::Reshape,
) -> Result<Option<Arc<ReshapeField>>, Fault> {
    Ok(None)
}
