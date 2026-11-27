//! Pictures of a photo for the models of inference, the wand and the colours of tools (spec §7.9c,
//! §12.6): the background of the current version, or the composite of zone L below a layer, at a
//! level of the picture's pyramid or of a rectangle at a scale, turned upright as the media shows
//! it, as display sRGB from 0 to 1 (linear Rec.2020 to the primaries of Rec.709, the transfer of
//! sRGB, clipped), with the affine that takes a pixel of it back to the picture's pixels; and the
//! colours of display sRGB taken to linear Rec.2020 and back.

use columbina_model::layers::Affine;
use columbina_pixels::{Plane, Rect};

use super::geometry::{self, Dihedral};
use super::stack::{self, StackParts};
use crate::rpc::Fault;

/// From linear Rec.2020 to linear Rec.709 (BT.2087), by rows.
const TO_709: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641, -0.072_850],
    [-0.124_550, 1.132_900, -0.008_349],
    [-0.018_151, -0.100_579, 1.118_730],
];

/// From linear Rec.709 to linear Rec.2020 (BT.2087), by rows.
const TO_2020: [[f32; 3]; 3] = [
    [0.627_404, 0.329_283, 0.043_313],
    [0.069_097, 0.919_540, 0.011_362],
    [0.016_391, 0.088_013, 0.895_595],
];

/// A picture for a model: display sRGB 0..1 (linear Rec.2020 → Rec.709 primaries → the sRGB
/// transfer, clipped), upright, and the affine from its pixels to picture pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Pictured {
    pub plane: Plane<[f32; 3]>,
    pub to_picture: Affine,
    pub upright: Dihedral,
}

/// `rgb` by the matrix `matrix`.
fn times(matrix: &[[f32; 3]; 3], rgb: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2])
}

/// A value of linear light encoded by the transfer of sRGB, held to 0..1 (0 of one that is not a
/// number).
fn encoded(value: f32) -> f32 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    let value = value.min(1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// A code of sRGB (held to 0..1) as linear light.
fn decoded(code: f32) -> f32 {
    if !code.is_finite() || code <= 0.0 {
        return 0.0;
    }
    let code = code.min(1.0);
    if code <= 0.040_45 {
        code / 12.92
    } else {
        ((code + 0.055) / 1.055).powf(2.4)
    }
}

/// A sample of linear Rec.2020 (premultiplied: as it lies over black) as display sRGB, 0 to 1.
#[must_use]
pub fn to_display(linear: [f32; 4]) -> [f32; 3] {
    times(&TO_709, [linear[0], linear[1], linear[2]]).map(encoded)
}

/// A colour of display sRGB (0 to 1) as linear Rec.2020.
#[must_use]
pub fn from_display(srgb: [f32; 3]) -> [f32; 3] {
    times(&TO_2020, srgb.map(decoded))
}

/// The affine `[a, b, c, d, e, f]` of `map`, which is affine: from where it takes the origin and
/// the two units.
fn affine_of(map: impl Fn((f64, f64)) -> (f64, f64)) -> Affine {
    let origin = map((0.0, 0.0));
    let across = map((1.0, 0.0));
    let down = map((0.0, 1.0));
    Affine([
        across.0 - origin.0,
        across.1 - origin.1,
        down.0 - origin.0,
        down.1 - origin.1,
        origin.0,
        origin.1,
    ])
}

/// `linear` (premultiplied linear Rec.2020, as stored) as display sRGB, turned upright by
/// `upright`.
#[must_use]
pub fn upright_display(linear: &Plane<[f32; 4]>, upright: Dihedral) -> Plane<[f32; 3]> {
    let (width, height) = upright.size((linear.width, linear.height));
    let size = (f64::from(width), f64::from(height));
    let back = upright.inverse();
    let mut plane = Plane::new(width, height, [0.0_f32; 3]);
    for y in 0..height {
        for x in 0..width {
            let stored = back.apply((f64::from(x) + 0.5, f64::from(y) + 0.5), size);
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a pixel of the plane, held to it"
            )]
            let sample = linear.clamped(stored.0.floor() as i64, stored.1.floor() as i64);
            *plane.at_mut(x, y) = to_display(sample);
        }
    }
    plane
}

/// The level of a picture of `picture` pixels whose longer side is nearest `long` and no larger.
fn level_for(picture: (u32, u32), long: u32) -> u32 {
    let long = long.max(1);
    (0..30)
        .find(|level| {
            let (width, height) = stack::level_size(picture, *level);
            width.max(height) <= long
        })
        .unwrap_or(30)
}

/// The background of the current version of `parts` (no layer, `until` none), or the composite
/// below layer `until`, upright, at the pyramid level whose long side is nearest `long` and no
/// larger: the level's own pixels ([`resampled`] makes it `long` exactly, where a model asks for
/// that).
///
/// # Errors
/// There is no such photo, its picture cannot be read, or a layer cannot be drawn.
pub fn display_plane(
    parts: &mut StackParts<'_>,
    until: Option<usize>,
    long: u32,
) -> Result<Pictured, Fault> {
    let shape = stack::shape_of(parts, u32::MAX)?;
    let level = level_for(shape.picture, long);
    let (width, height) = stack::level_size(shape.picture, level);
    let rect = Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(width),
        y1: i64::from(height),
    };
    // Below no layer: the background alone.
    let linear = stack::composite_until(parts, until.unwrap_or(0), rect, level)?;
    let upright = shape.upright;
    let plane = upright_display(&linear, upright);
    let size = (f64::from(plane.width), f64::from(plane.height));
    let factor = f64::from(level).exp2();
    let to_picture = affine_of(|point| {
        let stored = upright.inverse().apply(point, size);
        (stored.0 * factor, stored.1 * factor)
    });
    Ok(Pictured {
        plane,
        to_picture,
        upright,
    })
}

