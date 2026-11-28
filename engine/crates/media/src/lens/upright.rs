//! Upright (photo spec §14.4.2): the Transform of the lens corrections that makes the lines of a
//! picture level and upright, as Lightroom's Upright modes make them.
//!
//! The lines are found in the picture that a version starts from, its lens corrected and no
//! Transform, at a level of its pyramid at most [`LONGEST`] pixels long ([`lines_of`]:
//! `columbina_warp::lines::detect`, each at least [`LEAST_LINE`] of its long side, none along an
//! edge of nothing that the corrections leave), and taken into the picture as it is shown, about
//! its middle, in units of half its shorter side, as the Transform is made ([`shown_lines`]). A
//! line within [`LEAN`] degrees of upright is a vertical, within as many of level a horizontal.
//! Then ([`solve`]):
//!
//! - **Level**: `rotate` makes the median of the angles of the horizontals level, or of the
//!   verticals upright where there are more of them, each weighed by its length.
//! - **Vertical**: `rotate` and `vertical` make the verticals parallel and upright (their
//!   vanishing point sent to infinity): the least sum of the squares of their angles from
//!   upright after the Transform, each weighed by its length, the Transform's forward map being
//!   the inverse of [`super::transform_inverse`]'s. Of no verticals, as Level.
//! - **Full**: `horizontal` too, the horizontals' angles from level counted with the verticals'.
//! - **Auto**: as Full, `vertical` and `horizontal` each held to [`AUTO_SHARE`] of its range for a
//!   balanced look, and `aspect` 0.
//!
//! Each value is within the model's bounds, and what no line tells is 0. The Transform's scale is
//! kept, and its aspect but by Auto. The search is one of patterns: each value stepped either
//! way, a step taken where it makes the sum less, the steps halved where none does, from the
//! rotation of Level and no perspective.

use std::f64::consts::{FRAC_PI_2, PI};

use columbina_model::lens::{Transform, Upright, MOST_MANUAL, MOST_ROTATE};
use columbina_warp::lines::{self, Segment};
use columbina_warp::Plane;

use super::transform_inverse;

/// The longest side, in pixels, of the picture that Upright finds lines in: the level of the
/// pyramid of the picture that is at most so long.
pub const LONGEST: u32 = 1024;

/// The least length of a line that Upright takes, as a share of the long side of its picture.
pub const LEAST_LINE: f64 = 0.05;

/// How far, in degrees, a line may lean from upright to be a vertical, or from level to be a
/// horizontal.
pub const LEAN: f64 = 20.0;

/// The share of its range that Auto holds each of the vertical and the horizontal to.
pub const AUTO_SHARE: f64 = 0.5;

/// How near, in pixels, a line may come to a pixel of nothing (one that the lens corrections
/// read from outside the picture taken) and still be taken: the edge of nothing is no line of
/// the scene.
const REACH: i64 = 2;

/// The most rounds of the search.
const MOST_ROUNDS: usize = 20_000;

/// The first steps of the search of the rotation (degrees), the vertical and the horizontal.
const FIRST_STEPS: [f64; 3] = [1.0, 0.1, 0.1];

/// How small the steps of the search get before it stops.
const LAST_STEPS: [f64; 3] = [1e-4, 1e-5, 1e-5];

/// How finely the values found are written: the rotation to a thousandth of a degree, the
/// perspectives to a ten-thousandth.
const PLACES: [f64; 3] = [1_000.0, 10_000.0, 10_000.0];

/// The matrix of a direction of a picture shown as it is: the lines are shown already.
const AS_IT_IS: [[f64; 2]; 2] = [[1.0, 0.0], [0.0, 1.0]];

/// The homography that moves nothing.
const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// A line of a picture as Upright weighs it: its ends in the picture as it is shown, about its
/// middle, in units of half its shorter side (as [`super::transform_inverse`] takes points), and
/// its weight, its length in the pixels that it was found in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub weight: f64,
}

impl Line {
    /// The way it runs, from one end to the other.
    fn along(&self) -> [f64; 2] {
        [self.to[0] - self.from[0], self.to[1] - self.from[1]]
    }
}

