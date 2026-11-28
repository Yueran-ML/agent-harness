//! The short-time transform of Fourier of a signal and its inverse (§8.3 of the video AI spec):
//! frames of `n_fft` samples every `hop`, each multiplied by a window and transformed into its
//! `n_fft / 2 + 1` bins; and back, the inverse of each frame multiplied by the window again,
//! overlapped by the hop, added, and divided by the sum of the squared windows over each sample,
//! so that the inverse of the forward transform is the signal again wherever a window covers it.
//!
//! A centred transform takes a signal as `torch.stft` does with `center=True`: `n_fft / 2`
//! samples are laid before and after it by reflection (the edge sample is not repeated: the one
//! before the first is the second), so that frame `t` is centred on sample `t · hop`. A
//! transform that is not centred starts its first frame at the first sample and leaves out what
//! a whole frame does not reach at the end.
//!
//! The forward transform is the plain sum, X\[k\] = Σ x\[n\]·e^(−2πikn/N), with no scale; the
//! inverse divides by N.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

pub use rustfft::num_complex::Complex32;

/// The window that each frame is multiplied by, of the frame's length N.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Window {
    /// The periodic Hann window, ½ − ½·cos(2πn/N), as `torch.hann_window` makes it: the window
    /// of Whisper, Beat This, Spleeter and UVR.
    Hann,
    /// Kaldi's: the symmetric Hann window, ½ − ½·cos(2πn/(N − 1)), to the power 0.85.
    Povey,
    /// `DeepFilterNet`'s power-complementary window, sin(π/2 · sin²(π(n + ½)/N)): the squares of
    /// the window and of the same window half a length later add up to 1.
    Vorbis,
}

impl Window {
    /// The `length` weights of the window.
    #[must_use]
    pub fn coefficients(self, length: usize) -> Vec<f32> {
        let n = length as f64;
        (0..length)
            .map(|index| {
                let i = index as f64;
                let weight = match self {
                    Window::Hann => 0.5 - 0.5 * (TAU * i / n).cos(),
                    Window::Povey if length > 1 => (0.5 - 0.5 * (TAU * i / (n - 1.0)).cos())
                        .max(0.0)
                        .powf(0.85),
                    Window::Povey => 1.0,
                    Window::Vorbis => {
                        let sine = (PI * (i + 0.5) / n).sin();
                        (FRAC_PI_2 * sine * sine).sin()
                    }
                };
                weight as f32
            })
            .collect()
    }
}

/// A short-time transform of Fourier of one frame length, hop and window: planned once, both
/// ways, and used for any number of signals, from any thread.
#[derive(Clone)]
pub struct Stft {
    n_fft: usize,
    hop: usize,
    centre: bool,
    shape: Window,
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
}

impl std::fmt::Debug for Stft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stft")
            .field("n_fft", &self.n_fft)
            .field("hop", &self.hop)
            .field("window", &self.shape)
            .field("centre", &self.centre)
            .finish_non_exhaustive()
    }
}

impl Stft {
    /// Plans the transforms of frames of `n_fft` samples every `hop`, each multiplied by
    /// `window`, centred where `centre` says (see the module). An `n_fft` or a `hop` of 0 is
    /// taken as 1.
    #[must_use]
    pub fn new(n_fft: usize, hop: usize, window: Window, centre: bool) -> Stft {
        let n_fft = n_fft.max(1);
        let mut planner = RealFftPlanner::<f32>::new();
        Stft {
            n_fft,
            hop: hop.max(1),
            centre,
            shape: window,
            window: window.coefficients(n_fft),
            forward: planner.plan_fft_forward(n_fft),
            inverse: planner.plan_fft_inverse(n_fft),
        }
    }

    /// The bins of the spectrum of a frame: `n_fft / 2 + 1`.
    #[must_use]
    pub fn bins(&self) -> usize {
        self.n_fft / 2 + 1
    }

    /// The frames that [`Stft::forward`] gives of a signal of `samples` samples: 1 +
    /// `samples / hop` of a centred transform (of an even `n_fft`), 1 + (`samples` − `n_fft`) /
    /// `hop` of one that is not centred where a whole frame fits and none where it does not;
    /// none of no samples.
    #[must_use]
    pub fn frames(&self, samples: usize) -> usize {
        if samples == 0 {
            return 0;
        }
        let padded = samples + 2 * self.pad();
        if padded < self.n_fft {
            0
        } else {
            1 + (padded - self.n_fft) / self.hop
        }
    }

