//! Where one recording lies against another, to the hundredth of a second: the lag at which
//! their features ([`mod@crate::features`]) rise together.
//!
//! # The score of a lag
//!
//! With the second recording laid `d` features after the start of the first, the two overlap in
//! `n` features. The score of `d` is `ρ · √n`, where `ρ` is the correlation of the two over
//! what overlaps: the sum of the products of their features there, each less the mean of its
//! recording, over the root of the product of the sums of their squares there. `ρ` is between
//! −1 and 1 at every lag, however little overlaps; and of two recordings that share nothing it
//! strays from 0 by about `1 / √n`, so that `ρ · √n` strays as far at every lag: a short
//! overlap that happens to fit well does not outdo a long one that fits.
//!
//! The sums of products of all lags are had at once by a transform of Fourier (the inverse of
//! the spectrum of the one times the conjugate of that of the other, both padded with nothing
//! to the power of two that holds them end to end), and the sums of squares from running sums.
//! The spectrum of the first recording is made once; each block of the second (see Long
//! recordings) then costs two transforms and one pass over the lags. An hour against an hour
//! is twelve blocks against transforms of 2^19 numbers: tenths of a second, in about 15 MB.
//!
//! # The confidence
//!
//! The best lag is the one of the highest score. What it is held against is the highest score
//! of any other lag, more than `exclude` features from it (a fifth of a second: nearer ones are
//! the same peak): of two recordings that share nothing, the two highest of many thousands of
//! scores are nearly alike. Of five hundred pairs of sound made for the purpose that shared
//! nothing (speech-like noise, and bursts), laid by a transcription of this code, the ratio was
//! above 1.5 for six and reached 1.71; of pairs that shared their sound it was 2.3 at the
//! least, through noise as loud as the sound and through the echo of a room. So the confidence
//! is 0 where that ratio is 1 or less, 1 where it is [`RATIO_SURE`], 3, or more, and runs
//! evenly between: half, at a ratio of 2, is where a lag may be [`ACCEPTED`], and below
//! [`REJECTED`], a ratio of 1.4, nothing stands out at all. These are to be held against real
//! recordings. Sound that repeats, as music on a beat does, has peaks a beat apart that are
//! nearly as high, and is told so by a low confidence rather than laid a beat off.
//!
//! # Long recordings
//!
//! Over minutes the clocks of two recorders drift apart ([`crate::line`]), and the lag at
//! which the starts of the recordings fit is no longer the one at which their ends fit: the
//! peak of the whole is smeared over many lags and sinks, at 50 parts in a million over an hour
//! to an eighteenth of its height. So where both recordings are long, the second is cut into
//! blocks of five minutes, each of which is laid against the whole of the first by itself;
//! within a block the drift is below a feature. The answer is the lag that the most blocks
//! agree on, allowing for a drift between them; a line through theirs gives the lag at each
//! place and a first measure of the drift. One block that agrees with another by chance is as
//! likely as one lag in all those tried, so every block that agrees counts for a confidence of
//! a half at least, and the confidence of them together is that at least one of them is right,
//! were they independent: `1 − Π (1 − cᵢ)`.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::features::{Features, FEATURE_RATE};
use crate::fft::{Complex32, Fft};
use crate::line::{self, Point, Track};
use crate::{vertex, SyncError};

/// The ratio of the best score to the next best from which the confidence is 1.
pub const RATIO_SURE: f64 = 3.0;

/// The most that a ratio is told as: where no other lag has a score above 0.
pub const RATIO_MOST: f64 = 1000.0;

/// The confidence from which a lag found by sound may be taken: a ratio of 2.
pub const ACCEPTED: f64 = 0.5;

/// The confidence below which nothing was found: the recordings share no sound, or too
/// little. A ratio of 1.4.
pub const REJECTED: f64 = 0.2;

/// The fewest features of a recording that is laid against another: half a second.
pub const FEWEST_FEATURES: usize = 50;

/// How far apart, in features, the lags of two blocks may be and agree, before their drift.
const AGREE_WITHIN: f64 = 2.0;

/// The most drift that is allowed for between two blocks, and that a line through them may
/// say: 300 parts in a million, three times what the worst recorders do.
pub const MOST_DRIFT: f64 = 300e-6;

/// What a block that agrees with another counts for at least.
const AGREEING: f64 = 0.5;

