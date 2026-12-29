//! Smart Reframe (spec §13.6, the research §3.7): what a clip is about in each of its shots,
//! and the path of a window of the timeline's shape over its picture that keeps it in view.
//!
//! Everything here is in shares of the upright picture of the clip's media (x right, y down, 0
//! to 1 over its width and its height, spec §2) and in its source frames. What the server reads
//! of the media and what the models find in it are given here as numbers, so that the choices
//! are tested without either.
//!
//! - [`shots`]: the shots of the frames that a clip shows, cut where its scene series says a
//!   shot begins.
//! - [`sample_frames`]: the frames of a shot that are looked at, [`PER_SECOND`] a second.
//! - [`tracks`], [`weight`] and [`subject`]: what Auto takes the shot to be about, of the
//!   things that the detectors found: the track of most weight, by the share of the shot that
//!   it is seen in, the mean area of its boxes, how near the middle they are and its class (a
//!   face 3, a person 2, any other thing 1).
//! - [`Window`]: the largest window of the timeline's shape that fits in the picture, the scale
//!   that makes it fill the timeline, and the place of the clip that puts a point of the
//!   picture in the middle of the timeline, as the compositor places a fitted picture
//!   (`compose/src/geometry.rs`, `placement`).
//! - [`path`]: per shot, a window that stays still, pans one way, or follows, held within the
//!   picture, after `AutoFlip`'s three kinds of camera (Apache-2.0: its idea read, none of its
//!   code).
//! - [`keys`]: the keys of `transform.x` and `transform.y` of the whole clip, at as few of the
//!   samples as give every sample its place ([`needed`]), the last of each shot held to the cut.
//! - [`extent`] and [`salient`]: the box of what a mask holds, for the predictor's masks and
//!   the saliency of `BiRefNet_lite`.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::similar_names,
    clippy::many_single_char_names,
    reason = "frames and pixels are counted in floats and back, and the axes of a box are \
              named alike but for which they are of"
)]

use crate::filter::OneEuro;

/// How many samples a second a shot is looked at (§13.6).
pub const PER_SECOND: f64 = 4.0;

/// The least probability of the scene series at which a shot begins (as Detect Scene Cuts
/// takes it by default, §13.1).
pub const CUT: f32 = 0.5;

/// The least overlap (intersection over union) of a box with the last box of a track for it to
/// go on that track.
pub const LINK: f64 = 0.3;

/// The most samples in a row that a track may miss and still go on.
pub const GAP: usize = 2;

/// The share of the free travel of the window within which the subject's middle must stay,
/// each way, for a shot to be still.
pub const STILL: f64 = 0.1;

/// How far against its way the subject's middle may go from one sample to the next, as a share
/// of the free travel, for a shot to be a pan.
pub const BACK: f64 = 0.05;

/// The most degree of the curve of a follow.
pub const DEGREE: usize = 3;

/// How what the curve of a follow leaves of the subject's way is smoothed: One Euro forward and
/// backward, at the rate of the samples.
pub const SMOOTH: OneEuro = OneEuro {
    min_cutoff: 0.5,
    beta: 1.0,
    derivative_cutoff: 1.0,
};

/// What a detector found a thing to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    /// A face, which `BlazeFace` finds.
    Face,
    /// A person: the class 0 of D-FINE-N, or a person that the pose finds.
    Person,
    /// Any other thing: another class of D-FINE-N, or the salient part of the picture that
    /// `BiRefNet_lite` finds.
    Other,
}

impl Class {
    /// How much more Auto takes a thing of this class than another (§13.6): a face 3, a person
    /// 2, any other thing 1.
    #[must_use]
    pub fn weight(self) -> f64 {
        match self {
            Class::Face => 3.0,
            Class::Person => 2.0,
            Class::Other => 1.0,
        }
    }
}

/// A thing found at a sample: what it is, its box (x, y, width and height, in shares of the
/// upright picture) and how sure the detector is of it, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub class: Class,
    pub rect: [f64; 4],
    pub score: f64,
}

/// The things found at one sample of a shot: its source frame, and each thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub frame: i64,
    pub found: Vec<Found>,
}

/// A thing followed over the samples of a shot: what it is, and its box at each sample where
/// it was found (none at the others).
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub class: Class,
    pub boxes: Vec<Option<[f64; 4]>>,
}

/// The middle of a box (x, y, width, height).
#[must_use]
pub fn centre(rect: [f64; 4]) -> [f64; 2] {
    [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0]
}

/// How much two boxes overlap: the area of what they share over the area of what either
/// covers; 0 where they share nothing or cover nothing.
#[must_use]
pub fn overlap(a: [f64; 4], b: [f64; 4]) -> f64 {
    let across = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let down = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if across <= 0.0 || down <= 0.0 {
        return 0.0;
    }
    let shared = across * down;
    let either = a[2] * a[3] + b[2] * b[3] - shared;
    if either > 0.0 {
        shared / either
    } else {
        0.0
    }
}

/// How near the middle of the picture a point is: 1 there, 0 at a corner, by its distance.
#[must_use]
pub fn centredness(point: [f64; 2]) -> f64 {
    let corner = 0.5_f64.hypot(0.5);
    let distance = (point[0] - 0.5).hypot(point[1] - 0.5);
    (1.0 - distance / corner).clamp(0.0, 1.0)
}

