//! The log-mel spectrograms of the speech and beat models (§8.3 of the video AI spec).
//!
//! - [`whisper`]: Whisper's 128 bands, which Qwen3-ASR takes too (its "whisper128"), as
//!   `WhisperFeatureExtractor` makes them: sound of 16 kHz, frames of 400 samples (25 ms) every
//!   160 (10 ms), centred, the periodic Hann window, the power of each bin, the 128 Slaney
//!   filters of 0..8000 Hz computed as librosa's `filters.mel` computes them ([`slaney_filters`]),
//!   log10 of at least 10⁻¹⁰, the last frame left out, every value raised to at least the
//!   loudest less 8, then (x + 4) / 4.
//! - [`beat_this`]: Beat This's 128 bands at 50 frames a second: sound of 22 050 Hz, frames of
//!   1024 samples every 441, centred, the periodic Hann window, the magnitude of each bin divided
//!   by √1024, the filters of the model's own `mel-filterbank.bin`, then ln(1 + 1000 x).
//!
//! The transforms are planned once for the process and the filters computed once.

use std::sync::OnceLock;

use super::stft::{Stft, Window};

/// The rate of Whisper's sound, in samples a second.
pub const WHISPER_RATE: f64 = 16_000.0;
/// The samples of a frame of Whisper's spectrogram (25 ms), the length of its transform.
pub const WHISPER_FFT: usize = 400;
/// The samples from one frame of Whisper's spectrogram to the next (10 ms).
pub const WHISPER_HOP: usize = 160;
/// The bands of the spectrogram of Whisper large-v3, and of Qwen3-ASR.
pub const WHISPER_MELS: usize = 128;
/// The highest frequency of Whisper's filters, in Hz: half its rate.
const WHISPER_TOP: f64 = 8000.0;
/// The least power of a band, taken before its logarithm.
const WHISPER_LEAST: f32 = 1e-10;
/// How far below the loudest value of a spectrogram (in log10) every other value is raised to.
const WHISPER_RANGE: f32 = 8.0;

/// The rate of Beat This's sound, in samples a second.
pub const BEAT_THIS_RATE: f64 = 22_050.0;
/// The samples of a frame of Beat This's spectrogram, the length of its transform.
pub const BEAT_THIS_FFT: usize = 1024;
/// The samples from one frame of Beat This's spectrogram to the next: 50 frames a second.
pub const BEAT_THIS_HOP: usize = 441;
/// The bands of Beat This's spectrogram, the columns of its filters.
pub const BEAT_THIS_MELS: usize = 128;
/// The bins of a frame of Beat This's transform, the rows of its filters: 1024 / 2 + 1.
pub const BEAT_THIS_BINS: usize = BEAT_THIS_FFT / 2 + 1;
/// What Beat This's bands are multiplied by before ln(1 + x).
const BEAT_THIS_GAIN: f32 = 1000.0;

/// Hz per mel of the Slaney scale below its break.
const SLANEY_LINEAR: f64 = 200.0 / 3.0;
/// Where the Slaney scale turns from linear to logarithmic, in Hz.
const SLANEY_BREAK: f64 = 1000.0;

/// Whisper's transform and filters, made once.
static WHISPER: OnceLock<Front> = OnceLock::new();
/// Beat This's transform, planned once.
static BEAT_THIS: OnceLock<Stft> = OnceLock::new();

/// Whisper's (and Qwen3-ASR's) log-mel spectrogram of `samples` (mono, 16 kHz, −1..1), laid out
/// `[128][frames]`: band by band, each the frames in order; and the frames.
///
/// `frames`: the samples are first cut, or padded with silence (zeros), to `frames × 160`, so
/// that the result has exactly that many frames, its padding the log of silence raised as every
/// other value is (Whisper's 30 s are `Some(3000)`). None: as many frames as the samples give,
/// `samples / 160` (the centred transform's last frame left out, as Whisper leaves it).
#[must_use]
pub fn whisper(samples: &[f32], frames: Option<usize>) -> (Vec<f32>, usize) {
    let fitted;
    let signal = match frames {
        Some(frames) => {
            fitted = fitted_to(samples, frames * WHISPER_HOP);
            fitted.as_slice()
        }
        None => samples,
    };
    let front = whisper_front();
    let spectra = front.stft.forward(signal);
    let count = spectra.len().saturating_sub(1);
    let mut values = vec![0.0_f32; WHISPER_MELS * count];
    let mut power = vec![0.0_f32; front.stft.bins()];
    for (frame, spectrum) in spectra.iter().take(count).enumerate() {
        for (value, bin) in power.iter_mut().zip(spectrum) {
            *value = bin.norm_sqr();
        }
        for band in 0..WHISPER_MELS {
            let energy = front.bank.band(band, &power);
            values[band * count + frame] = energy.max(WHISPER_LEAST).log10();
        }
    }
    let loudest = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let floor = loudest - WHISPER_RANGE;
    for value in &mut values {
        *value = (value.max(floor) + 4.0) / 4.0;
    }
    (values, count)
}

