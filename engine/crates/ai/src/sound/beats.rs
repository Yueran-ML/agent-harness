//! Beats of music found by DSP, and what is told of beats however they were found (video spec
//! §13.5, the research §3.9): the job `beats` runs Beat This where it is installed and this where
//! it is not, and tells the tempo and the meter of either by [`tempo`] and [`meter`].
//!
//! - **Onsets.** The spectral flux of the sound's mel bands: frames of [`FRAME`] samples every
//!   [`HOP`], each frame's 40 bands from 30 Hz to 8 kHz in decibels (floored 80 dB below full
//!   scale), and the rises of every band from the frame before summed. [`Envelope`] takes the
//!   sound a block at a time, so that a long recording is never held whole.
//! - **Tempo.** The flux high-passed at 0.4 Hz, smoothed by a Gaussian of 12 ms and divided by its
//!   deviation; its autocorrelation over the periods of 30 to 300 beats a minute, weighted by a
//!   log-normal prior centred on 120 beats a minute (one octave of deviation), the best period
//!   found between frames by the parabola through its neighbours.
//! - **Beats.** Ellis's dynamic programme (D. P. W. Ellis, "Beat Tracking by Dynamic
//!   Programming", 2007): the best score of a beat at each frame is its onset and the best of a
//!   beat before it, from half to twice the period back, less `TIGHTNESS × (ln(gap / period))²`;
//!   the beats are traced back from the best score. The weak beats at either end (of an onset
//!   below half of the beats' root mean square) are taken away, and each beat is moved to the
//!   middle of its onset (its peak within [`SNAP`] frames, weighed over [`REACH`] frames about the
//!   peak), then by [`DELAY`]: a sound is seen as it enters a frame, before the frame's middle.
//!
//! The DSP tells no downbeats, so the meter of its beats is not told. Times are seconds from the
//! first sample given.
//!
//! A long recording is given to Beat This in [`parts`] that overlap, so that its sound and its
//! spectrogram are never held whole; [`Merged`] keeps the beats of each part that lie in what it
//! owns, so that a beat that two parts found is kept once, of the part whose middle is nearer.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    reason = "frames and samples are counted in floats and back, far below where f64 loses one"
)]

use std::f64::consts::PI;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

/// The samples a second of the sound that the DSP takes: Beat This's, so that the job reads the
/// sound of media once for either.
pub const RATE: u32 = 22_050;

/// The samples of a frame of the spectrogram (46 ms).
pub const FRAME: usize = 1024;

/// The samples from one frame to the next (5.8 ms): fine enough that a beat is placed within a
/// millisecond or two once it is moved to the middle of its onset.
pub const HOP: usize = 128;

/// The frames a second of the flux.
pub const FRAMES_A_SECOND: f64 = RATE as f64 / HOP as f64;

/// How many samples after the middle of the frame in which an onset is seen the sound began: a
/// sound is seen as it enters the frame, about a hop inside its leading edge.
pub const DELAY: f64 = (FRAME / 2 - HOP) as f64;

/// The beats that an interval of [`tempo`] is measured over, so that the rounding of each time to
/// a frame (of 20 ms for Beat This) is shared among them.
pub const SPAN: usize = 8;

/// The mel bands that the flux is summed over, and the frequencies that they span.
const BANDS: usize = 40;
const LOWEST_HZ: f64 = 30.0;
const HIGHEST_HZ: f64 = 8000.0;

/// The level of a band, as a share of full scale, below which it is taken as silence (−80 dB).
const FLOOR: f32 = 1e-4;

/// What the magnitude of a bin is multiplied by so that a sine of full scale has a level of 1:
/// the Hann window holds half of the frame's samples.
const SCALE: f32 = 4.0 / FRAME as f32;

/// The cut-off of the high pass that takes the slow swell of the flux away (Ellis's).
const CUTOFF_HZ: f64 = 0.4;

/// The deviation of the Gaussian that the flux is smoothed by, in frames.
const SMOOTH: f64 = 2.0;