/// The shots of the source frames `first..=last`: a shot begins at `first` and at each frame
/// whose probability (`probabilities[i]` being that of frame `first + i`, none past its end) is
/// at least `threshold` and above that of the frame before it and no lower than that of the
/// frame after it, so that of a run of frames as likely the first alone begins one (the prune
/// of Detect Scene Cuts, §13.1). Each shot as its first and last frame, in order; none where
/// `last` is before `first`.
#[must_use]
pub fn shots(first: i64, last: i64, probabilities: &[f32], threshold: f32) -> Vec<[i64; 2]> {
    if last < first {
        return Vec::new();
    }
    let at = |frame: i64| -> f32 {
        usize::try_from(frame - first)
            .ok()
            .and_then(|index| probabilities.get(index))
            .copied()
            .unwrap_or(0.0)
    };
    let mut starts = vec![first];
    for frame in first + 1..=last {
        let here = at(frame);
        if here >= threshold && here > at(frame - 1) && here >= at(frame + 1) {
            starts.push(frame);
        }
    }
    let ends = starts.iter().skip(1).map(|start| start - 1).chain([last]);
    starts.iter().zip(ends).map(|(&a, b)| [a, b]).collect()
}

/// The frames of `shot` (its first and last) that are looked at, `per_second` a second of
/// pictures of `rate` frames a second: its first, then one every `rate / per_second` frames
/// (every frame where that is less than one), each once, none past its last.
#[must_use]
pub fn sample_frames(shot: [i64; 2], rate: f64, per_second: f64) -> Vec<i64> {
    let [first, last] = shot;
    if last < first {
        return Vec::new();
    }
    let step = if rate.is_finite() && per_second.is_finite() && per_second > 0.0 {
        (rate / per_second).max(1.0)
    } else {
        1.0
    };
    let mut frames = Vec::new();
    let mut index = 0.0_f64;
    loop {
        let frame = first + (index * step).floor() as i64;
        if frame > last {
            break;
        }
        if frames.last() != Some(&frame) {
            frames.push(frame);
        }
        index += 1.0;
    }
    frames
}

/// The tracks of the things found at `samples`: each thing, the most sure of a sample first,
/// goes on the track of its class that overlaps it most (at least [`LINK`]) by the track's last
/// box, found within the last [`GAP`] + 1 samples, and not yet gone on at this sample; else it
/// begins a track of its own.
#[must_use]
pub fn tracks(samples: &[Sample]) -> Vec<Track> {
    let count = samples.len();
    let mut tracks: Vec<Track> = Vec::new();
    // The sample that each track was last found at, and its box there.
    let mut last: Vec<(usize, [f64; 4])> = Vec::new();
    for (at, sample) in samples.iter().enumerate() {
        let mut found: Vec<&Found> = sample.found.iter().collect();
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut taken = vec![false; tracks.len()];
        for thing in found {
            let best = tracks
                .iter()
                .zip(&last)
                .enumerate()
                .filter(|(index, (track, (seen, _)))| {
                    !taken[*index] && track.class == thing.class && at - seen <= GAP + 1
                })
                .map(|(index, (track, (seen, rect)))| {
                    let mut predicted = *rect;
                    if let Some((then, old)) = track.boxes[..*seen]
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(|(i, b)| b.map(|b| (i, b)))
                    {
                        let scale = (at - seen) as f64 / (seen - then) as f64;
                        for axis in 0..2 {
                            predicted[axis] += (rect[axis] - old[axis]) * scale;
                        }
                    }
                    let score = overlap(predicted, thing.rect).max(overlap(*rect, thing.rect));
                    let similar = (2..4).all(|i| {
                        rect[i] > 0.0 && (0.67..=1.5).contains(&(thing.rect[i] / rect[i]))
                    });
                    let a = centre(predicted);
                    let b = centre(thing.rect);
                    let near =
                        similar && ((a[0] - b[0]) / rect[2]).hypot((a[1] - b[1]) / rect[3]) < 1.5;
                    (index, if near { score.max(LINK) } else { score })
                })
                .filter(|(_, overlap)| *overlap >= LINK)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((index, _)) = best {
                tracks[index].boxes[at] = Some(thing.rect);
                last[index] = (at, thing.rect);
                taken[index] = true;
            } else {
                let mut boxes = vec![None; count];
                boxes[at] = Some(thing.rect);
                tracks.push(Track {
                    class: thing.class,
                    boxes,
                });
                last.push((at, thing.rect));
                taken.push(true);
            }
        }
    }
    tracks
}

/// How much Auto takes a track (§13.6): the share of the shot's samples that it is found at,
/// times the mean area of its boxes, times how near the middle of the picture they are on
/// average ([`centredness`]), times its class's weight; 0 for a track found at none.
#[must_use]
pub fn weight(track: &Track) -> f64 {
    let boxes: Vec<[f64; 4]> = track.boxes.iter().flatten().copied().collect();
    if boxes.is_empty() {
        return 0.0;
    }
    let found = boxes.len() as f64;
    let share = found / track.boxes.len() as f64;
    let area = boxes.iter().map(|rect| rect[2] * rect[3]).sum::<f64>() / found;
    let centred = boxes
        .iter()
        .map(|rect| centredness(centre(*rect)))
        .sum::<f64>()
        / found;
    share * area * centred * track.class.weight()
}

/// The box of Auto's subject at each of `samples`: that of the track of most [`weight`] (the
/// first of those of as much), none at the samples where it was not found; none at every
/// sample where nothing was found at all.
#[must_use]
pub fn subject(samples: &[Sample]) -> Vec<Option<[f64; 4]>> {
    let all = tracks(samples);
    let mut best: Option<(&Track, f64)> = None;
    let person_present = all.iter().any(|track| {
        track.class != Class::Other
            && track.boxes.iter().flatten().count() >= samples.len().div_ceil(2)
    });
    for track in &all {
        if person_present && track.class == Class::Other {
            continue;
        }
        let heavy = weight(track);
        if best.is_none_or(|(_, most)| heavy > most) {
            best = Some((track, heavy));
        }
    }
    best.map_or_else(
        || vec![None; samples.len()],
        |(track, _)| track.boxes.clone(),
    )
}