/// Beat This's log-mel spectrogram of `samples` (mono, 22 050 Hz, −1..1), laid out
/// `[frames][128]`: frame by frame, each its bands; and the frames, 1 + `samples / 441`.
///
/// `filters` are the model's `mel-filterbank.bin` read as floats (little-endian), laid out
/// `[513][128]`: for each bin of the transform, its weight in each band. Filters that hold fewer
/// rows weigh the bins beyond them as nothing.
#[must_use]
pub fn beat_this(samples: &[f32], filters: &[f32]) -> (Vec<f32>, usize) {
    let stft =
        BEAT_THIS.get_or_init(|| Stft::new(BEAT_THIS_FFT, BEAT_THIS_HOP, Window::Hann, true));
    let spectra = stft.forward(samples);
    let rows = filters.as_chunks::<BEAT_THIS_MELS>().0;
    let scale = 1.0 / (BEAT_THIS_FFT as f32).sqrt();
    let mut values = Vec::with_capacity(spectra.len() * BEAT_THIS_MELS);
    for spectrum in &spectra {
        let mut bands = [0.0_f32; BEAT_THIS_MELS];
        for (bin, row) in spectrum.iter().zip(rows) {
            let magnitude = bin.norm() * scale;
            for (band, weight) in bands.iter_mut().zip(row) {
                *band += magnitude * weight;
            }
        }
        values.extend(bands.iter().map(|band| (BEAT_THIS_GAIN * band).ln_1p()));
    }
    (values, spectra.len())
}

/// The mel filters of the Slaney scale for a transform of `n_fft` samples of sound of `rate`,
/// as librosa's `filters.mel` (with `htk=False`, `norm="slaney"`) computes them: `mels`
/// triangles between `mels + 2` frequencies spaced evenly in mel from `low` to `high` Hz, each
/// rising from its first frequency to its second and falling to its third, weighed by the bins'
/// frequencies (bin k at k · `rate` / `n_fft`) and scaled by 2 / (third − first) so that each
/// covers an area of 1 over frequency. Laid out `[mels][n_fft / 2 + 1]`.
#[must_use]
pub fn slaney_filters(rate: f64, n_fft: usize, mels: usize, low: f64, high: f64) -> Vec<f32> {
    let bins = n_fft / 2 + 1;
    let first = slaney_mel(low);
    let step = (slaney_mel(high) - first) / (mels + 1) as f64;
    let edges: Vec<f64> = (0..mels + 2)
        .map(|index| slaney_hz(first + step * index as f64))
        .collect();
    let mut weights = vec![0.0_f32; mels * bins];
    for (row, corners) in weights.chunks_mut(bins).zip(edges.windows(3)) {
        let (left, middle, right) = (corners[0], corners[1], corners[2]);
        let scale = 2.0 / (right - left);
        for (bin, weight) in row.iter_mut().enumerate() {
            let hz = bin as f64 * rate / n_fft as f64;
            let rising = (hz - left) / (middle - left);
            let falling = (right - hz) / (right - middle);
            *weight = (rising.min(falling).max(0.0) * scale) as f32;
        }
    }
    weights
}

/// The mel of `hz` on the Slaney scale: linear below 1 kHz (200/3 Hz a mel), logarithmic above
/// (27 mels for each factor of 6.4).
fn slaney_mel(hz: f64) -> f64 {
    if hz >= SLANEY_BREAK {
        SLANEY_BREAK / SLANEY_LINEAR + (hz / SLANEY_BREAK).ln() / slaney_log_step()
    } else {
        hz / SLANEY_LINEAR
    }
}

/// The frequency in Hz of `mel` on the Slaney scale: the inverse of [`slaney_mel`].
fn slaney_hz(mel: f64) -> f64 {
    let at_break = SLANEY_BREAK / SLANEY_LINEAR;
    if mel >= at_break {
        SLANEY_BREAK * (slaney_log_step() * (mel - at_break)).exp()
    } else {
        mel * SLANEY_LINEAR
    }
}

/// The natural logarithm of the factor of frequency of one mel above the break: ln(6.4) / 27.
fn slaney_log_step() -> f64 {
    6.4_f64.ln() / 27.0
}

/// `samples` cut, or padded with zeros, to `length`.
fn fitted_to(samples: &[f32], length: usize) -> Vec<f32> {
    let mut fitted = samples[..samples.len().min(length)].to_vec();
    fitted.resize(length, 0.0);
    fitted
}

