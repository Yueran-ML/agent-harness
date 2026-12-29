//! The profiles of dialogue and the fit of the equaliser of the Dialogue Matcher (§15.5 of the
//! video AI spec; Reference Manual 20, pp. 982–983 and 3804–3806): what the dialogue of a clip
//! sounds like, captured as a [`Profile`] (Capture), and what makes another clip sound like it
//! ([`matched`], Apply).
//!
//! # What is measured of a clip ([`measured`])
//!
//! The server reads the part of a clip's media that the clip plays, measures its energy after
//! BS.1770's K filter in cells of 10 ms (as for the Dialogue Leveler), finds which of its blocks
//! of 100 ms are speech (its VAD series, `leveler::speech_blocks`) and hears its frames of speech
//! into a [`Spectrum`]. Of those:
//!
//! - its loudness: the power mean of the momentary loudness of its blocks of speech that are
//!   louder than silence, each moved by the clip's Volume there: a loudness gated by the VAD, as
//!   BS.1770's integrated loudness is gated by levels;
//! - its long-term spectrum: the mean power of each third of an octave of its frames of speech
//!   ([`BANDS`] bands from 20 Hz to 20 kHz, [`centres`]), in dB of a full scale's mean square;
//! - how long its room rings ([`rt60`]), blind: the slopes of the falls of its energy from the
//!   peaks of its speech, the lower third of them.
//!
//! # A profile ([`profile`])
//!
//! What is heard of a clip: its own equaliser's response added to its spectrum, and to its
//! loudness what that equaliser adds; its Volume in both.
//!
//! # Matching a clip to a profile ([`matched`])
//!
//! - The clip's spectrum, as its media gives it (its equaliser is the one that is replaced), and
//!   the profile's, each brought to the same K-weighted level, are differenced; the difference is
//!   smoothed over neighbouring bands, weighted by how much both hold of each band, and held to
//!   ±12 dB ([`difference`]).
//! - A low shelf, two peaks and a high shelf are fitted to it ([`fit`]): each alone first, on a
//!   grid of frequencies, gains and widths, then all four together, a setting at a time, with
//!   steps that halve where none helps. Their responses are those of the engine's equaliser (the
//!   cookbook's biquads at 48 kHz, shelves of slope 1).
//! - Its Volume is moved by the difference of loudness, less what the equaliser fitted adds.
//! - Where the profile is drier (its RT60 [`DRIER_S`] or more shorter), the ambience of the clip's
//!   Dialogue Separator is lowered by 20·log10 of the ratio of the two RT60s: 6 dB for half.
//!
//! Adding reverb, where the profile is wetter, is not made (the video AI spec's Q6).

use std::f64::consts::TAU;
use std::fmt;
use std::sync::Arc;

use clavilux_model::audio::fx::{EqBand, EqKind, Equalizer};
use clavilux_model::audio::sound_ai::{MOST_DB as AMBIENCE_MOST_DB, OFF_DB};
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};

use super::leveler::{self, CELLS_A_BLOCK, SILENCE_LUFS};

/// The bands of a spectrum: thirds of an octave from 20 Hz to 20 kHz.
pub const BANDS: usize = 31;

/// What measures a profile: the signal processing of this module, in its first version.
pub const MODEL: &str = "dsp/1";

/// The level of a band that holds nothing, in dB: a number, so that a profile is written as one.
pub const FLOOR_DB: f64 = -150.0;

/// The samples of a frame of the spectrum.
pub const FRAME: usize = 8192;

/// How many samples a frame of the spectrum begins after the one before.
pub const HOP: usize = 4096;

/// How much shorter a profile's RT60 is, at the least, for a clip's ambience to be lowered, in
/// seconds.
pub const DRIER_S: f64 = 0.1;

/// The rate that the equaliser is fitted at, as the engine designs it at the rate of a timeline.
const RATE: f64 = 48_000.0;

/// The highest frequency that a band is designed at, as a share of the rate (as the engine's).
const MOST_FREQ_SHARE: f64 = 0.45;

/// The most gain of a band of the fit, either way, and of the difference fitted, in dB.
const MOST_GAIN: f64 = 12.0;

/// The level, under a spectrum's whole, at which a band begins to count in the fit, and how much
/// more it takes to count fully, in dB.
const QUIETEST_DB: f64 = -45.0;
const RAMP_DB: f64 = 15.0;

/// The widths (Q) that a peak is tried at on its grid, and the widest and narrowest it may be.
const WIDTHS: [f64; 7] = [0.5, 0.71, 1.0, 1.41, 2.0, 2.83, 4.0];
const WIDEST: f64 = 0.5;
const NARROWEST: f64 = 4.0;

/// The frequencies of the grid of a shelf and of a peak, and the half decibels of its gains on
/// either side of 0.
const SHELF_STEPS: u32 = 12;
const PEAK_STEPS: u32 = 24;
const HALF_DBS: i32 = 24;

/// The rounds of the fit of the four bands together.
const ROUNDS: usize = 48;

/// Less than this is no change of the error of a fit.
const TINY: f64 = 1e-12;

/// The level of a cell of no energy, in dB: below anything heard.
const NOTHING_DB: f64 = -300.0;

/// The cells of a second.
const CELLS_A_SECOND: f64 = 100.0;

/// How a fall of energy is found and timed ([`rt60`]): it begins at a peak of speech within
/// `LOUD_ENOUGH_DB` of its median level; it goes on while a cell is no more than `NOISE_RISE_DB`
/// above the lowest before it and more than `ABOVE_FLOOR_DB` above the floor (the tenth of the
/// levels); it counts where it falls `LEAST_DROP_DB` or more; its first `SKIPPED_DB` (the end of
/// the direct sound) are left out of its slope, which takes `LEAST_POINTS` cells or more.
const LOUD_ENOUGH_DB: f64 = 10.0;
const NOISE_RISE_DB: f64 = 1.0;
const ABOVE_FLOOR_DB: f64 = 6.0;
const LEAST_DROP_DB: f64 = 15.0;
const SKIPPED_DB: f64 = 5.0;
const LEAST_POINTS: usize = 4;

/// The least span of the levels of a clip, from its floor to its speech, in which falls are
/// looked for; the least falls of an RT60; and the shortest and the longest RT60 told.
const LEAST_RANGE_DB: f64 = 20.0;
const LEAST_FALLS: usize = 3;
const SHORTEST_S: f64 = 0.05;
const LONGEST_S: f64 = 5.0;

/// The centre of each band, in Hz: `1000 × 10^(k/10)` for `k` from −17 to 13 (IEC 61260's thirds
/// of an octave in base ten), 19.95 Hz to 19.95 kHz.
#[must_use]
pub fn centres() -> [f64; BANDS] {
    std::array::from_fn(|band| 1000.0 * 10.0_f64.powf((band as f64 - 17.0) / 10.0))
}

