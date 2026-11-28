//! UVR's MDX-NET `Voc_FT` (`uvr_mdx_voc_ft`, §8.2 and §15.2 of the video AI spec): the vocals of
//! 44.1 kHz stereo, what the strong mode of Voice Isolation and the Music Remixer's vocals take.
//!
//! The model takes `input` `[1, 4, 3072, 256]` and gives `output` of the same shape: the real
//! and the imaginary parts of the two channels' spectra (left real, left imaginary, right real,
//! right imaginary), the 3072 lowest bins of each frame, 256 frames. The spectrum is the one of
//! UVR's model data for the file (its `model_data.json`, the entry of the file's hash:
//! `mdx_n_fft_scale_set` 7680, `mdx_dim_f_set` 3072, `mdx_dim_t_set` 8, `compensate` 1.021;
//! checked against that entry when the file is pinned): frames of [`FFT`] samples every [`HOP`],
//! Hann's periodic window, centred, as `torch.stft` makes them.
//!
//! As UVR's `SeperateMDX` does (read, not copied): the sound is cut into chunks of [`CHUNK`]
//! samples (whose spectrum is 256 frames), the first beginning [`TRIM`] samples before the
//! sound, one every half chunk ([`STEP`], an overlap of one half); each chunk's spectrum is
//! given to the model with its three lowest bins zeroed ([`LOW_BINS`], as UVR's `run_model`
//! zeroes them), what it gives is made a spectrum of 3841 bins whose bins from 3072 on are zero,
//! and its inverse is the chunk's vocals; the chunks' vocals are weighed by Hann's window and
//! joined, and the whole multiplied by [`COMPENSATE`].

use rustfft::num_complex::Complex32;

use super::{joined, piece_of, Pieces, Stereo};
use crate::audio::stft::{Stft, Window};
use crate::error::InferError;
use crate::models::{floats, Run};
use crate::tensor::Input;
use crate::Cancel;

/// The rate of the sound that the model takes.
pub const RATE: u32 = 44_100;

/// The samples of a frame of the spectrum.
pub const FFT: usize = 7680;

/// The samples from one frame to the next.
pub const HOP: usize = 1024;

/// The bins of a frame.
pub const BINS: usize = FFT / 2 + 1;

/// The bins of a frame that the model is given: the lowest.
pub const DIM_F: usize = 3072;

/// The frames of a chunk.
pub const DIM_T: usize = 256;

/// The lowest bins of each frame given to the model as zeros.
pub const LOW_BINS: usize = 3;

/// What the vocals are multiplied by at the end, as UVR's model data says of this file.
pub const COMPENSATE: f32 = 1.021;

/// The samples of a chunk: as many as make [`DIM_T`] centred frames.
pub const CHUNK: usize = HOP * (DIM_T - 1);

/// The samples of zeros before the sound in the first chunk: half a frame.
pub const TRIM: usize = FFT / 2;

/// The samples from one chunk to the next: half a chunk.
pub const STEP: usize = CHUNK / 2;

/// The values that the model takes and gives.
const VALUES: usize = 4 * DIM_F * DIM_T;

/// The vocals of `left` and `right` (44.1 kHz stereo; the shorter channel read as zeros past its
/// end), each as long as the longer of the two. `progress` is told the share of the chunks done
/// after each.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a chunk; what a run gives; a failed
/// run where a run gives no output of the size of its input.
pub fn vocals(
    left: &[f32],
    right: &[f32],
    run: Run<'_>,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Stereo, InferError> {
    let samples = left.len().max(right.len());
    let stft = Stft::new(FFT, HOP, Window::Hann, true);
    let pieces = Pieces {
        length: CHUNK,
        step: STEP,
        before: TRIM,
    };
    let mut each = |start: isize| chunk(left, right, start, &stft, run);
    let made = joined(samples, pieces, 2, cancel, progress, &mut each)?;
    let mut channels = made.into_iter().map(|mut channel| {
        for sample in &mut channel {
            *sample *= COMPENSATE;
        }
        channel
    });
    let left = channels.next().unwrap_or_default();
    let right = channels.next().unwrap_or_default();
    Ok((left, right))
}

/// The vocals of the chunk of `left` and `right` that begins at `start`: its two channels, each
/// [`CHUNK`] samples.
fn chunk(
    left: &[f32],
    right: &[f32],
    start: isize,
    stft: &Stft,
    run: Run<'_>,
) -> Result<Vec<Vec<f32>>, InferError> {
    let spectra = [
        stft.forward(&piece_of(left, start, CHUNK)),
        stft.forward(&piece_of(right, start, CHUNK)),
    ];
    let outputs = run(vec![model_input(&spectra)])?;
    let values = floats(&outputs, VALUES, "the vocals of MDX-NET Voc_FT")?;
    Ok((0..2)
        .map(|channel| stft.inverse(&spectrum_of(values, channel), CHUNK))
        .collect())
}

/// The input of the model of the spectra of a chunk's two channels (frames of [`BINS`]):
/// `[1, 4, DIM_F, DIM_T]`, each channel's real parts then its imaginary, bin after bin, the
/// frames of each bin together; the [`LOW_BINS`] lowest bins and the frames past those given
/// zeros.
pub(crate) fn model_input(spectra: &[Vec<Vec<Complex32>>; 2]) -> Input {
    let mut data = vec![0.0; VALUES];
    for (channel, frames) in spectra.iter().enumerate() {
        for (frame, bins) in frames.iter().take(DIM_T).enumerate() {
            for (bin, value) in bins.iter().enumerate().take(DIM_F).skip(LOW_BINS) {
                data[place(2 * channel, bin, frame)] = value.re;
                data[place(2 * channel + 1, bin, frame)] = value.im;
            }
        }
    }
    Input::F32 {
        shape: vec![1, 4, DIM_F, DIM_T],
        data,
    }
}

/// The spectrum of channel `channel` (0 left, 1 right) of what the model gave (`values`, laid
/// out as its input): [`DIM_T`] frames of [`BINS`], the bins from [`DIM_F`] on zeros.
pub(crate) fn spectrum_of(values: &[f32], channel: usize) -> Vec<Vec<Complex32>> {
    (0..DIM_T)
        .map(|frame| {
            let mut bins = vec![Complex32::new(0.0, 0.0); BINS];
            for (bin, value) in bins.iter_mut().enumerate().take(DIM_F) {
                *value = Complex32::new(
                    values[place(2 * channel, bin, frame)],
                    values[place(2 * channel + 1, bin, frame)],
                );
            }
            bins
        })
        .collect()
}

/// The place of (part, bin, frame) in the model's tensor: its parts are the left's real and
/// imaginary, then the right's.
fn place(part: usize, bin: usize, frame: usize) -> usize {
    (part * DIM_F + bin) * DIM_T + frame
}
