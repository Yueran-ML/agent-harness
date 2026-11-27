//! The straight lines of a grey picture (§13.4.1, §13.4.4, §14.4.2): the frames of glasses about
//! an eye, the lines about a body that its warp should not bend, and the verticals and
//! horizontals that Upright makes straight.
//!
//! 1. The gradient of each pixel by Sobel's kernels, as the step of grey it crosses (a step of
//!    `h` between two pixels is `h` at both).
//! 2. Edge pixels: those of a step of at least [`EDGE`] that are the largest along their
//!    gradient (non-maximum suppression over the four directions).
//! 3. A Hough transform of 0.5° and 1 pixel: each edge pixel votes for the lines through it whose
//!    normal is within 4° of its gradient.
//! 4. Each peak, the highest first, is followed across the picture: the edge pixels within a
//!    pixel of it whose gradient is within 5° of its normal, runs of them with gaps of at most 3
//!    pixels, each run fitted by least squares and kept where it is at least `least` long. An
//!    edge pixel that a kept segment took is not taken again.
//!
//! Points are in the grey picture's own pixels, the centre of pixel (i, j) at (i + 0.5, j + 0.5).

use std::f64::consts::{FRAC_PI_4, PI};

use crate::Plane;

/// A straight segment found in a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// One end, in the picture's pixels.
    pub from: [f64; 2],
    /// The other end.
    pub to: [f64; 2],
    /// How strongly it shows: the sum over its edge pixels of the step of grey that each
    /// crosses, about its length times its contrast.
    pub strength: f64,
}

impl Segment {
    /// Its length.
    #[must_use]
    pub fn length(&self) -> f64 {
        (self.to[0] - self.from[0]).hypot(self.to[1] - self.from[1])
    }

    /// The angle of its line from the x axis towards the y axis (down), radians, 0 to π.
    #[must_use]
    pub fn angle(&self) -> f64 {
        (self.to[1] - self.from[1])
            .atan2(self.to[0] - self.from[0])
            .rem_euclid(PI)
    }

    /// The unit normal of its line (none for a segment of no length).
    #[must_use]
    pub fn normal(&self) -> [f64; 2] {
        let (dx, dy) = (self.to[0] - self.from[0], self.to[1] - self.from[1]);
        let length = dx.hypot(dy);
        if length > 0.0 {
            [-dy / length, dx / length]
        } else {
            [0.0, 0.0]
        }
    }

    /// The point a share `t` of the way from `from` to `to`.
    #[must_use]
    pub fn point(&self, t: f64) -> [f64; 2] {
        [
            self.from[0] + t * (self.to[0] - self.from[0]),
            self.from[1] + t * (self.to[1] - self.from[1]),
        ]
    }

