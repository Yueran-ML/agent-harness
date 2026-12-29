//! The protection of the background about a body that is reshaped (§13.4.4, the beauty
//! research §2.4), in the two levels that this round builds (B7):
//!
//! 1. The warp acts on the person and on a band about them only: its weight `m` is 1 in the
//!    person's mask, `w(r/μ)` at a distance `r` outside it, and 0 in other people's masks, with
//!    a ramp outside them ([`weights`]).
//! 2. Besides, the straight lines in that band keep straight: near each, the displacement loses
//!    its component along the line's normal, `D′ = D − b(x)·(D·n)·n`, `b` falling with the
//!    distance to the line ([`straighten`]), so that the points of a line slide along it.
//!
//! The distances are exact Euclidean distances over the corner samples of the masks, by the
//! lower envelope of parabolas of Felzenszwalb and Huttenlocher ("Distance transforms of sampled
//! functions", 2012), once along the columns and once along the rows.

use crate::falloff::w;
use crate::lines::Segment;
use crate::{Field, Plane, Window};

/// The first level of protection: the mask and its band.
pub const BAND: u8 = 1;

/// The second level: the band, and the straight lines in it kept straight.
pub const LINES: u8 = 2;

/// The value that stands for no sample being near, squared, in samples.
const FAR: f64 = 1e20;

/// The distance in picture pixels from each sample of `window` (row after row) to the nearest
/// sample of it where `inside` holds, 0 there; infinite where it holds nowhere in the window.
/// `inside` is asked of the samples of the plane the window is of, with cells of `cell` picture
/// pixels.
#[must_use]
pub fn distances(inside: &dyn Fn(u32, u32) -> bool, window: Window, cell: f64) -> Vec<f64> {
    let (columns, rows) = (window.columns() as usize, window.rows() as usize);
    let mut squared = vec![FAR; columns * rows];
    let mut line = Vec::with_capacity(rows.max(columns));
    for column in 0..columns {
        line.clear();
        line.extend((0..rows).map(|row| {
            let at = (window.i0 + column as u32, window.j0 + row as u32);
            if inside(at.0, at.1) {
                0.0
            } else {
                FAR
            }
        }));
        for (row, value) in envelope(&line).into_iter().enumerate() {
            squared[row * columns + column] = value;
        }
    }
    for line in squared.chunks_mut(columns.max(1)) {
        let along = envelope(line);
        line.copy_from_slice(&along);
    }
    squared
        .into_iter()
        .map(|value| {
            if value >= FAR / 2.0 {
                f64::INFINITY
            } else {
                value.sqrt() * cell
            }
        })
        .collect()
}

/// The squared distances (in samples) of the samples of a line to the nearest sample of cost
/// 0, or more generally `min over q of (p − q)² + cost(q)`: the lower envelope of the parabolas
/// rooted at each sample.
fn envelope(costs: &[f64]) -> Vec<f64> {
    let count = costs.len();
    if count == 0 {
        return Vec::new();
    }
    let mut hull: Vec<usize> = Vec::with_capacity(count);
    let mut bounds: Vec<f64> = Vec::with_capacity(count);
    hull.push(0);
    bounds.push(f64::NEG_INFINITY);
    for (place, &cost) in costs.iter().enumerate().skip(1) {
        let here = place as f64;
        while let Some(&last) = hull.last() {
            let there = last as f64;
            let crossing =
                ((cost + here * here) - (costs[last] + there * there)) / (2.0 * (here - there));
            let bound = bounds.last().copied().unwrap_or(f64::NEG_INFINITY);
            if crossing <= bound && hull.len() > 1 {
                hull.pop();
                bounds.pop();
            } else {
                hull.push(place);
                bounds.push(crossing);
                break;
            }
        }
    }
    let mut out = vec![0.0; count];
    let mut parabola = 0;
    for (place, value) in out.iter_mut().enumerate() {
        let here = place as f64;
        while parabola + 1 < hull.len() && bounds[parabola + 1] < here {
            parabola += 1;
        }
        let root = hull[parabola];
        let offset = here - root as f64;
        *value = offset * offset + costs[root];
    }
    out
}

/// The share of a warp that is let act at each sample of `window` (row after row) away from the
/// masks of other people (`others`, corner samples of cells of `cell` picture pixels, of the
/// plane the window is of): 0 in them (128 and over), rising to 1 at `ramp` picture pixels from
/// them as `1 − w(r / ramp)`; 1 everywhere without them.
#[must_use]
pub fn apart(others: &[&Plane<u8>], window: Window, cell: f64, ramp: f64) -> Vec<f64> {
    let count = window.columns() as usize * window.rows() as usize;
    if others.is_empty() {
        return vec![1.0; count];
    }
    let inside = |column: u32, row: u32| others.iter().any(|mask| covers(mask, column, row));
    distances(&inside, window, cell)
        .into_iter()
        .map(|distance| 1.0 - w(distance / ramp.max(f64::MIN_POSITIVE)))
        .collect()
}