/// A transform and the filters of its bins.
struct Front {
    stft: Stft,
    bank: Bank,
}

/// Whisper's transform and filters, made the first time they are asked for.
fn whisper_front() -> &'static Front {
    WHISPER.get_or_init(|| {
        let stft = Stft::new(WHISPER_FFT, WHISPER_HOP, Window::Hann, true);
        let filters = slaney_filters(WHISPER_RATE, WHISPER_FFT, WHISPER_MELS, 0.0, WHISPER_TOP);
        let bank = Bank::new(filters, stft.bins());
        Front { stft, bank }
    })
}

/// Filters laid out `[bands][bins]`, with the bins where each is not zero, so that a band is
/// summed over its own bins only.
struct Bank {
    weights: Vec<f32>,
    bins: usize,
    /// The first bin and the end of the bins of each band that are not zero.
    spans: Vec<(usize, usize)>,
}

impl Bank {
    fn new(weights: Vec<f32>, bins: usize) -> Bank {
        let bins = bins.max(1);
        let spans = weights
            .chunks(bins)
            .map(|row| {
                let first = row.iter().position(|&weight| weight != 0.0).unwrap_or(0);
                let end = row
                    .iter()
                    .rposition(|&weight| weight != 0.0)
                    .map_or(0, |last| last + 1);
                (first, end.max(first))
            })
            .collect();
        Bank {
            weights,
            bins,
            spans,
        }
    }