/// The lines of `grey` (its values 0 for black to 1 for white: the picture with its lens
/// corrected and no Transform) that Upright weighs: those that `columbina_warp::lines::detect`
/// finds at least [`LEAST_LINE`] of its long side long, but those that come within [`REACH`]
/// pixels of a pixel that `opaque` (of its size; 0 for a pixel of nothing) says is of nothing.
#[must_use]
pub fn lines_of(grey: &Plane<f32>, opaque: Option<&Plane<u8>>) -> Vec<Segment> {
    let long = f64::from(grey.width.max(grey.height));
    let found = lines::detect(grey, LEAST_LINE * long);
    let Some(opaque) = opaque else {
        return found;
    };
    found
        .into_iter()
        .filter(|segment| !nears_nothing(segment, opaque))
        .collect()
}

/// Whether `segment` comes within [`REACH`] pixels of a pixel of nothing of `opaque`: of the
/// pixels about a point of it at every pixel along it.
fn nears_nothing(segment: &Segment, opaque: &Plane<u8>) -> bool {
    let steps = count_of(segment.length()).max(1);
    (0..=steps).any(|step| {
        let [x, y] = segment.point(f64::from(step) / f64::from(steps));
        let (column, row) = (place_of(x), place_of(y));
        (-REACH..=REACH).any(|down| {
            (-REACH..=REACH).any(|across| {
                opaque
                    .get(column + across, row + down)
                    .is_some_and(|value| value == 0)
            })
        })
    })
}

/// `length` rounded up to a whole count, held to 0 to 65 536 (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded up and held to 0..=65536 first"
)]
fn count_of(length: f64) -> u32 {
    length.ceil().clamp(0.0, 65_536.0) as u32
}

/// The whole number at or below `value`, held to ±2³¹ (a NaN: 0): the place of a pixel.
#[allow(
    clippy::cast_possible_truncation,
    reason = "floored and held to ±2^31 first"
)]
fn place_of(value: f64) -> i64 {
    value.floor().clamp(-2_147_483_648.0, 2_147_483_647.0) as i64
}

/// `segments` of a picture of `size` pixels as it is stored, as Upright weighs them ([`Line`]):
/// each end taken about the middle, in units of half the shorter side, into the picture as it is
/// shown by `upright`, the matrix that takes a direction of the stored picture to the shown one
/// (as [`super::transform_inverse`] takes it).
#[must_use]
pub fn shown_lines(segments: &[Segment], size: (u32, u32), upright: [[f64; 2]; 2]) -> Vec<Line> {
    let (width, height) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    let half = width.min(height) / 2.0;
    let shown = |point: [f64; 2]| {
        let (x, y) = (
            (point[0] - width / 2.0) / half,
            (point[1] - height / 2.0) / half,
        );
        [
            upright[0][0].mul_add(x, upright[0][1] * y),
            upright[1][0].mul_add(x, upright[1][1] * y),
        ]
    };
    segments
        .iter()
        .filter(|segment| segment.length() > 0.0)
        .map(|segment| Line {
            from: shown(segment.from),
            to: shown(segment.to),
            weight: segment.length(),
        })
        .collect()
}

/// The Transform that Upright `mode` makes of `lines` (as [`shown_lines`] gives them), from the
/// Transform `from` that the version has: its scale kept, and its aspect but by Auto, which makes
/// it 0; its rotation and its perspectives found as the head of this module says, each within the
/// model's bounds (those of Auto within [`AUTO_SHARE`] of them), what no line tells 0; and
/// `upright` the mode.
#[must_use]
pub fn solve(lines: &[Line], mode: Upright, from: &Transform) -> Transform {
    let base = Transform {
        vertical: 0.0,
        horizontal: 0.0,
        rotate: 0.0,
        scale: from.scale,
        aspect: if mode == Upright::Auto {
            0.0
        } else {
            from.aspect
        },
        upright: Some(mode),
    };
    let (verticals, horizontals) = families(lines);
    // A search where it has lines to weigh; else the rotation of Level alone, 0 of no lines.
    let searching = plan(mode)
        .filter(|&(_, _, levels)| !verticals.is_empty() || (levels && !horizontals.is_empty()));
    let found = if let Some((free, most, levels)) = searching {
        let weighed: &[Line] = if levels { &horizontals } else { &[] };
        searched(&base, &verticals, weighed, free, most)
    } else {
        [levelled(&verticals, &horizontals), 0.0, 0.0]
    };
    with(&base, kept(found))
}