    /// How far `point` is from its nearest point.
    #[must_use]
    pub fn distance(&self, point: [f64; 2]) -> f64 {
        let (dx, dy) = (self.to[0] - self.from[0], self.to[1] - self.from[1]);
        let squared = dx * dx + dy * dy;
        let t = if squared > 0.0 {
            (((point[0] - self.from[0]) * dx + (point[1] - self.from[1]) * dy) / squared)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let nearest = self.point(t);
        (point[0] - nearest[0]).hypot(point[1] - nearest[1])
    }

    /// It in other coordinates: each end mapped by `map`.
    #[must_use]
    pub fn mapped(&self, map: impl Fn([f64; 2]) -> [f64; 2]) -> Segment {
        Segment {
            from: map(self.from),
            to: map(self.to),
            strength: self.strength,
        }
    }
}

/// The least step of grey (of 0 to 1) across an edge that an edge pixel has.
pub const EDGE: f64 = 0.04;

/// The bins of angle of the Hough transform: of 0.5° over half a turn.
const ANGLES: usize = 360;

/// The angle of a bin, radians.
const STEP: f64 = PI / 360.0;

/// The bins of angle either side of its gradient's that an edge pixel votes in: 4°.
const SPREAD: i64 = 8;

/// How far the gradient of an edge pixel may turn from a line's normal for it to lie on the
/// line: 5°.
const TURN: f64 = PI / 36.0;

/// How far an edge pixel's centre may be from a line for it to lie on the line, pixels.
const NEAR: f64 = 1.0;

/// The longest gap along a line that a segment bridges, pixels.
const GAP: f64 = 3.0;

/// The most peaks of the transform that are followed.
const PEAKS: usize = 2000;

/// The straight lines of `grey` (its values a grey of 0 for black to 1 for white) at least
/// `least` of its pixels long, the longest first.
#[must_use]
pub fn detect(grey: &Plane<f32>, least: f64) -> Vec<Segment> {
    let least = if least.is_nan() { 0.0 } else { least.max(0.0) };
    let edges = edges(grey);
    if edges.list.is_empty() {
        return Vec::new();
    }
    let hough = Hough::of(&edges);
    let fewest = (0.5 * least).floor().clamp(5.0, f64::from(u32::MAX)) as u32;
    let mut follower = Follower::new(&edges, least);
    for (_, angle, distance) in hough.peaks(fewest) {
        let (theta, rho) = hough.line(angle, distance);
        follower.follow(theta, rho);
    }
    let mut segments = follower.segments;
    segments.sort_by(|a, b| b.length().total_cmp(&a.length()));
    segments
}

/// An edge pixel.
#[derive(Clone, Copy, Debug)]
struct Edge {
    x: u32,
    y: u32,
    /// The step of grey it crosses.
    contrast: f64,
    /// The angle of its gradient, radians, 0 to π (the normal of the edge's line).
    angle: f64,
}

/// The edge pixels of a picture, and where each pixel's is.
struct Edges {
    width: u32,
    height: u32,
    /// Of each pixel, row after row: 1 more than the place of its edge in `list`, 0 for none.
    at: Vec<u32>,
    list: Vec<Edge>,
}

impl Edges {
    /// The place in `list` of the edge at (x, y), if there is one.
    fn of(&self, x: i64, y: i64) -> Option<usize> {
        let inside =
            (0..i64::from(self.width)).contains(&x) && (0..i64::from(self.height)).contains(&y);
        if !inside {
            return None;
        }
        let place = self.at[y as usize * self.width as usize + x as usize];
        place.checked_sub(1).map(|place| place as usize)
    }
}

/// The gradients of `grey` by Sobel's kernels, over 4: the step of grey that each pixel crosses
/// along x and along y, its edge pixels repeated beyond it; row after row.
fn gradients(grey: &Plane<f32>) -> Vec<[f64; 2]> {
    let (width, height) = (i64::from(grey.width), i64::from(grey.height));
    let value = |x: i64, y: i64| {
        f64::from(grey.at(x.clamp(0, width - 1) as u32, y.clamp(0, height - 1) as u32))
    };
    let mut out = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let gx = (value(x + 1, y - 1) + 2.0 * value(x + 1, y) + value(x + 1, y + 1))
                - (value(x - 1, y - 1) + 2.0 * value(x - 1, y) + value(x - 1, y + 1));
            let gy = (value(x - 1, y + 1) + 2.0 * value(x, y + 1) + value(x + 1, y + 1))
                - (value(x - 1, y - 1) + 2.0 * value(x, y - 1) + value(x + 1, y - 1));
            out.push([gx / 4.0, gy / 4.0]);
        }
    }
    out
}

/// The edge pixels of `grey`: of a step of at least [`EDGE`], each the largest along its
/// gradient, the one before it being smaller and the one after it no larger.
fn edges(grey: &Plane<f32>) -> Edges {
    let (width, height) = (grey.width, grey.height);
    let mut edges = Edges {
        width,
        height,
        at: vec![0; width as usize * height as usize],
        list: Vec::new(),
    };
    if width < 3 || height < 3 {
        return edges;
    }
    let gradients = gradients(grey);
    let magnitude = |x: i64, y: i64| {
        let inside = (0..i64::from(width)).contains(&x) && (0..i64::from(height)).contains(&y);
        if inside {
            let gradient = gradients[y as usize * width as usize + x as usize];
            gradient[0].hypot(gradient[1])
        } else {
            0.0
        }
    };
    for y in 0..i64::from(height) {
        for x in 0..i64::from(width) {
            let gradient = gradients[y as usize * width as usize + x as usize];
            let contrast = gradient[0].hypot(gradient[1]);
            if contrast < EDGE {
                continue;
            }
            let direction = gradient[1].atan2(gradient[0]);
            let (dx, dy) = match ((direction / FRAC_PI_4).round() as i64).rem_euclid(4) {
                0 => (1, 0),
                1 => (1, 1),
                2 => (0, 1),
                _ => (-1, 1),
            };
            if contrast > magnitude(x - dx, y - dy) && contrast >= magnitude(x + dx, y + dy) {
                edges.list.push(Edge {
                    x: x as u32,
                    y: y as u32,
                    contrast,
                    angle: direction.rem_euclid(PI),
                });
                edges.at[y as usize * width as usize + x as usize] = edges.list.len() as u32;
            }
        }
    }
    edges
}

