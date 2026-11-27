//! The masks that the shapes of `photo.select` make over the picture, and what is done with masks
//! (spec §8.1, §8.2): rectangles, ellipses and polygons given in output pixels and drawn on the
//! picture, feathering, the combination with the selection, the inverse and the modifications of
//! a selection, and the mask or the alpha of a layer.
//!
//! A shape is taken to the picture point by point: each corner of a rectangle or a polygon, and
//! the points that an ellipse is drawn through, are put where the output shows them on the
//! picture ([`super::Placement::picture_of_output`]), so that a rectangle of a straightened photo
//! is the polygon of the picture under it. Where the legs of a reshape layer stretch the picture,
//! which bends straight lines of the output, the edges are first cut into points a few pixels
//! apart. Then the polygon is drawn at the picture's size with 4 × 4 samples a pixel
//! (`columbina_pixels::raster`).

use std::f64::consts::{PI, TAU};

use columbina_model::layers::{Affine, Hash, LayerContent};
use columbina_model::Look;
use columbina_pixels::raster::{self, Combine};
use columbina_pixels::{read_rgba, Plane, Store};

use super::{
    bilinear_rgba, blocks, byte, count_of, digest_of, float_of, layer_of, pixels_fault, read_mask,
    rect_through, refused, Modify, Options, Placement,
};
use crate::rpc::Fault;

/// How far apart, in output pixels, the points of an edge are put where the legs bend it.
const DENSE_STEP: f64 = 2.0;

/// The most points that the edges of a shape are cut into where the legs bend them: past it, the
/// points are put further apart.
const MOST_DENSE: usize = 1_000_000;

/// The fewest and the most points that an ellipse is drawn through.
const ELLIPSE_POINTS: (usize, usize) = (64, 4096);

/// The least value of a pixel that is selected where a mask is made hard.
pub(super) const HALF: u8 = 128;

/// The side of the blocks of the picture that the alpha of a layer is taken over at once, and
/// the least, where the layer is drawn much smaller than its pixels.
const BLOCK: u32 = 512;
const LEAST_BLOCK: u32 = 16;

/// The mask over the picture of the rectangle `[x, y, width, height]` of the output.
pub(super) fn rect(
    placement: &Placement,
    [x, y, width, height]: [f64; 4],
    antialias: bool,
) -> Plane<u8> {
    let corners = [
        [x, y],
        [x + width, y],
        [x + width, y + height],
        [x, y + height],
    ];
    polygon(placement, &corners, antialias)
}

/// The mask over the picture of the ellipse within the rectangle `[x, y, width, height]` of the
/// output: the polygon of as many points as half its length in pixels, 64 to 4096.
pub(super) fn ellipse(
    placement: &Placement,
    [x, y, width, height]: [f64; 4],
    antialias: bool,
) -> Plane<u8> {
    let (radius_x, radius_y) = ((width / 2.0).abs(), (height / 2.0).abs());
    let centre = (x + width / 2.0, y + height / 2.0);
    let around = PI * (radius_x + radius_y);
    let count = count_of(around / 2.0).clamp(ELLIPSE_POINTS.0, ELLIPSE_POINTS.1);
    let points: Vec<[f64; 2]> = (0..count)
        .map(|at| {
            let angle = TAU * float_of(at) / float_of(count);
            [
                centre.0 + radius_x * angle.cos(),
                centre.1 + radius_y * angle.sin(),
            ]
        })
        .collect();
    polygon(placement, &points, antialias)
}

/// The mask over the picture of the polygon `points` of the output (even-odd), its edges
/// anti-aliased, or made hard at [`HALF`].
pub(super) fn polygon(placement: &Placement, points: &[[f64; 2]], antialias: bool) -> Plane<u8> {
    let (width, height) = placement.picture;
    let mask = raster::polygon(width, height, &on_picture(placement, points));
    if antialias {
        mask
    } else {
        hardened(mask)
    }
}