/// What the search of `mode` moves (the rotation, the vertical, the horizontal), how far either
/// way each perspective may go, and whether it weighs the horizontals; none for Level, which
/// takes a median.
fn plan(mode: Upright) -> Option<([bool; 3], f64, bool)> {
    match mode {
        Upright::Level => None,
        Upright::Vertical => Some(([true, true, false], MOST_MANUAL, false)),
        Upright::Full => Some(([true; 3], MOST_MANUAL, true)),
        Upright::Auto => Some(([true; 3], AUTO_SHARE * MOST_MANUAL, true)),
    }
}

/// The verticals and the horizontals of `lines`: those within [`LEAN`] of upright, and those
/// within it of level.
fn families(lines: &[Line]) -> (Vec<Line>, Vec<Line>) {
    let lean = LEAN.to_radians();
    let mut verticals = Vec::new();
    let mut horizontals = Vec::new();
    for line in lines {
        let along = line.along();
        if deviation(along, FRAC_PI_2).abs() <= lean {
            verticals.push(*line);
        } else if deviation(along, 0.0).abs() <= lean {
            horizontals.push(*line);
        }
    }
    (verticals, horizontals)
}

/// How far a line that runs `along` turns from the angle `target` (0 level, π/2 upright; y
/// down), in radians, from −π/2 to π/2: more than 0 clockwise. A line runs either way, so it is
/// at the angle nearer its target of the two.
fn deviation(along: [f64; 2], target: f64) -> f64 {
    (along[1].atan2(along[0]) - target + FRAC_PI_2).rem_euclid(PI) - FRAC_PI_2
}

/// The rotation, in degrees clockwise, that makes the median of the angles of `horizontals`
/// level, or of `verticals` upright where there are more of them, each weighed by its length;
/// within [`MOST_ROTATE`]. 0 of no lines.
fn levelled(verticals: &[Line], horizontals: &[Line]) -> f64 {
    let (family, target) = if verticals.len() > horizontals.len() {
        (verticals, FRAC_PI_2)
    } else {
        (horizontals, 0.0)
    };
    median(
        family
            .iter()
            .map(|line| (deviation(line.along(), target), line.weight)),
    )
    .map_or(0.0, |turn| {
        (-turn.to_degrees()).clamp(-MOST_ROTATE, MOST_ROTATE)
    })
}

/// The median of `values` (each with its weight): the least of them at which the weights of
/// those up to it reach half of all; none of no values.
fn median(values: impl Iterator<Item = (f64, f64)>) -> Option<f64> {
    let mut values: Vec<(f64, f64)> = values
        .filter(|&(value, weight)| value.is_finite() && weight > 0.0)
        .collect();
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = values.iter().map(|&(_, weight)| weight).sum::<f64>() / 2.0;
    let mut reached = 0.0;
    values
        .iter()
        .find(|&&(_, weight)| {
            reached += weight;
            reached >= half
        })
        .map(|&(value, _)| value)
}

/// The rotation (degrees), the vertical and the horizontal of a Transform from `base`, those
/// that `free` names moved, at which the sum of the squares of the angles of `verticals` from
/// upright and of `horizontals` from level after it is least ([`squares`]): searched by
/// patterns from the rotation of [`levelled`] and no perspective, each value within its bounds
/// (the perspectives within `most`).
fn searched(
    base: &Transform,
    verticals: &[Line],
    horizontals: &[Line],
    free: [bool; 3],
    most: f64,
) -> [f64; 3] {
    let bounds = [MOST_ROTATE, most, most];
    let sum = |values: [f64; 3]| squares(&with(base, values), verticals, horizontals);
    let mut at = [levelled(verticals, horizontals), 0.0, 0.0];
    let mut best = sum(at);
    let mut steps = FIRST_STEPS;
    for _ in 0..MOST_ROUNDS {
        if steps
            .iter()
            .zip(LAST_STEPS)
            .all(|(step, last)| *step < last)
        {
            break;
        }
        let better = (0..3)
            .filter(|&axis| free[axis])
            .flat_map(|axis| [(axis, 1.0), (axis, -1.0)])
            .find_map(|(axis, sign): (usize, f64)| {
                let mut next = at;
                next[axis] = sign
                    .mul_add(steps[axis], at[axis])
                    .clamp(-bounds[axis], bounds[axis]);
                let tried = sum(next);
                (tried < best).then_some((next, tried))
            });
        if let Some((next, tried)) = better {
            at = next;
            best = tried;
        } else {
            steps = steps.map(|step| step / 2.0);
        }
    }
    at
}

