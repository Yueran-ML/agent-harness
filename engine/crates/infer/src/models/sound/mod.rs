//! The models of sound (§8.4 of the video AI spec): the sound that each is given made into the
//! tensors that it takes, and what it gives back made into what the jobs use.
//!
//! - [`yamnet`]: the classes of `AudioSet` scored for windows of 0.975 s of 16 kHz mono, one
//!   window every 0.48 s.
//! - [`beat_this`]: the beats and the downbeats of a piece of music, of its log-mel spectrogram
//!   at 50 frames a second, by chunks of 30 s.
//! - [`dfn3`]: speech freed of its noise, `DeepFilterNet3` over 48 kHz mono.
//! - [`mdx`]: the vocals of a song, UVR's MDX-NET `Voc_FT` over 44.1 kHz stereo.
//! - [`spleeter`]: the vocals, the drums, the bass and the rest of a song, Spleeter's four stems
//!   over 44.1 kHz stereo.
//!
//! Sound is given as slices of samples, a channel to a slice, at the rate that each model says;
//! the jobs resample it. Every function runs its models through runs
//! ([`crate::models::Run`]), as the models of the photos do, and looks at its cancel before each
//! run, so that a job's cancel ends it between two runs as well as within one
//! ([`InferError::Cancelled`]); what a run fails with reaches the caller as it is.
//!
//! Where outputs of one graph are of one size (the beats and the downbeats of Beat This, three
//! of the encoder of `DeepFilterNet3`), each is found by its name, else by its place in the
//! registry's order, which is the order that the runtime gives them in.
//!
//! The spectra are those of [`crate::audio::stft`]: frames centred on every hop, the sound
//! reflected at its ends, the plain transform of each windowed frame (as `torch.stft` makes
//! them, with no scale), and an inverse that overlaps and adds the frames and divides by the
//! summed squared window, so that frames given back unchanged are the sound they were made of.
//! The two models of songs are run on pieces of a fixed length that overlap by half (`Pieces`,
//! `joined`).

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::float_cmp,
    clippy::similar_names,
    reason = "the processing of sound counts samples, frames and bins in floats and back, places \
              pieces before the first sample by signed counts, names a beat and its beats, a \
              channel's real and imaginary parts alike, and its tests tell values that floats \
              hold exactly to the bit"
)]

pub mod beat_this;
pub mod dfn3;
pub mod mdx;
pub mod spleeter;
pub mod yamnet;

use std::f64::consts::PI;

use crate::error::InferError;
use crate::models::broken;
use crate::tensor::{Input, Output};
use crate::Cancel;

/// Two channels of sound of one length: the left, then the right.
pub type Stereo = (Vec<f32>, Vec<f32>);

/// What is made of each piece of a sound ([`joined`]): given where the piece begins in the
/// samples of the sound (before its first sample where negative), the sounds made of it, each
/// as long as the piece.
pub(crate) type Each<'a> = &'a mut dyn FnMut(isize) -> Result<Vec<Vec<f32>>, InferError>;

/// [`InferError::Cancelled`] where `cancel` is set.
pub(crate) fn checked(cancel: &Cancel) -> Result<(), InferError> {
    if cancel.is_cancelled() {
        Err(InferError::Cancelled)
    } else {
        Ok(())
    }
}

/// The output of `outputs` called `name`, else the one at `place` (of the registry's order).
pub(crate) fn output_named<'a>(
    outputs: &'a [Output],
    name: &str,
    place: usize,
) -> Option<&'a Output> {
    outputs
        .iter()
        .find(|output| output.name == name)
        .or_else(|| outputs.get(place))
}

/// The floats of the output of `outputs` called `name` (else the one at `place`), which are
/// `count`: `what` they are of.
pub(crate) fn named_floats<'a>(
    outputs: &'a [Output],
    name: &str,
    place: usize,
    count: usize,
    what: &str,
) -> Result<&'a [f32], InferError> {
    let output = output_named(outputs, name, place)
        .ok_or_else(|| broken(format!("{what}: no output {name}")))?;
    let values = output.f32()?;
    if values.len() == count {
        Ok(values)
    } else {
        Err(broken(format!(
            "{what}: {} floats where {count} were expected",
            values.len()
        )))
    }
}

/// An output of floats given again as an input of its own shape: what an encoder gives, which
/// its decoders take.
pub(crate) fn input_of(output: &Output) -> Result<Input, InferError> {
    Ok(Input::F32 {
        shape: output.dims()?,
        data: output.f32()?.to_vec(),
    })
}

