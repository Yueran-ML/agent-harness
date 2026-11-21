//! Where one recording lies against another, to the sample: the lag at which their waves fit,
//! measured in short windows spread over what they share.
//!
//! The features ([`mod@crate::coarse`]) say the lag to a hundredth of a second. About that lag the
//! sound itself is laid against itself: a window of two seconds of the second recording is
//! slid over the first, a few hundredths of a second either way, and where the sum of their
//! products is highest for what the two hold there is the lag of that window, to the sample.
//! Between the samples the top of the peak is read from the parabola through it and its two
//! neighbours.
//!
//! # Why windows, and why within a band
//!
//! - Windows, because of the drift ([`crate::line`]): over an hour the lag changes by many
//!   samples, and one sum over the whole would smear it. Each window measures the lag where it
//!   lies, and the line through the windows gives the lag everywhere, and the drift. And a
//!   window that holds no sound, or an echo louder than the sound, is put aside by that line
//!   without spoiling the rest.
//! - Within a band, 300 Hz to 3400 Hz, because that is where two microphones hear the same:
//!   below it are rumble, wind and hum, which each has of its own and which, being slow, give
//!   broad peaks; above it a small microphone at a distance has little left. The band is cut
//!   in the spectra, which the sums of products are made from in any case, so it costs nothing
//!   and shifts nothing: no phase is touched.
//!
//! # Weighting
//!
//! [`Weighting::Plain`] is the sum of products itself, over the root of the energies of the
//! two: a correlation between −1 and 1, which is the strength of the measure. That is what the
//! editors that align by sound use.
//!
//! [`Weighting::Phat`] gives every frequency of the band the same weight whatever it holds of
//! the sound (the phase transform of the generalised cross-correlation): its peak is sharper
//! in a room that echoes, and it is drawn to noise where one of the two has no sound in a part
//! of the band. It is here to be tried on real recordings; its strength is the height of the
//! peak as a part of what a perfect fit would give.
//!
//! # Reading
//!
//! Nothing here reads a file. [`windows`] says which samples of each recording to read,
//! [`Matcher::measure`] takes them, and [`fit`] lays the line: so the engine reads a few
//! seconds about each of two dozen places, not the hour. [`fine`] does all three of sound that
//! is in memory.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::fft::{Complex32, Fft};
use crate::line::{self, Point, Track};
use crate::vertex;

/// How the frequencies of the band are weighted (see the module's doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weighting {
    /// As they are.
    #[default]
    Plain,
    /// Each alike: the phase transform.
    Phat,
}

/// How the lag is measured to the sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FineOptions {
    /// The length of a window, in seconds.
    pub window: f64,
    /// The most windows that are measured, spread evenly over what the recordings share.
    pub windows: usize,
    /// How far either way of the lag that is expected a window is slid, in seconds: more than
    /// the hundredth of a second that the features are sure to.
    pub search: f64,
    /// The drift that is allowed for beyond that: a window is slid this much further for each
    /// second that it lies from where the lag was measured (as a part: 300e-6 is 300 parts in
    /// a million).
    pub allowance: f64,
    /// The lowest frequency of the band, in Hz.
    pub low_hz: f64,
    /// The highest, in Hz.
    pub high_hz: f64,
    /// How the frequencies of the band are weighted.
    pub weighting: Weighting,
    /// The least strength of a window that is kept: below it nothing was found in it.
    pub min_strength: f64,
    /// How far from the line a window may lie and be fitted, in seconds: a quarter of a
    /// millisecond, which is two samples of 8000 a second.
    pub tolerance: f64,
}

impl Default for FineOptions {
    fn default() -> Self {
        FineOptions {
            window: 2.0,
            windows: 24,
            search: 0.03,
            allowance: crate::coarse::MOST_DRIFT,
            low_hz: 300.0,
            high_hz: 3400.0,
            weighting: Weighting::Plain,
            min_strength: 0.08,
            tolerance: 0.000_25,
        }
    }
}

/// The mean square of a window, within the band, below which it holds no sound: −120 dB of the
/// full scale.
const NO_SOUND: f64 = 1e-12;

/// The shortest window, in parts of a second: a quarter.
const SHORTEST: u32 = 4;

/// A window to measure: the samples of each recording to read for it. Those of the first are
/// those of the second where the lag is as expected, and as many more before and after as the
/// window is slid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The samples of the first recording.
    pub first: Range<usize>,
    /// The samples of the second.
    pub second: Range<usize>,
}

impl Window {
    /// How many samples either way the window is slid.
    #[must_use]
    pub fn radius(&self) -> usize {
        self.first.len().saturating_sub(self.second.len()) / 2
    }