/// The votes of a Hough transform: for each bin of angle θ (of the normal) and of distance ρ
/// from the origin, the edge pixels on the line `x·cos θ + y·sin θ = ρ`.
struct Hough {
    /// The bin of distance 0 (ρ runs from −offset to offset).
    offset: f64,
    /// The bins of distance.
    distances: usize,
    /// The votes, angle after angle.
    votes: Vec<u32>,
}

impl Hough {
    /// The votes of `edges`.
    fn of(edges: &Edges) -> Hough {
        let offset = f64::from(edges.width).hypot(f64::from(edges.height)).ceil();
        let distances = 2 * offset as usize + 1;
        let table: Vec<[f64; 2]> = (0..ANGLES)
            .map(|bin| {
                let theta = bin as f64 * STEP;
                [theta.cos(), theta.sin()]
            })
            .collect();
        let mut votes = vec![0_u32; ANGLES * distances];
        for edge in &edges.list {
            let (x, y) = (f64::from(edge.x) + 0.5, f64::from(edge.y) + 0.5);
            let centre = (edge.angle / STEP).round() as i64;
            for spread in -SPREAD..=SPREAD {
                let bin = (centre + spread).rem_euclid(ANGLES as i64) as usize;
                let [cos, sin] = table[bin];
                let distance = (x * cos + y * sin + offset).round().max(0.0) as usize;
                if distance < distances {
                    votes[bin * distances + distance] += 1;
                }
            }
        }
        Hough {
            offset,
            distances,
            votes,
        }
    }

    /// The angle θ and the distance ρ of the line of bin (angle, distance).
    fn line(&self, angle: usize, distance: usize) -> (f64, f64) {
        (angle as f64 * STEP, distance as f64 - self.offset)
    }

    /// The peaks of at least `fewest` votes, the highest first: (votes, angle, distance) of each
    /// bin that has more votes than every other within two bins either way, and no fewer than
    /// those before it there.
    fn peaks(&self, fewest: u32) -> Vec<(u32, usize, usize)> {
        let mut peaks = Vec::new();
        for angle in 0..ANGLES {
            for distance in 0..self.distances {
                let votes = self.votes[angle * self.distances + distance];
                if votes >= fewest && self.tops(angle, distance, votes) {
                    peaks.push((votes, angle, distance));
                }
            }
        }
        peaks.sort_unstable_by_key(|&(votes, angle, distance)| {
            (std::cmp::Reverse(votes), angle, distance)
        });
        peaks.truncate(PEAKS);
        peaks
    }

    /// Whether bin (angle, distance) of `votes` tops the bins within two either way.
    fn tops(&self, angle: usize, distance: usize, votes: u32) -> bool {
        for other_angle in angle.saturating_sub(2)..=(angle + 2).min(ANGLES - 1) {
            for other_distance in
                distance.saturating_sub(2)..=(distance + 2).min(self.distances - 1)
            {
                if (other_angle, other_distance) == (angle, distance) {
                    continue;
                }
                let other = self.votes[other_angle * self.distances + other_distance];
                let before = (other_angle, other_distance) < (angle, distance);
                if other > votes || (other == votes && before) {
                    return false;
                }
            }
        }
        true
    }
}

/// What the following of the peaks keeps: the edge pixels that kept segments took, the run that
/// each pixel was last taken into, and the segments.
struct Follower<'a> {
    edges: &'a Edges,
    least: f64,
    used: Vec<bool>,
    taken: Vec<u32>,
    run: u32,
    segments: Vec<Segment>,
}