/// What the dialogue of a clip sounds like (`sound.dialogue_profile`), as the protocol writes
/// it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Its loudness over its speech, in LUFS.
    pub loudness: f64,
    /// Its long-term level in each band of [`centres`], in dB.
    pub spectrum: [f64; BANDS],
    /// How long its room rings: the seconds that its sound takes to fall by 60 dB; none where
    /// that cannot be told.
    #[serde(default)]
    pub rt60: Option<f64>,
    /// What measured it: [`MODEL`].
    pub model: String,
}

impl Profile {
    /// Whether a clip may be matched to it: it is of [`MODEL`], its numbers are finite, and its
    /// RT60 is above 0 where it has one.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        self.model == MODEL
            && self.loudness.is_finite()
            && self.spectrum.iter().all(|db| db.is_finite())
            && self
                .rt60
                .is_none_or(|seconds| seconds.is_finite() && seconds > 0.0)
    }
}

/// What is measured of a clip ([`measured`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    /// Its loudness over its speech, its Volume in it, in LUFS; none where no speech is heard.
    pub loudness: Option<f64>,
    /// What its Volume adds to that loudness, in dB.
    pub volume_db: f64,
    /// The long-term level of its frames of speech in each band, of its media; none where no frame
    /// is of speech.
    pub spectrum: Option<[f64; BANDS]>,
    /// How long its room rings, in seconds; none where that cannot be told.
    pub rt60: Option<f64>,
}

/// What matching a clip to a profile sets of it ([`matched`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Matched {
    /// What its Volume is moved by, in dB, to a hundredth.
    pub gain_db: f64,
    /// Its equaliser: a low shelf, two peaks and a high shelf, on.
    pub eq: Equalizer,
    /// The ambience of its Dialogue Separator, in dB, to a tenth; none where the profile is not
    /// drier.
    pub ambience_db: Option<f64>,
}

/// The long-term spectrum of the speech of a sound of one channel, heard as it is read
/// ([`Spectrum::push`]): of each frame of [`FRAME`] samples, one every [`HOP`], whose centre lies
/// in a block of 100 ms of speech, the power of each bin of its transform through a Hann window,
/// summed; the mean power of each band, as [`Spectrum::levels`] gives it.
pub struct Spectrum {
    rate: u32,
    /// Which blocks of 100 ms from the start of the sound are speech.
    speech: Vec<bool>,
    fft: Arc<dyn RealToComplex<f64>>,
    window: Vec<f64>,
    /// The sum of the squares of the window.
    window_energy: f64,
    /// The samples heard that no frame has gone past yet.
    held: Vec<f64>,
    /// The place in the sound of the first of `held`.
    first: usize,
    input: Vec<f64>,
    output: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
    /// The power of each bin, summed over the frames of speech.
    power: Vec<f64>,
    frames: u64,
    /// Of each band, the bins that lie in it and the share of each that does.
    shares: Vec<Vec<(usize, f64)>>,
}

impl fmt::Debug for Spectrum {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Spectrum")
            .field("rate", &self.rate)
            .field("frames", &self.frames)
            .field("first", &self.first)
            .finish_non_exhaustive()
    }
}

/// The ratio of the upper edge of a band to its centre, and of its centre to its lower edge: a
/// sixth of an octave in base ten.
fn edge() -> f64 {
    10.0_f64.powf(0.05)
}

/// The level of a power in dB, and [`FLOOR_DB`] at the least.
fn decibels(power: f64) -> f64 {
    if power > 0.0 && power.is_finite() {
        (10.0 * power.log10()).max(FLOOR_DB)
    } else {
        FLOOR_DB
    }
}

/// Of each band, the bins of a transform of [`FRAME`] samples at `rate` that lie in it, `bins` of
/// them from 0 Hz, each with the share of its width that lies in the band.
fn shares_of(rate: u32, bins: usize) -> Vec<Vec<(usize, f64)>> {
    let width = f64::from(rate) / FRAME as f64;
    let last = bins.saturating_sub(1);
    centres()
        .iter()
        .map(|&centre| {
            let (low, high) = (centre / edge(), centre * edge());
            let first = (low / width - 0.5).floor().max(0.0) as usize;
            let past = ((high / width + 0.5).ceil() as usize).min(last);
            (first..=past)
                .filter_map(|bin| {
                    let from = (bin as f64 - 0.5) * width;
                    let to = (bin as f64 + 0.5) * width;
                    let overlap = to.min(high) - from.max(low);
                    (overlap > 0.0).then_some((bin, overlap / width))
                })
                .collect()
        })
        .collect()
}

impl Spectrum {
    /// A spectrum of a sound at `rate`, of which the blocks of 100 ms that `speech` says are
    /// speech are heard.
    #[must_use]
    pub fn new(rate: u32, speech: Vec<bool>) -> Spectrum {
        let rate = rate.max(1);
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(FRAME);
        let window: Vec<f64> = (0..FRAME)
            .map(|n| 0.5 - 0.5 * (TAU * n as f64 / FRAME as f64).cos())
            .collect();
        let window_energy: f64 = window.iter().map(|weight| weight * weight).sum();
        let input = fft.make_input_vec();
        let output = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        let bins = output.len();
        Spectrum {
            rate,
            speech,
            fft,
            window,
            window_energy,
            held: Vec::new(),
            first: 0,
            input,
            output,
            scratch,
            power: vec![0.0; bins],
            frames: 0,
            shares: shares_of(rate, bins),
        }
    }

    /// Hear the samples that follow those heard before: each frame that they complete is heard
    /// where its centre lies in a block of speech. A sample that is not a number is silence.
    pub fn push(&mut self, samples: &[f32]) {
        self.held.extend(samples.iter().map(|&sample| {
            if sample.is_finite() {
                f64::from(sample)
            } else {
                0.0
            }
        }));
        let mut at = 0;
        while self.held.len() - at >= FRAME {
            let centre = self.first + at + FRAME / 2;
            let block = centre / (self.rate as usize / 10).max(1);
            if self.speech.get(block).copied().unwrap_or(false) {
                self.hear(at);
            }
            at += HOP;
        }
        self.held.drain(..at);
        self.first += at;
    }

    /// Hear the frame of `held` from `at`: its power added to that of the frames before.
    fn hear(&mut self, at: usize) {
        let frame = &self.held[at..at + FRAME];
        for ((input, sample), weight) in self.input.iter_mut().zip(frame).zip(&self.window) {
            *input = sample * weight;
        }
        let done =
            self.fft
                .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch);
        if done.is_err() {
            return;
        }
        for (power, bin) in self.power.iter_mut().zip(&self.output) {
            *power += bin.norm_sqr();
        }
        self.frames += 1;
    }

    /// How many frames of speech were heard.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The mean power of each band over the frames heard, in dB of a full scale's mean square: a
    /// sine of amplitude 1 in a band is −3 dB there. [`FLOOR_DB`] of a band that holds nothing,
    /// and of every band where no frame was heard.
    #[must_use]
    pub fn levels(&self) -> [f64; BANDS] {
        if self.frames == 0 {
            return [FLOOR_DB; BANDS];
        }
        // Parseval through the window: the mean square of a frame is the sum of the powers of
        // both sides of its transform over the frame's length and the window's energy.
        let scale = 1.0 / (self.frames as f64 * FRAME as f64 * self.window_energy);
        let last = self.power.len().saturating_sub(1);
        std::array::from_fn(|band| {
            let power: f64 = self.shares.get(band).map_or(0.0, |bins| {
                bins.iter()
                    .map(|&(bin, share)| {
                        let sides = if bin == 0 || bin == last { 1.0 } else { 2.0 };
                        share * sides * self.power.get(bin).copied().unwrap_or(0.0)
                    })
                    .sum()
            });
            decibels(power * scale)
        })
    }
}

