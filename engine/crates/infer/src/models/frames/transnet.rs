//! `TransNetV2` (`transnetv2`, §8.2, §13.1): how likely each frame of a media is to begin a new
//! shot, for Detect Scene Cuts and the Scene Detect window.
//!
//! The model takes `frames` `[1, 100, 27, 48, 3]`: 100 frames of 48 × 27 pixels, RGB bytes, row
//! after row; and gives `single` and `many` `[1, 100, 1]`, the logits of each frame being a cut
//! (and, of `many`, of lying in one that is gradual, which is not used). As the model's own
//! `predict_frames` does, the frames are run in windows of [`WINDOW`] that begin every
//! [`STEP`] frames and the middle [`STEP`] of each are kept, the first window beginning with
//! [`PAD_BEFORE`] copies of the first frame and the last ending with 25 to 74 copies of the
//! last ([`padding_after`]), so that every frame lies in the middle of one window.

use super::named;
use crate::error::InferError;
use crate::models::{sigmoid, Run};
use crate::session::Cancel;
use crate::tensor::Input;

/// The model's id in the registry.
pub const MODEL: &str = "transnetv2";

/// Its file.
pub const FILE: &str = "transnetv2.onnx";

/// The width of the frames that the model takes.
pub const WIDTH: usize = 48;

/// Their height.
pub const HEIGHT: usize = 27;

/// The bytes of one frame: 48 × 27 pixels of RGB.
pub const FRAME: usize = WIDTH * HEIGHT * 3;

/// The frames of a window.
pub const WINDOW: usize = 100;

/// How many frames apart windows begin, and how many of each are kept.
pub const STEP: usize = 50;

/// The frames of a window before those that it keeps, and the copies of the first frame that
/// the first window begins with.
pub const PAD_BEFORE: usize = (WINDOW - STEP) / 2;

/// The copies of the last frame that the last window ends with, for `frames` frames: 25 more
/// than what fills its last [`STEP`] (25 to 74).
#[must_use]
pub fn padding_after(frames: usize) -> usize {
    let rest = frames % STEP;
    let last = if rest == 0 { STEP } else { rest };
    PAD_BEFORE + STEP - last
}

/// How likely each of `frames` (48 × 27 RGB bytes each, in order) is to begin a shot, 0..1:
/// the logistic of the model's `single`, by windows. No frames give none, and nothing is run.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a window, and what a run gives; a
/// failed run where a run gives no output of a value for each frame of its window.
pub fn probabilities(
    frames: &[[u8; FRAME]],
    run: Run<'_>,
    cancel: &Cancel,
) -> Result<Vec<f32>, InferError> {
    let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
        return Ok(Vec::new());
    };
    let padded: Vec<&[u8; FRAME]> = std::iter::repeat_n(first, PAD_BEFORE)
        .chain(frames)
        .chain(std::iter::repeat_n(last, padding_after(frames.len())))
        .collect();
    let mut kept = Vec::with_capacity(padded.len());
    for start in (0..=padded.len() - WINDOW).step_by(STEP) {
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let mut data = Vec::with_capacity(WINDOW * FRAME);
        for &frame in &padded[start..start + WINDOW] {
            data.extend_from_slice(frame);
        }
        let window = Input::U8 {
            shape: vec![1, WINDOW, HEIGHT, WIDTH, 3],
            data,
        };
        let outputs = run(vec![window])?;
        let logits = named(&outputs, "single", 0, WINDOW, "the cuts of TransNetV2")?;
        kept.extend(
            logits[PAD_BEFORE..PAD_BEFORE + STEP]
                .iter()
                .copied()
                .map(sigmoid),
        );
    }
    kept.truncate(frames.len());
    Ok(kept)
}
