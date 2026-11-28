//! CAM++ of 3D-Speaker, zh-en common advanced (`campplus_zh_en`, §8.2 and §8.4 of the video spec):
//! the voice print of a window of speech, as 3D-Speaker's runtime takes it (Apache-2.0; read, not
//! copied), in the ONNX export of `sherpa-onnx`.
//!
//! The graph takes `x` [1, frames, 80], Kaldi's fbank of the window as `crate::audio::fbank`
//! makes it (16 kHz, 25 ms every 10 ms, the mean of each bin over the window taken away), and
//! gives `embedding` [1, 192]; the print is that made of length 1, so that the cosine of two is
//! their dot product.

use crate::models::{broken, floats, Run};
use crate::tensor::Input;
use crate::InferError;

/// The bins of a frame of the fbank that the model takes.
pub const BINS: usize = 80;

/// The floats of a voice print.
pub const DIMENSION: usize = 192;

/// The voice print of a window of speech (`fbank` laid out `[frames][80]`; more frames than
/// `frames` are left out): its [`DIMENSION`] floats, made of length 1 (L2).
///
/// # Errors
/// What the run gives; a failed run where the fbank does not hold `frames` frames (or none is
/// asked), the run gives no print, or the print is of no length (or not finite).
pub fn embedding(fbank: &[f32], frames: usize, run: Run<'_>) -> Result<Vec<f32>, InferError> {
    if frames == 0 || fbank.len() < frames * BINS {
        return Err(broken(format!(
            "CAM++ is given a fbank of {} values for {frames} frames of {BINS} bins",
            fbank.len()
        )));
    }
    let outputs = run(vec![Input::F32 {
        shape: vec![1, frames, BINS],
        data: fbank[..frames * BINS].to_vec(),
    }])?;
    let print = floats(&outputs, DIMENSION, "the voice print of CAM++")?;
    let length = print.iter().map(|value| value * value).sum::<f32>().sqrt();
    if length.is_finite() && length > 0.0 {
        Ok(print.iter().map(|value| value / length).collect())
    } else {
        Err(broken(format!(
            "the voice print of CAM++ is of length {length}"
        )))
    }
}