/// The points of the picture that the polygon `points` of the output is drawn through: each
/// point taken to the picture, the edges first cut into points [`DENSE_STEP`] apart where the
/// legs bend them.
pub(super) fn on_picture(placement: &Placement, points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    if placement.legs.is_some() {
        densified(points)
            .into_iter()
            .map(|point| placement.picture_of_output(point))
            .collect()
    } else {
        points
            .iter()
            .map(|point| placement.picture_of_output(*point))
            .collect()
    }
}

/// The edges of the closed polygon `points`, each cut into points no more than [`DENSE_STEP`]
/// apart (further where there would be more than [`MOST_DENSE`]).
fn densified(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let length: f64 = edges(points).map(|(from, to)| distance(from, to)).sum();
    let step = (length / float_of(MOST_DENSE)).max(DENSE_STEP);
    let mut dense = Vec::new();
    for (from, to) in edges(points) {
        let parts = count_of(distance(from, to) / step).max(1);
        dense.extend((0..parts).map(|at| {
            let share = float_of(at) / float_of(parts);
            [
                from[0] + (to[0] - from[0]) * share,
                from[1] + (to[1] - from[1]) * share,
            ]
        }));
    }
    dense
}

/// Each edge of the closed polygon `points`, from a point to the next, the last back to the
/// first.
fn edges(points: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

fn distance(from: [f64; 2], to: [f64; 2]) -> f64 {
    (to[0] - from[0]).hypot(to[1] - from[1])
}

/// `mask` made hard: 255 where it is at least [`HALF`], else 0.
pub(super) fn hardened(mut mask: Plane<u8>) -> Plane<u8> {
    for value in &mut mask.data {
        *value = if *value >= HALF { 255 } else { 0 };
    }
    mask
}

/// `mask` feathered by `radius` pixels (a Gaussian of σ = radius / 2), as it is for none.
pub(super) fn feathered(mask: Plane<u8>, radius: f64) -> Plane<u8> {
    if radius > 0.0 {
        raster::feather(&mask, radius)
    } else {
        mask
    }
}

/// `mask`, where it selects something; none where it is all 0.
pub(super) fn selecting(mask: Plane<u8>) -> Option<Plane<u8>> {
    let any = mask.data.iter().any(|value| *value != 0);
    any.then_some(mask)
}

/// `new`, feathered by `options.feather`, laid on the selection `old` (none: no selection) by
/// `options.mode` (spec §8.2): in its place, the more of the two, the selection less it
/// (`old · (1 − new)`), the less of the two; none where nothing is selected then.
///
/// # Panics
/// `old` is not of the size of `new`.
pub(super) fn combine_planes(
    old: Option<&Plane<u8>>,
    new: Plane<u8>,
    options: &Options,
) -> Option<Plane<u8>> {
    let new = feathered(new, options.feather);
    let result = match (options.mode, old) {
        (Combine::Replace, _) | (Combine::Add, None) => new,
        (Combine::Subtract | Combine::Intersect, None) => return None,
        (how, Some(old)) => raster::combine(old, &new, how),
    };
    selecting(result)
}

/// The inverse of the selection `old` over a picture of `picture` pixels: of none, the whole
/// picture.
pub(super) fn inverted(old: Option<&Plane<u8>>, picture: (u32, u32)) -> Plane<u8> {
    old.map_or_else(|| Plane::new(picture.0, picture.1, 255), raster::invert)
}

/// The selection `old` modified by `px` pixels (spec §8.2): grown or shrunk by an exact distance
/// with an edge of a pixel, feathered by a Gaussian of σ = px / 2, or smoothed (that Gaussian,
/// then cut again at 128 with an edge of a pixel).
pub(super) fn modified(old: &Plane<u8>, by: Modify, px: f64) -> Plane<u8> {
    match by {
        Modify::Expand => raster::grow(old, px),
        Modify::Contract => raster::grow(old, -px),
        Modify::Feather => raster::feather(old, px),
        Modify::Smooth => rethresholded(&raster::feather(old, px)),
    }
}

/// `blurred` cut again at 128, with an edge of a pixel: each pixel is as much in as it lies
/// inside the edge where the blurred mask crosses 128, half a pixel either way, its distance from
/// there told by how steeply the blurred mask falls about it.
fn rethresholded(blurred: &Plane<u8>) -> Plane<u8> {
    let (width, height) = (blurred.width, blurred.height);
    let mut out = Plane::new(width, height, 0_u8);
    if width == 0 || height == 0 {
        return out;
    }
    let value = |x: i64, y: i64| f64::from(blurred.clamped(x, y));
    for y in 0..height {
        for x in 0..width {
            let (column, row) = (i64::from(x), i64::from(y));
            let here = value(column, row);
            let slope_x = (value(column + 1, row) - value(column - 1, row)) / 2.0;
            let slope_y = (value(column, row + 1) - value(column, row - 1)) / 2.0;
            let slope = slope_x.hypot(slope_y);
            let level = if slope > 1e-9 {
                0.5 + (here - 127.5) / slope
            } else if here >= 127.5 {
                1.0
            } else {
                0.0
            };
            *out.at_mut(x, y) = byte(255.0 * level.clamp(0.0, 1.0));
        }
    }
    out
}

/// The mask of layer `id` of `look` (`alpha` false), or the alpha of that pixel layer taken to
/// the picture through its transform (`alpha`), over a picture of `picture` pixels.
///
/// # Errors
/// There is no such layer (`missing`); it has no mask (`mask`), or is no pixel layer (`layer`);
/// its transform has no inverse (`layer_transform`); or its set is not in the store or not of its
/// kind (`missing_pixels`, `pixels_format`).
pub(super) fn of_layer(
    store: &Store,
    look: &Look,
    id: &str,
    alpha: bool,
    picture: (u32, u32),
) -> Result<Plane<u8>, Fault> {
    let layer = layer_of(look, id)?;
    if !alpha {
        let mask = layer
            .mask
            .as_ref()
            .ok_or_else(|| refused("mask", format!("layer {id} has no mask")))?;
        return read_mask(store, &mask.pixels, picture);
    }
    let LayerContent::Pixel {
        pixels, transform, ..
    } = &layer.content
    else {
        return Err(refused(
            "layer",
            format!("layer {id} is no pixel layer: only a pixel layer has an alpha to select"),
        ));
    };
    alpha_on_picture(store, pixels, transform, picture)
}

/// The alpha of the pixel layer of the set `pixels`, placed by `transform`, on each pixel of a
/// picture of `picture` pixels: read bilinearly where the pixel's centre lies on the layer.
fn alpha_on_picture(
    store: &Store,
    pixels: &Hash,
    transform: &Affine,
    picture: (u32, u32),
) -> Result<Plane<u8>, Fault> {
    let set = store
        .set(&digest_of(pixels)?)
        .map_err(|error| pixels_fault(&error))?;
    let back = transform.inverse().ok_or_else(|| {
        refused(
            "layer_transform",
            "the transform of the layer squashes it to nothing",
        )
    })?;
    let mut alpha = Plane::new(picture.0, picture.1, 0_u8);
    for block in blocks(picture, block_side(&back)) {
        let Some(rect) = rect_through(&back, block, (set.width, set.height)) else {
            continue;
        };
        let samples = read_rgba(store, &set, rect, 0).map_err(|error| pixels_fault(&error))?;
        for y in block.y0..block.y1 {
            for x in block.x0..block.x1 {
                let (u, v) = back.apply((f64::from(x) + 0.5, f64::from(y) + 0.5));
                let sample = bilinear_rgba(&samples, (rect.x0, rect.y0), u - 0.5, v - 0.5);
                *alpha.at_mut(x, y) = byte(255.0 * f64::from(sample[3]));
            }
        }
    }
    Ok(alpha)
}

/// The side of the blocks of the picture that a layer drawn by the inverse `back` is read over at
/// once: smaller where a pixel of the picture covers many of the layer's, so that what is read
/// for a block stays about as large as the block.
fn block_side(back: &Affine) -> u32 {
    let linear = back.0;
    let reach = (linear[0].abs() + linear[2].abs())
        .max(linear[1].abs() + linear[3].abs())
        .max(1.0);
    let side = count_of(f64::from(BLOCK) / reach);
    u32::try_from(side)
        .unwrap_or(BLOCK)
        .clamp(LEAST_BLOCK, BLOCK)
}
