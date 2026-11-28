//! The code of a corrector's Magic Mask (pp. 3201–3228; video spec §14.1): its matte sampled at
//! the pixel (a plane of kind [`super::PlaneKind::Mask`]) as `magic_key`, inverted where asked.
//! V3-07 writes it; until then it reads no plane, and a node with a Magic Mask keys nothing.

use columbina_model::grade::ai::MagicMask;

use super::EffectCode;

/// Its functions, named `mask_…`.
const LIBRARY: &str = include_str!("mask.wgsl");

/// What the Magic Mask `settings` of a node adds to it at `frame`.
#[must_use]
pub fn code(_settings: &MagicMask, _frame: f64) -> EffectCode {
    EffectCode {
        library: LIBRARY,
        ..EffectCode::default()
    }
}