    /// The lag at the middle of where the window is slid: the lag that was expected.
    fn expected(&self) -> i64 {
        self.first.start as i64 + self.radius() as i64 - self.second.start as i64
    }
}

/// The lag that a window measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    /// The sample of the first recording that the middle of the window was found at.
    pub at: f64,
    /// The lag there, in samples.
    pub lag: f64,
    /// How well the two fit there, from 0 to 1 (see [`Weighting`]).
    pub strength: f64,
}

/// Where the second recording lies against the first, to the sample.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fine {
    /// The lag, in samples, and how it changes along the first recording: level where fewer
    /// than three windows could be fitted.
    pub track: Track,
    /// How many windows the line was fitted to.
    pub used: usize,
    /// How many windows were to be measured.
    pub of: usize,
    /// The root of the mean square of what the windows fitted lie from the line, in samples.
    pub rms: f64,
    /// The median strength of the windows that measured a lag.
    pub strength: f64,
}

/// The windows to measure of two recordings of `first_len` and `second_len` samples at `rate`
/// a second, whose lag is `about` (in samples): at most [`FineOptions::windows`], spread
/// evenly over what the two share, the first and the last as far from its ends as a window is
/// slid there. Where
/// they share less than a window, one shorter window in the middle of it; where less than a
/// quarter of a second, none.
#[must_use]
pub fn windows(
    rate: u32,
    first_len: usize,
    second_len: usize,
    about: &Track,
    options: &FineOptions,
) -> Vec<Window> {
    let search = (options.search * f64::from(rate)).ceil().max(0.0) as usize;
    // The place p of the second recording sounds at the place t of the first where
    // p = t − lag(t): what they share runs from t = 0 or p = 0 to the end of either.
    let from = (-about.lag_at(0.0)).max(0.0).ceil();
    let to = (first_len as f64 - about.lag_at(first_len as f64))
        .min(second_len as f64)
        .floor();
    if to <= from {
        return Vec::new();
    }
    // How much further a window at a place of the first recording is slid for the drift.
    let further = |place: f64| {
        (options.allowance * (place - about.at).abs())
            .ceil()
            .max(0.0) as usize
    };
    let reach = search + further(about.place_of(from)).max(further(about.place_of(to)));
    let (from, to) = (from as usize + reach, (to as usize).saturating_sub(reach));
    let span = to.saturating_sub(from);
    let length = ((options.window * f64::from(rate)).round().max(1.0) as usize).min(span);
    if length == 0 || length < (rate / SHORTEST) as usize {
        return Vec::new();
    }
    let count = options.windows.min(span / length).max(1);
    (0..count)
        .filter_map(|n| {
            let start = from
                + if count == 1 {
                    (span - length) / 2
                } else {
                    n * (span - length) / (count - 1)
                };
            let middle = (start + length / 2) as f64;
            let place = about.place_of(middle);
            let lag = (place - middle).round() as i64;
            let radius = (search + further(place)).min(length);
            let first_from = start as i64 + lag - radius as i64;
            let first_to = first_from + (length + 2 * radius) as i64;
            (first_from >= 0 && first_to <= first_len as i64).then(|| Window {
                first: first_from as usize..first_to as usize,
                second: start..start + length,
            })
        })
        .collect()
}

/// Measures windows of sound at one rate: it keeps the transform and the room that windows of
/// one length need from one to the next.
pub struct Matcher {
    rate: u32,
    options: FineOptions,
    fft: Option<Fft>,
    first: Vec<f32>,
    second: Vec<f32>,
    first_spectrum: Vec<Complex32>,
    second_spectrum: Vec<Complex32>,
    squares: Vec<f64>,
    scores: Vec<f64>,
}

impl std::fmt::Debug for Matcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Matcher")
            .field("rate", &self.rate)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

impl Matcher {
    /// A matcher of sound of one channel at `rate` samples a second.
    #[must_use]
    pub fn new(rate: u32, options: &FineOptions) -> Self {
        Matcher {
            rate,
            options: *options,
            fft: None,
            first: Vec::new(),
            second: Vec::new(),
            first_spectrum: Vec::new(),
            second_spectrum: Vec::new(),
            squares: Vec::new(),
            scores: Vec::new(),
        }
    }

