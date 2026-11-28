//! Masks as `Plane<u8>` (photo spec §8): shapes drawn with 4 × 4 samples a pixel, a flood of what
//! is like a point, feathering, growing and shrinking by an exact distance, inversion,
//! combination, bounds and resampling.
//!
//! A mask's sample `(x, y)` is the pixel whose centre is at `(x + ½, y + ½)`; 255 is wholly in
//! it, 0 wholly out, and a pixel of at least [`HALF`] counts as in where a rule asks whether it
//! is. Rectangles are `[x, y, width, height]` in pixels.

use serde::{Deserialize, Serialize};

use crate::{byte_of, float_of, index_below, Plane};

/// How many samples a pixel is drawn with, each way.
const SUB: u32 = 4;

/// The least value of a pixel that counts as in a mask.
pub const HALF: u8 = 128;

/// The most that a mask is grown or shrunk by, in pixels.
pub const MOST_GROW: f64 = 4000.0;

/// The largest σ (pixels) that a feather blurs by its exact kernel; past it, by three boxes of
/// the same variance.
const EXACT: f64 = 3.0;

/// How a new mask is laid on the old one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// The new one alone.
    Replace,
    /// The larger of the two.
    Add,
    /// The old one less the new one: `old · (1 − new)`.
    Subtract,
    /// The smaller of the two.
    Intersect,
}