/// The tempo that the prior is centred on, and its deviation in octaves.
const PRIOR_BPM: f64 = 120.0;
const PRIOR_OCTAVES: f64 = 1.0;

/// The tempi that are looked for.
const SLOWEST_BPM: f64 = 30.0;
const FASTEST_BPM: f64 = 300.0;

/// How dearly the programme pays for a gap between beats that is not the period: α of Ellis's
/// `α × (ln(gap / period))²` (librosa's tightness).
const TIGHTNESS: f64 = 100.0;

/// The frames on either side of a beat that the peak of its onset is looked for in.
pub const SNAP: usize = 4;

/// The frames on either side of that peak that the middle of the onset is weighed over.
pub const REACH: usize = 6;

/// A mel band: the first bin of the spectrum that it takes, and the weight of that bin and of
/// each after it.
struct Band {
    first: usize,
    weights: Vec<f32>,
}

/// The onsets of sound, a frame at a time: the spectral flux of its mel bands, frame `k` centred
/// on sample `k × HOP` of the sound (the frames at its start reach before it, into silence).
pub struct Envelope {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    bands: Vec<Band>,
    /// The samples not framed yet, from the first sample of the next frame.
    held: Vec<f32>,
    frame: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    /// The level of each band in the frame before, in decibels.
    before: Vec<f32>,
    flux: Vec<f32>,
}

impl Envelope {
    /// An envelope of no sound yet.
    #[must_use]
    pub fn new() -> Envelope {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FRAME);
        let spectrum = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        Envelope {
            fft,
            window: hann(),
            bands: mel_bands(),
            held: vec![0.0; FRAME / 2],
            frame: vec![0.0; FRAME],
            spectrum,
            scratch,
            before: vec![decibels(0.0); BANDS],
            flux: Vec::new(),
        }
    }

    /// Take the next samples of the sound (one channel at [`RATE`]): the flux of every frame that
    /// they complete.
    pub fn push(&mut self, samples: &[f32]) {
        self.held.extend_from_slice(samples);
        let mut start = 0;
        while start + FRAME <= self.held.len() {
            self.frame.copy_from_slice(&self.held[start..start + FRAME]);
            self.take_frame();
            start += HOP;
        }
        self.held.drain(..start);
    }

    /// The flux of every frame of the sound, the last ones reaching past its end into silence.
    #[must_use]
    pub fn finish(mut self) -> Vec<f32> {
        self.push(&[0.0; FRAME / 2]);
        self.flux
    }

    /// The flux of the frame held in `frame`.
    fn take_frame(&mut self) {
        for (sample, weight) in self.frame.iter_mut().zip(&self.window) {
            *sample *= weight;
        }
        let done =
            self.fft
                .process_with_scratch(&mut self.frame, &mut self.spectrum, &mut self.scratch);
        debug_assert!(done.is_ok(), "the lengths are those of the plan");
        let mut flux = 0.0;
        for (band, before) in self.bands.iter().zip(&mut self.before) {
            let level: f32 = band
                .weights
                .iter()
                .zip(&self.spectrum[band.first..])
                .map(|(weight, bin)| weight * bin.norm())
                .sum();
            let now = decibels(level * SCALE);
            flux += (now - *before).max(0.0);
            *before = now;
        }
        self.flux.push(flux);
    }
}

impl Default for Envelope {
    fn default() -> Envelope {
        Envelope::new()
    }
}

/// The periodic Hann window of a frame.
fn hann() -> Vec<f32> {
    (0..FRAME)
        .map(|at| {
            let phase = 2.0 * PI * at as f64 / FRAME as f64;
            (0.5 - 0.5 * phase.cos()) as f32
        })
        .collect()
}