/// The window of a clip (§13.6): the largest window of the timeline's shape that fits in the
/// picture of its media, as shares of that picture's width and height, and the scale that
/// makes it fill the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// Its width, as a share of the picture's (1 where the picture is narrower than the
    /// timeline's shape).
    pub width: f64,
    /// Its height, as a share of the picture's.
    pub height: f64,
    /// How much larger the picture is made, fitted to the timeline, for the window to fill the
    /// timeline: `transform.scale`, at most `Transform::MOST_SCALE`.
    pub scale: f64,
}

impl Window {
    /// The window of a picture of `shown` pixels, upright, on a timeline of `canvas` pixels.
    /// The compositor fits a picture to the timeline (as large as it fits, its shape kept,
    /// `geometry::fit`), so it is made larger by the more of the two ratios of the timeline's
    /// sides to the fitted ones for it to cover the timeline; the window is what of it the
    /// timeline then shows. None where either has no pixels.
    #[must_use]
    pub fn of(canvas: (f64, f64), shown: (f64, f64)) -> Option<Window> {
        let sides = [canvas.0, canvas.1, shown.0, shown.1];
        if sides.iter().any(|side| !side.is_finite() || *side <= 0.0) {
            return None;
        }
        // The frame that the picture is fitted into, as `geometry::fit` makes it.
        let fitted = if canvas.0 * shown.1 <= canvas.1 * shown.0 {
            (canvas.0, shown.1 * canvas.0 / shown.0)
        } else {
            (shown.0 * canvas.1 / shown.1, canvas.1)
        };
        let most = clavilux_model::Transform::MOST_SCALE;
        let scale = (canvas.0 / fitted.0).max(canvas.1 / fitted.1).min(most);
        Some(Window {
            width: side(canvas.0 / (scale * fitted.0)),
            height: side(canvas.1 / (scale * fitted.1)),
            scale,
        })
    }

    /// Whether it is the whole picture, as of a picture of the timeline's shape, which
    /// reframing would not move.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.width >= 1.0 - 1e-9 && self.height >= 1.0 - 1e-9
    }

    /// How far its middle may go across and down: 1 less its width, 1 less its height.
    #[must_use]
    pub fn travel(&self) -> [f64; 2] {
        [(1.0 - self.width).max(0.0), (1.0 - self.height).max(0.0)]
    }

    /// `point` as the middle of the window held where the window lies within the picture: its
    /// x within half the window's width of the picture's sides, its y within half its height;
    /// the middle of the picture for a coordinate that is not a number.
    #[must_use]
    pub fn held(&self, point: [f64; 2]) -> [f64; 2] {
        let hold = |value: f64, size: f64| {
            let half = (size / 2.0).clamp(0.0, 0.5);
            if value.is_nan() {
                0.5
            } else {
                value.clamp(half, 1.0 - half)
            }
        };
        [hold(point[0], self.width), hold(point[1], self.height)]
    }

    /// The place of the clip that puts the point `middle` of its picture in the middle of the
    /// timeline, the picture made [`Window::scale`] times larger: `transform.x` in widths of the
    /// timeline and `transform.y` in heights of it (the units of `catalog.rs`). The compositor
    /// puts the middle of the fitted frame at the middle of the timeline moved by the place,
    /// and the frame `scale` times larger about it (`geometry::placement`), so the point lands
    /// at the middle where the place is (0.5 − x) / width and (0.5 − y) / height.
    #[must_use]
    pub fn place(&self, middle: [f64; 2]) -> [f64; 2] {
        [
            (0.5 - middle[0]) / self.width,
            (0.5 - middle[1]) / self.height,
        ]
    }
}

/// A side of a window as a share of the picture's, at most the whole of it: one that misses
/// the whole by no more than rounding is the whole, so that a window as high as the picture
/// holds its middle at the middle exactly.
fn side(share: f64) -> f64 {
    if share >= 1.0 - 1e-9 {
        1.0
    } else {
        share
    }
}

/// How the window goes over a shot (§13.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Path {
    /// It stays where it is: the subject moves less than [`STILL`] of the free travel.
    Still,
    /// It goes one way at one speed: the subject goes one way.
    Pan,
    /// It follows the subject on a smooth curve.
    Follow,
}