/// `value` as a small count.
fn small(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// A float made a single float, rounded.
#[allow(
    clippy::cast_possible_truncation,
    reason = "values of masks and their distances, well within the range of a single float"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

/// The two in order.
fn ordered(first: f64, second: f64) -> (f64, f64) {
    if first <= second {
        (first, second)
    } else {
        (second, first)
    }
}

/// The rows of pixels of a mask of `height` that a shape from `top` to `bottom` can reach.
fn rows_of(top: f64, bottom: f64, height: u32) -> (u32, u32) {
    (index_below(top, height), index_below(bottom.ceil(), height))
}

/// The value of a pixel of which `count` of its 16 samples are in.
fn coverage(count: i32) -> u8 {
    byte_of(f64::from(count.clamp(0, 16)) * 255.0 / 16.0)
}

/// The samples of a row of `width` pixels (`SUB` a pixel, the one `k` at `(k + ½) / SUB`) that
/// lie in `[from, to)` counted: wholly covered pixels into `whole` (a difference of each from the
/// one before), the others into `part`.
fn add_span(from: f64, to: f64, width: u32, whole: &mut [i32], part: &mut [i32]) {
    if from.is_nan() || to.is_nan() || from >= to {
        return;
    }
    let most = width.saturating_mul(SUB);
    let sub = f64::from(SUB);
    let first = index_below((sub * from - 0.5).ceil(), most);
    let end = index_below((sub * to - 0.5).ceil(), most);
    if first >= end {
        return;
    }
    let (first_pixel, end_pixel) = ((first / SUB) as usize, (end / SUB) as usize);
    if first_pixel == end_pixel {
        part[first_pixel] += small(end - first);
        return;
    }
    part[first_pixel] += small(SUB - first % SUB);
    whole[first_pixel + 1] += small(SUB);
    whole[end_pixel] -= small(SUB);
    if !end.is_multiple_of(SUB) {
        part[end_pixel] += small(end % SUB);
    }
}

/// What tells, for the row of samples at a `y`, the spans `[from, to)` of x that lie in a shape
/// (see [`cover`]).
type SpansOf<'a> = &'a mut dyn FnMut(f64, &mut Vec<(f64, f64)>);

/// A mask of `width × height` covered as `spans_of` tells: for each row of samples (`SUB` a
/// pixel, at `y + (k + ½) / SUB`) the spans `[from, to)` of x that lie in the shape; a sample at
/// `x + (k + ½) / SUB` is in where it lies in one. Only the rows of pixels `rows` are looked at,
/// in their order.
fn cover(width: u32, height: u32, rows: (u32, u32), spans_of: SpansOf<'_>) -> Plane<u8> {
    let mut mask = Plane::new(width, height, 0_u8);
    let wide = width as usize;
    let mut whole = vec![0_i32; wide + 1];
    let mut part = vec![0_i32; wide];
    let mut spans = Vec::new();
    for y in rows.0..rows.1.min(height) {
        whole.fill(0);
        part.fill(0);
        for sub in 0..SUB {
            let at = f64::from(y) + (f64::from(sub) + 0.5) / f64::from(SUB);
            spans.clear();
            spans_of(at, &mut spans);
            for &(from, to) in &spans {
                add_span(from, to, width, &mut whole, &mut part);
            }
        }
        let row = &mut mask.data[y as usize * wide..(y as usize + 1) * wide];
        let mut run = 0_i32;
        for ((value, whole), part) in row.iter_mut().zip(&whole).zip(&part) {
            run += whole;
            *value = coverage(run + part);
        }
    }
    mask
}

/// A mask of `width × height` of the rectangle `rect` (`[x, y, width, height]`, pixels), its
/// edges anti-aliased by 4 × 4 samples a pixel.
#[must_use]
pub fn rect(width: u32, height: u32, rect: [f64; 4]) -> Plane<u8> {
    let [x, y, across, down] = rect;
    let (left, right) = ordered(x, x + across);
    let (top, bottom) = ordered(y, y + down);
    cover(
        width,
        height,
        rows_of(top, bottom, height),
        &mut |at: f64, spans: &mut Vec<(f64, f64)>| {
            if (top..bottom).contains(&at) {
                spans.push((left, right));
            }
        },
    )
}

/// A mask of `width × height` of the ellipse inscribed in `rect` (`[x, y, width, height]`,
/// pixels), its edges anti-aliased by 4 × 4 samples a pixel.
#[must_use]
pub fn ellipse(width: u32, height: u32, rect: [f64; 4]) -> Plane<u8> {
    let [x, y, across, down] = rect;
    let (left, right) = ordered(x, x + across);
    let (top, bottom) = ordered(y, y + down);
    let (centre_x, centre_y) = (f64::midpoint(left, right), f64::midpoint(top, bottom));
    let (radius_x, radius_y) = ((right - left) / 2.0, (bottom - top) / 2.0);
    if radius_x.is_nan() || radius_y.is_nan() || radius_x <= 0.0 || radius_y <= 0.0 {
        return Plane::new(width, height, 0);
    }
    cover(
        width,
        height,
        rows_of(top, bottom, height),
        &mut |at: f64, spans: &mut Vec<(f64, f64)>| {
            let along = (at - centre_y) / radius_y;
            if along.abs() < 1.0 {
                let half = radius_x * (1.0 - along * along).sqrt();
                spans.push((centre_x - half, centre_x + half));
            }
        },
    )
}

/// An edge of a polygon that is not level: from its top to its bottom (exclusive), its x at
/// its top and how much x changes a pixel down.
#[derive(Clone, Copy)]
struct Edge {
    top: f64,
    bottom: f64,
    x_top: f64,
    slope: f64,
}

impl Edge {
    /// The edge from `from` to `to`; none of a level one or of one not finite.
    fn of(from: [f64; 2], to: [f64; 2]) -> Option<Edge> {
        if !from.iter().chain(&to).all(|value| value.is_finite()) {
            return None;
        }
        let (upper, lower) = if from[1] <= to[1] {
            (from, to)
        } else {
            (to, from)
        };
        if lower[1] <= upper[1] {
            return None;
        }
        Some(Edge {
            top: upper[1],
            bottom: lower[1],
            x_top: upper[0],
            slope: (lower[0] - upper[0]) / (lower[1] - upper[1]),
        })
    }

    /// Its x at `y`.
    fn x_at(&self, y: f64) -> f64 {
        self.x_top + (y - self.top) * self.slope
    }
}

/// A mask of `width × height` of the polygon `points` (pixels, closed from the last point back
/// to the first), by the even-odd rule, its edges anti-aliased by 4 × 4 samples a pixel.
#[must_use]
pub fn polygon(width: u32, height: u32, points: &[[f64; 2]]) -> Plane<u8> {
    let mut edges: Vec<Edge> = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .filter_map(|(from, to)| Edge::of(*from, *to))
        .collect();
    if points.len() < 3 || edges.is_empty() {
        return Plane::new(width, height, 0);
    }
    edges.sort_by(|first, second| first.top.total_cmp(&second.top));
    let top = edges[0].top;
    let bottom = edges
        .iter()
        .map(|edge| edge.bottom)
        .fold(f64::NEG_INFINITY, f64::max);
    let mut next = 0;
    let mut active: Vec<usize> = vec![];
    let mut crossings: Vec<f64> = vec![];
    cover(
        width,
        height,
        rows_of(top, bottom, height),
        &mut |at: f64, spans: &mut Vec<(f64, f64)>| {
            while next < edges.len() && edges[next].top <= at {
                active.push(next);
                next += 1;
            }
            active.retain(|&edge| edges[edge].bottom > at);
            crossings.clear();
            crossings.extend(active.iter().map(|&edge| edges[edge].x_at(at)));
            crossings.sort_by(f64::total_cmp);
            for pair in crossings.as_chunks::<2>().0 {
                spans.push((pair[0], pair[1]));
            }
        },
    )
}

/// What a flood has asked of the pixels, each once.
struct Asked<'a> {
    width: u32,
    similar: &'a dyn Fn(u32, u32) -> u8,
    values: Vec<u8>,
    known: Vec<bool>,
    filled: Vec<bool>,
}

