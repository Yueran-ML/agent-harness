//! The code of Relight (pp. 3542–3549; video spec §14.4): Lambert and Blinn-Phong of a light
//! that is directional, a point or a spot, over the normals of a plane of kind
//! [`super::PlaneKind::Normals`] (and the distance of a [`super::PlaneKind::Depth`]), the light as
//! the node's key, and Output Surface Map. V3-09 writes it; until then it changes nothing and
//! reads no plane.

use columbina_model::grade::ai::Relight;

use super::EffectCode;

/// Its functions, named `relight_…`.
const LIBRARY: &str = include_str!("relight.wgsl");

/// What Relight with `settings` adds to its node at `frame`.
#[must_use]
pub fn code(_settings: &Relight, _frame: f64) -> EffectCode {
    EffectCode {
        library: LIBRARY,
        ..EffectCode::default()
    }
}
