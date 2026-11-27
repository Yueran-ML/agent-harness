//! Weighted prediction error (WPE) dereverberation of one channel (video spec §15.2): the late
//! reverberation of each band of a short-time Fourier transform, predicted from the frames a few
//! steps before it, the prediction weighted by the power of what is left, after Nakatani et al.
//! (2010) and Yoshioka and Nakatani (2012), as `nara_wpe` (MIT; read, never copied) does it. The
//! Dialogue Separator takes it away from its dialogue to make the dialogue dry
//! (`server/src/video_ai/sound/process.rs`).
//!
//! In each band of the transform (periodic Blackman windows of `size` samples every `shift`, as
//! `nara_wpe`'s transform has them), frame `Y[t]` is predicted from the `taps` frames
//! `Ỹ[t] = (Y[t − delay], …, Y[t − delay − taps + 1])` (none before the first) by the filter `g`
//! that makes `Σ |Y[t] − gᴴ Ỹ[t]|² / λ[t]` least, where `λ[t]` is the power of what was left,
//! `X[t] = Y[t] − gᴴ Ỹ[t]`, at the iteration before (of `Y` itself at the first): `R g = p`, with
//! `R = Σ Ỹ[t] Ỹ[t]ᴴ / λ[t]` and `p = Σ Ỹ[t] conj(Y[t]) / λ[t]`. The prediction `gᴴ Ỹ[t]` is the
//! late reverberation; what lies nearer than `delay` frames (the direct sound and its early
//! reflections) is kept. The power is held above 10⁻¹⁰ of the largest of its band, so that a
//! silent frame does not weigh without bound, and `R` is solved in `f64` by its Cholesky factors,
//! its diagonal loaded by 10⁻⁹ of its mean; a band that is silent, or whose `R` is not positive
//! even so, predicts nothing.
//!
//! The defaults ([`Options::default`]) are `nara_wpe`'s: taps 10, delay 3, three iterations and
//! frames of 512 samples every 128, which are made for sound at 16 kHz.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "the shares of the work and the phases of the window count samples in floats, far \
              below 2^52, and the bands solved in f64 are given back to the transform in f32"
)]

use std::sync::Arc;

use realfft::num_complex::{Complex32, Complex64};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// What the power of a frame is held above: this share of the largest of its band.
const POWER_FLOOR: f64 = 1e-10;

/// What the diagonal of a band's correlation is loaded by: this share of its mean.
const LOADING: f64 = 1e-9;

/// The least sum of the squared windows over a sample that the inverse transform divides by:
/// a sample that no frame reaches is silence.
const COVERED: f64 = 1e-12;

/// How WPE is run: `nara_wpe`'s defaults by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// How many frames of the past predict a frame: the length of each band's filter.
    pub taps: usize,
    /// How many frames before a frame the latest of those that predict it lies: what is nearer
    /// is kept.
    pub delay: usize,
    /// How many times the weights and the filters are estimated.
    pub iterations: usize,
    /// The samples of a frame of the transform.
    pub size: usize,
    /// The samples from one frame to the next.
    pub shift: usize,
}

impl Default for Options {
    /// Taps 10, delay 3, three iterations, frames of 512 samples every 128 (`nara_wpe`'s).
    fn default() -> Options {
        Options {
            taps: 10,
            delay: 3,
            iterations: 3,
            size: 512,
            shift: 128,
        }
    }
}

impl Options {
    /// Whether these options predict anything: a filter of one tap at least, estimated once at
    /// least, on frames of two samples at least, each shifted by one at least and by its size at
    /// most.
    fn predicts(self) -> bool {
        self.taps > 0
            && self.iterations > 0
            && self.size >= 2
            && self.shift > 0
            && self.shift <= self.size
    }
}

/// `samples` (one channel) without their late reverberation: `samples` less their
/// [`reverberation`], as long as they are.
#[must_use]
pub fn dereverb(samples: &[f32], options: Options) -> Vec<f32> {
    let late =
        reverberation(samples, options, &mut |_| true).unwrap_or_else(|| vec![0.0; samples.len()]);
    samples
        .iter()
        .zip(&late)
        .map(|(sample, tail)| sample - tail)
        .collect()
}

