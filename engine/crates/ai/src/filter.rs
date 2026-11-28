//! The smoothing of series of numbers (§3.12 of the video AI spec): the One Euro filter of
//! Casiez, Roussel and Vogel (CHI 2012), which smooths little where a series moves fast and much
//! where it rests, forward and of zero phase (the paths of Smart Reframe, the tracks of faces);
//! exponential smoothing; and the running median.

use std::f64::consts::TAU;

/// The One Euro filter: exponential smoothing whose cutoff rises with the speed of the series,
/// `min_cutoff + beta · |speed|`, the speed itself smoothed at `derivative_cutoff`. Cutoffs are
/// in Hz, the speed in units of the series a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OneEuro {
    /// The cutoff where the series rests, in Hz: the lower, the smoother.
    pub min_cutoff: f64,
    /// How much the cutoff rises with the speed: the higher, the less a fast move lags.
    pub beta: f64,
    /// The cutoff that the speed is smoothed at, in Hz.
    pub derivative_cutoff: f64,
}

impl OneEuro {
    /// `values`, taken `rate` times a second, smoothed from the first to the last. The first is
    /// kept. At each after it, the speed (from the value smoothed before it, as the filter's
    /// paper takes it) is smoothed at `derivative_cutoff`, the cutoff made of it as the type
    /// says, and the value mixed with the one smoothed before it, its own share
    /// 1 / (1 + rate / (2π · cutoff)).
    #[must_use]
    pub fn forward(&self, rate: f64, values: &[f64]) -> Vec<f64> {
        let Some((&first, rest)) = values.split_first() else {
            return Vec::new();
        };
        let speed_share = share(self.derivative_cutoff, rate);
        let (mut smoothed, mut speed) = (first, 0.0);
        let mut out = Vec::with_capacity(values.len());
        out.push(first);
        for &value in rest {
            let raw = (value - smoothed) * rate;
            speed = speed_share * raw + (1.0 - speed_share) * speed;
            let own = share(self.min_cutoff + self.beta * speed.abs(), rate);
            smoothed = own * value + (1.0 - own) * smoothed;
            out.push(smoothed);
        }
        out
    }

    /// `values`, taken `rate` times a second, smoothed forward and backward and the two
    /// averaged: what lags one way leads the other, so that the result does not lag.
    #[must_use]
    pub fn zero_phase(&self, rate: f64, values: &[f64]) -> Vec<f64> {
        let forward = self.forward(rate, values);
        let reversed: Vec<f64> = values.iter().rev().copied().collect();
        let mut backward = self.forward(rate, &reversed);
        backward.reverse();
        forward
            .iter()
            .zip(&backward)
            .map(|(&ahead, &behind)| f64::midpoint(ahead, behind))
            .collect()
    }
}

/// The share of a new value in exponential smoothing at `cutoff` Hz of values taken `rate` times
/// a second: 1 / (1 + rate / (2π · cutoff)).
fn share(cutoff: f64, rate: f64) -> f64 {
    1.0 / (1.0 + rate / (TAU * cutoff))
}

/// `values` smoothed exponentially: the first kept, each after it `alpha` of itself and
/// 1 − `alpha` of the value smoothed before it (`alpha` within 0..=1; 1 leaves the values as they
/// are, 0 keeps the first).
#[must_use]
pub fn ema(values: &[f64], alpha: f64) -> Vec<f64> {
    let alpha = alpha.clamp(0.0, 1.0);
    let mut out: Vec<f64> = Vec::with_capacity(values.len());
    for &value in values {
        let next = out
            .last()
            .map_or(value, |&before| alpha * value + (1.0 - alpha) * before);
        out.push(next);
    }
    out
}

/// The running median of `values`: of each, the median of the `width` values centred on it (an
/// even width made one more), the series reflected at its ends where the window passes them (the
/// value before the first is the second). A width of 0 or 1, or fewer than two values, leaves the
/// values as they are.
#[must_use]
pub fn median(values: &[f64], width: usize) -> Vec<f64> {
    let half = width / 2;
    if half == 0 || values.len() < 2 {
        return values.to_vec();
    }
    let mut window = Vec::with_capacity(2 * half + 1);
    let mut out = Vec::with_capacity(values.len());
    for index in 0..values.len() as isize {
        window.clear();
        window.extend(
            (index - half as isize..=index + half as isize)
                .map(|at| values[reflected(at, values.len())]),
        );
        let (_, middle, _) = window.select_nth_unstable_by(half, f64::total_cmp);
        out.push(*middle);
    }
    out
}

