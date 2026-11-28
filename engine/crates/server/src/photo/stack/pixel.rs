//! The samples of a pixel layer over a place of zone L (spec §6.3): its tiles (an `rgba16f` set
//! of cell 1, premultiplied linear Rec.2020, of any size) placed on the picture by its transform,
//! layer pixels to picture pixels.
//!
//! A layer moved by whole pixels of the level drawn is read from the pyramids of its tiles
//! (`Store::mips`, through `columbina_pixels::read_rgba`) as they lie, each sample of the level
//! the mean of the layer pixels that it covers: so a layer of the picture's size meets the
//! background as the background's own levels do, and a translation moves it exactly. Any other
//! transform samples a level of its pyramid bilinearly at the point that the transform's inverse
//! maps each pixel's centre to: the level of the layer whose samples are as large as a pixel
//! drawn (the level drawn, or `min(level, 8)` for a layer of its own scale; a layer made larger
//! or smaller by its transform a level finer or coarser). Outside its tiles a layer is
//! transparent.

use columbina_model::layers::{Affine, Hash};
use columbina_pixels::{Format, Plane, Rect, TileSet};

use super::cache::size_of;
use super::compose::{by_rows, Place, Run};

/// The finest level of a tile's pyramid that a layer is read at (`Mips` holds 0 to 8).
const MOST_MIP: u32 = 8;

/// The samples of the pixel layer whose tiles are `pixels`, placed by `transform`, over `place`:
/// premultiplied, transparent outside it and where it cannot be read.
pub(super) fn samples(
    run: &mut Run<'_>,
    pixels: &Hash,
    transform: &Affine,
    place: Place,
) -> Plane<[f32; 4]> {
    let (width, height) = size_of(place.rect);
    let Some(set) = run.set(pixels, Format::Rgba16f) else {
        return Plane::new(width, height, [0.0; 4]);
    };
    if let Some((x, y)) = whole_offset(transform, place.level) {
        let rect = Rect {
            x0: place.rect.x0 - x,
            y0: place.rect.y0 - y,
            x1: place.rect.x1 - x,
            y1: place.rect.y1 - y,
        };
        return run.rgba(&set, rect, place.level);
    }
    let Some(inverse) = transform.inverse() else {
        return Plane::new(width, height, [0.0; 4]);
    };
    sampled(run, &set, transform, &inverse, place)
}

/// Of a transform that moves a layer by whole pixels of `level` and nothing else, how many
/// pixels of the level across and down.
#[allow(
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::cast_possible_truncation,
    reason = "a move by whole pixels is told exactly, by the names of the six coefficients"
)]
fn whole_offset(transform: &Affine, level: u32) -> Option<(i64, i64)> {
    let [a, b, c, d, e, f] = transform.0;
    if a != 1.0 || b != 0.0 || c != 0.0 || d != 1.0 {
        return None;
    }
    let step = f64::from(1_u32 << level.min(30));
    let (x, y) = (e / step, f / step);
    let whole = |value: f64| value.is_finite() && value.fract() == 0.0 && value.abs() < 1e12;
    (whole(x) && whole(y)).then_some((x as i64, y as i64))
}

/// The level of a layer's pyramid that `transform` is sampled at for `level` of the picture: the
/// one whose samples are about as large as a pixel of the level, at most [`MOST_MIP`].
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "a level of a pyramid, from 0 to 8"
)]
fn mip_of(transform: &Affine, level: u32) -> u32 {
    let [a, b, c, d, _, _] = transform.0;
    let area = (a * d - b * c).abs();
    let across = f64::from(level.min(30)).exp2() / area.sqrt();
    if !across.is_finite() || across <= 1.0 {
        return 0;
    }
    (across.log2() + 1e-9)
        .floor()
        .clamp(0.0, f64::from(MOST_MIP)) as u32
}

/// The samples of `set` placed by `transform` (of inverse `inverse`) over `place`, each the
/// bilinear mean of the four samples of the layer's level [`mip_of`] about the point that the
/// pixel's centre comes from.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "pixels of a level and samples of a layer, far below 2^52"
)]
fn sampled(
    run: &mut Run<'_>,
    set: &TileSet,
    transform: &Affine,
    inverse: &Affine,
    place: Place,
) -> Plane<[f32; 4]> {
    let (width, height) = size_of(place.rect);
    let mut out = Plane::new(width, height, [0.0_f32; 4]);
    let step = f64::from(1_u32 << place.level.min(30));
    let mip = mip_of(transform, place.level);
    let unit = f64::from(1_u32 << mip);
    let Rect { x0, y0, x1, y1 } = place.rect;
    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
    let mut low = (f64::INFINITY, f64::INFINITY);
    let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (x, y) in corners {
        let (lx, ly) = inverse.apply((x as f64 * step, y as f64 * step));
        low = (low.0.min(lx / unit), low.1.min(ly / unit));
        high = (high.0.max(lx / unit), high.1.max(ly / unit));
    }
    if !(low.0.is_finite() && low.1.is_finite() && high.0.is_finite() && high.1.is_finite()) {
        return out;
    }
    let extent = (
        i64::from(set.width.div_ceil(1 << mip)),
        i64::from(set.height.div_ceil(1 << mip)),
    );
    let held = |value: f64, most: i64| (value as i64).clamp(0, most);
    let read = Rect {
        x0: held(low.0.floor() - 2.0, extent.0),
        y0: held(low.1.floor() - 2.0, extent.1),
        x1: held(high.0.ceil() + 2.0, extent.0),
        y1: held(high.1.ceil() + 2.0, extent.1),
    };
    if read.x1 <= read.x0 || read.y1 <= read.y0 {
        return out;
    }
    let samples = run.rgba(set, read, mip);
    let across = width as usize;
    by_rows(&mut out.data, across, |row, line| {
        let y = (y0 as f64 + row as f64 + 0.5) * step;
        for (column, pixel) in line.iter_mut().enumerate() {
            let x = (x0 as f64 + column as f64 + 0.5) * step;
            let (lx, ly) = inverse.apply((x, y));
            *pixel = bilinear(
                &samples,
                lx / unit - 0.5 - read.x0 as f64,
                ly / unit - 0.5 - read.y0 as f64,
            );
        }
    });
    out
}

/// `samples` at `(x, y)` of its own samples (sample `(i, j)` at `(i, j)`), by the four about it;
/// transparent beyond them.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a sample of a plane, held to it"
)]
fn bilinear(samples: &Plane<[f32; 4]>, x: f64, y: f64) -> [f32; 4] {
    if !x.is_finite() || !y.is_finite() {
        return [0.0; 4];
    }
    let (left, top) = (x.floor(), y.floor());
    let (tx, ty) = ((x - left) as f32, (y - top) as f32);
    let (left, top) = (left as i64, top as i64);
    let at = |column: i64, row: i64| samples.get(column, row).unwrap_or([0.0; 4]);
    let (top_left, top_right) = (at(left, top), at(left + 1, top));
    let (bottom_left, bottom_right) = (at(left, top + 1), at(left + 1, top + 1));
    std::array::from_fn(|channel| {
        let upper = top_left[channel] + (top_right[channel] - top_left[channel]) * tx;
        let lower = bottom_left[channel] + (bottom_right[channel] - bottom_left[channel]) * tx;
        upper + (lower - upper) * ty
    })
}