/// The late reverberation of `samples` (one channel, at a rate that `options` suit), as long as
/// they are: what WPE predicts of each frame from the frames `delay` and more before it. `going`
/// is told the share of the work done after each band (0..1) and stops it where it answers
/// false: none is given then. Options that predict nothing give silence.
#[must_use]
pub fn reverberation(
    samples: &[f32],
    options: Options,
    going: &mut dyn FnMut(f64) -> bool,
) -> Option<Vec<f32>> {
    if samples.is_empty() || !options.predicts() {
        return Some(vec![0.0; samples.len()]);
    }
    let transform = Stft::new(options.size, options.shift);
    let mut bands = transform.forward(samples);
    let count = bands.count();
    for band in 0..count {
        let late = predicted(bands.band(band), options);
        bands.band_mut(band).copy_from_slice(&late);
        if !going(share(band + 1, count)) {
            return None;
        }
    }
    Some(transform.inverse(&bands, samples.len()))
}

/// The short-time Fourier transform of one size and shift, both ways: periodic Blackman windows;
/// the signal led by `size − shift` samples of silence and followed by as many as its last frame
/// needs, so that every sample of it lies in `size / shift` frames; the inverse adds the frames,
/// windowed again, and divides each sample by the sum of the squared windows over it, so that the
/// inverse of the forward is the signal.
struct Stft {
    size: usize,
    shift: usize,
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
}

/// The bands of a transform: of each bin, its frames (`values[bin · frames + frame]`).
struct Bands {
    frames: usize,
    values: Vec<Complex64>,
}

impl Bands {
    /// How many bands there are.
    fn count(&self) -> usize {
        self.values.len().checked_div(self.frames).unwrap_or(0)
    }

    /// The frames of band `bin`.
    fn band(&self, bin: usize) -> &[Complex64] {
        &self.values[bin * self.frames..(bin + 1) * self.frames]
    }

    /// The frames of band `bin`, to be written.
    fn band_mut(&mut self, bin: usize) -> &mut [Complex64] {
        &mut self.values[bin * self.frames..(bin + 1) * self.frames]
    }
}

impl Stft {
    /// The transform of frames of `size` samples every `shift` (`size ≥ 2`, `1 ≤ shift ≤ size`).
    fn new(size: usize, shift: usize) -> Stft {
        let mut planner = RealFftPlanner::<f32>::new();
        Stft {
            size,
            shift,
            window: blackman(size),
            forward: planner.plan_fft_forward(size),
            inverse: planner.plan_fft_inverse(size),
        }
    }

    /// The silence that leads the signal: `size − shift` samples.
    fn lead(&self) -> usize {
        self.size - self.shift
    }

    /// How many frames a signal of `len` samples takes.
    fn frames(&self, len: usize) -> usize {
        (self.lead() + len).div_ceil(self.shift)
    }

    /// The bins of a frame: `size / 2 + 1`.
    fn bins(&self) -> usize {
        self.size / 2 + 1
    }

    /// The bands of `samples`.
    fn forward(&self, samples: &[f32]) -> Bands {
        let (frames, bins, lead) = (self.frames(samples.len()), self.bins(), self.lead());
        let mut values = vec![Complex64::default(); bins * frames];
        let mut signal = vec![0.0_f32; self.size];
        let mut spectrum = vec![Complex32::default(); bins];
        let mut scratch = vec![Complex32::default(); self.forward.get_scratch_len()];
        for frame in 0..frames {
            let start = frame * self.shift;
            for (index, (value, weight)) in signal.iter_mut().zip(&self.window).enumerate() {
                let sample = (start + index)
                    .checked_sub(lead)
                    .and_then(|at| samples.get(at))
                    .copied()
                    .unwrap_or(0.0);
                *value = sample * weight;
            }
            let done = self
                .forward
                .process_with_scratch(&mut signal, &mut spectrum, &mut scratch);
            debug_assert!(done.is_ok(), "the lengths are those that were planned");
            for (bin, value) in spectrum.iter().enumerate() {
                values[bin * frames + frame] =
                    Complex64::new(f64::from(value.re), f64::from(value.im));
            }
        }
        Bands { frames, values }
    }

