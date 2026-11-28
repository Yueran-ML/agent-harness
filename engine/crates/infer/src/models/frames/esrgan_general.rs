//! realesr-general-x4v3 (`realesr_general_x4v3`, §8.2, §10.4): the pictures of Super Scale,
//! two, three or four times as large, at a strength of noise reduction `dn` of 0..1.
//!
//! The author exports the model at five strengths of its noise reduction (0, 0.25, 0.5, 0.75
//! and 1, [`dn_file`]), as Real-ESRGAN mixes the weights of its two models by `dn`; a strength
//! between two of them is made of the results of the two about it, mixed by where it lies
//! between them ([`mix`]). Each file takes `input` `[1, 3, h, w]` of 0..1 and gives `output`
//! `[1, 3, 4h, 4w]`, held to 0..1 here.
//!
//! A picture of at most [`WHOLE`] (either way up) is run whole; a larger one in tiles of
//! [`TILE`] that overlap their neighbours by [`OVERLAP`] or more, each tile's result feathered
//! into theirs. The result is handed on as [`crate::models::esrgan::upscale`] hands its own: a
//! row of tiles at a time, top to bottom, each row of the result once, so that the whole of it
//! is never in memory. Twice and three times as large are the result four times as large made
//! smaller by area, a band of rows at a time (each band begins and ends on a row of the
//! picture, so that no row of the smaller result lies across two bands).

use columbina_pixels::Plane;

use super::{Laid, Span, Sums};
use crate::error::InferError;
use crate::models::esrgan::Rows;
use crate::models::letterbox::{area, cut};
use crate::models::{broken, floats, Run};
use crate::tensor::nchw;

/// The model's id in the registry.
pub const MODEL: &str = "realesr_general_x4v3";

/// The strengths of noise reduction that the author exports, one file each.
pub const STEPS: usize = 5;

/// The files of the five strengths, 0 to 1.
const FILES: [&str; STEPS] = [
    "realesr_general_x4v3_dn000.onnx",
    "realesr_general_x4v3_dn025.onnx",
    "realesr_general_x4v3_dn050.onnx",
    "realesr_general_x4v3_dn075.onnx",
    "realesr_general_x4v3_dn100.onnx",
];

/// How many times as large the model makes a picture.
pub const SCALE: u32 = 4;

/// The side of a tile, in pixels of the picture.
pub const TILE: u32 = 512;

/// The least overlap of two neighbouring tiles, which their results are feathered over.
pub const OVERLAP: u32 = 16;

/// The largest picture that is run whole, its long side and its short side.
pub const WHOLE: [u32; 2] = [1280, 720];

/// How a picture is cut into tiles: their side, their least overlap, and the largest picture
/// run whole (its long side and its short side).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tiling {
    pub(crate) tile: u32,
    pub(crate) overlap: u32,
    pub(crate) whole: [u32; 2],
}

/// The tiling of Super Scale.
pub(crate) const TILING: Tiling = Tiling {
    tile: TILE,
    overlap: OVERLAP,
    whole: WHOLE,
};

impl Tiling {
    /// Whether a picture of `width` × `height` is run whole.
    pub(crate) fn is_whole(self, width: u32, height: u32) -> bool {
        width.max(height) <= self.whole[0] && width.min(height) <= self.whole[1]
    }

    /// The tiles along a side of `length` of a picture that is run whole or not.
    pub(crate) fn span(self, length: u32, whole: bool) -> Span {
        if whole {
            Span {
                starts: vec![0],
                tile: length,
                feather: self.overlap,
            }
        } else {
            Span::over(0, length, self.tile.min(length), self.overlap)
        }
    }
}

/// The file of strength `step` (0 to 4, of 0, 0.25, 0.5, 0.75 and 1); a step past the last is
/// the last.
#[must_use]
pub fn dn_file(step: usize) -> &'static str {
    FILES[step.min(STEPS - 1)]
}

/// The steps whose files are run for the strength `dn` (held to 0..1; a value that is not a
/// number is 0), and how much of each result is taken: the one step where `dn` is one of
/// them, else the two about it, by where it lies between them.
#[must_use]
pub fn mix(dn: f32) -> Vec<(usize, f32)> {
    let dn = if dn.is_nan() { 0.0 } else { dn.clamp(0.0, 1.0) };
    let position = dn * (STEPS - 1) as f32;
    let lower = (position.floor() as usize).min(STEPS - 1);
    let towards = position - lower as f32;
    if towards <= 0.0 || lower + 1 >= STEPS {
        vec![(lower, 1.0)]
    } else {
        vec![(lower, 1.0 - towards), (lower + 1, towards)]
    }
}

