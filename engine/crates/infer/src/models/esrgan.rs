//! Real-ESRGAN (`realesrgan_x2plus` for ×2, `realesrgan_x4plus` for ×4, §12.6.9): a picture made
//! twice or four times as large, by tiles, the result handed on a row of tiles at a time so that
//! the whole of it is never in memory.
//!
//! The models take `[1, 3, h, w]` of RGB 0..1 and give `[1, 3, s·h, s·w]` of 0..1 (clamped
//! here). As the official `RealESRGANer` does: for ×2 the whole picture is first padded by
//! reflection on its right and bottom to even sides (x2plus begins with a pixel unshuffle by
//! 2), and the result cut back to twice the picture's size; the picture is run in tiles of
//! [`TILE`], each read with [`PAD`] pixels more on each side (as far as the padded picture
//! goes), its own part of the result cut out of what the model gives and joined to its
//! neighbours'. The padding is read through the mirror where a tile reaches it, so that the
//! padded picture is never made whole.

use columbina_pixels::Plane;

use super::{at, broken, floats, nchw, Run};
use crate::error::InferError;

/// The side of a tile, in pixels of the picture.
pub const TILE: u32 = 256;

/// The pixels read beyond a tile on each side.
pub const PAD: u32 = 10;

/// What is handed each row of tiles of the result: the result's first row in it and its rows,
/// the result's whole width.
pub type Rows<'a> = &'a mut dyn FnMut(u32, &Plane<[f32; 3]>) -> Result<(), InferError>;

/// One tile of the picture that a model is run on (x0, y0, x1, y1 in its pixels, the ends
/// left out): the part of the picture whose result it gives, and the part read for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub inner: [u32; 4],
    pub read: [u32; 4],
}

/// The tiles of a picture of `width` × `height`, row by row: each [`TILE`] square but at the
/// right and the bottom, each read [`PAD`] pixels beyond itself on each side as far as the
/// picture goes.
#[must_use]
pub fn tiles(width: u32, height: u32) -> Vec<Vec<Tile>> {
    let (columns, rows) = (width.div_ceil(TILE), height.div_ceil(TILE));
    (0..rows)
        .map(|row| {
            (0..columns)
                .map(|column| {
                    let inner = [
                        column * TILE,
                        row * TILE,
                        ((column + 1) * TILE).min(width),
                        ((row + 1) * TILE).min(height),
                    ];
                    let read = [
                        inner[0].saturating_sub(PAD),
                        inner[1].saturating_sub(PAD),
                        (inner[2] + PAD).min(width),
                        (inner[3] + PAD).min(height),
                    ];
                    Tile { inner, read }
                })
                .collect()
        })
        .collect()
}

/// The size that a picture of `width` × `height` is run at for `factor`: for 2, each side
/// padded to be even; else its own.
#[must_use]
pub fn padded_size(width: u32, height: u32, factor: u32) -> (u32, u32) {
    if factor == 2 {
        (width.next_multiple_of(2), height.next_multiple_of(2))
    } else {
        (width, height)
    }
}

/// `picture` padded by reflection on its right and its bottom to even sides: the column past
/// the last is the one before the last (a mirror on the last column, which it does not repeat),
/// and so the row; a side of 1 is repeated.
#[must_use]
pub fn even(picture: &Plane<[f32; 3]>) -> Plane<[f32; 3]> {
    let (width, height) = padded_size(picture.width, picture.height, 2);
    read(picture, [0, 0, width, height])
}