/// How the lag is sought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoarseOptions {
    /// The least and the most lag that may be the answer, in features, where something is
    /// known of it already: where the start of the second recording lies after that of the
    /// first. The scores of the other lags are still what the best is held against.
    pub lags: Option<(i64, i64)>,
    /// The fewest features that must overlap at a lag for it to be scored: 3 seconds. Of
    /// recordings shorter than this, the whole of the shorter.
    pub min_overlap: usize,
    /// How many features about the best lag are taken as the same peak.
    pub exclude: usize,
    /// The features of a block of a long recording: 5 minutes.
    pub block: usize,
    /// The most blocks that are laid: of a recording of more, they are spread evenly over it.
    pub most_blocks: usize,
}

impl Default for CoarseOptions {
    fn default() -> Self {
        CoarseOptions {
            lags: None,
            min_overlap: 3 * FEATURE_RATE as usize,
            exclude: FEATURE_RATE as usize / 5,
            block: 300 * FEATURE_RATE as usize,
            most_blocks: 16,
        }
    }
}

/// Where the second recording lies against the first, to the feature.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coarse {
    /// The lag, in features, and how it changes along the first recording where several
    /// blocks measured it (else it is level).
    pub track: Track,
    /// How surely this is the lag, from 0 to 1 (see the module's doc).
    pub confidence: f64,
    /// The best score over the next best, of the block that is surest; at most [`RATIO_MOST`].
    pub ratio: f64,
    /// The correlation of the two recordings over what overlaps of that block, from −1 to 1.
    pub strength: f64,
    /// How many features of the blocks that agree overlap the first recording.
    pub overlap: usize,
    /// How many blocks agree on the lag: 1 of recordings laid whole.
    pub blocks: usize,
    /// How many blocks were laid.
    pub of: usize,
}

impl Coarse {
    /// The lag in samples of sound at `rate` a second.
    #[must_use]
    pub fn in_samples(&self, rate: u32) -> Track {
        self.track.scaled(f64::from(rate) / f64::from(FEATURE_RATE))
    }
}

/// What is sought of a block.
#[derive(Clone, Copy)]
struct Seek {
    lags: Option<(i64, i64)>,
    min_overlap: usize,
    exclude: usize,
}

/// The best lag of a block against the first recording.
struct Peak {
    lag: i64,
    /// Where between the lags the top of the peak lies, from −0.5 to 0.5 of a feature.
    fraction: f64,
    score: f64,
    /// The best score of the other lags, where there are any.
    second: Option<f64>,
    overlap: usize,
}

impl Peak {
    fn ratio(&self) -> f64 {
        match self.second {
            Some(second) if second > 0.0 => (self.score / second).min(RATIO_MOST),
            _ => RATIO_MOST,
        }
    }

    fn strength(&self) -> f64 {
        self.score / (self.overlap.max(1) as f64).sqrt()
    }

    /// From the ratio; where there is no other lag to hold the best against, the correlation
    /// itself.
    fn confidence(&self) -> f64 {
        if self.second.is_some() {
            confidence_of(self.ratio())
        } else {
            self.strength().clamp(0.0, 1.0)
        }
    }
}

/// The confidence of a ratio of the best score to the next best.
#[must_use]
pub fn confidence_of(ratio: f64) -> f64 {
    ((ratio - 1.0) / (RATIO_SURE - 1.0)).clamp(0.0, 1.0)
}

/// The first recording, made ready to have blocks laid against it.
struct Correlator {
    fft: Fft,
    /// The spectrum of the first recording, less its mean, padded.
    reference: Vec<Complex32>,
    /// The running sums of the squares of the first recording less its mean: one more than it
    /// has features.
    squares: Vec<f64>,
    len: usize,
    signal: Vec<f32>,
    spectrum: Vec<Complex32>,
    scores: Vec<f32>,
}

/// The mean of `values`, 0 of none.
fn mean_of(values: &[f32]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().map(|&value| f64::from(value)).sum::<f64>() / values.len() as f64
}

/// `values` less their mean into the start of `signal`, the rest of which is cleared; and the
/// running sums of their squares.
fn centred(values: &[f32], signal: &mut [f32]) -> Vec<f64> {
    let mean = mean_of(values);
    signal.fill(0.0);
    let mut squares = Vec::with_capacity(values.len() + 1);
    let mut sum = 0.0_f64;
    squares.push(sum);
    for (slot, &value) in signal.iter_mut().zip(values) {
        let less = f64::from(value) - mean;
        *slot = less as f32;
        sum += less * less;
        squares.push(sum);
    }
    squares
}

