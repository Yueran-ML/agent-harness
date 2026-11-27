//! The warps of zone L (spec §6.2, §6.4 item 4, §10): a liquify layer's field (an `rg16f` set of
//! the corners of cells of `FIELD_CELL` picture pixels, read whole) or a reshape layer's
//! (`super::reshape::field`) is a backward map, the warped picture at `x` showing what is below
//! it at `u(x) = x + k(x)·D(x)`; `k`, the layer's opacity times its mask, lessens the warp where
//! it is low, with no double picture. What is below is read bicubically
//! (`columbina_warp::sample::backward`), beyond the place its edge repeated: the place is the part
//! drawn grown by the reach of the stack, which holds every displacement of the warp.

use columbina_pixels::Plane;
use columbina_warp::Field;

use super::compose::Place;
use super::masks::Shares;

/// `c`, the composite below a warp over `place`, warped by `field` scaled by `shares`.
#[must_use]
pub(super) fn warped(
    c: &Plane<[f32; 4]>,
    field: &Field,
    shares: &Shares,
    place: Place,
) -> Plane<[f32; 4]> {
    let scale = shares.scale(c.width, c.height);
    let rect = place.rect;
    columbina_warp::sample::backward(
        c,
        (rect.x0, rect.y0),
        field,
        scale.as_ref(),
        [rect.x0, rect.y0, rect.x1, rect.y1],
        place.level,
    )
}
