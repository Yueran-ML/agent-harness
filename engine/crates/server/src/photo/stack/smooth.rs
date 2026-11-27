//! A smoothing layer (photo plan P16; spec §6.4 item 3): frequency separation of what is below it
//! in `OKLab`, by `columbina_retouch::smooth::frequency_separation`, `L' = B2 + (1 − s)·Mb + kH·H`
//! of the bands `B1 = G(σ1) * L`, `B2 = G(σ2) * L`, `H = L − B1`, `Mb = B1 − B2`, and `a`, `b` taken
//! halfway towards their low pass by the strength; `σ2` the layer's radius in pixels of the level
//! drawn, `σ1` a fifth of it and a pixel at least. The layer's mask and opacity are done after, as
//! for any layer (`super::compose`), so that the separation is the same for every mask.

use columbina_model::layers::Smooth;
use columbina_pixels::Plane;

/// The level pixels that the bands of `smooth` read about each pixel at `level`: four standard
/// deviations of its low pass, and two more for the points of its filters.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a count of pixels, held to 65536"
)]
pub(super) fn reach(smooth: &Smooth, level: u32) -> u32 {
    let sigma = sigma_of(smooth, level);
    (4.0 * f64::from(sigma)).ceil().clamp(0.0, 65536.0) as u32 + 2
}

/// The standard deviation of the low pass of `smooth` at `level`, in its pixels.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a radius of pixels, at most 500"
)]
fn sigma_of(smooth: &Smooth, level: u32) -> f32 {
    let radius = if smooth.radius.is_finite() {
        smooth.radius.max(0.0)
    } else {
        0.0
    };
    (radius / f64::from(level.min(30)).exp2()) as f32
}

/// What smoothing layer `smooth` makes of `c` (premultiplied linear Rec.2020) at `level`, its
/// alpha kept.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "a strength and a texture from 0 to 1"
)]
pub(super) fn smoothed(c: &Plane<[f32; 4]>, smooth: &Smooth, level: u32) -> Plane<[f32; 4]> {
    let everywhere = Plane::new(c.width, c.height, 1.0_f32);
    let share = |value: f64| {
        if value.is_finite() {
            value.clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    };
    columbina_retouch::smooth::frequency_separation(
        c,
        &everywhere,
        share(smooth.strength),
        share(smooth.texture),
        sigma_of(smooth, level),
    )
}
