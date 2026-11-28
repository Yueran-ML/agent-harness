//! The code of Face Refinement (pp. 3535–3542; video spec §16.2): skin isolated within the
//! regions of a face (planes of kinds [`super::PlaneKind::FaceRegions`] and
//! [`super::PlaneKind::FaceDetail`]), its texture smoothed by a neighbourhood, its colour, side
//! lighting and the items of each feature, and Show Overlay. V4-03 writes it; until then it
//! changes nothing and reads no plane.

use columbina_model::grade::ai::FaceRefinement;

use super::EffectCode;

/// Its functions, named `face_…`.
const LIBRARY: &str = include_str!("face.wgsl");

/// What Face Refinement with `settings` adds to its node at `frame`.
#[must_use]
pub fn code(_settings: &FaceRefinement, _frame: f64) -> EffectCode {
    EffectCode {
        library: LIBRARY,
        ..EffectCode::default()
    }
}