/// The mel bands of the flux: triangles whose corners are equally spaced on the mel scale from
/// [`LOWEST_HZ`] to [`HIGHEST_HZ`], each from the middle of the one before to the middle of the one
/// after.
fn mel_bands() -> Vec<Band> {
    let mel = |hz: f64| 2595.0 * (1.0 + hz / 700.0).log10();
    let hz = |mel: f64| 700.0 * (10f64.powf(mel / 2595.0) - 1.0);
    let (low, high) = (mel(LOWEST_HZ), mel(HIGHEST_HZ));
    let corners: Vec<f64> = (0..BANDS + 2)
        .map(|at| hz(low + (high - low) * at as f64 / (BANDS + 1) as f64))
        .collect();
    let width = f64::from(RATE) / FRAME as f64;
    corners
        .windows(3)
        .map(|corner| {
            let (lower, middle, upper) = (corner[0], corner[1], corner[2]);
            let first = (lower / width).floor() as usize + 1;
            let end = ((upper / width).ceil() as usize).min(FRAME / 2 + 1);
            let weights = (first..end)
                .map(|bin| {
                    let at = bin as f64 * width;
                    let weight = if at <= middle {
                        (at - lower) / (middle - lower)
                    } else {
                        (upper - at) / (upper - middle)
                    };
                    weight.max(0.0) as f32
                })
                .collect();
            Band { first, weights }
        })
        .collect()
}

/// A level in decibels of full scale, silence at the floor.
fn decibels(level: f32) -> f32 {
    20.0 * level.max(FLOOR).log10()
}

/// The beats of a sound (one channel at [`RATE`]), in seconds from its first sample, in order:
/// [`Envelope`] and [`track`] at once.
#[must_use]
pub fn dsp(samples: &[f32]) -> Vec<f64> {
    let mut envelope = Envelope::new();
    envelope.push(samples);
    track(&envelope.finish())
}

/// The beats of the flux that [`Envelope`] gives, in seconds from the first sample of its sound,
/// in order; none where it has none (silence, or sound of no pulse).
#[must_use]
pub fn track(flux: &[f32]) -> Vec<f64> {
    with_confidence(flux).0
}

/// Beat grid and the normalized periodic peak, not a calibrated probability.
#[must_use]
pub fn with_confidence(flux: &[f32]) -> (Vec<f64>, f64) {
    let onsets = onsets(flux);
    let Some((period, confidence)) = period(&onsets) else {
        return (Vec::new(), 0.0);
    };
    let beats = trimmed(&onsets, &programme(&onsets, period));
    let mut seconds: Vec<f64> = beats
        .into_iter()
        .map(|beat| time_of(middle_of(&onsets, beat)))
        .collect();
    seconds.dedup_by(|later, earlier| *later <= *earlier);
    (seconds, confidence)
}

/// The onset strength of each frame: the flux high-passed, smoothed and divided by its deviation;
/// none where the flux is flat (silence below the floor).
fn onsets(flux: &[f32]) -> Vec<f64> {
    let pole = 1.0 - 2.0 * PI * CUTOFF_HZ / FRAMES_A_SECOND;
    let mut passed = Vec::with_capacity(flux.len());
    let (mut input, mut output) = (0.0_f64, 0.0_f64);
    for &value in flux {
        let value = f64::from(value);
        output = value - input + pole * output;
        input = value;
        passed.push(output);
    }
    let smoothed = smoothed(&passed);
    let count = smoothed.len().max(1) as f64;
    let mean = smoothed.iter().sum::<f64>() / count;
    let deviation = (smoothed
        .iter()
        .map(|value| (value - mean) * (value - mean))
        .sum::<f64>()
        / count)
        .sqrt();
    if deviation.is_nan() || deviation < 1e-9 {
        return Vec::new();
    }
    smoothed.iter().map(|value| value / deviation).collect()
}

/// `values` smoothed by a Gaussian of [`SMOOTH`] frames, cut at three deviations; beyond the ends
/// there is nothing.
fn smoothed(values: &[f64]) -> Vec<f64> {
    let reach = (3.0 * SMOOTH).ceil() as usize;
    let kernel: Vec<f64> = (0..=2 * reach)
        .map(|at| {
            let off = (at as f64 - reach as f64) / SMOOTH;
            (-0.5 * off * off).exp()
        })
        .collect();
    let total: f64 = kernel.iter().sum();
    (0..values.len())
        .map(|at| {
            let sum: f64 = kernel
                .iter()
                .enumerate()
                .filter_map(|(step, weight)| {
                    let from = (at + step).checked_sub(reach)?;
                    values.get(from).map(|value| value * weight)
                })
                .sum();
            sum / total
        })
        .collect()
}

