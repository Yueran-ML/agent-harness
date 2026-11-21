//! How the lag between two recordings changes as they run: a line through what was measured at
//! places along them, which a few wrong measures do not move.
//!
//! Two recorders each count their samples by a crystal of their own, and no two crystals agree:
//! one part in a million apart is 3.6 ms in an hour. So the lag between two recordings is not
//! one number: it grows or shrinks steadily, and a line fits it, whose slope is the drift.
//!
//! A measure may be wrong outright: a window in which nothing sounded, or in which the echo was
//! taken for the sound. So the line is first laid by medians, which up to half of the measures
//! cannot move (the slope is the median of the slopes between every two of them, after Theil
//! and Sen; its height the median of what is left), the measures far from it are put aside,
//! and the line of least squares through the others is the answer.

use serde::{Deserialize, Serialize};

/// The lag between two recordings as it changes along the first: at the place `t` of the
/// first it is `lag + slope · (t − at)`. The places and the lag are counted in one unit:
/// features, or samples.
///
/// The lag at a place of the first recording is how much further from its start that place is
/// than the place of the second recording that sounds the same is from the start of the second:
/// were neither clock to drift, where the second starts after the first starts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    /// The place of the first recording that the lag is given at.
    pub at: f64,
    /// The lag there.
    pub lag: f64,
    /// How much the lag grows from one place to the next: a millionth of it is one part in a
    /// million of drift. Above 0 where the second recording, played at the rate that it says,
    /// runs ahead of the first: its clock counted too few samples.
    pub slope: f64,
}

impl Track {
    /// A lag that does not change.
    #[must_use]
    pub fn steady(lag: f64) -> Self {
        Track {
            at: 0.0,
            lag,
            slope: 0.0,
        }
    }

    /// The lag at the place `t` of the first recording.
    #[must_use]
    pub fn lag_at(&self, t: f64) -> f64 {
        self.lag + self.slope * (t - self.at)
    }

    /// The same in another unit, of which each of this one holds `by`: features into samples
    /// by the samples of a hop.
    #[must_use]
    pub fn scaled(&self, by: f64) -> Self {
        Track {
            at: self.at * by,
            lag: self.lag * by,
            slope: self.slope,
        }
    }

    /// The place of the first recording that the place `p` of the second sounds at: the `t`
    /// that is `p` and the lag at `t`.
    #[must_use]
    pub fn place_of(&self, p: f64) -> f64 {
        // t = p + lag + slope · (t − at), and a slope is far below 1.
        let spread = 1.0 - self.slope;
        if spread.abs() < 1e-6 {
            return p + self.lag;
        }
        (p + self.lag - self.slope * self.at) / spread
    }

    /// The drift in parts in a million.
    #[must_use]
    pub fn ppm(&self) -> f64 {
        self.slope * 1e6
    }
}

/// A lag measured at a place of the first recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// The place.
    pub at: f64,
    /// The lag measured there.
    pub lag: f64,
}

/// A line through measures of a lag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// The line: it is given at the mean place of the measures that it was fitted to.
    pub track: Track,
    /// How many measures it was fitted to: those not put aside.
    pub used: usize,
    /// The root of the mean square of what those measures lie from it.
    pub rms: f64,
}

/// The fewest measures that a slope is fitted to: of fewer, the line is level, at their median.
pub const FEWEST_FOR_A_SLOPE: usize = 3;

/// The line through `points` (see the module's doc). A measure is put aside where it lies
/// further from the line of medians than `tolerance`, and further than 2.5 times the spread of
/// them all about it (1.4826 times the median of how far they lie). None where there is no
/// point.
#[must_use]
pub fn fit(points: &[Point], tolerance: f64) -> Option<Line> {
    if points.is_empty() {
        return None;
    }
    let slope = if points.len() >= FEWEST_FOR_A_SLOPE {
        let mut slopes = Vec::with_capacity(points.len() * (points.len() - 1) / 2);
        for (first, one) in points.iter().enumerate() {
            for other in &points[first + 1..] {
                let apart = other.at - one.at;
                if apart.abs() > 0.0 {
                    slopes.push((other.lag - one.lag) / apart);
                }
            }
        }
        median(&mut slopes).unwrap_or(0.0)
    } else {
        0.0
    };
    let mut heights: Vec<f64> = points
        .iter()
        .map(|point| point.lag - slope * point.at)
        .collect();
    let height = median(&mut heights)?;
    let off = |point: &Point| point.lag - slope * point.at - height;
    let mut far: Vec<f64> = points.iter().map(|point| off(point).abs()).collect();
    let spread = 1.4826 * median(&mut far)?;
    let reach = tolerance.max(2.5 * spread);
    let kept: Vec<Point> = points
        .iter()
        .copied()
        .filter(|point| off(point).abs() <= reach)
        .collect();
    let count = kept.len() as f64;
    let mean_at = kept.iter().map(|point| point.at).sum::<f64>() / count.max(1.0);
    let mean_lag = kept.iter().map(|point| point.lag).sum::<f64>() / count.max(1.0);
    let across: f64 = kept.iter().map(|point| (point.at - mean_at).powi(2)).sum();
    let along: f64 = kept
        .iter()
        .map(|point| (point.at - mean_at) * (point.lag - mean_lag))
        .sum();
    // Least squares through those kept, where there are enough of them at places apart;
    // else the line of medians, given at their mean place.
    let track = if kept.len() >= FEWEST_FOR_A_SLOPE && across > 0.0 {
        Track {
            at: mean_at,
            lag: mean_lag,
            slope: along / across,
        }
    } else {
        Track {
            at: mean_at,
            lag: height + slope * mean_at,
            slope,
        }
    };
    let squares: f64 = kept
        .iter()
        .map(|point| (point.lag - track.lag_at(point.at)).powi(2))
        .sum();
    Some(Line {
        track,
        used: kept.len(),
        rms: (squares / count.max(1.0)).sqrt(),
    })
}

