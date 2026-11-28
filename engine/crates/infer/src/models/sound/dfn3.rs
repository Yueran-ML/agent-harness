//! `DeepFilterNet3` (`deepfilternet3`, §8.2 and §15.2 of the video AI spec): speech freed of its
//! noise, of 48 kHz mono; what Voice Isolation and the Dialogue Separator are made of.
//!
//! The model is the three graphs of the project's own export (`enc.onnx`, `erb_dec.onnx`,
//! `df_dec.onnx`), run here over a whole block of frames at once, as the offline `enhance` of
//! `DeepFilterNet`'s Python runs the model (libDF and the model's code read, not copied):
//!
//! 1. The spectrum: frames of [`FFT`] samples every [`HOP`], Vorbis' window, the transform
//!    scaled as libDF's analysis scales it (by 2 · 480 / 960²).
//! 2. The features of each frame, normalised over the frames as libDF does, from libDF's states
//!    at the start of each block: the power of each of the 32 ERB bands ([`erb_widths`]) in dB
//!    less its running mean, over 40; and the 96 lowest bins over the root of their running mean
//!    magnitude ([`ALPHA`] a frame).
//! 3. The features moved [`LOOKAHEAD`] frames ahead (the model's `pad_feat`), so that
//!    the encoder's output for a frame has seen the two frames after it. The encoder takes
//!    `feat_erb` `[1, 1, T, 32]` and `feat_spec` `[1, 2, T, 96]` (the real parts, then the
//!    imaginary) and gives `e0`, `e1`, `e2`, `e3`, `emb`, `c0`, `lsnr`; the ERB decoder takes
//!    `emb`, `e3`, `e2`, `e1`, `e0` and gives the gains `m` `[1, 1, T, 32]` (0..1); the filter's
//!    decoder takes `emb`, `c0` and gives `coefs` `[1, T, 96, 10]`, five complex coefficients a
//!    bin, the real part of each before its imaginary.
//! 4. Each frame's bins multiplied by the gain of their band; then its 96 lowest bins made anew
//!    by the deep filter of order [`ORDER`] over the frames of the noisy spectrum from two before
//!    it to two after it (the model's `df_op`), no coefficient conjugated.
//! 5. Where the attenuation is limited, the noisy spectrum mixed back in, as libDF's
//!    `atten_lim` does; then the inverse transform.
//!
//! The frames are centred on every hop and the features moved ahead within the block, so that
//! what is made is not delayed: libDF's streaming delay (one frame less one hop, and the two
//! frames of lookahead) is never there to be taken away. A long sound is made in blocks of 30 s
//! ([`BLOCK`]), each run with the second before it ([`WARM_UP`], where the normalisation and the
//! model's recurrent state settle) and a tenth of a second after it ([`TAIL`], which the
//! lookahead reads), both dropped; two blocks meet in a fade of one hop ([`FADE`]).

use rustfft::num_complex::Complex32;

use super::{checked, input_of, output_named};
use crate::audio::stft::{Stft, Window};
use crate::error::InferError;
use crate::models::{broken, floats, Run};
use crate::tensor::{Input, Output};
use crate::Cancel;

/// The rate of the sound that the model takes.
pub const RATE: u32 = 48_000;

/// The samples of a frame of the spectrum (20 ms).
pub const FFT: usize = 960;

/// The samples from one frame to the next (10 ms).
pub const HOP: usize = 480;

/// The bins of a frame.
pub const BINS: usize = FFT / 2 + 1;

/// The ERB bands that the gains are of.
pub const BANDS: usize = 32;

/// The lowest bins, which the deep filter makes anew.
pub const DF_BINS: usize = 96;

/// The frames that the deep filter weighs for each frame.
pub const ORDER: usize = 5;

/// The frames after a frame that the model reads (its `conv_lookahead` and its `df_lookahead`,
/// both 2 in its `config.ini`; checked when the files are pinned).
pub const LOOKAHEAD: usize = 2;

/// The fewest bins of an ERB band.
pub const LEAST_WIDTH: usize = 2;

/// How much of the running means of the normalisation a frame keeps: e^(−10 ms / 1 s) rounded
/// to three places, as libDF rounds it.
pub const ALPHA: f32 = 0.99;

/// The samples of a block: 30 s.
pub const BLOCK: usize = 30 * RATE as usize;

/// The samples before a block that it is run with and that are dropped: 1 s.
pub const WARM_UP: usize = RATE as usize;

/// The samples after a block that it is run with and that are dropped: 0.1 s.
pub const TAIL: usize = 10 * HOP;

/// The samples over which one block's sound gives way to the next one's.
pub const FADE: usize = HOP;