    /// The signal of `bands`, its first `len` samples.
    fn inverse(&self, bands: &Bands, len: usize) -> Vec<f32> {
        let (frames, bins, lead) = (bands.frames, self.bins(), self.lead());
        let total = frames.saturating_sub(1) * self.shift + self.size;
        let mut sum = vec![0.0_f64; total];
        let mut covered = vec![0.0_f64; total];
        let mut spectrum = vec![Complex32::default(); bins];
        let mut signal = vec![0.0_f32; self.size];
        let mut scratch = vec![Complex32::default(); self.inverse.get_scratch_len()];
        let scale = 1.0 / self.size as f64;
        for frame in 0..frames {
            for (bin, value) in spectrum.iter_mut().enumerate() {
                let band = bands.values[bin * frames + frame];
                *value = Complex32::new(band.re as f32, band.im as f32);
            }
            // The spectrum of a real signal is real at its first bin and, of an even size, at
            // its last.
            spectrum[0].im = 0.0;
            if self.size.is_multiple_of(2) {
                spectrum[bins - 1].im = 0.0;
            }
            let done = self
                .inverse
                .process_with_scratch(&mut spectrum, &mut signal, &mut scratch);
            debug_assert!(
                done.is_ok(),
                "the lengths are those that were planned and the edges are real"
            );
            let start = frame * self.shift;
            for (index, (value, weight)) in signal.iter().zip(&self.window).enumerate() {
                let weight = f64::from(*weight);
                sum[start + index] += f64::from(*value) * scale * weight;
                covered[start + index] += weight * weight;
            }
        }
        (lead..lead + len)
            .map(|at| {
                if covered[at] > COVERED {
                    (sum[at] / covered[at]) as f32
                } else {
                    0.0
                }
            })
            .collect()
    }
}

/// The periodic Blackman window of `size` samples: `0.42 − 0.5 cos(2πn / size) + 0.08 cos(4πn /
/// size)`.
fn blackman(size: usize) -> Vec<f32> {
    let step = std::f64::consts::TAU / size as f64;
    (0..size)
        .map(|index| {
            let phase = step * index as f64;
            (0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos()) as f32
        })
        .collect()
}

/// What WPE predicts of each frame of the band `observed`: its late reverberation.
fn predicted(observed: &[Complex64], options: Options) -> Vec<Complex64> {
    let mut prediction = vec![Complex64::default(); observed.len()];
    let mut left = observed.to_vec();
    for _ in 0..options.iterations {
        let weights = inverse_power(&left);
        let Some(filter) = filter_of(observed, &weights, options) else {
            break;
        };
        predict(observed, &filter, options.delay, &mut prediction);
        for ((kept, now), late) in left.iter_mut().zip(observed).zip(&prediction) {
            *kept = now - late;
        }
    }
    prediction
}

/// The weight of each frame of a band: the inverse of the power of what is left of it, the power
/// held above [`POWER_FLOOR`] of the largest of the band.
fn inverse_power(left: &[Complex64]) -> Vec<f64> {
    let largest = left.iter().map(Complex64::norm_sqr).fold(0.0, f64::max);
    let floor = (largest * POWER_FLOOR).max(f64::MIN_POSITIVE);
    left.iter()
        .map(|value| 1.0 / value.norm_sqr().max(floor))
        .collect()
}