impl Correlator {
    /// For blocks of at most `longest` features.
    fn new(first: &[f32], longest: usize) -> Self {
        let mut fft = Fft::new((first.len() + longest).next_power_of_two());
        let mut signal = vec![0.0_f32; fft.size()];
        let squares = centred(first, &mut signal);
        let mut reference = vec![Complex32::default(); fft.bins()];
        fft.forward(&mut signal, &mut reference);
        Correlator {
            spectrum: vec![Complex32::default(); fft.bins()],
            fft,
            reference,
            squares,
            len: first.len(),
            signal,
            scores: Vec::new(),
        }
    }

    /// The best lag of `block` against the first recording: where the start of the block lies
    /// after the start of the first. None where no lag that is sought has enough overlap, or
    /// none of them a score above 0.
    fn peak(&mut self, block: &[f32], seek: Seek) -> Option<Peak> {
        let (na, nb) = (self.len, block.len());
        let size = self.fft.size();
        if na == 0 || nb == 0 || na + nb > size {
            return None;
        }
        let squares = centred(block, &mut self.signal);
        self.fft.forward(&mut self.signal, &mut self.spectrum);
        for (bin, reference) in self.spectrum.iter_mut().zip(&self.reference) {
            *bin = *reference * bin.conj();
        }
        // Now `signal[d mod size]` is the sum over t of first[t + d] · block[t].
        self.fft.inverse(&mut self.spectrum, &mut self.signal);
        let least = seek.min_overlap.min(na).min(nb).max(1);
        let lowest = 1 - nb as i64;
        self.scores.clear();
        for index in 0..na + nb - 1 {
            let lag = lowest + index as i64;
            let (a_from, a_to) = (lag.max(0) as usize, na.min((nb as i64 + lag) as usize));
            let (b_from, b_to) = ((-lag).max(0) as usize, nb.min((na as i64 - lag) as usize));
            let overlap = a_to - a_from;
            let score = if overlap < least {
                f32::NEG_INFINITY
            } else {
                let energy =
                    (self.squares[a_to] - self.squares[a_from]) * (squares[b_to] - squares[b_from]);
                if energy > 0.0 {
                    let sum = f64::from(self.signal[lag.rem_euclid(size as i64) as usize]);
                    (sum / energy.sqrt() * (overlap as f64).sqrt()) as f32
                } else {
                    0.0
                }
            };
            self.scores.push(score);
        }
        let sought = |index: usize| {
            seek.lags
                .is_none_or(|(low, high)| (low..=high).contains(&(lowest + index as i64)))
        };
        let mut top: Option<usize> = None;
        for (index, &score) in self.scores.iter().enumerate() {
            let higher = top.is_none_or(|top| score > self.scores[top]);
            if score.is_finite() && higher && sought(index) {
                top = Some(index);
            }
        }
        let top = top?;
        let score = f64::from(self.scores[top]);
        if score <= 0.0 {
            return None;
        }
        let second = self
            .scores
            .iter()
            .enumerate()
            .filter(|&(index, score)| index.abs_diff(top) > seek.exclude && score.is_finite())
            .map(|(_, &score)| f64::from(score))
            .reduce(f64::max);
        let beside = |index: Option<usize>| {
            index
                .and_then(|index| self.scores.get(index))
                .filter(|score| score.is_finite())
                .map(|&score| f64::from(score))
        };
        let fraction = match (beside(top.checked_sub(1)), beside(Some(top + 1))) {
            (Some(before), Some(after)) => vertex(before, score, after),
            _ => 0.0,
        };
        let lag = lowest + top as i64;
        let overlap = na.min((nb as i64 + lag) as usize) - lag.max(0) as usize;
        Some(Peak {
            lag,
            fraction,
            score,
            second,
            overlap,
        })
    }
}

/// What a block found.
struct Found {
    /// The middle of what the block overlaps of the first recording, in its features.
    at: f64,
    /// Where the start of the second recording lies after that of the first, by this block.
    lag: f64,
    confidence: f64,
    ratio: f64,
    strength: f64,
    overlap: usize,
}

/// The blocks that a recording of `len` features is laid in against one of `other`: the whole
/// of it where either is no longer than a block and a half; else blocks of `block` features
/// end to end, with what is left where that is half a block at least; and of more than `most`
/// blocks, `most` of them spread evenly from its start to its end.
fn blocks(len: usize, other: usize, block: usize, most: usize) -> Vec<Range<usize>> {
    if len.min(other) <= block + block / 2 {
        return vec![0..len];
    }
    let whole = len / block;
    let rest = len - whole * block;
    let most = most.max(1);
    if whole + usize::from(rest >= block / 2) <= most {
        let mut ranges: Vec<Range<usize>> =
            (0..whole).map(|n| n * block..(n + 1) * block).collect();
        if rest >= block / 2 {
            ranges.push(whole * block..len);
        }
        ranges
    } else {
        (0..most)
            .map(|n| {
                let start = if most == 1 {
                    0
                } else {
                    n * (len - block) / (most - 1)
                };
                start..start + block
            })
            .collect()
    }
}