impl Asked<'_> {
    fn at(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }

    /// How like the point the pixel `(x, y)` is.
    fn value(&mut self, x: u32, y: u32) -> u8 {
        let at = self.at(x, y);
        if !self.known[at] {
            self.values[at] = (self.similar)(x, y);
            self.known[at] = true;
        }
        self.values[at]
    }

    /// Whether the pixel `(x, y)` is like the point (at least half), and not filled yet.
    fn open(&mut self, x: u32, y: u32) -> bool {
        !self.filled[self.at(x, y)] && self.value(x, y) >= HALF
    }
}

/// A mask of `width × height` of what is like the pixel `at`: `similar(x, y)` says how like it
/// each pixel is (255 wholly, 0 not at all; a value between is a soft edge). Contiguous: the
/// pixels that are at least half like it ([`HALF`]) and are joined to it through such pixels,
/// side by side (4-connected), each of its own value, with the pixels beside them of theirs (so
/// that a soft edge is kept); else every pixel of its own value.
#[must_use]
pub fn flood(
    width: u32,
    height: u32,
    at: (u32, u32),
    similar: &dyn Fn(u32, u32) -> u8,
    contiguous: bool,
) -> Plane<u8> {
    let mut mask = Plane::new(width, height, 0_u8);
    if !contiguous {
        for y in 0..height {
            for x in 0..width {
                mask.data[y as usize * width as usize + x as usize] = similar(x, y);
            }
        }
        return mask;
    }
    if at.0 >= width || at.1 >= height {
        return mask;
    }
    let pixels = width as usize * height as usize;
    let mut asked = Asked {
        width,
        similar,
        values: vec![0; pixels],
        known: vec![false; pixels],
        filled: vec![false; pixels],
    };
    let mut seeds = vec![at];
    while let Some((x, y)) = seeds.pop() {
        if !asked.open(x, y) {
            continue;
        }
        let mut left = x;
        while left > 0 && asked.open(left - 1, y) {
            left -= 1;
        }
        let mut right = x;
        while right + 1 < width && asked.open(right + 1, y) {
            right += 1;
        }
        for column in left..=right {
            let here = asked.at(column, y);
            asked.filled[here] = true;
        }
        let beside = [y.checked_sub(1), (y + 1 < height).then_some(y + 1)];
        for row in beside.into_iter().flatten() {
            let mut column = left;
            while column <= right {
                if asked.open(column, row) {
                    seeds.push((column, row));
                    while column <= right && asked.open(column, row) {
                        column += 1;
                    }
                } else {
                    column += 1;
                }
            }
        }
    }
    for y in 0..height {
        for x in 0..width {
            let here = asked.at(x, y);
            let shown =
                asked.filled[here] || (asked.known[here] && filled_beside(&asked, x, y, height));
            if shown {
                mask.data[here] = asked.values[here];
            }
        }
    }
    mask
}

/// Whether a pixel beside `(x, y)` (side by side) was filled.
fn filled_beside(asked: &Asked<'_>, x: u32, y: u32, height: u32) -> bool {
    let beside = [
        x.checked_sub(1).map(|left| (left, y)),
        (x + 1 < asked.width).then_some((x + 1, y)),
        y.checked_sub(1).map(|up| (x, up)),
        (y + 1 < height).then_some((x, y + 1)),
    ];
    beside
        .into_iter()
        .flatten()
        .any(|(column, row)| asked.filled[asked.at(column, row)])
}

