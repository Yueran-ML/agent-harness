//! Spleeter's four stems (`spleeter_4stems`, §8.2 and §15.2 of the video AI spec): the vocals,
//! the drums, the bass and the rest of 44.1 kHz stereo, what the Music Remixer mixes.
//!
//! Each stem is a graph of its own (`vocals.onnx`, `drums.onnx`, `bass.onnx`, `other.onnx`),
//! which takes `x` `[2, segments, 512, 1024]`, the magnitudes of the two channels' spectra (the
//! 1024 lowest bins of each frame, 512 frames a segment), and gives `y` of the same shape, the
//! magnitudes of its stem. The spectrum is Spleeter's: frames of [`FFT`] samples every [`HOP`],
//! Hann's periodic window. As Spleeter makes its stems (read, not copied): each stem's soft
//! mask is its magnitude squared over the sum of the four's ([`POWER`], with Spleeter's
//! [`EPSILON`], so that the four masks of a bin add up to one); the bins from 1024 on, which the
//! graphs are not given, take the mean of the frame's mask (Spleeter's `average` extension, as
//! the spec asks, so that the four stems add up to the mixture there too: the configuration of
//! its four stems extends a mask by zeros); each stem is the mixture's spectrum multiplied by its
//! mask, transformed back.
//!
//! The sound is cut into pieces of one segment ([`PIECE`] samples, whose spectrum is 512
//! frames), the first beginning [`BEFORE`] samples (a frame of zeros, as Spleeter pads) before
//! the sound, one every half piece; the pieces' stems are weighed by Hann's window and joined.

use rustfft::num_complex::Complex32;

use super::{checked, joined, piece_of, Pieces, Stereo};
use crate::audio::stft::{Stft, Window};
use crate::error::InferError;
use crate::models::{floats, Run};
use crate::tensor::Input;
use crate::Cancel;

/// The rate of the sound that the graphs take.
pub const RATE: u32 = 44_100;

/// The samples of a frame of the spectrum.
pub const FFT: usize = 4096;

/// The samples from one frame to the next.
pub const HOP: usize = 1024;

/// The bins of a frame.
pub const BINS: usize = FFT / 2 + 1;

/// The bins of a frame that the graphs are given: the lowest.
pub const GIVEN: usize = 1024;

/// The frames of a segment.
pub const SEGMENT: usize = 512;

/// The stems, in the order of the graphs: vocals, drums, bass, other.
pub const STEMS: usize = 4;

/// The power of the magnitudes that the masks are made of (Spleeter's `separation_exponent`).
pub const POWER: i32 = 2;

/// What the sum of the powers is kept above (Spleeter's `EPSILON`), a share of it added to each.
pub const EPSILON: f32 = 1e-10;

/// The samples of a piece: as many as make [`SEGMENT`] centred frames.
pub const PIECE: usize = HOP * (SEGMENT - 1);

/// The samples of zeros before the sound in the first piece: one frame.
pub const BEFORE: usize = FFT;

/// The samples from one piece to the next: half a piece.
pub const STEP: usize = PIECE / 2;

/// The values that a graph takes and gives for one segment.
const VALUES: usize = 2 * SEGMENT * GIVEN;