/// Where `second` lies against `first`: the lag at which their features rise together (see the
/// module's doc), with how surely. The lag is where the start of the second lies after the
/// start of the first, and is below 0 where the second starts first.
///
/// # Errors
/// - [`SyncError::Mismatch`]: the features are not alike ([`Features::alike`]).
/// - [`SyncError::Silent`]: either recording is silent ([`Features::silent`]).
/// - [`SyncError::TooShort`]: either has fewer than [`FEWEST_FEATURES`] features.
/// - [`SyncError::NoOverlap`]: no lag that is sought lets them overlap enough, or at none of
///   them do they rise together at all.
pub fn coarse(
    first: &Features,
    second: &Features,
    options: &CoarseOptions,
) -> Result<Coarse, SyncError> {
    if !first.alike(second) {
        return Err(SyncError::Mismatch);
    }
    if first.silent() || second.silent() {
        return Err(SyncError::Silent);
    }
    let (a, b) = (first.values(), second.values());
    if a.len().min(b.len()) < FEWEST_FEATURES {
        return Err(SyncError::TooShort);
    }
    let block = options.block.max(FEWEST_FEATURES);
    // Leave no gap wide enough to hide a recording of the shorter length.
    let stride = a.len().saturating_sub(FEWEST_FEATURES).max(block);
    let needed = b.len().saturating_sub(block).div_ceil(stride) + 1;
    let ranges = blocks(
        b.len(),
        a.len(),
        options.block.max(FEWEST_FEATURES),
        options.most_blocks.max(needed),
    );
    let longest = ranges.iter().map(ExactSizeIterator::len).max().unwrap_or(0);
    let mut correlator = Correlator::new(a, longest);
    let of = ranges.len();
    let mut found = Vec::with_capacity(of);
    for range in ranges {
        let start = range.start as i64;
        let seek = Seek {
            lags: options
                .lags
                .map(|(low, high)| (low.saturating_add(start), high.saturating_add(start))),
            min_overlap: options.min_overlap,
            exclude: options.exclude,
        };
        let len = range.len();
        if let Some(peak) = correlator.peak(&b[range], seek) {
            let from = peak.lag.max(0) as f64;
            let to = a.len().min((len as i64 + peak.lag) as usize) as f64;
            found.push(Found {
                at: f64::midpoint(from, to),
                lag: peak.lag as f64 + peak.fraction - start as f64,
                confidence: peak.confidence(),
                ratio: peak.ratio(),
                strength: peak.strength(),
                overlap: peak.overlap,
            });
        }
    }
    agreed(&found, of).ok_or(SyncError::NoOverlap)
}

/// Where `clip` lies within `long`, of which it is a part: as [`coarse`], but only the lags at
/// which the whole of the clip lies within the long recording are scored, so that the best is
/// held against those alone.
///
/// # Errors
/// As [`coarse`]; and [`SyncError::TooShort`] where the clip is the longer.
pub fn inside(
    long: &Features,
    clip: &Features,
    options: &CoarseOptions,
) -> Result<Coarse, SyncError> {
    let room = long
        .len()
        .checked_sub(clip.len())
        .ok_or(SyncError::TooShort)?;
    let room = i64::try_from(room).unwrap_or(i64::MAX);
    let lags = match options.lags {
        Some((low, high)) => (low.max(0), high.min(room)),
        None => (0, room),
    };
    let whole = CoarseOptions {
        lags: Some(lags),
        min_overlap: usize::MAX,
        ..*options
    };
    coarse(long, clip, &whole)
}

/// The blocks whose lag agrees with that of `one`, allowing for a drift between them.
fn agreeing_with<'a>(found: &'a [Found], one: &Found) -> Vec<&'a Found> {
    found
        .iter()
        .filter(|other| {
            let apart = (other.lag - one.lag).abs();
            apart <= AGREE_WITHIN + MOST_DRIFT * (other.at - one.at).abs()
        })
        .collect()
}