/// The median of `values`, which are put in order: the mean of the middle two of an even
/// number. None of none.
pub(crate) fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    let middle = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(at: f64, lag: f64) -> Point {
        Point { at, lag }
    }

    #[test]
    fn the_median_of_an_even_number_is_the_mean_of_its_middle_two() {
        assert_eq!(median(&mut []), None);
        assert_eq!(median(&mut [3.0]), Some(3.0));
        assert_eq!(median(&mut [9.0, 1.0, 5.0]), Some(5.0));
        assert_eq!(median(&mut [9.0, 1.0, 5.0, 3.0]), Some(4.0));
    }

    #[test]
    fn a_line_through_measures_that_lie_on_one_is_that_line() {
        // 50 parts in a million from a lag of 400.
        let points: Vec<Point> = (0..12)
            .map(|n| {
                let at = f64::from(n) * 40_000.0;
                point(at, 400.0 + 50e-6 * at)
            })
            .collect();
        let line = fit(&points, 0.5).unwrap();
        assert_eq!(line.used, 12);
        assert!((line.track.ppm() - 50.0).abs() < 1e-6, "{line:?}");
        assert!((line.track.lag_at(0.0) - 400.0).abs() < 1e-6, "{line:?}");
        assert!(line.rms < 1e-6);
    }

    #[test]
    fn measures_that_are_wrong_outright_do_not_move_the_line() {
        let mut points: Vec<Point> = (0..15)
            .map(|n| {
                let at = f64::from(n) * 40_000.0;
                // A jitter of a fifth of a sample, the same each run.
                let jitter = f64::from((n * 7) % 5 - 2) * 0.1;
                point(at, -1200.0 - 80e-6 * at + jitter)
            })
            .collect();
        // Four of the fifteen took an echo for the sound, or found nothing.
        points[2].lag += 344.0;
        points[7].lag -= 90.0;
        points[8].lag += 17.0;
        points[14].lag += 4000.0;
        let line = fit(&points, 0.5).unwrap();
        assert_eq!(line.used, 11);
        assert!((line.track.ppm() + 80.0).abs() < 1.0, "{line:?}");
        assert!((line.track.lag_at(0.0) + 1200.0).abs() < 0.3, "{line:?}");
        assert!(line.rms < 0.3);
    }

    #[test]
    fn fewer_measures_than_three_give_a_level_line_at_their_median() {
        assert_eq!(fit(&[], 1.0), None);
        let one = fit(&[point(100.0, 7.0)], 1.0).unwrap();
        assert_eq!((one.used, one.track.slope), (1, 0.0));
        assert!((one.track.lag_at(5000.0) - 7.0).abs() < 1e-12);
        // Two that disagree by more than is borne: neither is put aside, and no slope is read
        // out of them.
        let two = fit(&[point(0.0, 7.0), point(1000.0, 9.0)], 1.5).unwrap();
        assert_eq!((two.used, two.track.slope), (2, 0.0));
        assert!((two.track.lag - 8.0).abs() < 1e-12);
    }

    #[test]
    fn the_place_of_the_first_recording_that_a_place_of_the_second_sounds_at() {
        let level = Track::steady(250.0);
        assert!((level.place_of(1000.0) - 1250.0).abs() < 1e-9);
        // With a drift, the place is where the lag is the lag at that place.
        let drifting = Track {
            at: 10_000.0,
            lag: 250.0,
            slope: 100e-6,
        };
        let at = drifting.place_of(50_000.0);
        assert!((at - 50_000.0 - drifting.lag_at(at)).abs() < 1e-6);
        // In samples, of 80 to a feature.
        let samples = drifting.scaled(80.0);
        assert!((samples.lag_at(800_000.0) - 80.0 * drifting.lag_at(10_000.0)).abs() < 1e-9);
        assert!((samples.ppm() - 100.0).abs() < 1e-9);
    }
}