/// The filter of the band `observed` (`taps` values): the solution of `R g = p` over its frames
/// weighted by `weights`; none where `R` is zero or not positive.
fn filter_of(observed: &[Complex64], weights: &[f64], options: Options) -> Option<Vec<Complex64>> {
    let (taps, delay) = (options.taps, options.delay);
    let mut correlation = vec![Complex64::default(); taps * taps];
    let mut cross = vec![Complex64::default(); taps];
    let mut past = vec![Complex64::default(); taps];
    // Before the frame `delay` every frame of the past is silence, and adds nothing.
    for (frame, (now, weight)) in observed.iter().zip(weights).enumerate().skip(delay) {
        for (tap, value) in past.iter_mut().enumerate() {
            *value = frame
                .checked_sub(delay + tap)
                .map_or_else(Complex64::default, |at| observed[at]);
        }
        for row in 0..taps {
            let weighted = past[row] * *weight;
            cross[row] += weighted * now.conj();
            for column in row..taps {
                correlation[row * taps + column] += weighted * past[column].conj();
            }
        }
    }
    // The lower triangle of a Hermitian matrix is the conjugate of its upper one.
    for row in 1..taps {
        for column in 0..row {
            correlation[row * taps + column] = correlation[column * taps + row].conj();
        }
    }
    solve(correlation, &cross, taps)
}

/// The solution of `matrix · x = vector`, `matrix` Hermitian of `n × n` (by rows), its diagonal
/// first loaded by [`LOADING`] of its mean: by its Cholesky factors `L Lᴴ`; none where it is zero,
/// not finite, or not positive even so.
fn solve(mut matrix: Vec<Complex64>, vector: &[Complex64], n: usize) -> Option<Vec<Complex64>> {
    let mean = (0..n).map(|at| matrix[at * n + at].re).sum::<f64>() / n as f64;
    if !mean.is_finite() || mean <= 0.0 {
        return None;
    }
    for at in 0..n {
        matrix[at * n + at].re += mean * LOADING;
    }
    // `L`, in the lower triangle of `factor`, its diagonal real and positive.
    let mut factor = vec![Complex64::default(); n * n];
    for column in 0..n {
        let diagonal = matrix[column * n + column].re
            - (0..column)
                .map(|k| factor[column * n + k].norm_sqr())
                .sum::<f64>();
        if !diagonal.is_finite() || diagonal <= 0.0 {
            return None;
        }
        let root = diagonal.sqrt();
        factor[column * n + column] = Complex64::new(root, 0.0);
        for row in column + 1..n {
            let known: Complex64 = (0..column)
                .map(|k| factor[row * n + k] * factor[column * n + k].conj())
                .sum();
            factor[row * n + column] = (matrix[row * n + column] - known) / root;
        }
    }
    // `L y = vector`, then `Lᴴ x = y`.
    let mut solution = vec![Complex64::default(); n];
    for row in 0..n {
        let known: Complex64 = (0..row).map(|k| factor[row * n + k] * solution[k]).sum();
        solution[row] = (vector[row] - known) / factor[row * n + row].re;
    }
    for row in (0..n).rev() {
        let known: Complex64 = (row + 1..n)
            .map(|k| factor[k * n + row].conj() * solution[k])
            .sum();
        solution[row] = (solution[row] - known) / factor[row * n + row].re;
    }
    Some(solution)
}

/// The prediction of each frame of `observed` by `filter`: `Σ conj(g[k]) · Y[t − delay − k]`.
fn predict(
    observed: &[Complex64],
    filter: &[Complex64],
    delay: usize,
    prediction: &mut [Complex64],
) {
    for (frame, late) in prediction.iter_mut().enumerate() {
        *late = filter
            .iter()
            .enumerate()
            .filter_map(|(tap, value)| {
                frame
                    .checked_sub(delay + tap)
                    .map(|at| value.conj() * observed[at])
            })
            .sum();
    }
}

/// `done` of `whole`, as a share 0..1.
fn share(done: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        done as f64 / whole as f64
    }
}

#[cfg(test)]
mod tests {
    //! The bounds of these tests are guesses until they run, all in this table:
    //!
    //! | bound | value | what it bounds |
    //! |---|---|---|
    //! | [`TAIL_CUT_DB`] | 10 | the least that WPE takes off the tails of bursts through a feedback comb |
    //! | [`SOURCE_KEPT_DB`] | 10 | the least that what WPE leaves lies off the source, below the source |
    //! | [`NOISE_KEPT_DB`] | 1 | the most that the energy of white noise of no reverberation changes |
    //! | [`ROUND_TRIP`] | 1e-4 | the most that a sample changes through the transform and back |
    //! | [`PREDICTION_ERROR`] | 1e-3 | the most energy, as a share, of the error of a band's prediction |

