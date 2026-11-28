//! Kaldi's filter bank as 3D-Speaker's `FBank` takes it for CAM++ (§8.3 of the video AI spec):
//! `torchaudio.compliance.kaldi.fbank` with its defaults but for the bins, then the mean of each
//! bin over the segment taken away.
//!
//! Of sound of 16 kHz: frames of 400 samples (25 ms) every 160 (10 ms), as many as fit whole
//! within the samples (Kaldi's `snip_edges`); no dither; each frame's mean taken away, then
//! pre-emphasis of 0.97 (the first sample by itself), then the Povey window; the frame padded
//! with zeros to 512 and its power spectrum taken; the bins, triangles of Kaldi's mel scale
//! (1127 · ln(1 + f / 700)) spaced evenly from 20 Hz to 8000 Hz and weighing the bins below the
//! highest; the natural log of each, at least of `f32::EPSILON`; and last the mean of each bin
//! over all the frames taken away (`mean_nor`).

use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex};

use super::stft::Window;

/// The rate of the sound, in samples a second.
pub const RATE: f64 = 16_000.0;
/// The samples of a frame: 25 ms.
pub const FRAME: usize = 400;
/// The samples from one frame to the next: 10 ms.
pub const SHIFT: usize = 160;
/// The length of the transform of a frame: the frame padded to the next power of two.
pub const FFT: usize = 512;
/// The bins that CAM++ takes.
pub const BINS: usize = 80;
/// The spectrum of a frame: 512 / 2 + 1 values.
const SPECTRUM: usize = FFT / 2 + 1;
/// What each sample of a frame takes away of the one before it.
const PREEMPHASIS: f32 = 0.97;
/// The lowest frequency of the bins, in Hz.
const LOWEST: f64 = 20.0;

/// The filter bank of `samples` (mono, 16 kHz, −1..1) in `bins` bins, laid out `[frames][bins]`,
/// each bin's mean over the frames taken away; and the frames ([`frames`] of the samples). Too
/// few samples for a frame give none.
#[must_use]
pub fn kaldi(samples: &[f32], bins: usize) -> (Vec<f32>, usize) {
    let count = frames(samples.len());
    if count == 0 || bins == 0 {
        return (Vec::new(), count);
    }
    let window = Window::Povey.coefficients(FRAME);
    let bank = filters(bins);
    let fft: Arc<dyn RealToComplex<f32>> = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let mut power = [0.0_f32; SPECTRUM];
    let mut values = Vec::with_capacity(count * bins);
    for frame in samples.windows(FRAME).step_by(SHIFT).take(count) {
        prepared(frame, &window, &mut input);
        let done = fft.process_with_scratch(&mut input, &mut spectrum, &mut scratch);
        debug_assert!(done.is_ok(), "the lengths are those of the plan");
        for (value, bin) in power.iter_mut().zip(&spectrum) {
            *value = bin.norm_sqr();
        }
        for row in &bank {
            let energy: f32 = row
                .iter()
                .zip(&power)
                .map(|(weight, value)| weight * value)
                .sum();
            values.push(energy.max(f32::EPSILON).ln());
        }
    }
    take_means(&mut values, bins);
    (values, count)
}

/// The frames of `samples` samples: as many frames of 400 every 160 as fit whole.
#[must_use]
pub fn frames(samples: usize) -> usize {
    if samples < FRAME {
        0
    } else {
        1 + (samples - FRAME) / SHIFT
    }
}

/// `frame` (400 samples) made ready for its transform, into `input` (512): its mean taken away,
/// pre-emphasised (each sample less 0.97 of the one before it, the first less 0.97 of itself),
/// multiplied by the window, and padded with zeros.
fn prepared(frame: &[f32], window: &[f32], input: &mut [f32]) {
    let mean = (frame.iter().map(|&sample| f64::from(sample)).sum::<f64>()
        / frame.len().max(1) as f64) as f32;
    let mut before = frame.first().map_or(0.0, |&first| first - mean);
    for ((slot, &sample), &weight) in input.iter_mut().zip(frame).zip(window) {
        let centred = sample - mean;
        *slot = (centred - PREEMPHASIS * before) * weight;
        before = centred;
    }
    for slot in input.iter_mut().skip(frame.len()) {
        *slot = 0.0;
    }
}

/// Kaldi's mel bins over the spectrum of a frame, `bins` of them: bin m rises from mel
/// low + m·δ to low + (m + 1)·δ and falls to low + (m + 2)·δ, δ = (high − low) / (bins + 1), the
/// mels those of 20 Hz and of half the rate; weighed by the mel of each of the first 256 bins of
/// the spectrum (31.25 Hz apart), the highest bin given no weight, as Kaldi gives it none.
fn filters(bins: usize) -> Vec<[f32; SPECTRUM]> {
    let low = kaldi_mel(LOWEST);
    let high = kaldi_mel(RATE / 2.0);
    let delta = (high - low) / (bins + 1) as f64;
    let width = RATE / FFT as f64;
    (0..bins)
        .map(|bin| {
            let left = low + bin as f64 * delta;
            let middle = low + (bin + 1) as f64 * delta;
            let right = low + (bin + 2) as f64 * delta;
            let mut row = [0.0_f32; SPECTRUM];
            for (index, weight) in row.iter_mut().take(FFT / 2).enumerate() {
                let mel = kaldi_mel(width * index as f64);
                let rising = (mel - left) / (middle - left);
                let falling = (right - mel) / (right - middle);
                *weight = rising.min(falling).max(0.0) as f32;
            }
            row
        })
        .collect()
}

