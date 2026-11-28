//! The code of Object Removal (pp. 3567–3569; video spec §16.1): the patch of a plane of kind
//! [`super::PlaneKind::Fill`] laid where the hole is (as it is, or matched to its surroundings'
//! colour), and grey where nothing could be found, and Show Mask. V4-01 writes it; until then
//! it changes nothing and reads no plane.

use columbina_model::grade::ai::ObjectRemoval;

use super::EffectCode;

/// Its functions, named `removal_…`.
const LIBRARY: &str = include_str!("removal.wgsl");

/// What Object Removal with `settings` adds to its node at `frame`.
#[must_use]
pub fn code(_settings: &ObjectRemoval, _frame: f64) -> EffectCode {
    EffectCode {
        library: LIBRARY,
        ..EffectCode::default()
    }
}