/// The attenuation from which on nothing of the noisy spectrum is mixed back in.
pub const NO_LIMIT_DB: f32 = 100.0;

/// The scale of libDF's analysis: 2 × the hop over the square of the frame.
const SCALE: f32 = (2 * HOP) as f32 / (FFT * FFT) as f32;

/// The running means of the bands' levels at the start of a block (dB, the lowest band's to the
/// highest's, equally spaced), and of the low bins' magnitudes.
const MEAN_STATES: [f32; 2] = [-60.0, -90.0];
const UNIT_STATES: [f32; 2] = [0.001, 0.0001];

/// What is added to a band's power before its level is taken, and what the level less its mean
/// is divided by.
const POWER_FLOOR: f32 = 1e-10;
const LEVEL_SPAN: f32 = 40.0;

/// The outputs of the encoder, in the registry's order.
const ENCODED: [&str; 7] = ["e0", "e1", "e2", "e3", "emb", "c0", "lsnr"];

/// What the ERB decoder takes of them, in its order, and what the filter's decoder takes.
const ERB_TAKES: [&str; 5] = ["emb", "e3", "e2", "e1", "e0"];
const DF_TAKES: [&str; 2] = ["emb", "c0"];

/// The three graphs of the model.
#[derive(Clone, Copy)]
struct Graphs<'a> {
    enc: Run<'a>,
    erb: Run<'a>,
    df: Run<'a>,
}

/// The features of the frames of a block, as the encoder takes them (before they are moved
/// ahead): the ERB levels (`[frames][32]`), and the real and the imaginary parts of the low
/// bins (`[frames][96]` each).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Features {
    pub erb: Vec<f32>,
    pub real: Vec<f32>,
    pub imaginary: Vec<f32>,
}

/// `samples` (48 kHz mono) freed of noise by `DeepFilterNet3` through its three graphs, not
/// delayed, as long as they are; `attenuation_db` the most that it takes away
/// ([`NO_LIMIT_DB`] or more for no limit). `progress` is told the share of the blocks done
/// after each.
///
/// # Errors
/// [`InferError::Cancelled`] where `cancel` is set before a block or between two graphs; what a
/// run gives; a failed run where the encoder does not give what the decoders take, or a decoder
/// gives no output of the size of its frames.
pub fn enhance(
    samples: &[f32],
    attenuation_db: f32,
    enc: Run<'_>,
    erb: Run<'_>,
    df: Run<'_>,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<f32>, InferError> {
    let total = samples.len();
    let mut enhanced = vec![0.0; total];
    let blocks = total.div_ceil(BLOCK);
    if blocks == 0 {
        return Ok(enhanced);
    }
    let stft = Stft::new(FFT, HOP, Window::Vorbis, true);
    let widths = erb_widths();
    let limit = limit_of(attenuation_db);
    let graphs = Graphs { enc, erb, df };
    for index in 0..blocks {
        checked(cancel)?;
        let start = index * BLOCK;
        let end = (start + BLOCK).min(total);
        let first = start.saturating_sub(WARM_UP);
        let last = (end + TAIL).min(total);
        let made = block(&samples[first..last], &stft, &widths, limit, graphs, cancel)?;
        laid(&mut enhanced, &made, first, start, end);
        progress((index + 1) as f64 / blocks as f64);
    }
    Ok(enhanced)
}

/// One block of sound made anew: its spectrum, its features, the three graphs, the gains and
/// the filter applied, the inverse transform.
fn block(
    samples: &[f32],
    stft: &Stft,
    widths: &[usize],
    limit: Option<f32>,
    graphs: Graphs<'_>,
    cancel: &Cancel,
) -> Result<Vec<f32>, InferError> {
    let frames = stft.forward(samples);
    let count = frames.len();
    let features = features(&frames, widths);
    let mut spec = ahead(&features.real, DF_BINS, LOOKAHEAD);
    spec.extend(ahead(&features.imaginary, DF_BINS, LOOKAHEAD));
    let encoded = (graphs.enc)(vec![
        Input::F32 {
            shape: vec![1, 1, count, BANDS],
            data: ahead(&features.erb, BANDS, LOOKAHEAD),
        },
        Input::F32 {
            shape: vec![1, 2, count, DF_BINS],
            data: spec,
        },
    ])?;
    checked(cancel)?;
    let gain_outputs = (graphs.erb)(taken(&encoded, &ERB_TAKES)?)?;
    checked(cancel)?;
    let filter_outputs = (graphs.df)(taken(&encoded, &DF_TAKES)?)?;
    let gains = floats(&gain_outputs, count * BANDS, "the gains of DeepFilterNet3")?;
    let coefficients = floats(
        &filter_outputs,
        count * DF_BINS * ORDER * 2,
        "the deep filter of DeepFilterNet3",
    )?;
    let made = cleaned(&frames, gains, coefficients, widths, limit);
    Ok(stft.inverse(&made, samples.len()))
}

