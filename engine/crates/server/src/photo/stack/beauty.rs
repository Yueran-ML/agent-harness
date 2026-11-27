//! The beauty layer (photo plan BE3; spec §13.5): smoothing of the skin, brighter skin, bright
//! eyes, white teeth and the blemishes healed, done to the composite below it.
//!
//! A stub with the signature of §6.4, which W3-09 writes whole: it leaves the composite as it is
//! and says so. The stack calls it only for a layer whose analysis is of the picture drawn.

use columbina_pixels::{Plane, Rect};

use super::StackParts;
use crate::rpc::Fault;

/// Do beauty layer `layer` to `c`, the composite below it over `rect` (picture pixels at `level`);
/// whether it changed anything. The stub: `Ok(false)`, `c` untouched.
///
/// # Errors
/// None in the stub.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the spec, which the beauty layer's work package fills"
)]
pub fn apply(
    _parts: &mut StackParts<'_>,
    _layer: &columbina_model::beauty::Beauty,
    _c: &mut Plane<[f32; 4]>,
    _rect: Rect,
    _level: u32,
) -> Result<bool, Fault> {
    Ok(false)
}