/// `picture` made `factor` (2, 3 or 4) times as large at the strength of noise reduction `dn`
/// (0..1), the files of the five strengths run through `runs` (of [`dn_file`] 0 to 4; only
/// those that [`mix`] names are run): the result handed to `each` a band of rows at a time,
/// top to bottom, every row of it once (the first row's place in the result, and the rows, as
/// wide as the result); `progress` told the share of the tiles done after each. The size of
/// the result, `factor` times the picture's.
///
/// # Errors
/// What a run gives (cancellation arrives as [`InferError::Cancelled`] from it) or `each`
/// gives; a failed run where `factor` is not 2, 3 or 4, or the output of a run is not four
/// times the size of its tile.
pub fn upscale(
    picture: &Plane<[f32; 3]>,
    factor: u32,
    dn: f32,
    runs: &[Run<'_>; STEPS],
    each: Rows<'_>,
    progress: &mut dyn FnMut(f64),
) -> Result<(u32, u32), InferError> {
    upscale_with(picture, factor, dn, runs, TILING, each, progress)
}

/// [`upscale`] by `tiling`.
pub(crate) fn upscale_with(
    picture: &Plane<[f32; 3]>,
    factor: u32,
    dn: f32,
    runs: &[Run<'_>; STEPS],
    tiling: Tiling,
    each: Rows<'_>,
    progress: &mut dyn FnMut(f64),
) -> Result<(u32, u32), InferError> {
    if !(2..=SCALE).contains(&factor) {
        return Err(broken(format!(
            "realesr-general makes pictures 2, 3 or 4 times as large, not {factor}"
        )));
    }
    let size = (picture.width * factor, picture.height * factor);
    if picture.width == 0 || picture.height == 0 {
        return Ok(size);
    }
    let whole = tiling.is_whole(picture.width, picture.height);
    let across = tiling.span(picture.width, whole);
    let down = tiling.span(picture.height, whole);
    let shares = mix(dn);
    let weights_across: Vec<Vec<f32>> = (0..across.starts.len())
        .map(|index| across.weights(index, SCALE))
        .collect();
    let sums_across = across.sums(picture.width, SCALE);
    let sums_down = down.sums(picture.height, SCALE);
    let mut sums = Sums::new(picture.width * SCALE, 0);
    let total = across.starts.len() * down.starts.len();
    let mut done = 0_usize;
    for (row, &top) in down.starts.iter().enumerate() {
        let top = top as u32;
        let weights_down = down.weights(row, SCALE);
        sums.reach((top + down.tile) * SCALE);
        for (column, &left) in across.starts.iter().enumerate() {
            let tile = cut(picture, [left as u32, top, across.tile, down.tile]);
            let input = nchw(&tile);
            for &(step, share) in &shares {
                let outputs = runs[step](vec![input.clone()])?;
                let count = 3 * (tile.width * SCALE) as usize * (tile.height * SCALE) as usize;
                let values = floats(&outputs, count, "the picture of realesr-general")?;
                let laid = Laid {
                    values,
                    left: left * i64::from(SCALE),
                    top: i64::from(top * SCALE),
                    across: &weights_across[column],
                    down: &weights_down,
                };
                sums.add(&laid, share);
            }
            done += 1;
            progress(done as f64 / total as f64);
        }
        let next = down
            .starts
            .get(row + 1)
            .map_or(picture.height, |&start| start as u32);
        let first = sums.top / SCALE * factor;
        let band = sums.take(next * SCALE, &sums_across, &sums_down);
        if band.height > 0 {
            each(first, &made_smaller(band, picture.width, factor))?;
        }
    }
    Ok(size)
}

/// A band of the result four times as large (as wide as it, its rows a whole number of rows of
/// the picture) made `factor` times as large as the picture `width` wide, by the mean of what
/// each of its pixels covers; the band itself at four times.
fn made_smaller(band: Plane<[f32; 3]>, width: u32, factor: u32) -> Plane<[f32; 3]> {
    if factor == SCALE {
        return band;
    }
    let rows = band.height / SCALE * factor;
    area(&band, width * factor, rows)
}