/// The power mean of the windows of the blocks of `speech` that are louder than silence, each
/// moved by `volume_db` of its block (0 dB where it gives none), as a loudness; none where there is
/// none.
fn gated(windows: &[f64], speech: &[bool], volume_db: &[f64]) -> Option<f64> {
    let (mut sum, mut count) = (0.0, 0_u64);
    for (at, &energy) in windows.iter().enumerate() {
        if !speech.get(at).copied().unwrap_or(false) || leveler::lufs(energy) <= SILENCE_LUFS {
            continue;
        }
        let gain = volume_db
            .get(at)
            .copied()
            .filter(|db| db.is_finite())
            .unwrap_or(0.0);
        sum += energy * 10.0_f64.powf(gain / 10.0);
        count += 1;
    }
    (count > 0).then(|| leveler::lufs(sum / count as f64))
}

/// What is measured of a clip (see the module): of `cells`, its energy after the K filter in cells
/// of 10 ms; `speech`, which of its blocks of 100 ms are speech (as many as it has); `volume_db`,
/// its Volume in each block; and `spectrum`, its frames of speech heard.
#[must_use]
pub fn measured(
    cells: &[f64],
    speech: &[bool],
    volume_db: &[f64],
    spectrum: &Spectrum,
) -> Measured {
    let windows = leveler::windows(cells, speech.len());
    let loudness = gated(&windows, speech, volume_db);
    let plain = gated(&windows, speech, &[]);
    let added = match (loudness, plain) {
        (Some(moved), Some(plain)) => moved - plain,
        _ => 0.0,
    };
    let cell_speech: Vec<bool> = (0..cells.len())
        .map(|cell| speech.get(cell / CELLS_A_BLOCK).copied().unwrap_or(false))
        .collect();
    Measured {
        loudness,
        volume_db: added,
        spectrum: (spectrum.frames() > 0).then(|| spectrum.levels()),
        rt60: rt60(cells, &cell_speech),
    }
}

/// The level of a cell's energy, in dB.
fn level_of(energy: f64) -> f64 {
    if energy > 0.0 && energy.is_finite() {
        10.0 * energy.log10()
    } else {
        NOTHING_DB
    }
}

/// The value at `share` (0 to 1) of `values` in order, those that are numbers: the one nearest that
/// place; none of none.
fn quantile(mut values: Vec<f64>, share: f64) -> Option<f64> {
    values.retain(|value| value.is_finite());
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    let at = ((values.len() - 1) as f64 * share.clamp(0.0, 1.0)).round() as usize;
    values.get(at).copied()
}

/// The slope of the line fitted by least squares to `points`, one a cell, in dB a cell.
fn slope_of(points: &[f64]) -> f64 {
    let count = points.len() as f64;
    let middle = (count - 1.0) / 2.0;
    let mean = points.iter().sum::<f64>() / count;
    let (mut across, mut spread) = (0.0, 0.0);
    for (at, &level) in points.iter().enumerate() {
        let off = at as f64 - middle;
        across += off * (level - mean);
        spread += off * off;
    }
    if spread > 0.0 {
        across / spread
    } else {
        0.0
    }
}

/// The last cell of the fall of `levels` that begins at `start`: on while a cell is no more than
/// [`NOISE_RISE_DB`] above the lowest before it and above `floor`.
fn fall_end(levels: &[f64], start: usize, floor: f64) -> usize {
    let mut end = start;
    let mut lowest = levels[start];
    while let Some(&next) = levels.get(end + 1) {
        if next > lowest + NOISE_RISE_DB || next <= floor {
            break;
        }
        end += 1;
        lowest = lowest.min(next);
    }
    end
}

/// The RT60 of a fall, its levels from its peak on: the slope fitted to its cells from
/// [`SKIPPED_DB`] under its peak on, made the seconds of a fall of 60 dB; none of one that falls
/// less than [`LEAST_DROP_DB`], has fewer than [`LEAST_POINTS`] cells to fit, or does not fall.
fn fall_seconds(fall: &[f64]) -> Option<f64> {
    let peak = *fall.first()?;
    let lowest = fall.iter().copied().fold(f64::INFINITY, f64::min);
    if peak - lowest < LEAST_DROP_DB {
        return None;
    }
    let from = fall.iter().position(|&level| level <= peak - SKIPPED_DB)?;
    let points = &fall[from..];
    if points.len() < LEAST_POINTS {
        return None;
    }
    let slope = slope_of(points);
    (slope < 0.0).then(|| -60.0 / (slope * CELLS_A_SECOND))
}

/// How long the room of a sound rings, blind (see the module): of `cells`, its energy in cells of
/// 10 ms, and `speech`, which cells are speech. Each fall from a peak of speech (see the constants
/// above) gives a time of 60 dB; the RT60 is the lower third of them, of `LEAST_FALLS` or more,
/// held to 0.05–5 s: a fall is never quicker than the room, but speech that trails off makes some
/// slower. None where there are fewer, or the levels from the floor (the tenth of them) to the
/// median of speech span less than `LEAST_RANGE_DB`.
#[must_use]
pub fn rt60(cells: &[f64], speech: &[bool]) -> Option<f64> {
    let levels: Vec<f64> = cells.iter().map(|&energy| level_of(energy)).collect();
    let said: Vec<f64> = levels
        .iter()
        .zip(speech)
        .filter(|&(_, &is)| is)
        .map(|(&level, _)| level)
        .collect();
    let level = quantile(said, 0.5)?;
    let floor = quantile(levels.clone(), 0.1)?;
    if level - floor < LEAST_RANGE_DB {
        return None;
    }
    let mut times = Vec::new();
    let mut at = 1;
    while at + 1 < levels.len() {
        let peak = speech.get(at).copied().unwrap_or(false)
            && levels[at] >= levels[at - 1]
            && levels[at] > levels[at + 1]
            && levels[at] >= level - LOUD_ENOUGH_DB;
        if !peak {
            at += 1;
            continue;
        }
        let end = fall_end(&levels, at, floor + ABOVE_FLOOR_DB);
        if let Some(seconds) = fall_seconds(&levels[at..=end]) {
            times.push(seconds);
        }
        at = end + 1;
    }
    if times.len() < LEAST_FALLS {
        return None;
    }
    quantile(times, 1.0 / 3.0).map(|seconds| seconds.clamp(SHORTEST_S, LONGEST_S))
}

