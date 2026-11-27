//! `MODNet` (`modnet_photographic_portrait_matting.onnx`, §12.6.8): the matte of the person of a
//! portrait, how much each pixel is of them.
//!
//! The model takes `[1, 3, H, W]` of `(x − 127.5) / 127.5` of 0..255 (−1..1), at the size of
//! [`size`], the picture resampled to it by area as `MODNet`'s own script resamples it; it gives
//! the matte `[1, 1, H, W]`, 0..1, which is resized back to the picture's (bilinearly where the
//! picture is larger, so that the matte's edges stay smooth).

use columbina_pixels::Plane;

use super::letterbox::{area, resized};
use super::{floats, nchw, Run};
use crate::error::InferError;

/// The size that the short side is made where the picture is too small or too large for the
/// model (the reference size of `MODNet`'s script).
pub const REFERENCE: u32 = 512;

/// What each side the model is given is a multiple of.
pub const MULTIPLE: u32 = 32;

/// The size that the model is given a picture of `width` × `height` at, as `MODNet`'s own
/// script makes it: where the picture's long side is below [`REFERENCE`] or its short side
/// above it, the short side made [`REFERENCE`] and the long one in proportion (its whole
/// pixels, rounded down); then each side floored to a multiple of [`MULTIPLE`] (and at least
/// that).
#[must_use]
pub fn size(width: u32, height: u32) -> (u32, u32) {
    let long = width.max(height);
    let short = width.min(height).max(1);
    let (wide, tall) = if long < REFERENCE || short > REFERENCE {
        let stretched = (f64::from(long) / f64::from(short) * f64::from(REFERENCE)) as u32;
        if width >= height {
            (stretched, REFERENCE)
        } else {
            (REFERENCE, stretched)
        }
    } else {
        (width, height)
    };
    (floored(wide), floored(tall))
}

/// `length` floored to a multiple of [`MULTIPLE`], at least [`MULTIPLE`].
fn floored(length: u32) -> u32 {
    (length / MULTIPLE * MULTIPLE).max(MULTIPLE)
}

/// The matte of the person in `picture`, in its pixels, 0..1: the picture resampled to
/// [`size`] by area, the model's matte (held to 0..1) resampled back.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its output is not of the size that it was given.
pub fn person(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Plane<f32>, InferError> {
    if picture.width == 0 || picture.height == 0 {
        return Ok(Plane {
            width: picture.width,
            height: picture.height,
            data: Vec::new(),
        });
    }
    let (width, height) = size(picture.width, picture.height);
    let image = area(picture, width, height);
    let outputs = run(vec![nchw(&image, [0.5; 3], [0.5; 3])])?;
    let alpha = floats(
        &outputs,
        width as usize * height as usize,
        "the matte of MODNet",
    )?;
    let matte = Plane {
        width,
        height,
        data: alpha.iter().map(|value| value.clamp(0.0, 1.0)).collect(),
    };
    Ok(resized(&matte, picture.width, picture.height))
}