/// What a block made (`made`, the sound from sample `first`) laid into `enhanced`: its samples
/// from `start` to `end`; and over the [`FADE`] before `start`, where the block before it lies,
/// a mix that moves from that block's sound to this one's.
fn laid(enhanced: &mut [f32], made: &[f32], first: usize, start: usize, end: usize) {
    if start > 0 {
        let from = start.saturating_sub(FADE).max(first);
        let length = (start - from) as f32;
        let mixed = made.get(from - first..).unwrap_or_default();
        for (offset, (sample, &new)) in enhanced[from..start].iter_mut().zip(mixed).enumerate() {
            let share = (offset as f32 + 0.5) / length;
            *sample += (new - *sample) * share;
        }
    }
    let given = made.get(start - first..).unwrap_or_default();
    for (sample, &new) in enhanced[start..end].iter_mut().zip(given) {
        *sample = new;
    }
}

/// The widths in bins of the 32 ERB bands of the 481 bins of a frame, from the lowest, as libDF
/// makes them: the bands' upper edges equally spaced on the ERB scale
/// (9.265 · ln(1 + f / (24.7 · 9.265))) from 0 to 24 kHz, each rounded to a bin; a band
/// narrower than [`LEAST_WIDTH`] widened to it, the bins that it took counted against the
/// next; the last band given the bin of the Nyquist frequency.
#[must_use]
pub fn erb_widths() -> Vec<usize> {
    let to_erb = |hz: f32| 9.265 * (hz / (24.7 * 9.265)).ln_1p();
    let to_hz = |erb: f32| 24.7 * 9.265 * ((erb / 9.265).exp() - 1.0);
    let bin_hz = RATE as f32 / FFT as f32;
    let step = to_erb(RATE as f32 / 2.0) / BANDS as f32;
    let least = LEAST_WIDTH as i64;
    let mut widths = Vec::with_capacity(BANDS);
    let (mut previous, mut over) = (0_i64, 0_i64);
    for band in 1..=BANDS {
        let edge = (to_hz(step * band as f32) / bin_hz).round() as i64;
        let natural = edge - previous - over;
        over = (least - natural).max(0);
        widths.push(natural.max(least) as usize);
        previous = edge;
    }
    if let Some(last) = widths.last_mut() {
        *last += 1;
    }
    let excess = widths.iter().sum::<usize>().saturating_sub(BINS);
    if let Some(last) = widths.last_mut() {
        *last = last.saturating_sub(excess);
    }
    widths
}

/// How much of the noisy spectrum is mixed back in to limit the attenuation to
/// `attenuation_db`, as libDF limits it: none from [`NO_LIMIT_DB`] on (or where it is not a
/// number), all of it below a hundredth of a dB, else the amplitude that many dB down.
pub(crate) fn limit_of(attenuation_db: f32) -> Option<f32> {
    let db = attenuation_db.abs();
    if db.is_nan() || db >= NO_LIMIT_DB {
        None
    } else if db < 0.01 {
        Some(1.0)
    } else {
        Some(10.0_f32.powf(-db / 20.0))
    }
}

/// `count` values from `ends[0]` to `ends[1]`, equally spaced, both ends among them.
fn spaced(ends: [f32; 2], count: usize) -> Vec<f32> {
    let steps = count.saturating_sub(1).max(1) as f32;
    (0..count)
        .map(|at| ends[0] + (ends[1] - ends[0]) * at as f32 / steps)
        .collect()
}