/// The weights of a Gaussian of `sigma` from its centre out to 3σ, adding up to 1 over both
/// sides.
fn kernel(sigma: f64) -> Vec<f64> {
    let reach = index_below((3.0 * sigma).ceil(), 1 << 16) as usize;
    let weights: Vec<f64> = (0..=reach)
        .map(|at| {
            let at = float_of(at);
            (-(at * at) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let total = weights[0] + 2.0 * weights[1..].iter().sum::<f64>();
    weights.iter().map(|weight| weight / total).collect()
}

/// The sizes (odd) of three boxes whose blur, one after the other, has the variance of a
/// Gaussian of `sigma`.
fn boxes(sigma: f64) -> [usize; 3] {
    let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let mut lower = index_below(ideal, 1 << 20).max(1);
    if lower.is_multiple_of(2) {
        lower -= 1;
    }
    let low = f64::from(lower);
    let fewer = (12.0 * sigma * sigma - 3.0 * low * low - 12.0 * low - 9.0) / (-4.0 * low - 4.0);
    let fewer = fewer.round();
    let (lower, upper) = (lower as usize, lower as usize + 2);
    [0.0, 1.0, 2.0].map(|at: f64| if at < fewer { lower } else { upper })
}

/// `line` blurred by a Gaussian of `sigma` into `out`, its ends repeated outward.
fn blur_line(line: &[f32], out: &mut Vec<f32>, sigma: f64, weights: &[f64], spare: &mut Vec<f32>) {
    out.clear();
    let Some(last) = line.len().checked_sub(1) else {
        return;
    };
    if sigma <= EXACT {
        let reach = weights.len() - 1;
        for at in 0..line.len() {
            let mut sum = weights[0] * f64::from(line[at]);
            for (gap, weight) in (1..=reach).zip(&weights[1..]) {
                let before = line[at.saturating_sub(gap)];
                let after = line[(at + gap).min(last)];
                sum += weight * (f64::from(before) + f64::from(after));
            }
            out.push(narrow(sum));
        }
        return;
    }
    spare.clear();
    spare.extend_from_slice(line);
    for size in boxes(sigma) {
        box_line(spare, out, size / 2);
        std::mem::swap(spare, out);
    }
    std::mem::swap(spare, out);
}

/// `line` blurred by a box of `2 · reach + 1` into `out`, its ends repeated outward.
fn box_line(line: &[f32], out: &mut Vec<f32>, reach: usize) {
    out.clear();
    let Some(last) = line.len().checked_sub(1) else {
        return;
    };
    let size = float_of(2 * reach + 1);
    let mut sum = f64::from(line[0]) * float_of(reach);
    for at in 0..=reach {
        sum += f64::from(line[at.min(last)]);
    }
    for at in 0..line.len() {
        out.push(narrow(sum / size));
        sum += f64::from(line[(at + reach + 1).min(last)]);
        sum -= f64::from(line[at.saturating_sub(reach)]);
    }
}

/// `mask` feathered: blurred by a Gaussian of σ = `radius / 2` pixels, its edges repeated
/// outward (exactly to σ = 3, by three boxes of its variance past that). A radius of 0 or less
/// leaves it as it is.
#[must_use]
pub fn feather(mask: &Plane<u8>, radius: f64) -> Plane<u8> {
    let sigma = radius / 2.0;
    if sigma.is_nan() || sigma <= 0.0 || mask.data.is_empty() {
        return mask.clone();
    }
    let (width, height) = (mask.width as usize, mask.height as usize);
    let weights = if sigma <= EXACT {
        kernel(sigma)
    } else {
        vec![]
    };
    let mut values: Vec<f32> = mask.data.iter().map(|value| f32::from(*value)).collect();
    let (mut line, mut out, mut spare) = (Vec::new(), Vec::new(), Vec::new());
    for row in values.chunks_mut(width) {
        line.clear();
        line.extend_from_slice(row);
        blur_line(&line, &mut out, sigma, &weights, &mut spare);
        row.copy_from_slice(&out);
    }
    for column in 0..width {
        line.clear();
        line.extend((0..height).map(|y| values[y * width + column]));
        blur_line(&line, &mut out, sigma, &weights, &mut spare);
        for (y, value) in out.iter().enumerate() {
            values[y * width + column] = *value;
        }
    }
    Plane {
        width: mask.width,
        height: mask.height,
        data: values
            .iter()
            .map(|value| byte_of(f64::from(*value)))
            .collect(),
    }
}

/// The lines of the distance transform of Felzenszwalb and Huttenlocher: the squared distance
/// of each place of a line to the nearest of its samples, each sample counting from its value.
#[derive(Default)]
struct Lines {
    values: Vec<f64>,
    distances: Vec<f64>,
    /// The places of the parabolas of the lower envelope, and where each begins.
    parabolas: Vec<usize>,
    starts: Vec<f64>,
}

impl Lines {
    /// Where the parabola of `later` comes below that of `earlier` (`earlier < later`).
    fn meet(&self, earlier: usize, later: usize) -> f64 {
        let (low, high) = (float_of(earlier), float_of(later));
        ((self.values[later] + high * high) - (self.values[earlier] + low * low))
            / (2.0 * (high - low))
    }

    /// `distances` made from `values`: each the least of `(q − p)² + values[p]` over `p`.
    fn transform(&mut self) {
        let count = self.values.len();
        self.distances.clear();
        self.distances.resize(count, 0.0);
        if count == 0 {
            return;
        }
        self.parabolas.clear();
        self.parabolas.resize(count, 0);
        self.starts.clear();
        self.starts.resize(count + 1, 0.0);
        let mut top = 0;
        self.starts[0] = f64::NEG_INFINITY;
        self.starts[1] = f64::INFINITY;
        for place in 1..count {
            let mut start = self.meet(self.parabolas[top], place);
            while start <= self.starts[top] {
                top -= 1;
                start = self.meet(self.parabolas[top], place);
            }
            top += 1;
            self.parabolas[top] = place;
            self.starts[top] = start;
            self.starts[top + 1] = f64::INFINITY;
        }
        let mut on = 0;
        for place in 0..count {
            while self.starts[on + 1] < float_of(place) {
                on += 1;
            }
            let nearest = self.parabolas[on];
            let gap = float_of(place) - float_of(nearest);
            self.distances[place] = gap * gap + self.values[nearest];
        }
    }
}

/// The squared distance (pixels) of each pixel of a plane of `width × height` to the nearest
/// pixel of `features`, held to `cap`, which beyond it is exact.
fn squared_distances(features: &[bool], width: usize, height: usize, cap: f64) -> Vec<f32> {
    let mut field: Vec<f32> = features
        .iter()
        .map(|feature| if *feature { 0.0 } else { narrow(cap) })
        .collect();
    let mut lines = Lines::default();
    for column in 0..width {
        lines.values.clear();
        lines
            .values
            .extend((0..height).map(|y| f64::from(field[y * width + column])));
        lines.transform();
        for (y, distance) in lines.distances.iter().enumerate() {
            field[y * width + column] = narrow(distance.min(cap));
        }
    }
    for row in field.chunks_mut(width) {
        lines.values.clear();
        lines
            .values
            .extend(row.iter().map(|value| f64::from(*value)));
        lines.transform();
        for (value, distance) in row.iter_mut().zip(&lines.distances) {
            *value = narrow(distance.min(cap));
        }
    }
    field
}

/// `mask` grown by `by` pixels (shrunk where `by < 0`, held to ±[`MOST_GROW`]): what is at least
/// [`HALF`] taken as the mask, the exact Euclidean distance of each pixel to it (growing) or to
/// what is outside it (shrinking), and an edge one pixel wide anti-aliased. Beyond the plane's
/// edges is neither in nor out: a mask that fills the plane shrinks to itself.
#[must_use]
pub fn grow(mask: &Plane<u8>, by: f64) -> Plane<u8> {
    if mask.data.is_empty() {
        return mask.clone();
    }
    let by = if by.is_nan() {
        0.0
    } else {
        by.clamp(-MOST_GROW, MOST_GROW)
    };
    let growing = by >= 0.0;
    let features: Vec<bool> = mask
        .data
        .iter()
        .map(|value| (*value >= HALF) == growing)
        .collect();
    let cap = (by.abs() + 2.0).powi(2);
    let distances = squared_distances(&features, mask.width as usize, mask.height as usize, cap);
    let data = mask
        .data
        .iter()
        .zip(&distances)
        .map(|(value, squared)| {
            let distance = f64::from(*squared).sqrt();
            let inside = *value >= HALF;
            let level = match (growing, inside) {
                (true, true) => 1.0,
                (true, false) => 1.0 + by - distance,
                (false, true) => by + distance,
                (false, false) => 0.0,
            };
            byte_of(255.0 * level.clamp(0.0, 1.0))
        })
        .collect();
    Plane {
        width: mask.width,
        height: mask.height,
        data,
    }
}

/// `mask` turned inside out: `255 − value`.
#[must_use]
pub fn invert(mask: &Plane<u8>) -> Plane<u8> {
    Plane {
        width: mask.width,
        height: mask.height,
        data: mask.data.iter().map(|value| 255 - value).collect(),
    }
}

/// `value · by / 255`, rounded.
fn scaled(value: u8, by: u8) -> u8 {
    byte_of(f64::from(value) * f64::from(by) / 255.0)
}

/// `new` laid on `old` by `how`: replacing it, the larger (add), `old · (1 − new)` (subtract),
/// the smaller (intersect).
///
/// # Panics
/// The two are not of one size.
#[must_use]
pub fn combine(old: &Plane<u8>, new: &Plane<u8>, how: Combine) -> Plane<u8> {
    assert_eq!(
        (old.width, old.height),
        (new.width, new.height),
        "masks of two sizes are not combined"
    );
    let data = old
        .data
        .iter()
        .zip(&new.data)
        .map(|(was, now)| match how {
            Combine::Replace => *now,
            Combine::Add => (*was).max(*now),
            Combine::Subtract => scaled(*was, 255 - now),
            Combine::Intersect => (*was).min(*now),
        })
        .collect();
    Plane {
        width: new.width,
        height: new.height,
        data,
    }
}

/// The smallest rectangle (`[x, y, width, height]`, pixels) that holds every pixel of `mask`
/// that is not 0; none where there is none.
#[must_use]
pub fn bounds(mask: &Plane<u8>) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    let wide = (mask.width as usize).max(1);
    for (y, row) in (0_u32..).zip(mask.data.chunks(wide)) {
        for (x, value) in (0_u32..).zip(row) {
            if *value == 0 {
                continue;
            }
            found = Some(match found {
                None => [x, y, x, y],
                Some([left, top, right, bottom]) => {
                    [left.min(x), top.min(y), right.max(x), bottom.max(y)]
                }
            });
        }
    }
    found.map(|[left, top, right, bottom]| [left, top, right - left + 1, bottom - top + 1])
}

/// `mask` made `width × height`, each pixel read bilinearly at the place of its centre.
#[must_use]
pub fn resample(mask: &Plane<u8>, width: u32, height: u32) -> Plane<u8> {
    if mask.width == width && mask.height == height {
        return mask.clone();
    }
    let mut out = Plane::new(width, height, 0_u8);
    if mask.data.is_empty() || out.data.is_empty() {
        return out;
    }
    let (last_x, last_y) = (mask.width - 1, mask.height - 1);
    let scale_x = f64::from(mask.width) / f64::from(width);
    let scale_y = f64::from(mask.height) / f64::from(height);
    let sample =
        |x: u32, y: u32| f64::from(mask.data[y as usize * mask.width as usize + x as usize]);
    for y in 0..height {
        let along_y = ((f64::from(y) + 0.5) * scale_y - 0.5).clamp(0.0, f64::from(last_y));
        let top = index_below(along_y, last_y);
        let bottom = (top + 1).min(last_y);
        let down = along_y - f64::from(top);
        for x in 0..width {
            let along_x = ((f64::from(x) + 0.5) * scale_x - 0.5).clamp(0.0, f64::from(last_x));
            let left = index_below(along_x, last_x);
            let right = (left + 1).min(last_x);
            let across = along_x - f64::from(left);
            let upper = (1.0 - across) * sample(left, top) + across * sample(right, top);
            let lower = (1.0 - across) * sample(left, bottom) + across * sample(right, bottom);
            out.data[y as usize * width as usize + x as usize] =
                byte_of((1.0 - down) * upper + down * lower);
        }
    }
    out
}