/// The lag that the most blocks agree on, the surest of them where as many agree on another.
fn agreed(found: &[Found], of: usize) -> Option<Coarse> {
    let mut best: Option<(&Found, Vec<&Found>)> = None;
    for one in found {
        let agreeing = agreeing_with(found, one);
        let better = best.as_ref().is_none_or(|(held, theirs)| {
            (agreeing.len(), one.confidence) > (theirs.len(), held.confidence)
        });
        if better {
            best = Some((one, agreeing));
        }
    }
    let (lead, agreeing) = best?;
    let points: Vec<Point> = agreeing
        .iter()
        .map(|one| Point {
            at: one.at,
            lag: one.lag,
        })
        .collect();
    let line = line::fit(&points, 1.0)?;
    let track = Track {
        slope: line.track.slope.clamp(-MOST_DRIFT, MOST_DRIFT),
        ..line.track
    };
    let confidence = if agreeing.len() == 1 {
        lead.confidence
    } else {
        let none_right: f64 = agreeing
            .iter()
            .map(|one| 1.0 - one.confidence.max(AGREEING))
            .product();
        1.0 - none_right
    };
    let surest = agreeing
        .iter()
        .max_by(|one, other| one.confidence.total_cmp(&other.confidence))?;
    Some(Coarse {
        track,
        confidence,
        ratio: surest.ratio,
        strength: surest.strength,
        overlap: agreeing.iter().map(|one| one.overlap).sum(),
        blocks: agreeing.len(),
        of,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_is_laid_whole_unless_both_are_longer_than_a_block_and_a_half() {
        assert_eq!(blocks(1000, 90_000, 300, 16), [0..300, 300..600, 600..900]);
        assert_eq!(blocks(450, 90_000, 300, 16), [0..450]);
        assert_eq!(blocks(90_000, 450, 300, 16), [0..90_000]);
        // What is left of less than half a block is not laid by itself (as in the first).
        assert_eq!(blocks(700, 700, 300, 16), [0..300, 300..600]);
        assert_eq!(blocks(750, 700, 300, 16), [0..300, 300..600, 600..750]);
    }

    #[test]
    fn of_more_blocks_than_are_laid_some_are_spread_from_the_start_to_the_end() {
        let spread = blocks(10_000, 10_000, 300, 4);
        assert_eq!(spread, [0..300, 3233..3533, 6466..6766, 9700..10_000]);
        assert_eq!(blocks(10_000, 10_000, 300, 1), [0..300]);
    }

    #[test]
    fn the_confidence_runs_from_a_ratio_of_one_to_a_ratio_of_three() {
        assert!(confidence_of(0.7).abs() < 1e-12);
        assert!(confidence_of(1.0).abs() < 1e-12);
        assert!((confidence_of(1.4) - REJECTED).abs() < 1e-12);
        assert!((confidence_of(2.0) - ACCEPTED).abs() < 1e-12);
        assert!((confidence_of(3.0) - 1.0).abs() < 1e-12);
        assert!((confidence_of(RATIO_MOST) - 1.0).abs() < 1e-12);
    }

    fn found(at: f64, lag: f64, confidence: f64) -> Found {
        Found {
            at,
            lag,
            confidence,
            ratio: 1.0 + confidence,
            strength: 0.5,
            overlap: 30_000,
        }
    }

    #[test]
    fn blocks_that_agree_outvote_a_surer_one_that_stands_alone() {
        // Three of five lie on a line of 100 parts in a million; one is sure of another lag.
        let blocks = [
            found(15_000.0, 20_001.5, 0.3),
            found(45_000.0, 20_004.5, 0.4),
            found(75_000.0, -3000.0, 0.9),
            found(105_000.0, 20_010.5, 0.2),
            found(135_000.0, 512.0, 0.1),
        ];
        let coarse = agreed(&blocks, 5).unwrap();
        assert_eq!((coarse.blocks, coarse.of), (3, 5));
        assert!((coarse.track.ppm() - 100.0).abs() < 1e-6, "{coarse:?}");
        assert!((coarse.track.lag_at(0.0) - 20_000.0).abs() < 1e-6);
        // Each that agrees counts for a half at least: 1 − 0.5³.
        assert!((coarse.confidence - 0.875).abs() < 1e-12);
        assert!((coarse.ratio - 1.4).abs() < 1e-12);
        assert_eq!(coarse.overlap, 90_000);
    }

    #[test]
    fn a_block_alone_is_as_sure_as_it_is_and_none_is_nothing() {
        let alone = agreed(&[found(100.0, 7.25, 0.3), found(4000.0, 900.0, 0.2)], 2).unwrap();
        assert_eq!(alone.blocks, 1);
        assert!((alone.confidence - 0.3).abs() < 1e-12);
        assert!((alone.track.lag - 7.25).abs() < 1e-12 && alone.track.slope.abs() < 1e-18);
        assert!(agreed(&[], 3).is_none());
    }
}