/// The middle of the window at each sample of a shot, and how it goes. `seconds` are the times
/// of the samples, `middles` the subject's middle at each (none where it was not found, taken
/// between the nearest samples that have one, or the middle of the picture where none has),
/// each held within the picture ([`Window::held`]), and `rate` how many samples a second there
/// are. Then:
///
/// - still at their mean, where they stay within [`STILL`] of the free travel each way;
/// - a pan along the line of least squares through them over time, where each way they go one
///   way (back by at most [`BACK`] of the travel from one sample to the next);
/// - else a follow: the curve of least squares of degree [`DEGREE`] at most through them, and
///   what it leaves of them smoothed by [`SMOOTH`] forward and backward and added to it; so a
///   way that such a curve holds is kept as it is, and one that it does not is followed
///   smoothly.
///
/// Each middle is held within the picture again.
#[must_use]
pub fn path(
    window: &Window,
    seconds: &[f64],
    middles: &[Option<[f64; 2]>],
    rate: f64,
) -> (Path, Vec<[f64; 2]>) {
    let held: Vec<[f64; 2]> = filled(middles)
        .into_iter()
        .map(|middle| window.held(middle))
        .collect();
    if held.is_empty() {
        return (Path::Still, held);
    }
    let travel = window.travel();
    let axes = [axis(&held, 0), axis(&held, 1)];
    let range = |values: &[f64]| {
        let low = values.iter().copied().fold(f64::INFINITY, f64::min);
        let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        high - low
    };
    if (0..2).all(|at| range(&axes[at]) <= STILL * travel[at]) {
        let mean = [mean_of(&axes[0]), mean_of(&axes[1])];
        return (Path::Still, vec![window.held(mean); held.len()]);
    }
    let times = times_of(seconds, held.len());
    if (0..2).all(|at| one_way(&axes[at], BACK * travel[at])) {
        let lines = [fitted(&times, &axes[0], 1), fitted(&times, &axes[1], 1)];
        let straight = joined(window, &lines);
        if straight.iter().zip(&held).all(|(pan, subject)| {
            (pan[0] - subject[0]).abs() <= window.width / 6.0
                && (pan[1] - subject[1]).abs() <= window.height / 6.0
        }) {
            return (Path::Pan, straight);
        }
    }
    let curves: [Vec<f64>; 2] = [0, 1].map(|at| {
        let curve = fitted(&times, &axes[at], DEGREE);
        let left: Vec<f64> = axes[at]
            .iter()
            .zip(&curve)
            .map(|(of, on)| of - on)
            .collect();
        let smoothed = SMOOTH.zero_phase(rate, &left);
        curve
            .iter()
            .zip(&smoothed)
            .map(|(on, more)| on + more)
            .collect()
    });
    (Path::Follow, joined(window, &curves))
}

/// The values of one axis (0 across, 1 down) of `points`.
fn axis(points: &[[f64; 2]], at: usize) -> Vec<f64> {
    points.iter().map(|point| point[at]).collect()
}

/// Points made of the values of their two axes, each held within the picture.
fn joined(window: &Window, axes: &[Vec<f64>; 2]) -> Vec<[f64; 2]> {
    axes[0]
        .iter()
        .zip(&axes[1])
        .map(|(&x, &y)| window.held([x, y]))
        .collect()
}

/// The mean of `values`; 0.5, the middle, of none.
fn mean_of(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.5
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// Whether `values` go one way: each no lower than the one before less `slack`, or each no
/// higher than it plus `slack`.
fn one_way(values: &[f64], slack: f64) -> bool {
    let up = values.windows(2).all(|pair| pair[1] >= pair[0] - slack);
    let down = values.windows(2).all(|pair| pair[1] <= pair[0] + slack);
    up || down
}

/// The times of `count` samples: `seconds` where they are as many and all numbers, else one a
/// sample.
fn times_of(seconds: &[f64], count: usize) -> Vec<f64> {
    if seconds.len() == count && seconds.iter().all(|second| second.is_finite()) {
        seconds.to_vec()
    } else {
        (0..count).map(|index| index as f64).collect()
    }
}

/// Each point of `points`: its own, else the one between the nearest before and after that
/// have one, by their places, else the nearest of them, else the middle of the picture.
fn filled(points: &[Option<[f64; 2]>]) -> Vec<[f64; 2]> {
    let known: Vec<(usize, [f64; 2])> = points
        .iter()
        .enumerate()
        .filter_map(|(index, point)| {
            point
                .filter(|p| p[0].is_finite() && p[1].is_finite())
                .map(|p| (index, p))
        })
        .collect();
    (0..points.len())
        .map(|index| {
            let after = known.partition_point(|(at, _)| *at < index);
            let before = after.checked_sub(1).and_then(|at| known.get(at));
            match (before, known.get(after)) {
                (_, Some((at, point))) if *at == index => *point,
                (Some((from, a)), Some((to, b))) => {
                    let share = (index - from) as f64 / (to - from) as f64;
                    [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share]
                }
                (Some((_, point)), None) | (None, Some((_, point))) => *point,
                (None, None) => [0.5, 0.5],
            }
        })
        .collect()
}

/// The values of the polynomial of least squares of degree `degree` at most (and below the
/// count of distinct times) through `values` at `times`, at those times; the mean where no
/// polynomial can be fitted.
fn fitted(times: &[f64], values: &[f64], degree: usize) -> Vec<f64> {
    let count = times.len().min(values.len());
    let mut distinct: Vec<f64> = times[..count].to_vec();
    distinct.sort_by(f64::total_cmp);
    distinct.dedup();
    let degree = degree.min(distinct.len().saturating_sub(1));
    // Times about their mean and over their spread, so that the sums stay of one size.
    let middle = mean_of(&times[..count]);
    let spread = times[..count]
        .iter()
        .map(|time| (time - middle).abs())
        .fold(0.0, f64::max)
        .max(1e-9);
    let at: Vec<f64> = times[..count]
        .iter()
        .map(|time| (time - middle) / spread)
        .collect();
    let coefficients = least_squares(&at, &values[..count], degree)
        .unwrap_or_else(|| vec![mean_of(&values[..count])]);
    at.iter()
        .map(|&t| {
            coefficients
                .iter()
                .rev()
                .fold(0.0, |sum, coefficient| sum * t + coefficient)
        })
        .collect()
}

/// The coefficients (of degree 0 first) of the polynomial of least squares of `degree`
/// through `values` at `times`, by its normal equations solved with partial pivoting; none
/// where they have no single answer.
fn least_squares(times: &[f64], values: &[f64], degree: usize) -> Option<Vec<f64>> {
    let size = degree + 1;
    // Each row the normal equation of one coefficient, then the sum of the values it is fitted
    // to.
    let mut rows: Vec<Vec<f64>> = (0..size)
        .map(|row| {
            let mut equation: Vec<f64> = (0..size)
                .map(|column| times.iter().map(|t| t.powi(power(row + column))).sum())
                .collect();
            equation.push(
                times
                    .iter()
                    .zip(values)
                    .map(|(t, value)| value * t.powi(power(row)))
                    .sum(),
            );
            equation
        })
        .collect();
    for column in 0..size {
        let pivot = (column..size)
            .max_by(|&a, &b| rows[a][column].abs().total_cmp(&rows[b][column].abs()))?;
        if rows[pivot][column].abs() < 1e-12 {
            return None;
        }
        rows.swap(column, pivot);
        let lead = rows[column].clone();
        for row in rows.iter_mut().skip(column + 1) {
            let factor = row[column] / lead[column];
            for (value, from) in row.iter_mut().zip(&lead).skip(column) {
                *value -= factor * from;
            }
        }
    }
    let mut coefficients = vec![0.0; size];
    for row in (0..size).rev() {
        let known: f64 = (row + 1..size)
            .map(|column| rows[row][column] * coefficients[column])
            .sum();
        coefficients[row] = (rows[row][size] - known) / rows[row][row];
    }
    coefficients
        .iter()
        .all(|coefficient| coefficient.is_finite())
        .then_some(coefficients)
}

/// A power of the small degrees here as the exponent `powi` takes.
fn power(exponent: usize) -> i32 {
    i32::try_from(exponent).unwrap_or(i32::MAX)
}

/// What a shot of a clip comes to: the frames that it was looked at, how its window goes, and
/// the window's middle at each of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub frames: Vec<i64>,
    pub path: Path,
    pub middles: Vec<[f64; 2]>,
}