/// The features of `frames` (the plain transforms of a block) as libDF makes them, its states
/// starting afresh: for each frame, the level of each band of `widths` (the mean power of its
/// bins, scaled as libDF's analysis scales them, in dB) less its running mean, over 40; and each
/// of the [`DF_BINS`] lowest bins, so scaled, over the root of its running mean magnitude.
pub(crate) fn features(frames: &[Vec<Complex32>], widths: &[usize]) -> Features {
    let count = frames.len();
    let mut erb = Vec::with_capacity(count * widths.len());
    let mut real = Vec::with_capacity(count * DF_BINS);
    let mut imaginary = Vec::with_capacity(count * DF_BINS);
    let mut means = spaced(MEAN_STATES, widths.len());
    let mut units = spaced(UNIT_STATES, DF_BINS);
    for frame in frames {
        let mut first = 0;
        for (&width, mean) in widths.iter().zip(&mut means) {
            let band = frame.get(first..first + width).unwrap_or_default();
            let power = band
                .iter()
                .map(|bin| (*bin * SCALE).norm_sqr())
                .sum::<f32>()
                / width.max(1) as f32;
            let level = 10.0 * (power + POWER_FLOOR).log10();
            *mean = level * (1.0 - ALPHA) + *mean * ALPHA;
            erb.push((level - *mean) / LEVEL_SPAN);
            first += width;
        }
        for (at, unit) in units.iter_mut().enumerate() {
            let value = frame
                .get(at)
                .map_or(Complex32::new(0.0, 0.0), |bin| *bin * SCALE);
            *unit = value.norm() * (1.0 - ALPHA) + *unit * ALPHA;
            let normed = value / unit.sqrt();
            real.push(normed.re);
            imaginary.push(normed.im);
        }
    }
    Features {
        erb,
        real,
        imaginary,
    }
}

/// `values`, rows of `width` (as many as it holds), moved `by` rows earlier: each row holds what
/// the row `by` after it held, the last `by` rows zeros (the model's `pad_feat`).
pub(crate) fn ahead(values: &[f32], width: usize, by: usize) -> Vec<f32> {
    let mut moved = vec![0.0; values.len()];
    let skipped = by.saturating_mul(width).min(values.len());
    moved[..values.len() - skipped].copy_from_slice(&values[skipped..]);
    moved
}

/// The inputs that a decoder takes (`names`, in its order) of the encoder's `outputs`, each
/// found by its name, else by its place among the encoder's outputs.
fn taken(outputs: &[Output], names: &[&str]) -> Result<Vec<Input>, InferError> {
    names
        .iter()
        .map(|name| {
            let place = ENCODED
                .iter()
                .position(|encoded| encoded == name)
                .unwrap_or(usize::MAX);
            let output = output_named(outputs, name, place)
                .ok_or_else(|| broken(format!("the encoder of DeepFilterNet3 gave no {name}")))?;
            input_of(output)
        })
        .collect()
}

/// The noisy frames made anew: each frame's bins multiplied by the gain of their band of
/// `widths` (`gains`, `[frames][32]`), then its [`DF_BINS`] lowest bins the sum of the bin of
/// the noisy frames from two before to two after it (none past the block), each multiplied by
/// its coefficient (`coefficients`, `[frames][96][5]` complex); where `limit` is some, the noisy
/// frame mixed back in by that share.
pub(crate) fn cleaned(
    frames: &[Vec<Complex32>],
    gains: &[f32],
    coefficients: &[f32],
    widths: &[usize],
    limit: Option<f32>,
) -> Vec<Vec<Complex32>> {
    (0..frames.len())
        .map(|frame| cleaned_frame(frames, frame, gains, coefficients, widths, limit))
        .collect()
}

/// Frame `frame` of `frames` made anew, as [`cleaned`] makes each.
fn cleaned_frame(
    frames: &[Vec<Complex32>],
    frame: usize,
    gains: &[f32],
    coefficients: &[f32],
    widths: &[usize],
    limit: Option<f32>,
) -> Vec<Complex32> {
    let noisy = &frames[frame];
    let mut made = noisy.clone();
    let mut first = 0;
    for (band, &width) in widths.iter().enumerate() {
        let gain = gains
            .get(frame * widths.len() + band)
            .copied()
            .unwrap_or(1.0);
        for bin in made.iter_mut().skip(first).take(width) {
            *bin *= gain;
        }
        first += width;
    }
    let sources: [Option<&Vec<Complex32>>; ORDER] = std::array::from_fn(|tap| {
        (frame + tap)
            .checked_sub(ORDER - 1 - LOOKAHEAD)
            .and_then(|at| frames.get(at))
    });
    for (bin, value) in made.iter_mut().enumerate().take(DF_BINS) {
        let mut sum = Complex32::new(0.0, 0.0);
        for (tap, &source) in sources.iter().enumerate() {
            let Some(&noisy_bin) = source.and_then(|source| source.get(bin)) else {
                continue;
            };
            let at = ((frame * DF_BINS + bin) * ORDER + tap) * 2;
            let coefficient = Complex32::new(
                coefficients.get(at).copied().unwrap_or(0.0),
                coefficients.get(at + 1).copied().unwrap_or(0.0),
            );
            sum += noisy_bin * coefficient;
        }
        *value = sum;
    }
    if let Some(share) = limit {
        for (value, &noisy_bin) in made.iter_mut().zip(noisy) {
            *value = *value * (1.0 - share) + noisy_bin * share;
        }
    }
    made
}