/// The period of the beats of `onsets`, in frames: the lag of the greatest autocorrelation
/// weighted by the prior, between its neighbours by the parabola through them; none where no lag
/// correlates.
fn period(onsets: &[f64]) -> Option<(f64, f64)> {
    let shortest = (FRAMES_A_SECOND * 60.0 / FASTEST_BPM).floor() as usize;
    let longest =
        ((FRAMES_A_SECOND * 60.0 / SLOWEST_BPM).ceil() as usize).min(onsets.len().checked_sub(1)?);
    if shortest + 2 > longest {
        return None;
    }
    let centre = FRAMES_A_SECOND * 60.0 / PRIOR_BPM;
    let strengths: Vec<f64> = (shortest..=longest)
        .map(|lag| {
            let correlation: f64 = onsets
                .iter()
                .zip(&onsets[lag..])
                .map(|(one, other)| one * other)
                .sum();
            let octaves = (lag as f64 / centre).log2() / PRIOR_OCTAVES;
            correlation * (-0.5 * octaves * octaves).exp()
        })
        .collect();
    let (best, top) = strengths
        .iter()
        .copied()
        .enumerate()
        .max_by(|one, other| one.1.total_cmp(&other.1))?;
    if top <= 0.0 {
        return None;
    }
    let before = best.checked_sub(1).and_then(|at| strengths.get(at));
    let shift = match (before, strengths.get(best + 1)) {
        (Some(&before), Some(&after)) => vertex(before, top, after),
        _ => 0.0,
    };
    let energy: f64 = onsets.iter().map(|v| v * v).sum();
    Some((
        (shortest + best) as f64 + shift,
        (top / energy).clamp(0.0, 1.0),
    ))
}

