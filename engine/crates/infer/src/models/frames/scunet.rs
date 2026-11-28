//! `SCUNet` (`scunet_real_psnr`, §8.2, §10.5): the pictures of `UltraNR`, denoised.
//!
//! The author exports `scunet_color_real_psnr` for tiles of a fixed size ([`TILE`]): it takes
//! `input` `[1, 3, 512, 512]` of 0..1 and gives `output` of the same, held to 0..1 here. A
//! picture is run in such tiles, overlapping their neighbours by [`OVERLAP`] or more and
//! feathered into them; the tiles reach [`MARGIN`] past each edge of the picture, and every
//! tile reads what lies past an edge in the picture's mirror there, so that the edges of the
//! picture lie inside a tile as its middle does and a picture smaller than a tile fills one.

use columbina_pixels::Plane;

use super::{reflected, Laid, Span, Sums};
use crate::error::InferError;
use crate::models::{at, floats, Run};
use crate::session::Cancel;
use crate::tensor::Input;

/// The model's id in the registry.
pub const MODEL: &str = "scunet_real_psnr";

/// Its file.
pub const FILE: &str = "scunet_color_real_psnr_512.onnx";

/// The side of the tiles that the file takes.
pub const TILE: u32 = 512;

/// The least overlap of two neighbouring tiles, which their results are feathered over.
pub const OVERLAP: u32 = 48;

/// How far the tiles reach past each edge of the picture.
pub const MARGIN: u32 = OVERLAP / 2;

/// The tiles along a side of `length` of a picture: [`TILE`] long, from [`MARGIN`] before its
/// start to [`MARGIN`] past its end.
pub(crate) fn span(length: u32) -> Span {
    Span::over(-i64::from(MARGIN), length + 2 * MARGIN, TILE, OVERLAP)
}

/// `picture` denoised by `SCUNet` (`run`), tile by tile: of its size, each value 0..1;
/// `progress` told the share of the tiles done after each. A picture of no pixels is given
/// back as it is.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a tile, and what a run gives; a
/// failed run where the output of a run is not of the size of a tile.
pub fn denoise(
    picture: &Plane<[f32; 3]>,
    run: Run<'_>,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Plane<[f32; 3]>, InferError> {
    if picture.width == 0 || picture.height == 0 {
        return Ok(picture.clone());
    }
    let across = span(picture.width);
    let down = span(picture.height);
    let weights_across: Vec<Vec<f32>> = (0..across.starts.len())
        .map(|index| across.weights(index, 1))
        .collect();
    let sums_across = across.sums(picture.width, 1);
    let sums_down = down.sums(picture.height, 1);
    let mut sums = Sums::new(picture.width, picture.height);
    let side = TILE as usize;
    let total = across.starts.len() * down.starts.len();
    let mut done = 0_usize;
    for (row, &top) in down.starts.iter().enumerate() {
        let weights_down = down.weights(row, 1);
        for (column, &left) in across.starts.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(InferError::Cancelled);
            }
            let outputs = run(vec![tile_of(picture, left, top)])?;
            let values = floats(&outputs, 3 * side * side, "the picture of SCUNet")?;
            let laid = Laid {
                values,
                left,
                top,
                across: &weights_across[column],
                down: &weights_down,
            };
            sums.add(&laid, 1.0);
            done += 1;
            progress(done as f64 / total as f64);
        }
    }
    Ok(sums.take(picture.height, &sums_across, &sums_down))
}

/// The tile of `picture` whose top left corner is at (`left`, `top`) of it, as one tensor
/// `[1, 3, 512, 512]`: what lies past an edge read in the picture's mirror there.
pub(crate) fn tile_of(picture: &Plane<[f32; 3]>, left: i64, top: i64) -> Input {
    let side = TILE as usize;
    let pixels = side * side;
    let mut data = vec![0.0; 3 * pixels];
    for j in 0..side {
        let y = reflected(top + j as i64, picture.height);
        for i in 0..side {
            let x = reflected(left + i as i64, picture.width);
            let pixel = picture.data[at(picture.width, x, y)];
            for (channel, value) in pixel.iter().enumerate() {
                data[channel * pixels + j * side + i] = *value;
            }
        }
    }
    Input::F32 {
        shape: vec![1, 3, side, side],
        data,
    }
}
