//! The share of a layer at each pixel of zone L (spec §6.2, §6.3): `k(x) = opacity · m(x)`, `m`
//! the layer's mask (0 to 1), or 1 where it has none or its mask is not enabled.
//!
//! A mask is an `r8` set of cell 1 of the picture's size, in picture space: at a level of the
//! pyramid it is read from its own pyramid (`Store::mips`, through `columbina_pixels::read_r8`),
//! whose means count only what lies inside the set as the background's levels count only what
//! lies inside the picture, so that a mask meets the background at its right and bottom edges as
//! it does inside. Outside the set a mask is its fill; one that cannot be read is no mask.

use columbina_model::layers::Layer;
use columbina_pixels::{Format, Plane};

use super::compose::{Place, Run};

/// The share of a layer at each pixel of a place.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shares {
    /// The same at every pixel: the layer's opacity, of a layer without a mask.
    Even(f32),
    /// Each pixel's, row after row.
    Each(Plane<f32>),
}

impl Shares {
    /// The share of the pixel at `at`, row after row.
    #[must_use]
    pub(super) fn at(&self, at: usize) -> f32 {
        match self {
            Shares::Even(share) => *share,
            Shares::Each(plane) => plane.data.get(at).copied().unwrap_or(0.0),
        }
    }

    /// Whether the layer shows nowhere: an opacity of 0.
    #[must_use]
    pub(super) fn is_nothing(&self) -> bool {
        matches!(self, Shares::Even(share) if *share <= 0.0)
    }

    /// The scale of a warp's displacement at each pixel of a place of `width` × `height`
    /// (`columbina_warp::sample::backward`): none where it is 1 everywhere.
    #[must_use]
    pub(super) fn scale(&self, width: u32, height: u32) -> Option<Plane<f32>> {
        match self {
            Shares::Even(share) if *share >= 1.0 => None,
            Shares::Even(share) => Some(Plane::new(width, height, *share)),
            Shares::Each(plane) => Some(plane.clone()),
        }
    }
}

/// The opacity of `layer`, held to 0..1.
#[allow(clippy::cast_possible_truncation, reason = "an opacity from 0 to 1")]
fn opacity_of(layer: &Layer) -> f32 {
    if layer.opacity.is_finite() {
        layer.opacity.clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}

/// The share of `layer` at each pixel of `place`.
pub(super) fn shares(run: &mut Run<'_>, layer: &Layer, place: Place) -> Shares {
    let opacity = opacity_of(layer);
    let Some(mask) = layer.mask.as_ref().filter(|mask| mask.enabled) else {
        return Shares::Even(opacity);
    };
    if opacity <= 0.0 {
        return Shares::Even(0.0);
    }
    let Some(set) = run.set(&mask.pixels, Format::R8) else {
        return Shares::Even(opacity);
    };
    let Some(read) = run.r8(&set, place.rect, place.level) else {
        return Shares::Even(opacity);
    };
    Shares::Each(Plane {
        width: read.width,
        height: read.height,
        data: read
            .data
            .iter()
            .map(|value| opacity * f32::from(*value) / 255.0)
            .collect(),
    })
}