/// The vocals, the drums, the bass and the rest of `left` and `right` (44.1 kHz stereo; the
/// shorter channel read as zeros past its end), each stem through its graph of `runs` (in that
/// order), each as long as the longer channel; the four add up to the mixture. `progress` is
/// told the share of the pieces done after each.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a piece or a run; what a run gives; a
/// failed run where a run gives no output of the size of its input.
pub fn separate(
    left: &[f32],
    right: &[f32],
    runs: [Run<'_>; STEMS],
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<[Stereo; STEMS], InferError> {
    let samples = left.len().max(right.len());
    let stft = Stft::new(FFT, HOP, Window::Hann, true);
    let pieces = Pieces {
        length: PIECE,
        step: STEP,
        before: BEFORE,
    };
    let mut each = |start: isize| piece(left, right, start, &stft, &runs, cancel);
    let made = joined(samples, pieces, 2 * STEMS, cancel, progress, &mut each)?;
    let mut channels = made.into_iter();
    Ok(std::array::from_fn(|_| {
        let left = channels.next().unwrap_or_default();
        let right = channels.next().unwrap_or_default();
        (left, right)
    }))
}

/// The stems of the piece of `left` and `right` that begins at `start`: each stem's left, then
/// its right, the stems in the order of `runs`, each [`PIECE`] samples; the cancel looked at
/// before each run.
fn piece(
    left: &[f32],
    right: &[f32],
    start: isize,
    stft: &Stft,
    runs: &[Run<'_>; STEMS],
    cancel: &Cancel,
) -> Result<Vec<Vec<f32>>, InferError> {
    let spectra = [
        stft.forward(&piece_of(left, start, PIECE)),
        stft.forward(&piece_of(right, start, PIECE)),
    ];
    let given = magnitudes(&spectra);
    let mut estimates = Vec::with_capacity(STEMS);
    for run in runs {
        checked(cancel)?;
        let outputs = run(vec![Input::F32 {
            shape: vec![2, 1, SEGMENT, GIVEN],
            data: given.clone(),
        }])?;
        estimates.push(floats(&outputs, VALUES, "a stem of Spleeter")?.to_vec());
    }
    let mut stems = Vec::with_capacity(2 * STEMS);
    for mask in masks(&estimates) {
        for (channel, frames) in spectra.iter().enumerate() {
            stems.push(stft.inverse(&masked(frames, &mask, channel), PIECE));
        }
    }
    Ok(stems)
}

/// The magnitudes that the graphs take of the spectra of a piece's two channels (frames of
/// [`BINS`]): `[2][SEGMENT][GIVEN]`, the frames past those given zeros.
pub(crate) fn magnitudes(spectra: &[Vec<Vec<Complex32>>; 2]) -> Vec<f32> {
    let mut data = vec![0.0; VALUES];
    for (channel, frames) in spectra.iter().enumerate() {
        for (frame, bins) in frames.iter().take(SEGMENT).enumerate() {
            let row = (channel * SEGMENT + frame) * GIVEN;
            for (value, bin) in data[row..row + GIVEN].iter_mut().zip(bins) {
                *value = bin.norm();
            }
        }
    }
    data
}

/// The soft masks of the stems of their estimated magnitudes (`estimates`, each laid out as the
/// graphs give them): at each value, the stem's magnitude squared and a share of [`EPSILON`],
/// over the sum of the four squared and [`EPSILON`]; so the masks of a value add up to one, and
/// a value where all four are zero is split evenly.
pub(crate) fn masks(estimates: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let count = estimates.iter().map(Vec::len).min().unwrap_or(0);
    let share = EPSILON / estimates.len().max(1) as f32;
    let mut total = vec![EPSILON; count];
    for estimate in estimates {
        for (sum, value) in total.iter_mut().zip(estimate) {
            *sum += value.powi(POWER);
        }
    }
    estimates
        .iter()
        .map(|estimate| {
            estimate
                .iter()
                .zip(&total)
                .map(|(value, sum)| (value.powi(POWER) + share) / *sum)
                .collect()
        })
        .collect()
}

/// The frames of channel `channel` of a piece's spectrum multiplied by a stem's `mask` (laid out
/// as the graphs give it): each bin below [`GIVEN`] by its own, each bin from [`GIVEN`] on by
/// the mean of its frame's; a frame past the segment by the mask of the segment's last frame.
pub(crate) fn masked(
    frames: &[Vec<Complex32>],
    mask: &[f32],
    channel: usize,
) -> Vec<Vec<Complex32>> {
    frames
        .iter()
        .enumerate()
        .map(|(frame, bins)| {
            let row = (channel * SEGMENT + frame.min(SEGMENT - 1)) * GIVEN;
            let own = mask.get(row..row + GIVEN).unwrap_or_default();
            let mean = own.iter().sum::<f32>() / GIVEN as f32;
            bins.iter()
                .enumerate()
                .map(|(bin, value)| *value * own.get(bin).copied().unwrap_or(mean))
                .collect()
        })
        .collect()
}