/// `pictured` made `long` pixels on its longer side, bilinearly, its affine with it.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sides of a picture, from 1"
)]
pub fn resampled(pictured: &Pictured, long: u32) -> Pictured {
    let (width, height) = (pictured.plane.width.max(1), pictured.plane.height.max(1));
    let ratio = f64::from(long.max(1)) / f64::from(width.max(height));
    let made = (
        (f64::from(width) * ratio).round().max(1.0) as u32,
        (f64::from(height) * ratio).round().max(1.0) as u32,
    );
    let (sx, sy) = (
        f64::from(width) / f64::from(made.0),
        f64::from(height) / f64::from(made.1),
    );
    let mut plane = Plane::new(made.0, made.1, [0.0_f32; 3]);
    for y in 0..made.1 {
        for x in 0..made.0 {
            let at = (
                (f64::from(x) + 0.5) * sx - 0.5,
                (f64::from(y) + 0.5) * sy - 0.5,
            );
            *plane.at_mut(x, y) = between(&pictured.plane, at);
        }
    }
    let scaled = Affine([sx, 0.0, 0.0, sy, 0.0, 0.0]);
    Pictured {
        plane,
        to_picture: scaled.then(&pictured.to_picture),
        upright: pictured.upright,
    }
}

/// `plane` at `at` of its own pixels (pixel `(i, j)` at `(i, j)`), by the four about it, its edge
/// repeated.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a pixel of a plane, held to it"
)]
fn between<const N: usize>(plane: &Plane<[f32; N]>, at: (f64, f64)) -> [f32; N] {
    let (x, y) = (
        if at.0.is_finite() { at.0 } else { 0.0 },
        if at.1.is_finite() { at.1 } else { 0.0 },
    );
    let (left, top) = (x.floor(), y.floor());
    let (tx, ty) = ((x - left) as f32, (y - top) as f32);
    let (left, top) = (left as i64, top as i64);
    let top_left = plane.clamped(left, top);
    let top_right = plane.clamped(left + 1, top);
    let bottom_left = plane.clamped(left, top + 1);
    let bottom_right = plane.clamped(left + 1, top + 1);
    std::array::from_fn(|channel| {
        let upper = top_left[channel] + (top_right[channel] - top_left[channel]) * tx;
        let lower = bottom_left[channel] + (bottom_right[channel] - bottom_left[channel]) * tx;
        upper + (lower - upper) * ty
    })
}

/// The same as [`display_plane`] of `rect` of the picture (its pixels), at `scale` of its pixels:
/// from the level of the pyramid with as many pixels as are drawn or up to twice as many, read
/// bilinearly.
///
/// # Errors
/// There is no such photo, its picture cannot be read, a layer cannot be drawn, or `scale` is not
/// more than 0 (`-32602`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixels of a picture and of a level, far below 2^52"
)]
pub fn display_rect(
    parts: &mut StackParts<'_>,
    until: Option<usize>,
    rect: Rect,
    scale: f64,
) -> Result<Pictured, Fault> {
    if !scale.is_finite() || scale <= 0.0 || rect.x1 <= rect.x0 || rect.y1 <= rect.y0 {
        return Err(Fault::params(format!(
            "a rectangle of a photo is drawn at a size more than 0, not {scale}, and is not empty"
        )));
    }
    let level = geometry::level(scale, false, 30);
    let factor = f64::from(level).exp2();
    let on_level = Rect {
        x0: (rect.x0 as f64 / factor).floor() as i64,
        y0: (rect.y0 as f64 / factor).floor() as i64,
        x1: (rect.x1 as f64 / factor).ceil() as i64,
        y1: (rect.y1 as f64 / factor).ceil() as i64,
    };
    // Below no layer: the background alone.
    let linear = stack::composite_until(parts, until.unwrap_or(0), on_level, level)?;
    let shape = stack::shape_of(parts, level)?;
    let made = (
        ((rect.x1 - rect.x0) as f64 * scale).ceil().max(1.0) as u32,
        ((rect.y1 - rect.y0) as f64 * scale).ceil().max(1.0) as u32,
    );
    let mut drawn = Plane::new(made.0, made.1, [0.0_f32; 4]);
    for y in 0..made.1 {
        for x in 0..made.0 {
            let point = (
                rect.x0 as f64 + (f64::from(x) + 0.5) / scale,
                rect.y0 as f64 + (f64::from(y) + 0.5) / scale,
            );
            let at = (
                point.0 / factor - 0.5 - on_level.x0 as f64,
                point.1 / factor - 0.5 - on_level.y0 as f64,
            );
            *drawn.at_mut(x, y) = between(&linear, at);
        }
    }
    let upright = shape.upright;
    let plane = upright_display(&drawn, upright);
    let size = (f64::from(plane.width), f64::from(plane.height));
    let origin = (rect.x0 as f64, rect.y0 as f64);
    let to_picture = affine_of(|point| {
        let on = upright.inverse().apply(point, size);
        (origin.0 + on.0 / scale, origin.1 + on.1 / scale)
    });
    Ok(Pictured {
        plane,
        to_picture,
        upright,
    })
}