/// The plan of a shot whose subject's box at each of `frames` (source frames of pictures of
/// `rate` frames a second) is `boxes` (none where it was not found): [`path`] of their middles,
/// at the times of the frames and as many samples a second as there are over the shot
/// ([`PER_SECOND`] for one sample).
#[must_use]
pub fn planned(window: &Window, frames: &[i64], boxes: &[Option<[f64; 4]>], rate: f64) -> Planned {
    let rate = if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        1.0
    };
    let seconds: Vec<f64> = frames.iter().map(|&frame| frame as f64 / rate).collect();
    let middles: Vec<Option<[f64; 2]>> = (0..frames.len())
        .map(|index| boxes.get(index).copied().flatten().map(centre))
        .collect();
    let lasts = match (seconds.first(), seconds.last()) {
        (Some(first), Some(last)) if last > first => last - first,
        _ => 0.0,
    };
    let per_second = if lasts > 0.0 {
        (seconds.len() - 1) as f64 / lasts
    } else {
        PER_SECOND
    };
    let (path, middles) = path(window, &seconds, &middles, per_second);
    Planned {
        frames: frames.to_vec(),
        path,
        middles,
    }
}

/// A key of the place of a clip: its source frame, `transform.x` and `transform.y` there, and
/// whether the place holds from there to the next key (the last key of a shot, so that the
/// window moves at the cut and not before).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub frame: i64,
    pub x: f64,
    pub y: f64,
    pub hold: bool,
}

/// How far, in widths or heights of the timeline, the place of a sample may be from the line
/// between the keys about it for it to need no key of its own.
pub const ON_LINE: f64 = 1e-9;

/// The keys of the place of a clip whose shots are `shots`, in order: of each shot, the places
/// of its samples ([`Window::place`] of the window's middle at each) at as few of them as give
/// every one of them, the keys going on a line from each to the next ([`needed`]: one of a
/// still shot, the two ends of a pan, more where a pan is held at the picture's edge or the
/// window follows); the last of each shot held, so that the window moves at the cut and not
/// before. A frame that is not after the key before it is left out, so that the keys are in the
/// order of their frames, one at a frame.
#[must_use]
pub fn keys(window: &Window, shots: &[Planned]) -> Vec<Place> {
    let mut keys: Vec<Place> = Vec::new();
    for shot in shots {
        let places: Vec<(i64, [f64; 2])> = shot
            .frames
            .iter()
            .zip(&shot.middles)
            .map(|(&frame, &middle)| (frame, window.place(middle)))
            .collect();
        let kept = needed(&places);
        for (index, &at) in kept.iter().enumerate() {
            let (frame, [x, y]) = places[at];
            if keys.last().is_some_and(|key| key.frame >= frame) {
                continue;
            }
            keys.push(Place {
                frame,
                x,
                y,
                hold: index + 1 == kept.len(),
            });
        }
    }
    keys
}

/// The samples of a shot, by their indices, that its keys need, of `places` (the source frame of
/// each sample and the place there, in order): where every place is one, the first alone; else
/// the first, the last, and each that the line from the sample kept before it to the one after
/// it does not pass through within [`ON_LINE`], nor the samples between them, so that the keys
/// give every sample its place.
#[must_use]
pub fn needed(places: &[(i64, [f64; 2])]) -> Vec<usize> {
    let Some(&(_, first)) = places.first() else {
        return Vec::new();
    };
    let same = |place: [f64; 2]| (0..2).all(|axis| (place[axis] - first[axis]).abs() <= ON_LINE);
    if places.iter().all(|&(_, place)| same(place)) {
        return vec![0];
    }
    let count = places.len();
    let mut kept = vec![0];
    for index in 1..count - 1 {
        let from = kept.last().copied().unwrap_or(0);
        let passes = (from + 1..=index)
            .all(|between| on_line(places[from], places[index + 1], places[between]));
        if !passes {
            kept.push(index);
        }
    }
    kept.push(count - 1);
    kept
}