/// How a long sound is cut into pieces that a model is run on one at a time: each piece `length`
/// samples, one every `step`, the first beginning `before` samples ahead of the sound, so that
/// the sound's first sample lies inside the first piece and not at its edge. What lies before
/// the sound and past its end is read as zeros.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pieces {
    pub length: usize,
    pub step: usize,
    pub before: usize,
}

impl Pieces {
    /// Where each piece over a sound of `samples` begins, in the samples of the sound (the first
    /// at −`before`): as many as it takes for the last to reach the sound's end; none for a
    /// sound of no samples.
    pub(crate) fn starts(self, samples: usize) -> Vec<isize> {
        if samples == 0 || self.step == 0 {
            return Vec::new();
        }
        let count = (self.before + samples).div_ceil(self.step);
        (0..count)
            .map(|piece| (piece * self.step) as isize - self.before as isize)
            .collect()
    }
}

/// The weight of each of the `length` samples of a piece where pieces overlap: Hann's window
/// over the piece, zero at its two ends (`NumPy`'s `hanning`, which UVR weighs the chunks of
/// MDX-NET by); a piece of one sample weighs 1.
pub(crate) fn weights(length: usize) -> Vec<f32> {
    if length < 2 {
        return vec![1.0; length];
    }
    let last = (length - 1) as f64;
    (0..length)
        .map(|at| (0.5 - 0.5 * (2.0 * PI * at as f64 / last).cos()) as f32)
        .collect()
}

/// Samples `start..start + length` of `sound`, zeros where they lie outside it.
pub(crate) fn piece_of(sound: &[f32], start: isize, length: usize) -> Vec<f32> {
    let mut piece = vec![0.0; length];
    if let Some((from, to, offset)) = covered(sound.len(), start, length) {
        piece[offset..offset + (to - from)].copy_from_slice(&sound[from..to]);
    }
    piece
}

/// The samples of a sound of `samples` that a piece of `length` beginning at `start` covers:
/// the first, the one after the last, and where the first lies in the piece; none where the
/// piece covers no sample of the sound.
fn covered(samples: usize, start: isize, length: usize) -> Option<(usize, usize, usize)> {
    let from = usize::try_from(start).unwrap_or(0);
    let end = start.saturating_add(length as isize);
    let to = usize::try_from(end).unwrap_or(0).min(samples);
    if from < to {
        Some((from, to, (from as isize - start) as usize))
    } else {
        None
    }
}

/// The weighed samples of one piece (`made`, beginning at `start` of the sound) added to the
/// sums of the sounds and its weights to theirs.
fn added(
    sums: &mut [Vec<f32>],
    weighed: &mut [f32],
    made: &[Vec<f32>],
    weights: &[f32],
    start: isize,
) {
    let Some((from, to, offset)) = covered(weighed.len(), start, weights.len()) else {
        return;
    };
    let within = &weights[offset..offset + (to - from)];
    for (total, weight) in weighed[from..to].iter_mut().zip(within) {
        *total += *weight;
    }
    for (sum, piece) in sums.iter_mut().zip(made) {
        let values = piece.get(offset..).unwrap_or_default();
        for ((total, weight), value) in sum[from..to].iter_mut().zip(within).zip(values) {
            *total += *weight * *value;
        }
    }
}

/// The sounds that `each` makes of the pieces of a sound of `samples` (`sounds` of them, each as
/// long as a piece), joined into sounds as long as the sound: each piece's samples weighed by
/// [`weights`] and the weighed sums divided by the sums of the weights, so that where two pieces
/// overlap the sound is their weighed mean and where one alone covers it, that one's. The cancel
/// is looked at before each piece, and `progress` told the share of the pieces done after each.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set; what `each` gives.
pub(crate) fn joined(
    samples: usize,
    pieces: Pieces,
    sounds: usize,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
    each: Each<'_>,
) -> Result<Vec<Vec<f32>>, InferError> {
    let starts = pieces.starts(samples);
    let weights = weights(pieces.length);
    let mut sums = vec![vec![0.0_f32; samples]; sounds];
    let mut weighed = vec![0.0_f32; samples];
    for (done, &start) in starts.iter().enumerate() {
        checked(cancel)?;
        let made = each(start)?;
        added(&mut sums, &mut weighed, &made, &weights, start);
        progress((done + 1) as f64 / starts.len() as f64);
    }
    for sum in &mut sums {
        for (total, weight) in sum.iter_mut().zip(&weighed) {
            *total = if *weight > 0.0 { *total / *weight } else { 0.0 };
        }
    }
    Ok(sums)
}

#[cfg(test)]
mod tests;
