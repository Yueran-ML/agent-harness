//! `BiRefNet_lite` (`birefnet_lite.onnx`, fp32, §12.6.7): the mask of the subject of a picture.
//!
//! The model takes `input_image` `[1, 3, 1024, 1024]`, the picture stretched over it, of RGB /
//! 255 normalised by the means and deviations of `ImageNet`; it gives the logits
//! `[1, 1, 1024, 1024]`, made shares by the logistic function and resized back to the
//! picture's.

use columbina_pixels::Plane;

use super::letterbox::resized;
use super::{floats, nchw, sigmoid, Run};
use crate::error::InferError;

/// The side of the model's square.
pub const SIZE: u32 = 1024;

/// The means and the deviations of `ImageNet`'s colours, of 0..1.
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const DEVIATION: [f32; 3] = [0.229, 0.224, 0.225];

/// The mask of the subject of `picture`, in its pixels, 0..1.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its output is not of the model's size.
pub fn subject(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Plane<f32>, InferError> {
    if picture.width == 0 || picture.height == 0 {
        return Ok(Plane {
            width: picture.width,
            height: picture.height,
            data: Vec::new(),
        });
    }
    let image = resized(picture, SIZE, SIZE);
    let outputs = run(vec![nchw(&image, MEAN, DEVIATION)])?;
    let side = SIZE as usize;
    let logits = floats(&outputs, side * side, "the mask of BiRefNet")?;
    let mask = Plane {
        width: SIZE,
        height: SIZE,
        data: logits.iter().copied().map(sigmoid).collect(),
    };
    Ok(resized(&mask, picture.width, picture.height))
}