/// The sum of the squares of the angles of `verticals` from upright and of `horizontals` from
/// level after `transform`, each weighed by its length; infinite where the Transform puts an end
/// of one behind the eye.
fn squares(transform: &Transform, verticals: &[Line], horizontals: &[Line]) -> f64 {
    let Some(forward) = Forward::of(transform) else {
        return f64::INFINITY;
    };
    let mut sum = 0.0;
    for (family, target) in [(verticals, FRAC_PI_2), (horizontals, 0.0)] {
        for line in family {
            let (Some(from), Some(to)) = (forward.map(line.from), forward.map(line.to)) else {
                return f64::INFINITY;
            };
            let turn = deviation([to[0] - from[0], to[1] - from[1]], target);
            sum += line.weight * turn * turn;
        }
    }
    sum
}

/// `base` with the rotation, the vertical and the horizontal of `values`.
fn with(base: &Transform, [rotate, vertical, horizontal]: [f64; 3]) -> Transform {
    Transform {
        rotate,
        vertical,
        horizontal,
        ..*base
    }
}

/// `values` (the rotation, the vertical, the horizontal) written to [`PLACES`], none of them −0.
fn kept(values: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|at| (values[at] * PLACES[at]).round() / PLACES[at] + 0.0)
}

/// A Transform forward, in the picture as it is shown, about its middle in units of half its
/// shorter side: what takes a point of the picture with its lens corrected to where it is shown
/// (the inverse of the homography of [`super::transform_inverse`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Forward([[f64; 3]; 3]);

impl Forward {
    /// The forward map of `transform`; none where its homography has no inverse.
    fn of(transform: &Transform) -> Option<Forward> {
        let Some(inverse) = transform_inverse(transform, AS_IT_IS) else {
            return Some(Forward(IDENTITY));
        };
        inverted(inverse).map(Forward)
    }

    /// Where `point` is taken; none where it is put behind the eye.
    fn map(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        let matrix = &self.0;
        let row = |at: usize| {
            matrix[at][0].mul_add(point[0], matrix[at][1].mul_add(point[1], matrix[at][2]))
        };
        let depth = row(2);
        (depth > 1e-9).then(|| [row(0) / depth, row(1) / depth])
    }
}