/// Where the parabola through three values a step apart peaks, in steps from the middle one:
/// within half a step; 0 where they bend no peak.
fn vertex(before: f64, middle: f64, after: f64) -> f64 {
    let bend = before - 2.0 * middle + after;
    if bend < 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

/// The frames of the beats of `onsets` at `period` by Ellis's dynamic programme, in order. The
/// beat before one may lie before the first frame, of no score (as librosa's frames before the
/// start are): the first beat that is found is then where a chain begins, rather than one that
/// the first frame must be the beat before.
fn programme(onsets: &[f64], period: f64) -> Vec<usize> {
    let shortest = ((period / 2.0).round() as usize).max(1);
    let longest = ((period * 2.0).round() as usize).max(shortest);
    let costs: Vec<f64> = (shortest..=longest)
        .map(|gap| {
            let off = (gap as f64 / period).ln();
            -TIGHTNESS * off * off
        })
        .collect();
    let mut score: Vec<f64> = Vec::with_capacity(onsets.len());
    let mut before: Vec<Option<usize>> = Vec::with_capacity(onsets.len());
    for (at, onset) in onsets.iter().enumerate() {
        let mut best: Option<(f64, Option<usize>)> = None;
        for (gap, cost) in (shortest..=longest).zip(&costs) {
            let from = at.checked_sub(gap);
            let value = cost + from.map_or(0.0, |from| score[from]);
            if best.is_none_or(|(top, _)| value > top) {
                best = Some((value, from));
            }
        }
        score.push(onset + best.map_or(0.0, |(value, _)| value));
        before.push(best.and_then(|(_, from)| from));
    }
    let Some(last) = (0..score.len()).max_by(|one, other| score[*one].total_cmp(&score[*other]))
    else {
        return Vec::new();
    };
    let mut beats = vec![last];
    let mut at = last;
    while let Some(earlier) = before[at] {
        beats.push(earlier);
        at = earlier;
    }
    beats.reverse();
    beats
}

/// The beats without the weak ones at either end: those whose onset is below half of the root
/// mean square of the beats' onsets.
fn trimmed(onsets: &[f64], beats: &[usize]) -> Vec<usize> {
    let strengths: Vec<f64> = beats.iter().map(|&beat| peak_of(onsets, beat).1).collect();
    let count = strengths.len().max(1) as f64;
    let loud = 0.5 * (strengths.iter().map(|one| one * one).sum::<f64>() / count).sqrt();
    let first = strengths.iter().position(|&one| one >= loud);
    let last = strengths.iter().rposition(|&one| one >= loud);
    match (first, last) {
        (Some(first), Some(last)) => beats[first..=last].to_vec(),
        _ => Vec::new(),
    }
}

/// The frame of the greatest onset within [`SNAP`] frames of `beat`, and that onset.
fn peak_of(onsets: &[f64], beat: usize) -> (usize, f64) {
    let from = beat.saturating_sub(SNAP);
    (from..=beat + SNAP)
        .filter_map(|at| onsets.get(at).map(|onset| (at, *onset)))
        .max_by(|one, other| one.1.total_cmp(&other.1))
        .unwrap_or((beat, 0.0))
}

/// The middle of the onset of `beat`, in frames: the mean of the frames within [`REACH`] of its
/// peak, each weighed by its onset where that is above nought.
fn middle_of(onsets: &[f64], beat: usize) -> f64 {
    let (peak, _) = peak_of(onsets, beat);
    let from = peak.saturating_sub(REACH);
    let (mut mass, mut moment) = (0.0, 0.0);
    for (at, onset) in onsets
        .iter()
        .enumerate()
        .skip(from)
        .take(peak + REACH + 1 - from)
    {
        let weight = onset.max(0.0);
        mass += weight;
        moment += weight * at as f64;
    }
    if mass > 0.0 {
        moment / mass
    } else {
        peak as f64
    }
}

/// The time of a frame, in seconds from the first sample, moved by [`DELAY`].
fn time_of(frame: f64) -> f64 {
    (frame * HOP as f64 + DELAY) / f64::from(RATE)
}

/// The tempo of beats at `seconds` (in order), in beats a minute: 60 over the median of their
/// intervals, each the time of [`SPAN`] beats divided by them (of all of them where there are
/// fewer), so that the rounding of each time to a frame is shared among the beats of a span; none
/// of fewer than two beats, or of beats that do not go forward.
#[must_use]
pub fn tempo(seconds: &[f64]) -> Option<f64> {
    let span = SPAN.min(seconds.len().checked_sub(1)?);
    if span == 0 {
        return None;
    }
    let mut intervals: Vec<f64> = seconds
        .windows(span + 1)
        .map(|run| (run[span] - run[0]) / span as f64)
        .collect();
    intervals.sort_by(f64::total_cmp);
    let half = intervals.len() / 2;
    let median = if intervals.len().is_multiple_of(2) {
        f64::midpoint(intervals[half - 1], intervals[half])
    } else {
        intervals[half]
    };
    if median > 0.0 {
        Some(60.0 / median)
    } else {
        None
    }
}

/// The beats of a bar of `downbeats` (indices of the beats that begin bars, in order): the median
/// number of beats from one downbeat to the next where it is 3 or 4, else 0 (not told), as of
/// fewer than two downbeats.
#[must_use]
pub fn meter(downbeats: &[usize]) -> u8 {
    let mut bars: Vec<usize> = downbeats
        .windows(2)
        .map(|pair| pair[1].saturating_sub(pair[0]))
        .collect();
    if bars.is_empty() {
        return 0;
    }
    bars.sort_unstable();
    match bars[bars.len() / 2] {
        3 => 3,
        4 => 4,
        _ => 0,
    }
}

/// A part of a long sound that beats are found in by themselves ([`parts`]), in microseconds of
/// the sound's time: what of the sound it reads, and what of that it owns, where the beats that it
/// finds are kept ([`Merged`]). Each is from its first up to its second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// What it reads of the sound.
    pub read: [i64; 2],
    /// What it owns of what it reads.
    pub own: [i64; 2],
}

