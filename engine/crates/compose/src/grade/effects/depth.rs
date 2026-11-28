//! The code of Depth Map (pp. 3531–3534; video spec §14.3): the levels of its map (`far`,
//! `near`, `gamma`), Isolate Specific Depth, Invert, the map as the node's key, and Depth Map
//! Preview, of a plane of kind [`super::PlaneKind::Depth`]. V3-09 writes it; until then it
//! changes nothing and reads no plane.

use columbina_model::grade::ai::DepthMap;

use super::EffectCode;

/// Its functions, named `depth_…`.
const LIBRARY: &str = include_str!("depth.wgsl");

/// What Depth Map with `settings` adds to its node at `frame`.
#[must_use]
pub fn code(_settings: &DepthMap, _frame: f64) -> EffectCode {
    EffectCode {
        library: LIBRARY,
        ..EffectCode::default()
    }
}