    /// The lag of a window: `first` and `second` are the samples of the two recordings that
    /// `window` names. None where they are not as long as it says, where either holds no
    /// sound in the band, where the best fit is weaker than [`FineOptions::min_strength`], or
    /// where it is at the end of where the window was slid, so that the true lag may lie
    /// beyond.
    #[allow(
        clippy::too_many_lines,
        reason = "one measure, told in order: the spectra, the band, the sums and the peak"
    )]
    pub fn measure(&mut self, first: &[f32], second: &[f32], window: &Window) -> Option<Measure> {
        let length = second.len();
        let radius = window.radius();
        if length == 0
            || first.len() != window.first.len()
            || length != window.second.len()
            || first.len() != length + 2 * radius
        {
            return None;
        }
        let size = first.len().next_power_of_two();
        if self.fft.as_ref().is_none_or(|fft| fft.size() != size) {
            let fft = Fft::new(size);
            self.first_spectrum = vec![Complex32::default(); fft.bins()];
            self.second_spectrum = vec![Complex32::default(); fft.bins()];
            self.fft = Some(fft);
        }
        let fft = self.fft.as_mut()?;
        for (signal, samples) in [(&mut self.first, first), (&mut self.second, second)] {
            signal.clear();
            signal.extend(samples.iter().map(
                |&sample| {
                    if sample.is_finite() {
                        sample
                    } else {
                        0.0
                    }
                },
            ));
            signal.resize(size, 0.0);
        }
        fft.forward(&mut self.first, &mut self.first_spectrum);
        fft.forward(&mut self.second, &mut self.second_spectrum);
        // The band, without the bin of no frequency and that of half the rate.
        let hz = f64::from(self.rate) / size as f64;
        let low = (self.options.low_hz / hz).ceil().max(1.0) as usize;
        let high = ((self.options.high_hz / hz).floor().max(0.0) as usize)
            .min((size / 2).saturating_sub(1));
        if low > high {
            return None;
        }
        let mut energy = 0.0_f64;
        for (bin, (ours, theirs)) in self
            .first_spectrum
            .iter_mut()
            .zip(&mut self.second_spectrum)
            .enumerate()
        {
            if bin < low || bin > high {
                *ours = Complex32::default();
                *theirs = Complex32::default();
            } else {
                energy += f64::from(theirs.norm_sqr());
                let cross = *ours * theirs.conj();
                *theirs = match self.options.weighting {
                    Weighting::Plain => cross,
                    Weighting::Phat => {
                        let norm = cross.norm();
                        if norm > 0.0 {
                            cross / norm
                        } else {
                            Complex32::default()
                        }
                    }
                };
            }
        }
        // The energy of the second within the band, by the theorem of Parseval.
        let energy = energy * 2.0 / size as f64;
        if energy <= NO_SOUND * length as f64 {
            return None;
        }
        // `second[k]` becomes the sum over t of first[t + k] · second[t], both within the
        // band; `first` becomes the first within the band.
        fft.inverse(&mut self.second_spectrum, &mut self.second);
        fft.inverse(&mut self.first_spectrum, &mut self.first);
        self.squares.clear();
        let mut sum = 0.0_f64;
        self.squares.push(sum);
        for &sample in &self.first[..first.len()] {
            sum += f64::from(sample) * f64::from(sample);
            self.squares.push(sum);
        }
        let perfect = 2.0 * (high - low + 1) as f64 / size as f64;
        self.scores.clear();
        for (slide, &product) in self.second[..=2 * radius].iter().enumerate() {
            let score = match self.options.weighting {
                Weighting::Plain => {
                    let under = self.squares[slide + length] - self.squares[slide];
                    if under > NO_SOUND * length as f64 {
                        f64::from(product) / (under * energy).sqrt()
                    } else {
                        0.0
                    }
                }
                Weighting::Phat => f64::from(product) / perfect,
            };
            self.scores.push(score);
        }
        let (top, &strength) = self
            .scores
            .iter()
            .enumerate()
            .max_by(|one, other| one.1.total_cmp(other.1))?;
        if strength < self.options.min_strength {
            return None;
        }
        let fraction = if radius == 0 {
            0.0
        } else if top == 0 || top == 2 * radius {
            return None;
        } else {
            vertex(self.scores[top - 1], strength, self.scores[top + 1])
        };
        let moved = top as f64 - radius as f64 + fraction;
        Some(Measure {
            at: window.first.start as f64 + radius as f64 + moved + length as f64 / 2.0,
            lag: window.expected() as f64 + moved,
            strength: strength.min(1.0),
        })
    }
}