    /// The spectra of the frames of `samples`, frame by frame, each of [`Stft::bins`] complex
    /// numbers.
    #[must_use]
    pub fn forward(&self, samples: &[f32]) -> Vec<Vec<Complex32>> {
        let count = self.frames(samples.len());
        let pad = self.pad() as isize;
        let mut frame = self.forward.make_input_vec();
        let mut scratch = self.forward.make_scratch_vec();
        let mut spectra = Vec::with_capacity(count);
        for index in 0..count {
            self.windowed(samples, (index * self.hop) as isize - pad, &mut frame);
            let mut spectrum = self.forward.make_output_vec();
            let done = self
                .forward
                .process_with_scratch(&mut frame, &mut spectrum, &mut scratch);
            debug_assert!(done.is_ok(), "the lengths are those of the plan");
            spectra.push(spectrum);
        }
        spectra
    }

    /// The signal of `frames`, each the spectrum of a frame (one shorter than [`Stft::bins`] is
    /// taken as zeros beyond its end, one longer is cut): the inverse of each multiplied by the
    /// window, laid `hop` samples after the one before, added, and divided at each sample by the
    /// sum of the squared windows over it where that sum is not 0. `length` samples from the
    /// first of the signal (after the padding of a centred transform); zeros where no frame
    /// reaches.
    #[must_use]
    pub fn inverse(&self, frames: &[Vec<Complex32>], length: usize) -> Vec<f32> {
        if frames.is_empty() {
            return vec![0.0; length];
        }
        let pad = self.pad();
        let covered = (frames.len() - 1) * self.hop + self.n_fft;
        let total = covered.max(length + pad);
        let mut sums = vec![0.0_f32; total];
        let mut squares = vec![0.0_f32; total];
        let mut spectrum = self.inverse.make_input_vec();
        let mut signal = self.inverse.make_output_vec();
        let mut scratch = self.inverse.make_scratch_vec();
        let scale = 1.0 / self.n_fft as f32;
        for (index, frame) in frames.iter().enumerate() {
            spectrum.fill(Complex32::default());
            for (bin, value) in spectrum.iter_mut().zip(frame) {
                *bin = *value;
            }
            // The edges of the spectrum of a real signal are real.
            if let Some(first) = spectrum.first_mut() {
                first.im = 0.0;
            }
            if self.n_fft.is_multiple_of(2) {
                if let Some(last) = spectrum.last_mut() {
                    last.im = 0.0;
                }
            }
            let done = self
                .inverse
                .process_with_scratch(&mut spectrum, &mut signal, &mut scratch);
            debug_assert!(done.is_ok(), "the lengths are those of the plan");
            let start = index * self.hop;
            let end = start + self.n_fft;
            let laid = sums[start..end].iter_mut().zip(&mut squares[start..end]);
            for ((sum, square), (value, weight)) in laid.zip(signal.iter().zip(&self.window)) {
                *sum += value * scale * weight;
                *square += weight * weight;
            }
        }
        (pad..pad + length)
            .map(|at| match (sums.get(at), squares.get(at)) {
                (Some(&sum), Some(&square)) if square > f32::MIN_POSITIVE => sum / square,
                (Some(&sum), _) => sum,
                _ => 0.0,
            })
            .collect()
    }

    /// The samples laid before and after a centred signal: `n_fft / 2`, or none.
    fn pad(&self) -> usize {
        if self.centre {
            self.n_fft / 2
        } else {
            0
        }
    }

    /// The `n_fft` samples of `samples` from `start` (before its first where it is negative),
    /// reflected at its ends, multiplied by the window, into `frame`.
    fn windowed(&self, samples: &[f32], start: isize, frame: &mut [f32]) {
        let end = start + self.n_fft as isize;
        if start >= 0 && end <= samples.len() as isize {
            let piece = &samples[start as usize..end as usize];
            for ((slot, sample), weight) in frame.iter_mut().zip(piece).zip(&self.window) {
                *slot = sample * weight;
            }
        } else {
            for ((slot, weight), at) in frame.iter_mut().zip(&self.window).zip(start..) {
                *slot = reflected(samples, at) * weight;
            }
        }
    }
}

