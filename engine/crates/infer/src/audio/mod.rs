//! The sound that the speech, beat and separation models are given, made of samples
//! (§8.3 of the video AI spec): what the models' code in `models::speech` and `models::sound`
//! hands to a run, and the transform back that a separation ends with.
//!
//! - [`mel`]: the log-mel spectrograms of Whisper (and of Qwen3-ASR, which takes Whisper's) and
//!   of Beat This, with the Slaney filters computed as librosa computes them.
//! - [`fbank`]: Kaldi's filter bank as 3D-Speaker's `FBank` takes it, the input of CAM++.
//! - [`stft`]: the short-time transform of Fourier and its inverse, by overlap and add, with the
//!   windows of the models (Hann, Povey, the power-complementary window of `DeepFilterNet`).
//!
//! Everything here is a pure function of the samples it is given (mono, at the rate that each
//! function names): no file is read, no thread started, no model run. The definitions are those
//! of the models' own front-ends, which were read to learn them (Apache-2.0, MIT, ISC); nothing
//! of them is copied.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::float_cmp,
    reason = "the front-ends count samples, bins and frames in floats and back, name the \
              edges and the middle of a filter alike but for which they are, and tell weights \
              that floats hold exactly to the bit"
)]

pub mod fbank;
pub mod mel;
pub mod stft;