/// The parts of a sound of `duration_us`: one every `part_us`, each reading what of the next lies
/// within `shared_us` too, and owning what lies nearer its middle than the next one's, the first
/// from the start and the last to the end and past it. A rest of no more than half of `shared_us`
/// is read by the part before it, so that no part is made of a few seconds alone; none of a sound
/// of nothing, or of no `part_us`.
#[must_use]
pub fn parts(duration_us: i64, part_us: i64, shared_us: i64) -> Vec<Part> {
    let mut parts = Vec::new();
    if part_us <= 0 {
        return parts;
    }
    let half = shared_us / 2;
    let mut start = 0;
    while start < duration_us {
        let next = start + part_us;
        let last = next + half >= duration_us;
        let first = if start == 0 { 0 } else { start + half };
        parts.push(Part {
            read: [start, if last { duration_us } else { next + shared_us }],
            own: [first, if last { i64::MAX } else { next + half }],
        });
        if last {
            break;
        }
        start = next;
    }
    parts
}

/// The beats of the parts of a sound, each kept once, in order: their times in seconds of the
/// sound's time, and the indices of those that are downbeats.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    /// The time of each beat.
    pub seconds: Vec<f64>,
    /// The beats that are downbeats, as indices into `seconds`.
    pub downbeats: Vec<usize>,
}