    /// Band `band` of the `power` of a frame's bins: the sum of its weights times the power.
    fn band(&self, band: usize, power: &[f32]) -> f32 {
        let (first, end) = self.spans[band];
        let row = &self.weights[band * self.bins..(band + 1) * self.bins];
        row[first..end]
            .iter()
            .zip(&power[first..end])
            .map(|(weight, value)| weight * value)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    // -----------------------------------------------------------------------------------------
    // The bounds of this file. Those marked GUESS were written without the tests having run.
    // -----------------------------------------------------------------------------------------

    /// How far a value of silence may be from (log10(10⁻¹⁰) + 4) / 4 = −1.5, and a padded frame
    /// from the floor of its spectrogram. GUESS.
    const SILENCE: f32 = 1e-5;

    /// How far the area of a Slaney filter, summed over bins of 1 Hz, may be from 1. GUESS (the
    /// narrowest filter spans about 47 bins, which the sum misses by about 0.2 %).
    const AREA: f64 = 1e-2;

    /// How far Beat This's band of a sine may be from ln(1 + 1000 · its magnitude), as a share.
    /// GUESS.
    const BAND: f32 = 1e-3;

    /// A sine of `hz` and `amplitude` sampled `count` times at `rate`.
    fn sine(hz: f64, amplitude: f64, rate: f64, count: usize) -> Vec<f32> {
        (0..count)
            .map(|n| (amplitude * (TAU * hz * n as f64 / rate).sin()) as f32)
            .collect()
    }

    /// The band of the largest value of frame `frame` of a Whisper spectrogram of `frames`.
    fn loudest_band(values: &[f32], frames: usize, frame: usize) -> usize {
        (0..WHISPER_MELS)
            .max_by(|&a, &b| values[a * frames + frame].total_cmp(&values[b * frames + frame]))
            .unwrap_or(WHISPER_MELS)
    }

    #[test]
    fn whisper_of_silence_is_the_log_of_its_least_power_everywhere() {
        let (values, frames) = whisper(&vec![0.0; 16_000], None);
        assert_eq!(frames, 100);
        assert_eq!(values.len(), WHISPER_MELS * 100);
        for value in values {
            assert!((value + 1.5).abs() < SILENCE, "{value}");
        }
    }

    #[test]
    fn whisper_of_a_sine_of_one_kilohertz_is_loudest_in_its_band() {
        let (values, frames) = whisper(&sine(1000.0, 0.5, WHISPER_RATE, 16_000), None);
        assert_eq!(frames, 100);
        // 1 kHz is bin 25 of 40 Hz; the filter that weighs it most is band 42, whose middle is
        // at 1005.6 Hz, the nearest middle to 1 kHz.
        let filters = slaney_filters(WHISPER_RATE, WHISPER_FFT, WHISPER_MELS, 0.0, WHISPER_TOP);
        let weighs_most = (0..WHISPER_MELS)
            .max_by(|&a, &b| filters[a * 201 + 25].total_cmp(&filters[b * 201 + 25]))
            .unwrap_or(WHISPER_MELS);
        assert_eq!(weighs_most, 42);
        for frame in [10, 50, 90] {
            assert_eq!(loudest_band(&values, frames, frame), 42, "frame {frame}");
        }
    }

    #[test]
    fn whisper_cuts_or_pads_the_samples_to_the_frames_asked() {
        let samples = sine(1000.0, 0.5, WHISPER_RATE, 16_000);
        let (whole, _) = whisper(&samples, None);
        let (padded, frames) = whisper(&samples, Some(200));
        assert_eq!((frames, padded.len()), (200, WHISPER_MELS * 200));
        let loudest = padded.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        for band in 0..WHISPER_MELS {
            // The frames that the sound reaches are those of the samples alone.
            for frame in 0..90 {
                let (was, is) = (whole[band * 100 + frame], padded[band * 200 + frame]);
                assert!((was - is).abs() < SILENCE, "band {band}, frame {frame}");
            }
            // From frame 102 on, a frame holds silence alone: the floor, the loudest less 2.
            for frame in 102..200 {
                let value = padded[band * 200 + frame];
                assert!(
                    (value - (loudest - 2.0)).abs() < SILENCE,
                    "band {band}, frame {frame}"
                );
            }
        }
        let (cut, frames) = whisper(&samples, Some(50));
        assert_eq!((frames, cut.len()), (50, WHISPER_MELS * 50));
        let (thirty, frames) = whisper(&samples, Some(3000));
        assert_eq!((frames, thirty.len()), (3000, WHISPER_MELS * 3000));
        assert_eq!(whisper(&[], None), (Vec::new(), 0));
        assert_eq!(whisper(&samples[..100], None), (Vec::new(), 0));
    }

    #[test]
    fn each_slaney_filter_covers_an_area_of_one() {
        // Bins of 1 Hz, so that the sum of a filter's weights is its area.
        let filters = slaney_filters(16_000.0, 16_000, WHISPER_MELS, 0.0, WHISPER_TOP);
        assert_eq!(filters.len(), WHISPER_MELS * 8001);
        for (band, row) in filters.chunks(8001).enumerate() {
            let area: f64 = row.iter().map(|&weight| f64::from(weight)).sum();
            assert!((area - 1.0).abs() < AREA, "band {band}: {area}");
        }
    }

    #[test]
    fn every_band_of_whisper_weighs_some_bin_and_none_below_zero() {
        let filters = slaney_filters(WHISPER_RATE, WHISPER_FFT, WHISPER_MELS, 0.0, WHISPER_TOP);
        assert_eq!(filters.len(), WHISPER_MELS * 201);
        for (band, row) in filters.chunks(201).enumerate() {
            assert!(row.iter().all(|&weight| weight >= 0.0), "band {band}");
            assert!(row.iter().any(|&weight| weight > 0.0), "band {band}");
        }
    }

    #[test]
    fn beat_this_of_a_sine_on_a_bin_is_the_log_of_its_scaled_magnitude() {
        // Filters that take bin k into band k, for the first 128 bins.
        let mut filters = vec![0.0_f32; BEAT_THIS_BINS * BEAT_THIS_MELS];
        for band in 0..BEAT_THIS_MELS {
            filters[band * BEAT_THIS_MELS + band] = 1.0;
        }
        // Bin 10 of 1024 at 22 050 Hz; an amplitude of 0.25 gives a magnitude of 0.25 · 1024 / 4
        // = 64 in the periodic Hann window, 2 once divided by √1024.
        let hz = 10.0 * BEAT_THIS_RATE / 1024.0;
        let samples = sine(hz, 0.25, BEAT_THIS_RATE, 22_050);
        let (values, frames) = beat_this(&samples, &filters);
        assert_eq!((frames, values.len()), (51, 51 * BEAT_THIS_MELS));
        let frame = &values[25 * BEAT_THIS_MELS..26 * BEAT_THIS_MELS];
        let loudest = (0..BEAT_THIS_MELS).max_by(|&a, &b| frame[a].total_cmp(&frame[b]));
        assert_eq!(loudest, Some(10));
        let expected = 2001.0_f32.ln();
        assert!(
            ((frame[10] - expected) / expected).abs() < BAND,
            "{}",
            frame[10]
        );
    }

    #[test]
    fn beat_this_of_silence_is_zero_at_fifty_frames_a_second() {
        let filters = vec![0.5_f32; BEAT_THIS_BINS * BEAT_THIS_MELS];
        let (values, frames) = beat_this(&vec![0.0; 22_050], &filters);
        assert_eq!((frames, values.len()), (51, 51 * BEAT_THIS_MELS));
        assert!(values.iter().all(|&value| value == 0.0));
        assert_eq!(beat_this(&[], &filters), (Vec::new(), 0));
    }
}