/// The index of `at` in a series of `length` (at least 2), reflected at both of its ends as often
/// as it takes.
fn reflected(at: isize, length: usize) -> usize {
    let length = length as isize;
    let period = 2 * (length - 1);
    let folded = at.rem_euclid(period);
    if folded < length {
        folded as usize
    } else {
        (period - folded) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------------------------
    // The bounds of this file. Those marked GUESS were written without the tests having run.
    // -----------------------------------------------------------------------------------------

    /// How far a step smoothed forward may be from it 60 steps after it (the share of the past
    /// left is about 1e-5). GUESS.
    const SETTLED: f64 = 1e-3;

    /// How far a step smoothed of zero phase may be from symmetric about its middle. GUESS.
    const MIRROR: f64 = 1e-9;

    /// How far a ramp smoothed of zero phase may be from it, away from its ends. GUESS.
    const RAMP: f64 = 1e-3;

    /// The least that the forward pass of a filter whose cutoff rises with the speed lags a ramp
    /// of 1 a second at 30 a second (about 0.065 where it has settled, its cutoff near 2.5 Hz).
    /// GUESS.
    const LAG: f64 = 0.05;

    /// The rate of the series of these tests: 30 a second.
    const RATE: f64 = 30.0;

    /// A filter of a fixed cutoff of 1 Hz (no speed taken into account).
    const STEADY: OneEuro = OneEuro {
        min_cutoff: 1.0,
        beta: 0.0,
        derivative_cutoff: 1.0,
    };

    /// `length` values, 0 before `at` and 1 from it.
    fn step(length: usize, at: usize) -> Vec<f64> {
        (0..length)
            .map(|index| if index < at { 0.0 } else { 1.0 })
            .collect()
    }

    /// `length` values rising by 1 a second.
    fn ramp(length: usize) -> Vec<f64> {
        (0..length).map(|index| index as f64 / RATE).collect()
    }

    #[test]
    fn one_euro_forward_lags_a_step_and_settles_on_it() {
        let out = STEADY.forward(RATE, &step(90, 30));
        assert_eq!(out.len(), 90);
        assert!(out[..30].iter().all(|&value| value == 0.0));
        assert!(out[30] > 0.0 && out[30] < 1.0, "{}", out[30]);
        assert!(out.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!((out[89] - 1.0).abs() < SETTLED, "{}", out[89]);
        assert_eq!(STEADY.forward(RATE, &[]), Vec::<f64>::new());
    }

    #[test]
    fn zero_phase_is_symmetric_about_a_step_and_does_not_lag_it() {
        let filter = OneEuro {
            beta: 0.5,
            ..STEADY
        };
        let values = step(100, 50);
        let out = filter.zero_phase(RATE, &values);
        assert_eq!(out.len(), 100);
        for index in 0..100 {
            let sum = out[index] + out[99 - index];
            assert!((sum - 1.0).abs() < MIRROR, "{index}: {sum}");
        }
        assert!(out[49] < 0.5 && out[50] > 0.5);
        // Forward alone, the step is still low where it rose.
        let forward = filter.forward(RATE, &values);
        assert!(forward[50] < out[50]);
    }

    #[test]
    fn zero_phase_follows_a_ramp_that_the_forward_pass_lags() {
        let filter = OneEuro {
            beta: 0.5,
            ..STEADY
        };
        let values = ramp(300);
        let forward = filter.forward(RATE, &values);
        assert!(values[150] - forward[150] > LAG, "{}", forward[150]);
        let both = filter.zero_phase(RATE, &values);
        for (index, (smoothed, value)) in both.iter().zip(&values).enumerate().take(200).skip(100) {
            assert!((smoothed - value).abs() < RAMP, "{index}: {smoothed}");
        }
    }

    #[test]
    fn a_larger_beta_lags_a_ramp_less() {
        let values = ramp(300);
        let slow = STEADY.forward(RATE, &values);
        let quick = OneEuro {
            beta: 0.5,
            ..STEADY
        }
        .forward(RATE, &values);
        let (lag_slow, lag_quick) = (values[150] - slow[150], values[150] - quick[150]);
        assert!(
            0.0 < lag_quick && lag_quick < lag_slow,
            "{lag_quick} {lag_slow}"
        );
    }

    #[test]
    fn ema_keeps_a_constant_and_mixes_by_its_share() {
        assert_eq!(ema(&[2.0; 5], 0.25), [2.0; 5]);
        assert_eq!(ema(&[0.0, 1.0, 1.0], 0.5), [0.0, 0.5, 0.75]);
        assert_eq!(ema(&[3.0, 1.0, 4.0], 1.0), [3.0, 1.0, 4.0]);
        assert_eq!(ema(&[3.0, 1.0, 4.0], 0.0), [3.0, 3.0, 3.0]);
        assert_eq!(ema(&[], 0.5), [] as [f64; 0]);
    }

    #[test]
    fn median_takes_away_a_spike_and_keeps_a_step() {
        assert_eq!(median(&[1.0, 1.0, 9.0, 1.0, 1.0], 3), [1.0; 5]);
        assert_eq!(
            median(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], 3),
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
        );
        // Reflected at its ends: a spike at the first value is taken away too.
        assert_eq!(median(&[5.0, 1.0, 1.0], 3), [1.0; 3]);
        assert_eq!(median(&[3.0, 1.0, 2.0], 1), [3.0, 1.0, 2.0]);
        assert_eq!(median(&[3.0, 1.0, 2.0], 2), [1.0, 2.0, 1.0]);
        assert_eq!(median(&[4.0], 5), [4.0]);
        assert_eq!(median(&[], 5), [] as [f64; 0]);
    }
}