/// What an equaliser of response `response` (dB at each band) adds to the loudness of a sound of
/// `spectrum`, the power of each band weighted by `weights` (the K filter's power at its centre),
/// in dB.
#[must_use]
pub fn loudness_change(
    spectrum: &[f64; BANDS],
    response: &[f64; BANDS],
    weights: &[f64; BANDS],
) -> f64 {
    let (mut before, mut after) = (0.0, 0.0);
    for ((&level, &gain), &weight) in spectrum.iter().zip(response).zip(weights) {
        let power = 10.0_f64.powf(level / 10.0) * weight;
        before += power;
        after += power * 10.0_f64.powf(gain / 10.0);
    }
    if before > 0.0 && after > 0.0 {
        10.0 * (after / before).log10()
    } else {
        0.0
    }
}

/// `spectrum` less its own K-weighted level: each band as far above or below its whole.
fn levelled(spectrum: &[f64; BANDS], weights: &[f64; BANDS]) -> [f64; BANDS] {
    let total: f64 = spectrum
        .iter()
        .zip(weights)
        .map(|(&level, &weight)| 10.0_f64.powf(level / 10.0) * weight)
        .sum();
    let whole = if total > 0.0 {
        10.0 * total.log10()
    } else {
        0.0
    };
    spectrum.map(|level| level - whole)
}

/// How much a band of centre `centre` Hz counts in the fit by its place: fully from 100 Hz to
/// 10 kHz, by a half from 50 Hz and to 16 kHz, else not.
fn reach(centre: f64) -> f64 {
    if (100.0..=10_000.0).contains(&centre) {
        1.0
    } else if (50.0..=16_000.0).contains(&centre) {
        0.5
    } else {
        0.0
    }
}

/// The difference that a clip's equaliser is fitted to (see the module), and how much each band
/// counts: of `profile`, the profile's spectrum, and of `clip`, the clip's, each less its own
/// level weighted by `weights` (the K filter's power at the centres). A band counts by its place
/// and by the quieter of the two there, from not at all 45 dB under the whole to fully 30 dB
/// under it; the difference of each band is the mean of its own and its neighbours' (weighed 1,
/// 2, 1 and by how much each counts), held to ±12 dB, and 0 where none counts.
#[must_use]
pub fn difference(
    profile: &[f64; BANDS],
    clip: &[f64; BANDS],
    weights: &[f64; BANDS],
) -> ([f64; BANDS], [f64; BANDS]) {
    let (heard, had) = (levelled(profile, weights), levelled(clip, weights));
    let centres = centres();
    let importance: [f64; BANDS] = std::array::from_fn(|band| {
        let quieter = heard[band].min(had[band]);
        reach(centres[band]) * ((quieter - QUIETEST_DB) / RAMP_DB).clamp(0.0, 1.0)
    });
    let raw: [f64; BANDS] = std::array::from_fn(|band| heard[band] - had[band]);
    let smoothed: [f64; BANDS] = std::array::from_fn(|band| {
        let (mut sum, mut weight) = (0.0, 0.0);
        for (offset, kernel) in [(-1_isize, 1.0), (0, 2.0), (1, 1.0)] {
            let Some(at) = band.checked_add_signed(offset).filter(|&at| at < BANDS) else {
                continue;
            };
            let share = kernel * importance[at];
            sum += share * raw[at];
            weight += share;
        }
        if weight > 0.0 {
            (sum / weight).clamp(-MOST_GAIN, MOST_GAIN)
        } else {
            0.0
        }
    });
    (smoothed, importance)
}

/// A band of the fit: its kind, its frequency in Hz, its gain in dB and its width (Q).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    kind: EqKind,
    freq: f64,
    gain: f64,
    q: f64,
}

/// Where a band of the fit may go: its kind, its lowest and highest frequency, where it rests at
/// no gain, and whether its width is fitted (a peak's).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room {
    kind: EqKind,
    low: f64,
    high: f64,
    rest: f64,
    peak: bool,
}

/// The four bands of the fit, in the order of a clip's equaliser: a low shelf, two peaks and a
/// high shelf.
const ROOMS: [Room; 4] = [
    Room {
        kind: EqKind::LowShelf,
        low: 40.0,
        high: 500.0,
        rest: 150.0,
        peak: false,
    },
    Room {
        kind: EqKind::Bell,
        low: 80.0,
        high: 8000.0,
        rest: 400.0,
        peak: true,
    },
    Room {
        kind: EqKind::Bell,
        low: 80.0,
        high: 8000.0,
        rest: 2500.0,
        peak: true,
    },
    Room {
        kind: EqKind::HighShelf,
        low: 1500.0,
        high: 12_000.0,
        rest: 6000.0,
        peak: false,
    },
];

/// The response of `band` at `at` Hz, in dB: the RBJ cookbook's biquad of its kind at 48 kHz, as
/// the engine's equaliser designs it (a shelf of slope 1; the frequency at most 0.45 of the rate).
fn band_db(band: &Band, at: f64) -> f64 {
    let w0 = TAU * band.freq.clamp(1.0, MOST_FREQ_SHARE * RATE) / RATE;
    let (sin, cos) = w0.sin_cos();
    let a = 10.0_f64.powf(band.gain / 40.0);
    // 2·√A·α of a shelf of slope 1, whose α is sin ω0 / √2.
    let root = (2.0 * a).sqrt() * sin;
    let [b0, b1, b2, a0, a1, a2] = match band.kind {
        EqKind::LowShelf => [
            a * ((a + 1.0) - (a - 1.0) * cos + root),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - root),
            (a + 1.0) + (a - 1.0) * cos + root,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - root,
        ],
        EqKind::HighShelf => [
            a * ((a + 1.0) + (a - 1.0) * cos + root),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - root),
            (a + 1.0) - (a - 1.0) * cos + root,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - root,
        ],
        _ => {
            let alpha = sin / (2.0 * band.q.max(0.01));
            [
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            ]
        }
    };
    let w = TAU * at / RATE;
    let (s1, c1) = w.sin_cos();
    let (s2, c2) = (2.0 * w).sin_cos();
    let top = (b0 + b1 * c1 + b2 * c2).hypot(b1 * s1 + b2 * s2);
    let bottom = (a0 + a1 * c1 + a2 * c2).hypot(a1 * s1 + a2 * s2);
    if top > 0.0 && bottom > 0.0 {
        20.0 * (top / bottom).log10()
    } else {
        0.0
    }
}

/// The response of `band` at each of `centres`, in dB.
fn band_response(band: &Band, centres: &[f64; BANDS]) -> [f64; BANDS] {
    centres.map(|at| band_db(band, at))
}

/// The sum of responses, band by band.
fn summed(responses: impl Iterator<Item = [f64; BANDS]>) -> [f64; BANDS] {
    let mut sum = [0.0; BANDS];
    for response in responses {
        for (into, db) in sum.iter_mut().zip(response) {
            *into += db;
        }
    }
    sum
}