impl Merged {
    /// The beats that were found in `part`, `seconds` from the start of what it reads and
    /// `downbeats` indices among them, kept where they lie in what it owns and after those kept
    /// before; a downbeat whose beat is not kept is not either.
    pub fn add(&mut self, part: &Part, seconds: &[f64], downbeats: &[usize]) {
        let start = part.read[0] as f64 / 1e6;
        let own = part.own[0] as f64 / 1e6..part.own[1] as f64 / 1e6;
        let mut kept = vec![None; seconds.len()];
        for (at, second) in seconds.iter().enumerate() {
            let time = start + second;
            let after = self.seconds.last().is_none_or(|last| time > *last);
            if own.contains(&time) && after {
                kept[at] = Some(self.seconds.len());
                self.seconds.push(time);
            }
        }
        self.downbeats.extend(
            downbeats
                .iter()
                .filter_map(|beat| kept.get(*beat).copied().flatten()),
        );
    }
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they run (the bound of a click's tempo, one beat a
    //! minute, is the brief's):
    //!
    //! | bound | value | what |
    //! |---|---|---|
    //! | `NEAR_CLICK` | 0.02 s | a beat found of a click lies within this of the click's start |
    //! | `ROUNDED_WITHIN` | 0.5 | the tempo of beats at 128 a minute rounded to frames of 20 ms, from 128 |

    use super::*;

    /// A beat found of a click lies within this many seconds of the click's start (guessed).
    const NEAR_CLICK: f64 = 0.02;
    /// The tempo of beats rounded to frames of 20 ms lies within this of theirs (guessed).
    const ROUNDED_WITHIN: f64 = 0.5;
    /// The tempo of a click is told within one beat a minute (the brief's).
    const CLICK_WITHIN: f64 = 1.0;
    /// The samples of a click: 20 ms of a tone of 1 kHz that dies away in 4 ms.
    const CLICK: usize = 441;

    /// The starts of the clicks of a click track, in seconds.
    fn starts(bpm: f64, seconds: f64, first: f64) -> Vec<f64> {
        let period = 60.0 / bpm;
        let count = ((seconds - 0.05 - first) / period).ceil().max(0.0) as u32;
        (0..count)
            .map(|at| first + f64::from(at) * period)
            .take_while(|start| *start < seconds - 0.05)
            .collect()
    }

    /// A click track at `bpm` of `seconds`, its first click at `first`.
    fn clicks(bpm: f64, seconds: f64, first: f64) -> Vec<f32> {
        let mut sound = vec![0.0_f32; (seconds * f64::from(RATE)) as usize];
        for start in starts(bpm, seconds, first) {
            let from = (start * f64::from(RATE)).round() as usize;
            for (step, sample) in sound.iter_mut().skip(from).take(CLICK).enumerate() {
                let time = step as f64 / f64::from(RATE);
                *sample = (0.8 * (2.0 * PI * 1000.0 * time).sin() * (-time / 0.004).exp()) as f32;
            }
        }
        sound
    }

    #[test]
    fn a_click_of_120_beats_a_minute_is_told_within_one_beat_a_minute() {
        let beats = dsp(&clicks(120.0, 20.0, 0.25));
        let bpm = tempo(&beats).unwrap();
        assert!((bpm - 120.0).abs() < CLICK_WITHIN, "{bpm}");
    }

    #[test]
    fn a_click_of_90_beats_a_minute_is_not_taken_for_the_prior_s_120() {
        let beats = dsp(&clicks(90.0, 24.0, 0.3));
        let bpm = tempo(&beats).unwrap();
        assert!((bpm - 90.0).abs() < CLICK_WITHIN, "{bpm}");
    }

    #[test]
    fn the_beats_of_a_click_fall_on_its_clicks_one_each() {
        let clicked = starts(120.0, 20.0, 0.25);
        let beats = dsp(&clicks(120.0, 20.0, 0.25));
        assert!(
            beats.len().abs_diff(clicked.len()) <= 1,
            "{} beats of {} clicks",
            beats.len(),
            clicked.len()
        );
        for start in &clicked[1..clicked.len() - 1] {
            let nearest = beats
                .iter()
                .map(|beat| (beat - start).abs())
                .fold(f64::INFINITY, f64::min);
            assert!(
                nearest < NEAR_CLICK,
                "the click at {start} is {nearest} s off"
            );
        }
        assert!(beats.windows(2).all(|pair| pair[1] > pair[0]));
    }

    #[test]
    fn no_beat_is_found_in_the_silence_before_the_music_or_after_it() {
        let clicked = starts(120.0, 12.0, 2.0);
        let mut sound = clicks(120.0, 12.0, 2.0);
        sound.resize(sound.len() + 3 * RATE as usize, 0.0);
        let beats = dsp(&sound);
        let (first, last) = (beats[0], beats[beats.len() - 1]);
        assert!(
            (first - clicked[0]).abs() < NEAR_CLICK,
            "the first beat is at {first}"
        );
        let end = clicked[clicked.len() - 1];
        assert!(
            (last - end).abs() < NEAR_CLICK,
            "the last beat is at {last}"
        );
    }

    #[test]
    fn silence_has_no_beats() {
        assert_eq!(dsp(&vec![0.0; 10 * RATE as usize]), [] as [f64; 0]);
        assert_eq!(dsp(&[]), [] as [f64; 0]);
    }

    #[test]
    fn the_flux_is_the_same_whether_the_sound_is_given_whole_or_in_blocks() {
        let sound = clicks(120.0, 6.0, 0.1);
        let mut whole = Envelope::new();
        whole.push(&sound);
        let mut blocks = Envelope::new();
        for block in sound.chunks(1000) {
            blocks.push(block);
        }
        let flux = whole.finish();
        assert_eq!(flux, blocks.finish());
        // A frame every hop, from the one centred on the first sample to the one centred past
        // the last.
        assert_eq!(flux.len(), sound.len() / HOP + 1);
    }

    #[test]
    fn an_onset_is_seen_where_its_sound_begins_and_nowhere_else() {
        // One click, at half a second.
        let sound = clicks(30.0, 1.0, 0.5);
        let mut envelope = Envelope::new();
        envelope.push(&sound);
        let flux = envelope.finish();
        let (loudest, _) = flux
            .iter()
            .enumerate()
            .max_by(|one, other| one.1.total_cmp(other.1))
            .unwrap();
        let seen = time_of(loudest as f64);
        assert!((seen - 0.5).abs() < NEAR_CLICK, "seen at {seen}");
        assert!(flux[..loudest - FRAME / HOP]
            .iter()
            .all(|value| *value == 0.0));
    }

    #[test]
    fn the_tempo_is_sixty_over_the_median_interval_measured_over_eight_beats() {
        let exact: Vec<f64> = (0..40).map(|at| 0.25 + f64::from(at) * 0.5).collect();
        assert!((tempo(&exact).unwrap() - 120.0).abs() < 1e-9);
        // Beats at 128 a minute that frames of 20 ms round: each interval alone is 23 or 24
        // frames (130.4 or 125 beats a minute).
        let rounded: Vec<f64> = (0..64)
            .map(|at| (f64::from(at) * 60.0 / 128.0 * 50.0).round() / 50.0)
            .collect();
        let bpm = tempo(&rounded).unwrap();
        assert!((bpm - 128.0).abs() < ROUNDED_WITHIN, "{bpm}");
        // A beat missed is outvoted.
        let mut missed = exact.clone();
        missed.remove(20);
        assert!((tempo(&missed).unwrap() - 120.0).abs() < 1e-9);
        // Fewer than a span: over all of them.
        assert!((tempo(&[1.0, 1.5, 2.0]).unwrap() - 120.0).abs() < 1e-9);
    }

    #[test]
    fn fewer_than_two_beats_or_beats_that_do_not_go_forward_have_no_tempo() {
        assert_eq!(tempo(&[]), None);
        assert_eq!(tempo(&[3.0]), None);
        assert_eq!(tempo(&[3.0, 3.0]), None);
    }

    #[test]
    fn the_meter_is_the_median_count_of_beats_in_a_bar_where_it_is_three_or_four() {
        assert_eq!(meter(&[0, 4, 8, 12]), 4);
        assert_eq!(meter(&[1, 4, 7, 10]), 3);
        assert_eq!(meter(&[0, 4, 8, 11, 15, 19]), 4);
        assert_eq!(meter(&[0, 5, 10]), 0);
        assert_eq!(meter(&[0, 2, 4]), 0);
        assert_eq!(meter(&[6]), 0);
        assert_eq!(meter(&[]), 0);
    }

    /// A second, in microseconds.
    const S: i64 = 1_000_000;

    #[test]
    fn a_long_sound_is_cut_into_parts_that_share_what_lies_about_their_ends() {
        assert_eq!(parts(0, 600 * S, 20 * S), [] as [Part; 0]);
        assert_eq!(parts(300 * S, 0, 20 * S), [] as [Part; 0]);
        let whole = |duration: i64| Part {
            read: [0, duration],
            own: [0, i64::MAX],
        };
        assert_eq!(parts(300 * S, 600 * S, 20 * S), [whole(300 * S)]);
        // A rest of ten seconds or less is read with the part before it.
        assert_eq!(parts(610 * S, 600 * S, 20 * S), [whole(610 * S)]);
        assert_eq!(
            parts(1500 * S, 600 * S, 20 * S),
            [
                Part {
                    read: [0, 620 * S],
                    own: [0, 610 * S],
                },
                Part {
                    read: [600 * S, 1220 * S],
                    own: [610 * S, 1210 * S],
                },
                Part {
                    read: [1200 * S, 1500 * S],
                    own: [1210 * S, i64::MAX],
                },
            ]
        );
    }

    #[test]
    fn the_beats_of_parts_are_kept_once_each_with_their_downbeats() {
        let cut = parts(1500 * S, 600 * S, 20 * S);
        let mut merged = Merged::default();
        merged.add(&cut[0], &[100.0, 605.0, 615.0], &[0, 2]);
        merged.add(&cut[1], &[5.0, 15.0, 20.0], &[1]);
        merged.add(&cut[2], &[5.0, 15.0], &[0, 1]);
        assert_eq!(merged.seconds, [100.0, 605.0, 615.0, 620.0, 1215.0]);
        assert_eq!(merged.downbeats, [0, 2, 4]);
    }

    #[test]
    fn the_mel_bands_lie_within_the_spectrum_and_each_takes_some_bin() {
        let bands = mel_bands();
        assert_eq!(bands.len(), BANDS);
        for band in &bands {
            assert_ne!(band.weights.len(), 0);
            assert!(band.first + band.weights.len() <= FRAME / 2 + 1);
            assert!(band.weights.iter().any(|weight| *weight > 0.0));
        }
        assert!((FRAMES_A_SECOND - f64::from(RATE) / HOP as f64).abs() < 1e-12);
    }
}