/// Whether `mask` is 128 or more at sample (column, row); not beyond it.
fn covers(mask: &Plane<u8>, column: u32, row: u32) -> bool {
    column < mask.width && row < mask.height && mask.at(column, row) >= 128
}

/// The weights of the first level over a window, row after row: `m` of each sample, and its
/// distance outside the person's mask (0 in it).
#[derive(Clone, Debug, PartialEq)]
pub struct Weights {
    /// The samples weighed.
    pub window: Window,
    /// `m`, 0 to 1.
    pub values: Vec<f64>,
    /// The distance outside the person's mask, picture pixels.
    pub outside: Vec<f64>,
}

impl Weights {
    /// `m` at sample (column, row) of the plane; 0 beyond the window.
    #[must_use]
    pub fn at(&self, column: u32, row: u32) -> f64 {
        if self.window.holds(column, row) {
            self.values[self.window.index(column, row)]
        } else {
            0.0
        }
    }

    /// Whether sample (column, row) is in the band about the person: outside their mask, with a
    /// weight above 0.
    #[must_use]
    pub fn in_band(&self, column: u32, row: u32) -> bool {
        self.window.holds(column, row) && {
            let index = self.window.index(column, row);
            self.outside[index] > 0.0 && self.values[index] > 0.0
        }
    }
}

/// The first level: the weight `m` of the body's warp at each sample of `window`, 1 where `own`
/// (the person's mask, at the samples of the plane the window is of) holds, `w(r / reach)` at a
/// distance `r` outside it (`reach` = μ, picture pixels), and times [`apart`] of the masks of
/// other people with a ramp of half the reach.
#[must_use]
pub fn weights(
    own: &dyn Fn(u32, u32) -> bool,
    others: &[&Plane<u8>],
    window: Window,
    cell: f64,
    reach: f64,
) -> Weights {
    let outside = distances(own, window, cell);
    let apart = apart(others, window, cell, 0.5 * reach);
    let values = outside
        .iter()
        .zip(&apart)
        .map(|(&distance, &apart)| {
            let near = if distance <= 0.0 {
                1.0
            } else {
                w(distance / reach.max(f64::MIN_POSITIVE))
            };
            near * apart
        })
        .collect();
    Weights {
        window,
        values,
        outside,
    }
}

/// Whether `line` (picture pixels) passes through the band of `weights` (cells of `cell`): one
/// of its points a cell apart lies there.
#[must_use]
pub fn crosses(line: &Segment, weights: &Weights, cell: f64) -> bool {
    let steps = (line.length() / cell).ceil().max(1.0) as u32;
    let mut band = 0;
    let mut clear = 0;
    for step in 0..=steps {
        let point = line.point(f64::from(step) / f64::from(steps));
        let (column, row) = ((point[0] / cell).round(), (point[1] / cell).round());
        if column < 0.0 || row < 0.0 {
            continue;
        }
        let (x, y) = (column as u32, row as u32);
        if weights.in_band(x, y) {
            band += 1;
            if weights.outside[weights.window.index(x, y)] > 2.0 * cell {
                clear += 1;
            }
        }
    }
    band > 0 && clear * 4 >= band
}

/// The second level: the displacements of `part` (the samples of `window` of a plane of cells of
/// `cell` picture pixels) lose, near each of `lines`, their component along its normal:
/// `D′ = D − b·(D·n)·n` with `b = w(d / reach)` at the distance `d` from the line, one line after
/// the other, each over the samples within `reach` of it alone.
pub fn straighten(part: &mut Field, window: Window, cell: f64, lines: &[Segment], reach: f64) {
    if lines.is_empty() || reach.is_nan() || reach <= 0.0 {
        return;
    }
    let size = (part.data.width, part.data.height);
    let origin = [f64::from(window.i0) * cell, f64::from(window.j0) * cell];
    for line in lines {
        let normal = line.normal();
        // The samples of the part within the line's bounds grown by the reach.
        let around = [
            line.from[0].min(line.to[0]) - reach - origin[0],
            line.from[1].min(line.to[1]) - reach - origin[1],
            line.from[0].max(line.to[0]) + reach - origin[0],
            line.from[1].max(line.to[1]) + reach - origin[1],
        ];
        let Some(near) = Window::within(around, cell, size) else {
            continue;
        };
        for row in near.j0..=near.j1 {
            for column in near.i0..=near.i1 {
                let value = part.sample(column, row);
                if value == [0.0, 0.0] {
                    continue;
                }
                let point = [
                    origin[0] + f64::from(column) * cell,
                    origin[1] + f64::from(row) * cell,
                ];
                let held = w(line.distance(point) / reach);
                if held <= 0.0 {
                    continue;
                }
                let across = value[0] * normal[0] + value[1] * normal[1];
                *part.data.at_mut(column, row) = [
                    (value[0] - held * across * normal[0]) as f32,
                    (value[1] - held * across * normal[1]) as f32,
                ];
            }
        }
    }
}