/// How far `made` is from `wanted`: the sum of the squares of their differences, each weighted
/// by `importance`.
fn error(made: &[f64; BANDS], wanted: &[f64; BANDS], importance: &[f64; BANDS]) -> f64 {
    made.iter()
        .zip(wanted)
        .zip(importance)
        .map(|((made, wanted), weight)| weight * (made - wanted).powi(2))
        .sum()
}

/// The band in `room` that alone comes nearest `wanted`, of a grid of frequencies (log-spaced),
/// widths and gains (by half a decibel); the band at rest where none comes nearer than none.
fn best_alone(
    room: Room,
    wanted: &[f64; BANDS],
    importance: &[f64; BANDS],
    centres: &[f64; BANDS],
) -> Band {
    let mut best = Band {
        kind: room.kind,
        freq: room.rest,
        gain: 0.0,
        q: 1.0,
    };
    let mut least = error(&[0.0; BANDS], wanted, importance);
    let steps = if room.peak { PEAK_STEPS } else { SHELF_STEPS };
    let ratio = (room.high / room.low).powf(1.0 / f64::from(steps));
    let widths: &[f64] = if room.peak { &WIDTHS } else { &[1.0] };
    for step in 0..=steps {
        let freq = room.low * ratio.powi(step as i32);
        for &q in widths {
            for half in -HALF_DBS..=HALF_DBS {
                let band = Band {
                    kind: room.kind,
                    freq,
                    gain: f64::from(half) * 0.5,
                    q,
                };
                let wrong = error(&band_response(&band, centres), wanted, importance);
                if wrong < least - TINY {
                    least = wrong;
                    best = band;
                }
            }
        }
    }
    best
}

/// A setting of a band that the fit of the four together moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Freq,
    Gain,
    Width,
}

/// The moves of the fit of the four together: each setting up and down.
const MOVES: [(Setting, bool); 6] = [
    (Setting::Freq, true),
    (Setting::Freq, false),
    (Setting::Gain, true),
    (Setting::Gain, false),
    (Setting::Width, true),
    (Setting::Width, false),
];

/// How far a move goes: the ratio of a frequency, a gain in dB, the ratio of a width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Steps {
    ratio: f64,
    gain: f64,
    widen: f64,
}

impl Steps {
    /// Half as far.
    #[must_use]
    fn halved(self) -> Steps {
        Steps {
            ratio: self.ratio.sqrt(),
            gain: self.gain / 2.0,
            widen: self.widen.sqrt(),
        }
    }
}

/// `band` moved by `steps` in `setting`, up or down, within `room`; none where that changes
/// nothing (a shelf has no width, and a setting at its bound stays).
fn moved(band: Band, room: Room, (setting, up): (Setting, bool), steps: Steps) -> Option<Band> {
    let mut next = band;
    match setting {
        Setting::Freq => {
            let by = if up { steps.ratio } else { steps.ratio.recip() };
            next.freq = (band.freq * by).clamp(room.low, room.high);
        }
        Setting::Gain => {
            let by = if up { steps.gain } else { -steps.gain };
            next.gain = (band.gain + by).clamp(-MOST_GAIN, MOST_GAIN);
        }
        Setting::Width => {
            if !room.peak {
                return None;
            }
            let by = if up { steps.widen } else { steps.widen.recip() };
            next.q = (band.q * by).clamp(WIDEST, NARROWEST);
        }
    }
    (next != band).then_some(next)
}

/// `bands` moved one setting at a time while a move brings their sum nearer `wanted`, the steps
/// halved after a round in which none did, for [`ROUNDS`] rounds.
fn refined(
    bands: &mut [Band; 4],
    wanted: &[f64; BANDS],
    importance: &[f64; BANDS],
    centres: &[f64; BANDS],
) {
    let mut made = bands.map(|band| band_response(&band, centres));
    let mut least = error(&summed(made.iter().copied()), wanted, importance);
    let mut steps = Steps {
        ratio: 2.0_f64.powf(1.0 / 6.0),
        gain: 0.5,
        widen: 2.0_f64.powf(0.25),
    };
    for _ in 0..ROUNDS {
        let mut better = false;
        for (at, room) in ROOMS.iter().enumerate() {
            for change in MOVES {
                let Some(candidate) = moved(bands[at], *room, change, steps) else {
                    continue;
                };
                let mut trial = made;
                trial[at] = band_response(&candidate, centres);
                let wrong = error(&summed(trial.iter().copied()), wanted, importance);
                if wrong < least - TINY {
                    bands[at] = candidate;
                    made = trial;
                    least = wrong;
                    better = true;
                }
            }
        }
        if !better {
            steps = steps.halved();
        }
    }
}

/// `value` to the nearest of `parts` a unit (100 for a hundredth).
fn rounded(value: f64, parts: f64) -> f64 {
    (value * parts).round() / parts
}

/// The equaliser of a clip of `bands`: on, each band on, its frequency to the hertz, its gain to
/// a tenth of a decibel, a peak's width to a hundredth (a shelf's at 1, which it does not use).
fn equalizer_of(bands: &[Band; 4]) -> Equalizer {
    Equalizer {
        on: true,
        bands: bands
            .iter()
            .map(|band| EqBand {
                on: true,
                kind: band.kind,
                freq: band.freq.round().clamp(20.0, 20_000.0),
                gain_db: rounded(band.gain, 10.0),
                q: if band.kind == EqKind::Bell {
                    rounded(band.q, 100.0).clamp(WIDEST, NARROWEST)
                } else {
                    1.0
                },
                ..EqBand::default()
            })
            .collect(),
        gain_db: 0.0,
    }
}

/// The equaliser of a clip fitted to `difference` (dB at each band), as `importance` weighs each
/// band (see the module): a low shelf (40–500 Hz), two peaks (80 Hz–8 kHz, Q 0.5–4) and a high
/// shelf (1.5–12 kHz), each of ±12 dB.
#[must_use]
pub fn fit(difference: &[f64; BANDS], importance: &[f64; BANDS]) -> Equalizer {
    let centres = centres();
    let mut bands = ROOMS.map(|room| Band {
        kind: room.kind,
        freq: room.rest,
        gain: 0.0,
        q: 1.0,
    });
    // Each alone on what the others leave: the shelves first, then the peaks.
    for at in [0, 3, 1, 2] {
        let others = summed(
            bands
                .iter()
                .enumerate()
                .filter(|&(other, _)| other != at)
                .map(|(_, band)| band_response(band, &centres)),
        );
        let wanted: [f64; BANDS] = std::array::from_fn(|band| difference[band] - others[band]);
        bands[at] = best_alone(ROOMS[at], &wanted, importance, &centres);
    }
    refined(&mut bands, difference, importance, &centres);
    equalizer_of(&bands)
}