/// Whether the place of `point` (a frame and a place) lies within [`ON_LINE`] of the line from
/// `from` to `to`, at its frame; never where `to` is not after `from`.
fn on_line(from: (i64, [f64; 2]), to: (i64, [f64; 2]), point: (i64, [f64; 2])) -> bool {
    let span = (to.0 - from.0) as f64;
    if span <= 0.0 {
        return false;
    }
    let share = (point.0 - from.0) as f64 / span;
    (0..2).all(|axis| {
        let along = from.1[axis] + (to.1[axis] - from.1[axis]) * share;
        (along - point.1[axis]).abs() <= ON_LINE
    })
}

/// The box (x, y, width and height, in shares) of the cells of a mask of `width` × `height`
/// cells, row by row, whose value is above `above`; none where none is (or the mask is not of
/// that size).
#[must_use]
pub fn extent(mask: &[f32], width: usize, height: usize, above: f32) -> Option<[f64; 4]> {
    if width == 0 || height == 0 || mask.len() != width * height {
        return None;
    }
    let mut low = [usize::MAX; 2];
    let mut high = [0_usize; 2];
    for (row, cells) in mask.chunks(width).enumerate() {
        for (column, value) in cells.iter().enumerate() {
            if *value > above {
                low = [low[0].min(column), low[1].min(row)];
                high = [high[0].max(column), high[1].max(row)];
            }
        }
    }
    if low[0] > high[0] || low[1] > high[1] {
        return None;
    }
    let (wide, tall) = (width as f64, height as f64);
    Some([
        low[0] as f64 / wide,
        low[1] as f64 / tall,
        (high[0] + 1 - low[0]) as f64 / wide,
        (high[1] + 1 - low[1]) as f64 / tall,
    ])
}

/// The salient part of a picture of a mask of it (`BiRefNet_lite`'s, 0 to 1, `width` ×
/// `height` row by row): a box of the size of the [`extent`] of what is over a half, about the
/// mean place of the mask weighted by its values; none where nothing is over a half.
#[must_use]
pub fn salient(mask: &[f32], width: usize, height: usize) -> Option<[f64; 4]> {
    let [_, _, wide, tall] = extent(mask, width, height, 0.5)?;
    let mut sum = 0.0_f64;
    let mut at = [0.0_f64; 2];
    for (row, cells) in mask.chunks(width).enumerate() {
        for (column, value) in cells.iter().enumerate() {
            let weight = f64::from(value.clamp(0.0, 1.0));
            sum += weight;
            at[0] += weight * (column as f64 + 0.5);
            at[1] += weight * (row as f64 + 0.5);
        }
    }
    if sum <= 0.0 {
        return None;
    }
    let middle = [at[0] / sum / width as f64, at[1] / sum / height as f64];
    Some([middle[0] - wide / 2.0, middle[1] - tall / 2.0, wide, tall])
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "the tests compare values that floats hold exactly"
)]
mod tests {
    //! Bounds worked out by hand, not run yet:
    //!
    //! | test | bound | worked out |
    //! |---|---|---|
    //! | 16:9 on 9:16 | the window 0.31640625 wide, scale 3.16049 | (9/16) / (16/9) and its inverse |
    //! | a follow | within 1e-6 of the subject at every sample | a parabola, which the cubic holds: what it leaves is rounding, which One Euro keeps near 0 |
    //! | a pan | within 1e-9 of the line | the subject moves on a line |
    //! | still | a range of 0.04 within 0.1 × 0.684 | the travel of a window 0.316 wide |

    use super::*;

    fn found(class: Class, rect: [f64; 4]) -> Found {
        Found {
            class,
            rect,
            score: 0.9,
        }
    }

    fn sample(frame: i64, things: &[Found]) -> Sample {
        Sample {
            frame,
            found: things.to_vec(),
        }
    }

    fn near(a: f64, b: f64, within: f64) -> bool {
        (a - b).abs() <= within
    }

    /// The window of a picture of 16:9 on a timeline of 9:16.
    fn upright_window() -> Window {
        Window::of((1080.0, 1920.0), (1920.0, 1080.0)).unwrap()
    }

    #[test]
    fn a_shot_begins_at_the_first_frame_and_where_a_cut_is_the_greatest_within_a_frame() {
        // A plateau of two frames as likely makes one cut, at its first.
        let probabilities = [0.0, 0.1, 0.9, 0.9, 0.2, 0.0, 0.6, 0.7, 0.0, 0.4];
        assert_eq!(
            shots(100, 109, &probabilities, CUT),
            [[100, 101], [102, 106], [107, 109]]
        );
        assert_eq!(shots(5, 4, &probabilities, CUT), [] as [[i64; 2]; 0]);
        // Frames past what is known are no cut.
        assert_eq!(shots(0, 3, &[], CUT), [[0, 3]]);
    }

    #[test]
    fn a_shot_is_looked_at_four_times_a_second_from_its_first_frame() {
        assert_eq!(sample_frames([0, 30], 25.0, 4.0), [0, 6, 12, 18, 25]);
        assert_eq!(sample_frames([10, 12], 2.0, 4.0), [10, 11, 12]);
        assert_eq!(sample_frames([7, 7], 30.0, 4.0), [7]);
        assert_eq!(sample_frames([8, 7], 30.0, 4.0), [] as [i64; 0]);
    }