/// The mel of `hz` on Kaldi's scale.
fn kaldi_mel(hz: f64) -> f64 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

/// The mean of each of the `bins` columns of `values` (`[frames][bins]`) over the frames taken
/// away from it.
fn take_means(values: &mut [f32], bins: usize) {
    let frames = values.len() / bins.max(1);
    if frames == 0 {
        return;
    }
    let mut sums = vec![0.0_f64; bins];
    for row in values.chunks(bins) {
        for (sum, &value) in sums.iter_mut().zip(row) {
            *sum += f64::from(value);
        }
    }
    let means: Vec<f32> = sums
        .iter()
        .map(|sum| (sum / frames as f64) as f32)
        .collect();
    for row in values.chunks_mut(bins) {
        for (value, mean) in row.iter_mut().zip(&means) {
            *value -= mean;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------------------------
    // The bounds of this file. Those marked GUESS were written without the tests having run.
    // -----------------------------------------------------------------------------------------

    /// How far the mean of a bin over the frames may be from 0 once it is taken away. GUESS.
    const MEAN: f32 = 1e-4;

    /// The least that some value of a rising tone's bank must lie from its bin's mean (the tone
    /// passes through the low bins and leaves them, a difference of several units of the
    /// natural log). GUESS.
    const SPREAD: f32 = 0.1;

    /// A second of sound of 16 kHz, of a tone that rises and some noise, the same at every run.
    fn speechlike() -> Vec<f32> {
        let mut state = 0x9e37_79b9_u32;
        (0..16_000_u32)
            .map(|n| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (state >> 8) as f32 / 16_777_216.0 - 0.5;
                let t = f64::from(n) / RATE;
                let tone = (std::f64::consts::TAU * (200.0 + 300.0 * t) * t).sin() as f32;
                0.3 * tone + 0.05 * noise
            })
            .collect()
    }

    #[test]
    fn frames_of_25_ms_are_counted_every_10_ms_within_the_samples() {
        assert_eq!(
            [
                frames(0),
                frames(399),
                frames(400),
                frames(559),
                frames(560)
            ],
            [0, 0, 1, 1, 2]
        );
        assert_eq!(frames(16_000), 98);
        let (values, count) = kaldi(&speechlike(), BINS);
        assert_eq!((count, values.len()), (98, 98 * BINS));
    }

    #[test]
    fn the_mean_of_each_bin_over_the_frames_is_taken_away() {
        let (values, count) = kaldi(&speechlike(), BINS);
        for bin in 0..BINS {
            let sum: f32 = values.iter().skip(bin).step_by(BINS).sum();
            let mean = sum / count as f32;
            assert!(mean.abs() < MEAN, "bin {bin}: {mean}");
        }
        // The bins are not all alike: the tone and the noise give them levels of their own.
        let spread = values
            .iter()
            .fold(0.0_f32, |most, value| most.max(value.abs()));
        assert!(spread > SPREAD, "{spread}");
    }

    #[test]
    fn too_few_samples_for_a_frame_give_no_frames() {
        assert_eq!(kaldi(&[0.1; 399], BINS), (Vec::new(), 0));
        assert_eq!(kaldi(&[], BINS), (Vec::new(), 0));
    }

    #[test]
    fn a_constant_is_the_floor_in_every_frame_and_nothing_once_the_mean_is_gone() {
        let (values, count) = kaldi(&[0.25; 1600], BINS);
        assert_eq!(count, 8);
        assert!(values.iter().all(|&value| value == 0.0), "{values:?}");
    }

    #[test]
    fn the_bins_rise_and_fall_in_mel_and_leave_the_highest_bin_out() {
        let bank = filters(BINS);
        assert_eq!(bank.len(), BINS);
        for (bin, row) in bank.iter().enumerate() {
            assert_eq!(row[FFT / 2], 0.0, "bin {bin}");
            assert_eq!(row[0], 0.0, "bin {bin}: 0 Hz is below 20 Hz");
            assert!(row.iter().all(|&weight| (0.0..=1.0).contains(&weight)));
            assert!(row.iter().any(|&weight| weight > 0.0), "bin {bin}");
        }
        // Each bin peaks above the one before it.
        let peak = |row: &[f32; SPECTRUM]| {
            (0..SPECTRUM)
                .max_by(|&a, &b| row[a].total_cmp(&row[b]))
                .unwrap_or(0)
        };
        for pair in bank.windows(2) {
            assert!(peak(&pair[0]) <= peak(&pair[1]));
        }
    }
}