/// The response of a clip's equaliser at each band, in dB: of its bands that are on and of the
/// kinds that the fit makes (shelves and peaks; another kind is left out), and its gain after
/// them; 0 dB where it is off.
#[must_use]
pub fn response(eq: &Equalizer) -> [f64; BANDS] {
    let mut made = [0.0; BANDS];
    if !eq.on {
        return made;
    }
    let centres = centres();
    for band in eq.bands.iter().filter(|band| band.on) {
        if !matches!(
            band.kind,
            EqKind::LowShelf | EqKind::Bell | EqKind::HighShelf
        ) {
            continue;
        }
        let fitted = Band {
            kind: band.kind,
            freq: band.freq,
            gain: band.gain_db,
            q: band.q,
        };
        for (into, db) in made.iter_mut().zip(band_response(&fitted, &centres)) {
            *into += db;
        }
    }
    let after = if eq.gain_db.is_finite() {
        eq.gain_db
    } else {
        0.0
    };
    made.map(|db| db + after)
}

/// The profile of a clip measured as `measured`, whose own equaliser's response is `eq_db` (dB
/// at each band; 0 where it is off), the power of each band weighted by `weights` in its loudness
/// (see the module): its spectrum with that response and its Volume in it, to a hundredth of a
/// decibel; its loudness with what the equaliser adds, to a hundredth; its RT60 to a thousandth of
/// a second. None where no speech is heard of it.
#[must_use]
pub fn profile(
    measured: &Measured,
    eq_db: &[f64; BANDS],
    weights: &[f64; BANDS],
) -> Option<Profile> {
    let (loudness, spectrum) = (measured.loudness?, measured.spectrum?);
    let added = loudness_change(&spectrum, eq_db, weights);
    let moved = if measured.volume_db.is_finite() {
        measured.volume_db
    } else {
        0.0
    };
    let heard: [f64; BANDS] = std::array::from_fn(|band| {
        if spectrum[band] <= FLOOR_DB {
            FLOOR_DB
        } else {
            rounded((spectrum[band] + eq_db[band] + moved).max(FLOOR_DB), 100.0)
        }
    });
    Some(Profile {
        loudness: rounded(loudness + added, 100.0),
        spectrum: heard,
        rt60: measured.rt60.map(|seconds| rounded(seconds, 1000.0)),
        model: MODEL.to_owned(),
    })
}

/// What the ambience of a clip is lowered by where `profile` (its RT60, in seconds) is drier than
/// `clip` by [`DRIER_S`] or more: 20·log10 of their ratio; none where it is not, or either is not
/// told.
fn drier(profile: Option<f64>, clip: Option<f64>) -> Option<f64> {
    let (profile, clip) = (profile?, clip?);
    (profile > 0.0 && clip > 0.0 && profile <= clip - DRIER_S)
        .then(|| 20.0 * (profile / clip).log10())
}