    #[test]
    fn things_go_on_the_track_they_overlap_across_a_gap_of_two_samples_and_not_three() {
        let face = |x: f64| found(Class::Face, [x, 0.2, 0.2, 0.2]);
        let samples = [
            sample(0, &[face(0.10)]),
            sample(1, &[]),
            sample(2, &[]),
            sample(3, &[face(0.12)]),
            sample(4, &[]),
            sample(5, &[]),
            sample(6, &[]),
            sample(7, &[face(0.14)]),
        ];
        let made = tracks(&samples);
        assert_eq!(made.len(), 2);
        assert_eq!(made[0].boxes.iter().flatten().count(), 2);
        assert_eq!(made[1].boxes.iter().flatten().count(), 1);
        // A person over the face is a track of its own.
        let both = [sample(
            0,
            &[face(0.1), found(Class::Person, [0.1, 0.2, 0.2, 0.2])],
        )];
        assert_eq!(tracks(&both).len(), 2);
    }

    #[test]
    fn auto_takes_the_thing_of_most_share_area_centredness_and_class_weight() {
        // A person in the middle all through, a face as large at the edge all through, a larger
        // thing in the middle at one sample of four.
        let person = found(Class::Person, [0.4, 0.3, 0.2, 0.4]);
        let face = found(Class::Face, [0.0, 0.0, 0.2, 0.4]);
        let other = found(Class::Other, [0.25, 0.25, 0.5, 0.5]);
        let samples = [
            sample(0, &[person, face, other]),
            sample(1, &[person, face]),
            sample(2, &[person, face]),
            sample(3, &[person, face]),
        ];
        assert_eq!(subject(&samples), [Some(person.rect); 4]);
        // A face weighs 3 where a person of the same box weighs 2.
        let even = [sample(
            0,
            &[
                found(Class::Person, [0.1, 0.4, 0.2, 0.2]),
                found(Class::Face, [0.7, 0.4, 0.2, 0.2]),
            ],
        )];
        assert_eq!(subject(&even), [Some([0.7, 0.4, 0.2, 0.2])]);
        // Nothing found: no subject.
        assert_eq!(subject(&[sample(0, &[])]), [None]);
    }

    #[test]
    fn the_window_of_a_wide_picture_on_an_upright_timeline_is_a_third_of_its_width() {
        let window = upright_window();
        assert!(near(window.width, 0.316_406_25, 1e-9), "{window:?}");
        assert!(near(window.height, 1.0, 1e-12));
        assert!(near(window.scale, 3.160_493_827_160_494, 1e-9));
        assert!(!window.is_whole());
        // Of the timeline's shape: the whole picture, not made larger.
        let whole = Window::of((1920.0, 1080.0), (3840.0, 2160.0)).unwrap();
        assert!(whole.is_whole());
        assert!(near(whole.scale, 1.0, 1e-12));
        // Narrower than the timeline: the window is as wide as the picture.
        let narrow = Window::of((1920.0, 1080.0), (1080.0, 1920.0)).unwrap();
        assert!(near(narrow.width, 1.0, 1e-12));
        assert!(near(narrow.height, 0.316_406_25, 1e-9));
        assert_eq!(Window::of((0.0, 1080.0), (1920.0, 1080.0)), None);
    }

    #[test]
    fn the_window_is_held_within_the_picture_and_its_place_puts_its_middle_at_the_middle() {
        let window = upright_window();
        let half = window.width / 2.0;
        assert_eq!(window.held([0.0, 0.9]), [half, 0.5]);
        assert_eq!(window.held([1.0, 0.1]), [1.0 - half, 0.5]);
        assert_eq!(window.held([f64::NAN, 0.5]), [0.5, 0.5]);
        assert_eq!(window.place([0.5, 0.5]), [0.0, 0.0]);
        let [x, y] = window.place([0.25, 0.5]);
        assert!(near(x, 0.25 / window.width, 1e-12));
        assert!(near(y, 0.0, 1e-12));
    }

    #[test]
    fn a_subject_that_stays_within_a_tenth_of_the_travel_makes_a_still_window() {
        let window = upright_window();
        let seconds: Vec<f64> = (0..8).map(|i| f64::from(i) * 0.25).collect();
        let jitter = [0.5, 0.52, 0.49, 0.51, 0.5, 0.48, 0.5, 0.51];
        let middles: Vec<Option<[f64; 2]>> = jitter.iter().map(|&x| Some([x, 0.4])).collect();
        let (kind, went) = path(&window, &seconds, &middles, 4.0);
        assert_eq!(kind, Path::Still);
        let first = went[0];
        assert!(went.iter().all(|point| *point == first));
        assert!(near(first[0], mean_of(&jitter), 1e-12));
        // The height is all of the picture: the window cannot go up or down.
        assert!(near(first[1], 0.5, 1e-12));
    }

    #[test]
    fn a_subject_that_goes_one_way_makes_a_pan_on_a_line() {
        let window = upright_window();
        let seconds: Vec<f64> = (0..9).map(|i| f64::from(i) * 0.25).collect();
        let middles: Vec<Option<[f64; 2]>> =
            seconds.iter().map(|t| Some([0.3 + 0.1 * t, 0.5])).collect();
        let (kind, went) = path(&window, &seconds, &middles, 4.0);
        assert_eq!(kind, Path::Pan);
        for (point, t) in went.iter().zip(&seconds) {
            assert!(near(point[0], 0.3 + 0.1 * t, 1e-9), "{point:?} at {t}");
        }
    }