/// The lag of two recordings to the sample, from what `planned` windows measured, where
/// `measures` are of those that measured anything: the line through them ([`line::fit`]). None
/// where none did.
#[must_use]
pub fn fit(measures: &[Measure], planned: usize, rate: u32, options: &FineOptions) -> Option<Fine> {
    let points: Vec<Point> = measures
        .iter()
        .map(|measure| Point {
            at: measure.at,
            lag: measure.lag,
        })
        .collect();
    let line = line::fit(&points, options.tolerance * f64::from(rate))?;
    let mut strengths: Vec<f64> = measures.iter().map(|measure| measure.strength).collect();
    Some(Fine {
        track: line.track,
        used: line.used,
        of: planned.max(measures.len()),
        rms: line.rms,
        strength: line::median(&mut strengths)?,
    })
}

/// The lag of two recordings that are in memory, to the sample, about the lag `about` (in
/// samples) that their features gave: [`windows`], [`Matcher::measure`] of each, and [`fit`].
/// None where no window measured anything: then the lag of the features stands.
#[must_use]
pub fn fine(
    first: &[f32],
    second: &[f32],
    rate: u32,
    about: &Track,
    options: &FineOptions,
) -> Option<Fine> {
    let planned = windows(rate, first.len(), second.len(), about, options);
    let mut matcher = Matcher::new(rate, options);
    let measures: Vec<Measure> = planned
        .iter()
        .filter_map(|window| {
            let ours = first.get(window.first.clone())?;
            let theirs = second.get(window.second.clone())?;
            matcher.measure(ours, theirs, window)
        })
        .collect();
    fit(&measures, planned.len(), rate, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The options, with no drift allowed for: every window is slid a search either way.
    fn level() -> FineOptions {
        FineOptions {
            allowance: 0.0,
            ..FineOptions::default()
        }
    }

    #[test]
    fn the_windows_are_spread_over_what_two_recordings_share() {
        // The second starts 5 s into a first of 60 s, and lasts 20 s: at 8000 samples a
        // second, a search of 240 samples and windows of 16000.
        let options = level();
        let planned = windows(8000, 480_000, 160_000, &Track::steady(40_000.0), &options);
        // 160000 less a search at each end hold nine windows end to end.
        assert_eq!(planned.len(), 9);
        assert_eq!(planned[0].second, 240..16_240);
        assert_eq!(planned[0].first, 40_000..56_480);
        assert_eq!(planned[8].second, 143_760..159_760);
        for window in &planned {
            assert_eq!(window.radius(), 240);
            assert_eq!(window.expected(), 40_000);
            assert_eq!(window.second.len(), 16_000);
        }
    }

    #[test]
    fn no_more_windows_are_planned_than_are_asked_for() {
        let options = FineOptions {
            windows: 4,
            ..level()
        };
        let planned = windows(8000, 4_000_000, 4_000_000, &Track::steady(0.0), &options);
        assert_eq!(planned.len(), 4);
        assert_eq!(planned[0].second.start, 240);
        assert_eq!(planned[3].second.end, 4_000_000 - 240);
    }

    #[test]
    fn a_second_recording_that_starts_first_is_measured_where_the_first_runs() {
        // The second starts 10 s before the first, which lasts 30 s.
        let planned = windows(8000, 240_000, 800_000, &Track::steady(-80_000.0), &level());
        assert_eq!(planned.len(), 14);
        assert_eq!(planned[0].second.start, 80_240);
        assert_eq!(planned[0].first.start, 0);
        assert_eq!(planned[13].first.end, 240_000);
    }

    #[test]
    fn what_two_recordings_share_of_less_than_a_window_is_one_shorter_window() {
        // They share the last second of the first.
        let options = level();
        let planned = windows(8000, 80_000, 80_000, &Track::steady(72_000.0), &options);
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].second, 240..7760);
        // Of less than a quarter of a second, or of nothing, none.
        assert_eq!(
            windows(8000, 80_000, 80_000, &Track::steady(78_000.0), &options),
            [] as [Window; 0]
        );
        assert_eq!(
            windows(8000, 80_000, 80_000, &Track::steady(90_000.0), &options),
            [] as [Window; 0]
        );
    }

    #[test]
    fn a_window_far_from_where_the_lag_was_measured_is_slid_further() {
        // An hour of 8000 samples a second, its lag measured at its start: the last window
        // lies 3598 s from there, and 300 parts in a million of that are 8635 samples.
        let options = FineOptions::default();
        let planned = windows(8000, 28_800_000, 28_800_000, &Track::steady(0.0), &options);
        assert_eq!(planned.len(), 24);
        assert!((240..=250).contains(&planned[0].radius()), "{planned:?}");
        assert!((8870..=8880).contains(&planned[23].radius()), "{planned:?}");
        // Every window lies within both recordings.
        assert!(planned
            .iter()
            .all(|window| window.first.end <= 28_800_000 && window.second.end <= 28_800_000));
    }
}