    use realfft::num_complex::Complex64;

    use super::{dereverb, predicted, reverberation, Options, Stft};

    /// The least that WPE takes off the tails (dB; a guess until it runs).
    const TAIL_CUT_DB: f64 = 10.0;
    /// The least that what WPE leaves lies off the source, below the source (dB; a guess).
    const SOURCE_KEPT_DB: f64 = 10.0;
    /// The most that the energy of white noise changes (dB; a guess).
    const NOISE_KEPT_DB: f64 = 1.0;
    /// The most that a sample changes through the transform and back (a guess).
    const ROUND_TRIP: f32 = 1e-4;
    /// The most energy of the error of a band's prediction, as a share of the prediction's (a
    /// guess).
    const PREDICTION_ERROR: f64 = 1e-3;

    /// The rate of the sounds of these tests, for which `nara_wpe`'s defaults are made.
    const RATE: usize = 16_000;
    /// The first burst begins at 100 ms.
    const FIRST: usize = 1_600;
    /// A burst lasts 50 ms.
    const BURST: usize = 800;
    /// A burst begins every 600 ms.
    const EVERY: usize = 9_600;
    /// The tail of a burst is measured from 30 ms after it ends …
    const TAIL_FROM: usize = 480;
    /// … to 300 ms after it ends.
    const TAIL_TO: usize = 4_800;
    /// The comb's delay, 40 ms: five shifts of 128 samples.
    const COMB: usize = 640;
    /// The comb's feedback.
    const FEEDBACK: f32 = 0.6;