    #[test]
    fn a_subject_that_goes_and_comes_back_is_followed_within_the_picture() {
        let window = upright_window();
        let seconds: Vec<f64> = (0..17).map(|i| f64::from(i) * 0.25).collect();
        // Out and back: a parabola, which a curve of degree 3 holds.
        let at = |t: f64| 0.3 + 0.4 * t * (4.0 - t) / 4.0;
        let middles: Vec<Option<[f64; 2]>> = seconds.iter().map(|&t| Some([at(t), 0.5])).collect();
        let (kind, followed) = path(&window, &seconds, &middles, 4.0);
        assert_eq!(kind, Path::Follow);
        for (point, &t) in followed.iter().zip(&seconds) {
            let wanted = window.held([at(t), 0.5]);
            assert!(near(point[0], wanted[0], 1e-6), "{point:?} at {t}");
        }
        // Beyond the edge: held where the window stays within the picture.
        let edge: Vec<Option<[f64; 2]>> = seconds.iter().map(|_| Some([0.0, 0.5])).collect();
        let (_, held) = path(&window, &seconds, &edge, 4.0);
        assert!(held
            .iter()
            .all(|point| near(point[0], window.width / 2.0, 1e-12)));
    }

    #[test]
    fn samples_where_the_subject_was_not_found_take_the_middle_between_their_neighbours() {
        let points = [None, Some([0.2, 0.4]), None, None, Some([0.5, 0.1]), None];
        let between = filled(&points);
        assert_eq!(between[0], [0.2, 0.4]);
        assert!(near(between[2][0], 0.3, 1e-12) && near(between[3][1], 0.2, 1e-12));
        assert_eq!(between[5], [0.5, 0.1]);
        assert_eq!(filled(&[None, None]), [[0.5, 0.5], [0.5, 0.5]]);
    }

    #[test]
    fn the_keys_of_a_clip_are_as_few_as_each_path_needs_the_last_of_each_shot_held_to_the_cut() {
        let window = upright_window();
        let shots = [
            Planned {
                frames: vec![0, 6, 12],
                path: Path::Still,
                middles: vec![[0.5, 0.5]; 3],
            },
            Planned {
                frames: vec![13, 19, 25],
                path: Path::Pan,
                middles: vec![[0.3, 0.5], [0.35, 0.5], [0.4, 0.5]],
            },
            Planned {
                frames: vec![26, 32, 38],
                path: Path::Follow,
                middles: vec![[0.4, 0.5], [0.45, 0.5], [0.42, 0.5]],
            },
        ];
        let made = keys(&window, &shots);
        let frames: Vec<(i64, bool)> = made.iter().map(|key| (key.frame, key.hold)).collect();
        // One key of the still shot, the two ends of the pan, every sample of the follow.
        assert_eq!(
            frames,
            [
                (0, true),
                (13, false),
                (25, true),
                (26, false),
                (32, false),
                (38, true)
            ]
        );
        assert_eq!(made[0].x, 0.0);
        assert!(near(made[2].x, 0.1 / window.width, 1e-12));
        // A frame that is not after the key before it is left out.
        let late = [
            Planned {
                frames: vec![0, 12],
                path: Path::Pan,
                middles: vec![[0.5, 0.5], [0.6, 0.5]],
            },
            Planned {
                frames: vec![12, 20],
                path: Path::Pan,
                middles: vec![[0.3, 0.5], [0.4, 0.5]],
            },
        ];
        let kept: Vec<i64> = keys(&window, &late).iter().map(|key| key.frame).collect();
        assert_eq!(kept, [0, 12, 20]);
    }

    #[test]
    fn a_key_is_left_out_only_where_the_line_between_the_keys_about_it_gives_its_place() {
        // A pan held at the picture's edge for its first two samples: the bend keeps a key.
        let along = |frame: i64, x: f64| (frame, [x, 0.0]);
        let bend = [
            along(0, 0.1),
            along(6, 0.1),
            along(12, 0.2),
            along(18, 0.3),
            along(24, 0.4),
        ];
        assert_eq!(needed(&bend), [0, 1, 4]);
        // Every place one: the first alone.
        assert_eq!(needed(&[along(0, 0.2), along(6, 0.2), along(12, 0.2)]), [0]);
        // A turn keeps every sample.
        assert_eq!(
            needed(&[along(0, 0.1), along(6, 0.3), along(12, 0.2)]),
            [0, 1, 2]
        );
        assert_eq!(needed(&[]), [] as [usize; 0]);
        assert_eq!(needed(&[along(3, 0.5)]), [0]);
    }

    #[test]
    fn the_extent_of_a_mask_and_its_salient_part_are_in_shares() {
        let mut mask = vec![0.0_f32; 16];
        for at in [5, 6, 9, 10] {
            mask[at] = 1.0;
        }
        assert_eq!(extent(&mask, 4, 4, 0.5), Some([0.25, 0.25, 0.5, 0.5]));
        assert_eq!(salient(&mask, 4, 4), Some([0.25, 0.25, 0.5, 0.5]));
        assert_eq!(extent(&[0.0; 16], 4, 4, 0.5), None);
        assert_eq!(extent(&[1.0; 15], 4, 4, 0.5), None);
    }

    #[test]
    fn a_plan_takes_the_middles_of_the_boxes_at_the_times_of_their_frames() {
        let window = upright_window();
        let boxes = [Some([0.4, 0.4, 0.2, 0.2]), None, Some([0.4, 0.4, 0.2, 0.2])];
        let plan = planned(&window, &[0, 6, 12], &boxes, 24.0);
        assert_eq!(plan.path, Path::Still);
        assert_eq!(plan.frames, [0, 6, 12]);
        assert!(plan.middles.iter().all(|m| near(m[0], 0.5, 1e-12)));
    }
}