/// Sample `at` of `samples` (not empty), reflected at both of its ends as often as it takes: the
/// sample before the first is the second, the one after the last the one before the last.
fn reflected(samples: &[f32], at: isize) -> f32 {
    let length = samples.len() as isize;
    if length <= 1 {
        return samples.first().copied().unwrap_or(0.0);
    }
    let period = 2 * (length - 1);
    let folded = at.rem_euclid(period);
    let index = if folded < length {
        folded
    } else {
        period - folded
    };
    samples[index as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------------------------
    // The bounds of this file. Those marked GUESS were written without the tests having run.
    // -----------------------------------------------------------------------------------------

    /// How far a signal may come back from its transform and the inverse (the brief's bound).
    const ROUND_TRIP: f32 = 1e-4;

    /// How far the squares of the power-complementary window and of itself half a length later
    /// may add up from 1. GUESS.
    const COMPLEMENT: f32 = 1e-6;

    /// A signal of `length` samples, of two tones and some noise, the same at every run.
    fn signal(length: usize) -> Vec<f32> {
        let mut state = 0x2545_f491_u32;
        (0..length)
            .map(|n| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (state >> 8) as f32 / 16_777_216.0 - 0.5;
                let t = n as f32;
                0.5 * (t * 0.05).sin() + 0.25 * (t * 0.31).cos() + 0.1 * noise
            })
            .collect()
    }

    #[test]
    fn a_signal_comes_back_from_its_centred_transform_through_each_window() {
        let samples = signal(500);
        for window in [Window::Hann, Window::Povey, Window::Vorbis] {
            let stft = Stft::new(64, 16, window, true);
            let back = stft.inverse(&stft.forward(&samples), samples.len());
            assert_eq!(back.len(), samples.len());
            for (index, (was, is)) in samples.iter().zip(&back).enumerate() {
                assert!(
                    (was - is).abs() < ROUND_TRIP,
                    "{window:?} at {index}: {was} became {is}"
                );
            }
        }
    }

    #[test]
    fn a_transform_that_is_not_centred_gives_back_what_its_windows_cover() {
        let samples = signal(512);
        for window in [Window::Hann, Window::Povey, Window::Vorbis] {
            let stft = Stft::new(64, 16, window, false);
            let spectra = stft.forward(&samples);
            assert_eq!(spectra.len(), 1 + (512 - 64) / 16);
            let back = stft.inverse(&spectra, samples.len());
            // Within a frame of either end every sample lies under four windows.
            for index in 64..512 - 64 {
                let (was, is) = (samples[index], back[index]);
                assert!(
                    (was - is).abs() < ROUND_TRIP,
                    "{window:?} at {index}: {was} became {is}"
                );
            }
        }
    }

    #[test]
    fn frames_are_counted_as_torch_counts_them() {
        let centred = Stft::new(400, 160, Window::Hann, true);
        assert_eq!(centred.bins(), 201);
        assert_eq!(centred.frames(16_000), 101);
        assert_eq!(centred.forward(&vec![0.0; 16_000]).len(), 101);
        assert_eq!(centred.frames(1), 1);
        assert_eq!(centred.frames(0), 0);
        assert_eq!(centred.forward(&[]), Vec::<Vec<Complex32>>::new());
        let plain = Stft::new(400, 160, Window::Hann, false);
        assert_eq!(plain.frames(16_000), 98);
        assert_eq!(plain.frames(400), 1);
        assert_eq!(plain.frames(399), 0);
        assert_eq!(plain.forward(&[0.5; 399]), Vec::<Vec<Complex32>>::new());
    }

    #[test]
    fn a_sine_on_a_bin_is_loudest_in_that_bin() {
        let stft = Stft::new(256, 64, Window::Hann, true);
        let samples: Vec<f32> = (0..2048)
            .map(|n| (TAU * 10.0 * f64::from(n) / 256.0).sin() as f32)
            .collect();
        let spectra = stft.forward(&samples);
        for spectrum in &spectra[4..spectra.len() - 4] {
            assert_eq!(spectrum.len(), 129);
            let loudest = spectrum
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.norm().total_cmp(&b.1.norm()))
                .map(|(bin, _)| bin);
            assert_eq!(loudest, Some(10));
        }
    }

    #[test]
    fn the_windows_have_their_shapes() {
        let hann = Window::Hann.coefficients(8);
        assert_eq!(hann[0], 0.0);
        assert!((hann[4] - 1.0).abs() < COMPLEMENT);
        assert!((hann[2] - 0.5).abs() < COMPLEMENT);
        let povey = Window::Povey.coefficients(9);
        assert_eq!((povey[0], povey[8]), (0.0, 0.0));
        assert!((povey[4] - 1.0).abs() < COMPLEMENT);
        for index in 0..9 {
            assert!((povey[index] - povey[8 - index]).abs() < COMPLEMENT);
        }
        assert_eq!(Window::Povey.coefficients(1), [1.0]);
        let vorbis = Window::Vorbis.coefficients(16);
        for index in 0..8 {
            let sum = vorbis[index] * vorbis[index] + vorbis[index + 8] * vorbis[index + 8];
            assert!((sum - 1.0).abs() < COMPLEMENT, "{index}: {sum}");
        }
        assert_eq!(Window::Hann.coefficients(0), Vec::<f32>::new());
    }

    #[test]
    fn reflection_bounces_at_both_ends() {
        let samples = [0.0, 1.0, 2.0, 3.0];
        let at = |index: isize| reflected(&samples, index);
        assert_eq!(
            [
                at(-3),
                at(-2),
                at(-1),
                at(0),
                at(3),
                at(4),
                at(5),
                at(6),
                at(7)
            ],
            [3.0, 2.0, 1.0, 0.0, 3.0, 2.0, 1.0, 0.0, 1.0]
        );
        assert_eq!(reflected(&[7.0], -5), 7.0);
    }
}