/// The pixels of `rect` (x0, y0, x1, y1, the ends left out) of `picture` as padded by
/// reflection on its right and its bottom: a column or a row past its last is read in the
/// mirror of the last ([`mirrored`]).
fn read(picture: &Plane<[f32; 3]>, rect: [u32; 4]) -> Plane<[f32; 3]> {
    let [x0, y0, x1, y1] = rect;
    let (width, height) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in y0..y1 {
        let row = mirrored(y, picture.height);
        for x in x0..x1 {
            data.push(picture.data[at(picture.width, mirrored(x, picture.width), row)]);
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// Index `index` of a side of `length` read in the mirror past its end.
fn mirrored(index: u32, length: u32) -> u32 {
    if index < length {
        index
    } else {
        (2 * length).saturating_sub(index + 2).min(length - 1)
    }
}

/// `picture` made `factor` (2 or 4) times as large by its model through `run`: the result
/// handed to `each` a row of tiles at a time, top to bottom, every row of it once (the first
/// row's place in the result, and the rows, as wide as the result); `progress` told the share of
/// the tiles done after each. The size of the result, `factor` times the picture's.
///
/// # Errors
/// What a run gives (cancellation arrives as [`InferError::Cancelled`] from `run`) or `each`
/// gives; a failed run where a factor is neither 2 nor 4, or the output of a run is not of the
/// size that its tile asks.
pub fn upscale(
    picture: &Plane<[f32; 3]>,
    factor: u32,
    run: Run<'_>,
    each: Rows<'_>,
    progress: &mut dyn FnMut(f64),
) -> Result<(u32, u32), InferError> {
    if factor != 2 && factor != 4 {
        return Err(broken(format!(
            "Real-ESRGAN makes pictures 2 or 4 times as large, not {factor}"
        )));
    }
    let (width, height) = (picture.width * factor, picture.height * factor);
    if picture.width == 0 || picture.height == 0 {
        return Ok((width, height));
    }
    let (padded_width, padded_height) = padded_size(picture.width, picture.height, factor);
    let rows = tiles(padded_width, padded_height);
    let total: usize = rows.iter().map(Vec::len).sum();
    let mut done = 0_usize;
    for row in &rows {
        let Some(first) = row.first() else {
            continue;
        };
        let top = first.inner[1] * factor;
        let bottom = (first.inner[3] * factor).min(height);
        if bottom <= top {
            continue;
        }
        let mut strip = Plane {
            width,
            height: bottom - top,
            data: vec![[0.0; 3]; width as usize * (bottom - top) as usize],
        };
        for tile in row {
            let made = tile_result(picture, *tile, factor, run)?;
            laid(&mut strip, &made, *tile, factor, top);
            done += 1;
            progress(done as f64 / total as f64);
        }
        each(top, &strip)?;
    }
    Ok((width, height))
}

/// What the model makes of the part of `picture` (padded as [`read`] reads it) that `tile`
/// reads, clamped to 0..1.
fn tile_result(
    picture: &Plane<[f32; 3]>,
    tile: Tile,
    factor: u32,
    run: Run<'_>,
) -> Result<Plane<[f32; 3]>, InferError> {
    let input = read(picture, tile.read);
    let outputs = run(vec![nchw(&input, [0.0; 3], [1.0; 3])])?;
    let (width, height) = (input.width * factor, input.height * factor);
    let pixels = width as usize * height as usize;
    let values = floats(&outputs, 3 * pixels, "the result of Real-ESRGAN")?;
    let data = (0..pixels)
        .map(|index| {
            [
                values[index],
                values[pixels + index],
                values[2 * pixels + index],
            ]
            .map(|value| value.clamp(0.0, 1.0))
        })
        .collect();
    Ok(Plane {
        width,
        height,
        data,
    })
}

/// The part of `made` (the result of what `tile` reads) that is the tile's own, put into
/// `strip` (the rows of the result from `top`), what lies beyond the strip's width and height
/// cut.
fn laid(strip: &mut Plane<[f32; 3]>, made: &Plane<[f32; 3]>, tile: Tile, factor: u32, top: u32) {
    let [x0, y0, x1, y1] = tile.inner;
    let left = (x0 - tile.read[0]) * factor;
    let upper = (y0 - tile.read[1]) * factor;
    let wide = ((x1 * factor).min(strip.width)).saturating_sub(x0 * factor) as usize;
    let rows = ((y1 * factor).min(top + strip.height)).saturating_sub(y0 * factor);
    for row in 0..rows {
        let from = at(made.width, left, upper + row);
        let to = at(strip.width, x0 * factor, y0 * factor + row - top);
        strip.data[to..to + wide].copy_from_slice(&made.data[from..from + wide]);
    }
}