/// The inverse of `matrix`, its adjugate over its determinant; none where it has none.
fn inverted(matrix: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let at = |row: usize, column: usize| matrix[row % 3][column % 3];
    // The cofactor of each place, transposed: of a 3 × 3 matrix, by its places taken round.
    let adjugate: [[f64; 3]; 3] = std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            at(column + 1, row + 1) * at(column + 2, row + 2)
                - at(column + 1, row + 2) * at(column + 2, row + 1)
        })
    });
    let determinant: f64 = (0..3)
        .map(|column| matrix[0][column] * adjugate[column][0])
        .sum();
    if !determinant.is_finite() || determinant.abs() < 1e-12 {
        return None;
    }
    Some(adjugate.map(|row| row.map(|value| value / determinant)))
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they were run; the first run (2026-11-28) gave what
    //! each says, and each is kept:
    //!
    //! | test | bound | measured |
    //! |---|---|---|
    //! | a tilted horizon levelled | 1e-3° | 0, in the thousandths it is written to |
    //! | the lines of a picture levelled | 0.5° | 0.003°, of the one line found |
    //! | converging lines after Vertical and Full | 0.05° | 7e-4° and 3e-4° |
    //! | the vertical of a vanishing point 4 high | 0.6 to 0.85 | 0.7143 |

    use super::*;

    /// A line from `from` to `to`, of the shown picture, weighed by its length there.
    fn line(from: [f64; 2], to: [f64; 2]) -> Line {
        Line {
            from,
            to,
            weight: (to[0] - from[0]).hypot(to[1] - from[1]),
        }
    }

    /// The angles of `lines` after `transform` from `target` (0 level, π/2 upright), degrees.
    fn turns_after(transform: &Transform, lines: &[Line], target: f64) -> Vec<f64> {
        let forward = Forward::of(transform).expect("a Transform with an inverse");
        lines
            .iter()
            .map(|line| {
                let from = forward.map(line.from).expect("in front");
                let to = forward.map(line.to).expect("in front");
                deviation([to[0] - from[0], to[1] - from[1]], target).to_degrees()
            })
            .collect()
    }

    /// Lines from points of the shown picture `share` of the way to `vanishing`.
    fn towards(vanishing: [f64; 2], starts: &[[f64; 2]], share: f64) -> Vec<Line> {
        starts
            .iter()
            .map(|&start| {
                let end = [
                    share.mul_add(vanishing[0] - start[0], start[0]),
                    share.mul_add(vanishing[1] - start[1], start[1]),
                ];
                line(start, end)
            })
            .collect()
    }

    #[test]
    fn the_inverse_of_a_homography_undoes_it() {
        let transform = Transform {
            vertical: 0.4,
            horizontal: -0.3,
            rotate: 3.0,
            scale: 1.1,
            aspect: 0.2,
            upright: None,
        };
        let inverse = transform_inverse(&transform, AS_IT_IS).expect("not at rest");
        let forward = Forward::of(&transform).expect("an inverse");
        for point in [[0.0, 0.0], [0.7, -0.4], [-1.2, 0.9]] {
            let there = forward.map(point).expect("in front");
            let row =
                |at: usize| inverse[at][0] * there[0] + inverse[at][1] * there[1] + inverse[at][2];
            let back = [row(0) / row(2), row(1) / row(2)];
            assert!(
                (back[0] - point[0]).abs() < 1e-9 && (back[1] - point[1]).abs() < 1e-9,
                "{point:?} {back:?}"
            );
        }
        assert_eq!(
            inverted([[1.0, 2.0, 0.0], [2.0, 4.0, 0.0], [0.0, 0.0, 1.0]]),
            None
        );
    }

    #[test]
    fn level_turns_a_tilted_horizon_level() {
        // Horizons tilted 3° clockwise: Level turns the picture 3° back.
        let tilt = 3_f64.to_radians().tan();
        let lines: Vec<Line> = [-0.5, 0.0, 0.4]
            .iter()
            .map(|&y| line([-1.0, y], [1.0, 2.0f64.mul_add(tilt, y)]))
            .collect();
        let solved = solve(&lines, Upright::Level, &Transform::default());
        assert!((solved.rotate + 3.0).abs() < 1e-3, "{solved:?}");
        assert!(solved.vertical.abs() < 1e-12 && solved.horizontal.abs() < 1e-12);
        assert_eq!(solved.upright, Some(Upright::Level));
        for turn in turns_after(&solved, &lines, 0.0) {
            assert!(turn.abs() < 1e-2, "{turn}");
        }
    }

    #[test]
    fn level_takes_the_median_and_the_verticals_where_there_are_more_of_them() {
        // Two lines lean 2° clockwise from upright (their tops to the right) and one 6°: the
        // median is 2°.
        let lean = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            line([0.0, 0.5], [sin, 0.5 - cos])
        };
        let lines = [
            lean(2.0),
            lean(2.0),
            lean(6.0),
            line([-1.0, 0.0], [1.0, 0.05]),
        ];
        let solved = solve(&lines, Upright::Level, &Transform::default());
        assert!((solved.rotate + 2.0).abs() < 1e-3, "{solved:?}");
    }

    #[test]
    fn vertical_makes_converging_verticals_parallel_and_upright() {
        // Lines that meet at a point 4 above the middle and a little to the right, as the walls
        // of a building shot from below.
        let vanishing = [0.2, -4.0];
        let starts = [[-1.2, 0.9], [-0.6, 0.9], [0.0, 0.9], [0.6, 0.9], [1.2, 0.9]];
        let lines = towards(vanishing, &starts, 0.3);
        let before = turns_after(&Transform::default(), &lines, FRAC_PI_2);
        assert!(before.iter().any(|turn| turn.abs() > 5.0), "{before:?}");
        let solved = solve(&lines, Upright::Vertical, &Transform::default());
        assert_eq!(solved.upright, Some(Upright::Vertical));
        assert!(solved.horizontal.abs() < 1e-12, "{solved:?}");
        // The point goes to infinity at 1 + 0.35 · v · −4 = 0: v of about 0.71.
        assert!(
            solved.vertical > 0.6 && solved.vertical < 0.85,
            "{solved:?}"
        );
        for turn in turns_after(&solved, &lines, FRAC_PI_2) {
            assert!(turn.abs() < 0.05, "{turn} {solved:?}");
        }
    }

    #[test]
    fn full_makes_the_horizontals_level_too() {
        let verticals = towards(
            [0.0, -4.0],
            &[[-1.0, 0.8], [-0.4, 0.8], [0.4, 0.8], [1.0, 0.8]],
            0.3,
        );
        let horizontals = towards(
            [4.0, 0.0],
            &[[-1.2, -0.7], [-1.2, -0.2], [-1.2, 0.3], [-1.2, 0.8]],
            0.4,
        );
        let lines: Vec<Line> = verticals.iter().chain(&horizontals).copied().collect();
        let solved = solve(&lines, Upright::Full, &Transform::default());
        assert!(
            solved.vertical > 0.5 && solved.horizontal < -0.5,
            "{solved:?}"
        );
        for turn in turns_after(&solved, &verticals, FRAC_PI_2)
            .into_iter()
            .chain(turns_after(&solved, &horizontals, 0.0))
        {
            assert!(turn.abs() < 0.05, "{turn} {solved:?}");
        }
        // Vertical leaves the horizontals as they lean.
        let upright_only = solve(&lines, Upright::Vertical, &Transform::default());
        assert!(upright_only.horizontal.abs() < 1e-12, "{upright_only:?}");
    }

    #[test]
    fn auto_holds_each_perspective_to_half_its_range_and_sets_no_aspect() {
        // A vanishing point 2 above wants a vertical of 1.4, beyond the range.
        let lines = towards(
            [0.0, -2.0],
            &[[-1.0, 0.8], [-0.4, 0.8], [0.4, 0.8], [1.0, 0.8]],
            0.3,
        );
        let from = Transform {
            aspect: 0.3,
            scale: 1.2,
            ..Transform::default()
        };
        let auto = solve(&lines, Upright::Auto, &from);
        let full = solve(&lines, Upright::Full, &from);
        assert!(
            auto.vertical > 0.49 && auto.vertical <= AUTO_SHARE,
            "{auto:?}"
        );
        assert!(
            full.vertical > 0.99 && full.vertical <= MOST_MANUAL,
            "{full:?}"
        );
        assert!(auto.aspect.abs() < 1e-12 && (full.aspect - 0.3).abs() < 1e-12);
        assert!((auto.scale - 1.2).abs() < 1e-12 && (full.scale - 1.2).abs() < 1e-12);
        assert_eq!(auto.upright, Some(Upright::Auto));
    }

    #[test]
    fn of_no_lines_each_mode_leaves_the_transform_at_rest_but_its_scale_and_aspect() {
        let from = Transform {
            rotate: 4.0,
            vertical: 0.3,
            aspect: 0.2,
            scale: 1.25,
            ..Transform::default()
        };
        for mode in [
            Upright::Level,
            Upright::Vertical,
            Upright::Full,
            Upright::Auto,
        ] {
            let solved = solve(&[], mode, &from);
            assert!(
                solved.rotate.abs() < 1e-12
                    && solved.vertical.abs() < 1e-12
                    && solved.horizontal.abs() < 1e-12,
                "{mode:?} {solved:?}"
            );
            assert!((solved.scale - 1.25).abs() < 1e-12);
            let aspect = if mode == Upright::Auto { 0.0 } else { 0.2 };
            assert!(
                (solved.aspect - aspect).abs() < 1e-12,
                "{mode:?} {solved:?}"
            );
            assert_eq!(solved.upright, Some(mode));
        }
    }

    #[test]
    fn the_lines_are_read_in_the_picture_as_it_is_shown() {
        // A horizon of the stored picture tilted 3° clockwise, shown turned a quarter clockwise
        // (right goes down): an upright line that leans 3° clockwise, which Level turns back.
        let tilt = 3_f64.to_radians().tan();
        let segment = Segment {
            from: [20.0, 150.0],
            to: [380.0, 360.0f64.mul_add(tilt, 150.0)],
            strength: 1.0,
        };
        let quarter = [[0.0, -1.0], [1.0, 0.0]];
        let lines = shown_lines(&[segment], (400, 300), quarter);
        assert_eq!(lines.len(), 1);
        // Half of the shorter side is 150: the start is 180 left of the middle, 1.2 of it, and
        // shown turned it is 1.2 above it.
        assert!((lines[0].from[0] - 0.0).abs() < 1e-12 && (lines[0].from[1] + 1.2).abs() < 1e-12);
        let solved = solve(&lines, Upright::Level, &Transform::default());
        assert!((solved.rotate + 3.0).abs() < 1e-3, "{solved:?}");
        let stored = solve(
            &shown_lines(&[segment], (400, 300), AS_IT_IS),
            Upright::Level,
            &Transform::default(),
        );
        assert!((stored.rotate + 3.0).abs() < 1e-3, "{stored:?}");
    }

    /// A grey picture of `width` × `height` dark above the line through its middle that falls
    /// `tilt` degrees clockwise, and light below it.
    fn horizon(width: u32, height: u32, tilt: f64) -> Plane<f32> {
        let slope = tilt.to_radians().tan();
        let mut grey = Plane::new(width, height, 0.0_f32);
        for y in 0..height {
            for x in 0..width {
                let across = f64::from(x) + 0.5 - f64::from(width) / 2.0;
                let line = slope.mul_add(across, f64::from(height) / 2.0);
                *grey.at_mut(x, y) = if f64::from(y) + 0.5 < line { 0.2 } else { 0.8 };
            }
        }
        grey
    }

    #[test]
    fn the_lines_of_a_picture_are_found_and_its_horizon_levelled() {
        let grey = horizon(400, 300, 4.0);
        let segments = lines_of(&grey, None);
        assert_ne!(segments, Vec::<Segment>::new());
        let lines = shown_lines(&segments, (400, 300), AS_IT_IS);
        let solved = solve(&lines, Upright::Level, &Transform::default());
        assert!((solved.rotate + 4.0).abs() < 0.5, "{solved:?}");
    }

    #[test]
    fn a_line_along_an_edge_of_nothing_is_left_out() {
        // The horizon runs through a strip of nothing across the middle of the picture, as the
        // edge of a correction might: it is no line of the scene.
        let grey = horizon(400, 300, 4.0);
        let mut opaque = Plane::new(400, 300, 255_u8);
        for y in 0..300 {
            for x in 198..203 {
                *opaque.at_mut(x, y) = 0;
            }
        }
        let kept = lines_of(&grey, Some(&opaque));
        let level = shown_lines(&kept, (400, 300), AS_IT_IS)
            .into_iter()
            .filter(|line| deviation(line.along(), 0.0).abs() < LEAN.to_radians())
            .count();
        assert_eq!(level, 0, "{kept:?}");
        // All of the picture: kept.
        assert_eq!(
            lines_of(&grey, Some(&Plane::new(400, 300, 255_u8))),
            lines_of(&grey, None)
        );
    }

    #[test]
    fn the_values_found_are_written_to_their_places_and_never_as_minus_zero() {
        let written = kept([-0.000_000_1, 0.123_456_78, -0.5]);
        assert_eq!(written[0].to_bits(), 0.0_f64.to_bits(), "{written:?}");
        assert!((written[1] - 0.1235).abs() < 1e-12 && (written[2] + 0.5).abs() < 1e-12);
    }
}