    /// White noise of `len` samples in −1..1, the same for the same `seed` (xorshift).
    fn noise(len: usize, seed: u32) -> Vec<f32> {
        let mut state = seed.max(1);
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                f32::from(u16::try_from(state >> 16).unwrap_or(0)) / 32_768.0 - 1.0
            })
            .collect()
    }

    /// `len` samples of silence with bursts of white noise of [`BURST`] samples, one every
    /// [`EVERY`] from [`FIRST`].
    fn bursts(len: usize) -> Vec<f32> {
        let noise = noise(len, 7);
        (0..len)
            .map(|at| {
                if at >= FIRST && (at - FIRST) % EVERY < BURST {
                    noise[at]
                } else {
                    0.0
                }
            })
            .collect()
    }

    /// `source` through a feedback comb: `y[n] = s[n] + gain · y[n − delay]`.
    fn comb(source: &[f32], delay: usize, gain: f32) -> Vec<f32> {
        let mut out = source.to_vec();
        for at in delay..out.len() {
            out[at] += gain * out[at - delay];
        }
        out
    }

    /// The energy of `samples`.
    fn energy(samples: &[f32]) -> f64 {
        samples
            .iter()
            .map(|sample| f64::from(*sample).powi(2))
            .sum()
    }

    /// The energy of `samples` over the tails of the bursts of [`bursts`]: from [`TAIL_FROM`] to
    /// [`TAIL_TO`] samples after each burst ends.
    fn tail_energy(samples: &[f32]) -> f64 {
        let mut total = 0.0;
        let mut start = FIRST;
        while start < samples.len() {
            let from = start + BURST + TAIL_FROM;
            let to = (start + BURST + TAIL_TO).min(samples.len());
            total += energy(samples.get(from..to).unwrap_or_default());
            start += EVERY;
        }
        total
    }

    fn decibels(ratio: f64) -> f64 {
        10.0 * ratio.log10()
    }

    #[test]
    fn wpe_shortens_the_reverberant_tails_of_bursts_and_keeps_their_source() {
        // The comb's delay is five shifts of the transform, so that in every band each frame is
        // the source's plus 0.6 of the frame five before it: a prediction that the filter (of the
        // frames 3 to 12 before) holds.
        let source = bursts(3 * RATE);
        let wet = comb(&source, COMB, FEEDBACK);
        let dry = dereverb(&wet, Options::default());
        assert_eq!(dry.len(), wet.len());
        let cut = decibels(tail_energy(&dry) / tail_energy(&wet));
        assert!(cut < -TAIL_CUT_DB, "the tails lost only {cut:.1} dB");
        let off: Vec<f32> = dry
            .iter()
            .zip(&source)
            .map(|(left, given)| left - given)
            .collect();
        let kept = decibels(energy(&off) / energy(&source));
        assert!(
            kept < -SOURCE_KEPT_DB,
            "what is left lies {kept:.1} dB off the source"
        );
    }

    #[test]
    fn wpe_keeps_white_noise_that_has_no_reverberation() {
        let noise = noise(2 * RATE, 11);
        let dry = dereverb(&noise, Options::default());
        let change = decibels(energy(&dry) / energy(&noise));
        assert!(
            change.abs() < NOISE_KEPT_DB,
            "white noise changed by {change:.2} dB"
        );
    }

    #[test]
    fn the_prediction_of_a_band_is_the_echo_of_the_frame_five_before() {
        // One band whose frames are a sparse source's plus 0.6 of the frame five before.
        let values = noise(800, 5);
        let source: Vec<Complex64> = (0..400)
            .map(|frame| {
                if frame % 50 < 4 {
                    Complex64::new(
                        f64::from(values[2 * frame]),
                        f64::from(values[2 * frame + 1]),
                    )
                } else {
                    Complex64::default()
                }
            })
            .collect();
        let mut observed = source.clone();
        for frame in 5..observed.len() {
            observed[frame] = source[frame] + observed[frame - 5] * 0.6;
        }
        let prediction = predicted(&observed, Options::default());
        let (mut error, mut echo) = (0.0, 0.0);
        for frame in 5..observed.len() {
            let expected = observed[frame - 5] * 0.6;
            error += (prediction[frame] - expected).norm_sqr();
            echo += expected.norm_sqr();
        }
        assert!(
            error < PREDICTION_ERROR * echo,
            "the prediction is off by {error} of {echo}"
        );
    }

    #[test]
    fn the_transform_and_its_inverse_give_the_samples_back() {
        // 5000 samples: not a whole number of shifts, so that the last frame runs past them.
        let samples = noise(5_000, 3);
        let transform = Stft::new(512, 128);
        let back = transform.inverse(&transform.forward(&samples), samples.len());
        assert_eq!(back.len(), samples.len());
        let worst = samples
            .iter()
            .zip(&back)
            .map(|(sample, again)| (sample - again).abs())
            .fold(0.0, f32::max);
        assert!(worst < ROUND_TRIP, "a sample changed by {worst}");
    }

    #[test]
    fn silence_has_no_reverberation_and_no_sound_gives_none() {
        assert_eq!(
            dereverb(&[0.0; 1_000], Options::default()),
            [0.0_f32; 1_000]
        );
        assert_eq!(dereverb(&[], Options::default()), [] as [f32; 0]);
    }

    #[test]
    fn options_of_no_taps_or_no_iterations_find_no_reverberation() {
        let samples = noise(2_000, 9);
        for options in [
            Options {
                taps: 0,
                ..Options::default()
            },
            Options {
                iterations: 0,
                ..Options::default()
            },
            Options {
                shift: 0,
                ..Options::default()
            },
        ] {
            assert_eq!(dereverb(&samples, options), samples);
        }
    }

    #[test]
    fn wpe_stops_where_it_is_told_to_and_gives_nothing() {
        let samples = noise(4_000, 5);
        let mut asked = 0;
        let found = reverberation(&samples, Options::default(), &mut |_| {
            asked += 1;
            asked < 3
        });
        assert_eq!(found, None);
        assert_eq!(asked, 3);
    }

    #[test]
    fn the_defaults_are_those_of_nara_wpe() {
        assert_eq!(
            Options::default(),
            Options {
                taps: 10,
                delay: 3,
                iterations: 3,
                size: 512,
                shift: 128
            }
        );
    }
}