/// What matching a clip measured as `clip` to `profile` sets of it (see the module), the power of
/// each band weighted by `weights` (the K filter's power at the centres), `ambience_db` the
/// ambience of the Dialogue Separator in force on it (0 where none is): none where no speech is
/// heard of it, which is then left as it is.
#[must_use]
pub fn matched(
    profile: &Profile,
    clip: &Measured,
    weights: &[f64; BANDS],
    ambience_db: f64,
) -> Option<Matched> {
    let (loudness, spectrum) = (clip.loudness?, clip.spectrum?);
    let (wanted, importance) = difference(&profile.spectrum, &spectrum, weights);
    let eq = fit(&wanted, &importance);
    let added = loudness_change(&spectrum, &response(&eq), weights);
    let gain_db = rounded(profile.loudness - (loudness + added), 100.0);
    // RT60 is measured from the source, before any separator attenuation.
    let ambience_db = drier(profile.rt60, clip.rt60)
        .map(|lowered| rounded(lowered.clamp(OFF_DB, AMBIENCE_MOST_DB), 10.0))
        .or(match (profile.rt60, clip.rt60) {
            (Some(target), Some(source)) if target > 0.0 && source > 0.0 && ambience_db < 0.0 => {
                Some(0.0)
            }
            _ => None,
        });
    Some(Matched {
        gain_db,
        eq,
        ambience_db,
    })
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | bound | what |
    //! |---|---|
    //! | `0.05` dB | the level of a steady sine in its band is within this of its mean square (Parseval through a Hann window) |
    //! | `40` dB | a sine's band is at least this above the bands beside it (the window's leakage) |
    //! | `60` dB | a band of no sound heard is at least this under one that was heard |
    //! | `1e-9` | a loudness of cells of one energy is within this of that energy's |
    //! | `1e-6` s | the RT60 of falls of an exact slope is within this of it |
    //! | `0.75` dB | the fit of an equaliser of the four kinds that the fit makes gives its response back within this, band by band, where the bands count |
    //! | `0.01` dB | a cookbook band at its own frequency (a peak), or far within its shelf, is within this of its gain |

    use serde_json::{json, Value};

    use super::*;

    /// How near a sine's band is to its mean square, in dB.
    const SINE: f64 = 0.05;

    /// How near a loudness of cells of one energy is to that energy's.
    const SAME: f64 = 1e-9;

    /// How near a fitted equaliser's response is to the one fitted to, in dB.
    const FITTED: f64 = 0.75;

    /// The energy of a loudness, in LUFS.
    fn energy(lufs: f64) -> f64 {
        10.0_f64.powf((lufs + 0.691) / 10.0)
    }

    /// `seconds` of a sine of `freq` Hz and `amplitude` at `rate`.
    fn tone(rate: u32, freq: f64, amplitude: f64, seconds: f64) -> Vec<f32> {
        let count = (f64::from(rate) * seconds) as usize;
        (0..count)
            .map(|n| (amplitude * (TAU * freq * n as f64 / f64::from(rate)).sin()) as f32)
            .collect()
    }

    /// A spectrum like that of speech: highest at band 15 (about 630 Hz), 1.5 dB lower a band
    /// away from it.
    fn speech_like() -> [f64; BANDS] {
        std::array::from_fn(|band| -20.0 - 1.5 * (band as f64 - 15.0).abs())
    }

    /// A band of a clip's equaliser, on.
    fn band(kind: EqKind, freq: f64, gain_db: f64, q: f64) -> EqBand {
        EqBand {
            on: true,
            kind,
            freq,
            gain_db,
            q,
            ..EqBand::default()
        }
    }

    /// What is measured of a clip of `loudness` and `spectrum`, of no Volume.
    fn clip_of(loudness: f64, spectrum: [f64; BANDS], rt60: Option<f64>) -> Measured {
        Measured {
            loudness: Some(loudness),
            volume_db: 0.0,
            spectrum: Some(spectrum),
            rt60,
        }
    }

    /// A profile of `loudness` and `spectrum`.
    fn profile_of(loudness: f64, spectrum: [f64; BANDS], rt60: Option<f64>) -> Profile {
        Profile {
            loudness,
            spectrum,
            rt60,
            model: MODEL.to_owned(),
        }
    }

    #[test]
    fn the_bands_are_the_thirds_of_an_octave_from_20_hz_to_20_khz() {
        let centres = centres();
        assert!((centres[0] - 19.953).abs() < 0.001, "{}", centres[0]);
        assert_eq!(centres[17], 1000.0);
        assert!((centres[30] - 19_952.6).abs() < 0.1, "{}", centres[30]);
        for pair in centres.windows(2) {
            assert!((pair[1] / pair[0] - 10.0_f64.powf(0.1)).abs() < 1e-12);
        }
    }

    #[test]
    fn a_sine_is_heard_in_its_band_at_its_mean_square() {
        let samples = tone(48_000, 1000.0, 0.5, 2.0);
        let mut spectrum = Spectrum::new(48_000, vec![true; 20]);
        // Heard in two reads, a frame across the two.
        spectrum.push(&samples[..30_000]);
        spectrum.push(&samples[30_000..]);
        assert_eq!(spectrum.frames(), 22);
        let levels = spectrum.levels();
        let wanted = 10.0 * 0.125_f64.log10();
        assert!((levels[17] - wanted).abs() < SINE, "{}", levels[17]);
        assert!(levels[16] < wanted - 40.0, "{}", levels[16]);
        assert!(levels[18] < wanted - 40.0, "{}", levels[18]);
    }

    #[test]
    fn only_the_frames_of_speech_are_heard() {
        // 1.5 s of 100 Hz, then 2 s of 1 kHz; speech from 2 s on.
        let mut samples = tone(48_000, 100.0, 0.5, 1.5);
        samples.extend(tone(48_000, 1000.0, 0.5, 2.0));
        let speech: Vec<bool> = (0..35).map(|block| block >= 20).collect();
        let mut spectrum = Spectrum::new(48_000, speech);
        spectrum.push(&samples);
        assert_eq!(spectrum.frames(), 17);
        let levels = spectrum.levels();
        assert!(
            levels[7] < levels[17] - 60.0,
            "{} {}",
            levels[7],
            levels[17]
        );
        // Nothing heard: every band at the floor.
        let none = Spectrum::new(48_000, vec![false; 35]);
        assert_eq!(none.levels(), [FLOOR_DB; BANDS]);
        assert_eq!(none.frames(), 0);
    }

    #[test]
    fn the_loudness_of_a_clip_is_that_of_its_speech_moved_by_its_volume() {
        let cells = vec![energy(-23.0); 1000];
        let speech = vec![true; 100];
        let quiet = Spectrum::new(48_000, speech.clone());
        let plain = measured(&cells, &speech, &[], &quiet);
        assert!((plain.loudness.unwrap() + 23.0).abs() < SAME);
        assert_eq!(plain.spectrum, None);
        assert_eq!(plain.volume_db, 0.0);
        let louder = measured(&cells, &speech, &[6.0; 100], &quiet);
        assert!((louder.loudness.unwrap() + 17.0).abs() < SAME);
        assert!((louder.volume_db - 6.0).abs() < SAME);
        // Loud sound that is not speech is left out.
        let mut mixed = cells.clone();
        for cell in &mut mixed[500..] {
            *cell = energy(-10.0);
        }
        let half: Vec<bool> = (0..100).map(|block| block < 45).collect();
        let gated = measured(&mixed, &half, &[], &quiet);
        assert!((gated.loudness.unwrap() + 23.0).abs() < SAME);
        // No speech, no loudness; and a steady sound has no falls to time.
        assert_eq!(measured(&cells, &[false; 100], &[], &quiet).loudness, None);
        assert_eq!(plain.rt60, None);
    }

    /// The energies of `periods` bursts of speech of 300 ms at 0 dB, each falling at the slope of
    /// `rt60` to a floor at −60 dB that lasts 500 ms; and which cells are speech (the bursts).
    fn decays(rt60: f64, periods: usize) -> (Vec<f64>, Vec<bool>) {
        let fall = 60.0 / (rt60 * CELLS_A_SECOND);
        let (mut levels, mut speech) = (Vec::new(), Vec::new());
        for _ in 0..periods {
            levels.extend([0.0; 30]);
            speech.extend([true; 30]);
            let mut level = 0.0;
            loop {
                level -= fall;
                if level < -60.0 {
                    break;
                }
                levels.push(level);
                speech.push(false);
            }
            levels.extend([-60.0; 50]);
            speech.extend([false; 50]);
        }
        let cells = levels
            .iter()
            .map(|level| 10.0_f64.powf(level / 10.0))
            .collect();
        (cells, speech)
    }

    #[test]
    fn the_rt60_of_falls_of_a_known_slope_is_that_slope() {
        for seconds in [0.3, 0.5, 1.0] {
            let (cells, speech) = decays(seconds, 10);
            let found = rt60(&cells, &speech).unwrap();
            assert!((found - seconds).abs() < 1e-6, "{seconds}: {found}");
        }
        // Too few falls tell nothing.
        let (cells, speech) = decays(0.5, 2);
        assert_eq!(rt60(&cells, &speech), None);
        // Nor a sound whose levels span too little.
        assert_eq!(rt60(&[1.0; 500], &[true; 500]), None);
    }

    #[test]
    fn a_cookbook_band_has_its_gain_at_its_frequency_and_its_shelf() {
        let peak = Band {
            kind: EqKind::Bell,
            freq: 1000.0,
            gain: 6.0,
            q: 1.0,
        };
        assert!((band_db(&peak, 1000.0) - 6.0).abs() < 0.01);
        assert!(band_db(&peak, 10.0).abs() < 0.01);
        let low = Band {
            kind: EqKind::LowShelf,
            freq: 500.0,
            gain: -6.0,
            q: 1.0,
        };
        assert!((band_db(&low, 5.0) + 6.0).abs() < 0.01);
        assert!(band_db(&low, 20_000.0).abs() < 0.01);
        let high = Band {
            kind: EqKind::HighShelf,
            freq: 2000.0,
            gain: 4.0,
            q: 1.0,
        };
        assert!((band_db(&high, 23_900.0) - 4.0).abs() < 0.01);
        assert!(band_db(&high, 20.0).abs() < 0.01);
        // At no gain, nothing.
        let flat = Band { gain: 0.0, ..peak };
        assert_eq!(band_db(&flat, 1000.0), 0.0);
    }

    #[test]
    fn the_fit_of_an_equaliser_of_its_own_kinds_gives_its_response_back() {
        let known = Equalizer {
            on: true,
            bands: vec![
                band(EqKind::LowShelf, 120.0, 4.0, 1.0),
                band(EqKind::Bell, 800.0, -3.0, 1.0),
                band(EqKind::Bell, 3000.0, 5.0, 2.0),
                band(EqKind::HighShelf, 8000.0, -4.0, 1.0),
            ],
            gain_db: 0.0,
        };
        let wanted = response(&known);
        let importance: [f64; BANDS] =
            std::array::from_fn(|band| if (4..=28).contains(&band) { 1.0 } else { 0.0 });
        let made = fit(&wanted, &importance);
        assert_eq!(made.check(false), Ok(()));
        let got = response(&made);
        let worst = (4..=28)
            .map(|at| (got[at] - wanted[at]).abs())
            .fold(0.0, f64::max);
        assert!(worst < FITTED, "{got:?} against {wanted:?}");
        let kinds: Vec<EqKind> = made.bands.iter().map(|band| band.kind).collect();
        assert_eq!(
            kinds,
            [
                EqKind::LowShelf,
                EqKind::Bell,
                EqKind::Bell,
                EqKind::HighShelf
            ]
        );
    }

    #[test]
    fn a_flat_difference_fits_an_equaliser_of_no_gain() {
        let made = fit(&[0.0; BANDS], &[1.0; BANDS]);
        assert!(made.on);
        assert!(made.bands.iter().all(|band| band.gain_db == 0.0 && band.on));
        assert_eq!(response(&made), [0.0; BANDS]);
        assert_eq!(made.check(false), Ok(()));
    }

    #[test]
    fn the_difference_of_two_spectra_leaves_their_levels_out() {
        let clip = speech_like();
        let louder = clip.map(|level| level + 10.0);
        let (made, importance) = difference(&louder, &clip, &[1.0; BANDS]);
        assert!(made.iter().all(|db| db.abs() < SAME), "{made:?}");
        // Bands under 50 Hz and over 16 kHz do not count; the loud middle does fully.
        assert_eq!(importance[3], 0.0);
        assert_eq!(importance[30], 0.0);
        assert_eq!(importance[15], 1.0);
        // A step of 6 dB from band 20 on is told as one, wherever the levels come to.
        let brighter: [f64; BANDS] =
            std::array::from_fn(|band| clip[band] + if band >= 20 { 6.0 } else { 0.0 });
        let (made, _) = difference(&brighter, &clip, &[1.0; BANDS]);
        assert!((made[25] - made[10] - 6.0).abs() < SAME, "{made:?}");
    }

    #[test]
    fn matching_a_clip_moves_its_volume_by_the_difference_of_loudness() {
        let spectrum = speech_like();
        let made = matched(
            &profile_of(-20.0, spectrum, None),
            &clip_of(-26.0, spectrum, None),
            &[1.0; BANDS],
            0.0,
        )
        .unwrap();
        assert_eq!(made.gain_db, 6.0);
        assert_eq!(made.ambience_db, None);
        assert!(made.eq.bands.iter().all(|band| band.gain_db == 0.0));
        // Of a clip of no speech, nothing.
        let silent = Measured {
            loudness: None,
            ..clip_of(-26.0, spectrum, None)
        };
        assert_eq!(
            matched(
                &profile_of(-20.0, spectrum, None),
                &silent,
                &[1.0; BANDS],
                0.0
            ),
            None
        );
    }

    #[test]
    fn a_brighter_profile_fits_a_lift_of_the_highs_that_its_volume_makes_up_for() {
        let clip = speech_like();
        let brighter: [f64; BANDS] =
            std::array::from_fn(|band| clip[band] + if band >= 24 { 6.0 } else { 0.0 });
        let made = matched(
            &profile_of(-23.0, brighter, None),
            &clip_of(-23.0, clip, None),
            &[1.0; BANDS],
            0.0,
        )
        .unwrap();
        let got = response(&made.eq);
        assert!(got[27] - got[12] > 3.0, "{got:?}");
        // What the equaliser adds is taken back from the Volume.
        let added = loudness_change(&clip, &got, &[1.0; BANDS]);
        assert!(
            (made.gain_db + added).abs() < 0.006,
            "{} {added}",
            made.gain_db
        );
    }

    #[test]
    fn a_drier_profile_lowers_the_ambience_by_the_ratio_of_the_rt60s() {
        let spectrum = speech_like();
        let ambience = |profile: Option<f64>, clip: Option<f64>, now: f64| {
            matched(
                &profile_of(-20.0, spectrum, profile),
                &clip_of(-20.0, spectrum, clip),
                &[1.0; BANDS],
                now,
            )
            .unwrap()
            .ambience_db
        };
        assert_eq!(ambience(Some(0.4), Some(0.8), 0.0), Some(-6.0));
        assert_eq!(ambience(Some(0.4), Some(0.8), -10.0), Some(-6.0));
        assert_eq!(ambience(Some(0.4), Some(0.8), -58.0), Some(-6.0));
        assert_eq!(ambience(Some(0.9), Some(0.8), -6.0), Some(0.0));
        // Not drier by a tenth of a second, wetter, or untold: nothing.
        assert_eq!(ambience(Some(0.4), Some(0.45), 0.0), None);
        assert_eq!(ambience(Some(0.9), Some(0.8), 0.0), None);
        assert_eq!(ambience(None, Some(0.8), 0.0), None);
        assert_eq!(ambience(Some(0.4), None, 0.0), None);
    }

    #[test]
    fn a_profile_is_what_is_heard_of_a_clip_with_its_own_equaliser_and_volume() {
        let spectrum = speech_like();
        let measured = Measured {
            loudness: Some(-24.0),
            volume_db: 2.0,
            spectrum: Some(spectrum),
            rt60: Some(0.456_7),
        };
        let mut eq_db = [0.0; BANDS];
        eq_db[25] = 6.0;
        let made = profile(&measured, &eq_db, &[1.0; BANDS]).unwrap();
        assert_eq!(made.spectrum[25], rounded(spectrum[25] + 8.0, 100.0));
        assert_eq!(made.spectrum[10], rounded(spectrum[10] + 2.0, 100.0));
        assert_eq!(made.rt60, Some(0.457));
        assert_eq!(made.model, MODEL);
        let added = loudness_change(&spectrum, &eq_db, &[1.0; BANDS]);
        assert!(added > 0.0);
        assert!((made.loudness - (-24.0 + added)).abs() < 0.006);
        assert!(made.is_usable());
        // Of no speech, none.
        let silent = Measured {
            spectrum: None,
            ..measured
        };
        assert_eq!(profile(&silent, &eq_db, &[1.0; BANDS]), None);
    }

    #[test]
    fn a_profile_is_written_and_read_as_the_protocol_says() {
        let profile = profile_of(-23.5, [-40.0; BANDS], None);
        let written = serde_json::to_value(&profile).unwrap();
        assert_eq!(written["rt60"], Value::Null);
        assert_eq!(written["model"], "dsp/1");
        assert_eq!(written["spectrum"].as_array().map(Vec::len), Some(BANDS));
        let read: Profile = serde_json::from_value(written).unwrap();
        assert_eq!(read, profile);
        // A spectrum of another count, and a field that is not a profile's, are refused.
        let short = json!({"loudness": -20, "spectrum": [0.0], "rt60": 0.4, "model": "dsp/1"});
        assert!(serde_json::from_value::<Profile>(short).is_err());
        let mut more = serde_json::to_value(&profile).unwrap();
        more["reverb"] = json!(1.0);
        assert!(serde_json::from_value::<Profile>(more).is_err());
        // Another model's profile, or one of no number, is of no use.
        let other = Profile {
            model: "dsp/2".to_owned(),
            ..profile.clone()
        };
        assert!(!other.is_usable());
        let endless = Profile {
            rt60: Some(f64::INFINITY),
            ..profile.clone()
        };
        assert!(!endless.is_usable());
        assert!(profile.is_usable());
    }
}