impl<'a> Follower<'a> {
    fn new(edges: &'a Edges, least: f64) -> Follower<'a> {
        Follower {
            edges,
            least,
            used: vec![false; edges.list.len()],
            taken: vec![0; edges.list.len()],
            run: 1,
            segments: Vec::new(),
        }
    }

    /// Follow the line of normal angle `theta` at distance `rho` across the picture, keeping
    /// the runs of edge pixels on it that are long enough.
    fn follow(&mut self, theta: f64, rho: f64) {
        let normal = [theta.cos(), theta.sin()];
        let along = [-normal[1], normal[0]];
        let base = [rho * normal[0], rho * normal[1]];
        let size = [f64::from(self.edges.width), f64::from(self.edges.height)];
        let Some((first, last)) = clip(base, along, size) else {
            return;
        };
        let steps = (last - first).ceil().max(0.0) as u64;
        let mut run: Vec<usize> = Vec::new();
        let mut last_on: Option<f64> = None;
        for step in 0..=steps {
            let t = first + step as f64;
            let point = [base[0] + t * along[0], base[1] + t * along[1]];
            if self.support(point, base, normal, theta, &mut run) {
                last_on = Some(t);
            } else if last_on.is_some_and(|on| t - on > GAP) {
                self.close(&run);
                run.clear();
                last_on = None;
            }
        }
        self.close(&run);
    }

    /// Take into `run` the edge pixels about `point` that lie on the line through `base` of unit
    /// normal `normal` (of angle `theta`); whether any was there, of this run or taken now.
    fn support(
        &mut self,
        point: [f64; 2],
        base: [f64; 2],
        normal: [f64; 2],
        theta: f64,
        run: &mut Vec<usize>,
    ) -> bool {
        let (x, y) = (point[0].floor() as i64, point[1].floor() as i64);
        let mut found = false;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let Some(place) = self.edges.of(x + dx, y + dy) else {
                    continue;
                };
                if self.used[place] {
                    continue;
                }
                let edge = self.edges.list[place];
                let centre = [f64::from(edge.x) + 0.5, f64::from(edge.y) + 0.5];
                let off = (centre[0] - base[0]) * normal[0] + (centre[1] - base[1]) * normal[1];
                let turn = (edge.angle - theta).rem_euclid(PI);
                if off.abs() > NEAR || turn.min(PI - turn) > TURN {
                    continue;
                }
                found = true;
                if self.taken[place] != self.run {
                    self.taken[place] = self.run;
                    run.push(place);
                }
            }
        }
        found
    }

    /// End a run: fit a segment to its edge pixels, and keep it where it is long enough.
    fn close(&mut self, run: &[usize]) {
        self.run = self.run.wrapping_add(1).max(1);
        if run.len() < 2 {
            return;
        }
        let points: Vec<[f64; 2]> = run
            .iter()
            .map(|&place| {
                let edge = self.edges.list[place];
                [f64::from(edge.x) + 0.5, f64::from(edge.y) + 0.5]
            })
            .collect();
        let strength = run
            .iter()
            .map(|&place| self.edges.list[place].contrast)
            .sum();
        let Some(segment) = fitted(&points, strength) else {
            return;
        };
        if segment.length() < self.least {
            return;
        }
        for &place in run {
            self.used[place] = true;
        }
        self.segments.push(segment);
    }
}

/// The interval of `t` over which `base + t·along` lies within the picture of `size` (width,
/// height); none where the line misses it.
fn clip(base: [f64; 2], along: [f64; 2], size: [f64; 2]) -> Option<(f64, f64)> {
    let mut first = f64::NEG_INFINITY;
    let mut last = f64::INFINITY;
    for axis in 0..2 {
        if along[axis].abs() < 1e-12 {
            if !(0.0..=size[axis]).contains(&base[axis]) {
                return None;
            }
        } else {
            let a = -base[axis] / along[axis];
            let b = (size[axis] - base[axis]) / along[axis];
            first = first.max(a.min(b));
            last = last.min(a.max(b));
        }
    }
    (first.is_finite() && last.is_finite() && first <= last).then_some((first, last))
}

/// The segment that `points` lie along, fitted by total least squares, from the projection of
/// the first of them on it to that of the last; none for points all at one place.
fn fitted(points: &[[f64; 2]], strength: f64) -> Option<Segment> {
    let count = points.len() as f64;
    if count < 2.0 {
        return None;
    }
    let mean = [
        points.iter().map(|point| point[0]).sum::<f64>() / count,
        points.iter().map(|point| point[1]).sum::<f64>() / count,
    ];
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for point in points {
        let (dx, dy) = (point[0] - mean[0], point[1] - mean[1]);
        xx += dx * dx;
        xy += dx * dy;
        yy += dy * dy;
    }
    if xx + yy <= 0.0 {
        return None;
    }
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let direction = [angle.cos(), angle.sin()];
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for point in points {
        let along = (point[0] - mean[0]) * direction[0] + (point[1] - mean[1]) * direction[1];
        low = low.min(along);
        high = high.max(along);
    }
    Some(Segment {
        from: [mean[0] + low * direction[0], mean[1] + low * direction[1]],
        to: [mean[0] + high * direction[0], mean[1] + high * direction[1]],
        strength,
    })
}
