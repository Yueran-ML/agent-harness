//! The outlines of a mask (photo spec §5.8): where it is at least half ([`HALF`]), traced by
//! marching squares between the centres of its samples into closed polylines, and simplified by
//! Douglas–Peucker.
//!
//! The coordinates are those of the mask's samples: sample `(i, j)` is the square from `(i, j)`
//! to `(i + 1, j + 1)`, its centre at `(i + ½, j + ½)`, so that of a mask of cell 1 they are
//! picture pixels, and the outline of a mask of 0 and 255 lies on the edges of its pixels. Beyond
//! the mask's edges is outside it, so that an outline is closed where the mask meets its edge. A
//! polyline does not repeat its first point; what is in lies on its left as it goes (on the
//! screen, y down: it goes counterclockwise about what is in, clockwise about a hole).

use std::collections::HashMap;

use crate::raster::HALF;
use crate::Plane;

/// The value that is traced: between 127 and 128, so that a sample of 128 is in.
const LEVEL: f64 = 127.5;

/// A side of a square of four samples.
#[derive(Clone, Copy)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

/// The pieces of outline in a square whose corners in are `case` (top left 8, top right 4,
/// bottom right 2, bottom left 1), each from one side to another with what is in on its left; a
/// square of two opposite corners in joins them where its centre is in.
fn pieces(case: u8, centre_in: bool) -> &'static [(Side, Side)] {
    use Side::{Bottom, Left, Right, Top};
    match case {
        1 => &[(Bottom, Left)],
        2 => &[(Right, Bottom)],
        3 => &[(Right, Left)],
        4 => &[(Top, Right)],
        5 if centre_in => &[(Top, Left), (Bottom, Right)],
        5 => &[(Top, Right), (Bottom, Left)],
        6 => &[(Top, Bottom)],
        7 => &[(Top, Left)],
        8 => &[(Left, Top)],
        9 => &[(Bottom, Top)],
        10 if centre_in => &[(Right, Top), (Left, Bottom)],
        10 => &[(Left, Top), (Right, Bottom)],
        11 => &[(Right, Top)],
        12 => &[(Left, Right)],
        13 => &[(Bottom, Right)],
        14 => &[(Left, Bottom)],
        _ => &[],
    }
}

/// A mask with a ring of 0 about it: its sample `(x, y)` is the mask's `(x − 1, y − 1)`.
struct Padded<'a> {
    mask: &'a Plane<u8>,
}

impl Padded<'_> {
    fn value(&self, x: u32, y: u32) -> u8 {
        if x == 0 || y == 0 || x > self.mask.width || y > self.mask.height {
            return 0;
        }
        self.mask.data[(y - 1) as usize * self.mask.width as usize + (x - 1) as usize]
    }

    /// How many samples a row of it has.
    fn stride(&self) -> u64 {
        u64::from(self.mask.width) + 2
    }

    /// The name of the edge from its sample `(x, y)` to the one right of it (`across`) or below.
    fn edge_at(&self, x: u32, y: u32, across: bool) -> u64 {
        2 * (u64::from(y) * self.stride() + u64::from(x)) + u64::from(!across)
    }

    /// The name of the edge on `side` of the square whose top left sample is `(x, y)`.
    fn edge(&self, x: u32, y: u32, side: Side) -> u64 {
        match side {
            Side::Top => self.edge_at(x, y, true),
            Side::Bottom => self.edge_at(x, y + 1, true),
            Side::Left => self.edge_at(x, y, false),
            Side::Right => self.edge_at(x + 1, y, false),
        }
    }

    /// Where the outline crosses the edge `edge`, in the mask's coordinates.
    fn point(&self, edge: u64) -> [f64; 2] {
        let across = edge.is_multiple_of(2);
        let sample = edge / 2;
        let x = u32::try_from(sample % self.stride()).unwrap_or(0);
        let y = u32::try_from(sample / self.stride()).unwrap_or(0);
        let from = f64::from(self.value(x, y));
        let to = if across {
            f64::from(self.value(x + 1, y))
        } else {
            f64::from(self.value(x, y + 1))
        };
        let along = (LEVEL - from) / (to - from);
        let (centre_x, centre_y) = (f64::from(x) - 0.5, f64::from(y) - 0.5);
        if across {
            [centre_x + along, centre_y]
        } else {
            [centre_x, centre_y + along]
        }
    }
}

/// The outlines of where `mask` is at least [`HALF`]: closed polylines by marching squares, in
/// the coordinates of its samples, simplified by Douglas–Peucker to `tolerance` samples (none,
/// at 0 or less).
#[must_use]
pub fn outline(mask: &Plane<u8>, tolerance: f64) -> Vec<Vec<[f64; 2]>> {
    let padded = Padded { mask };
    let mut next: HashMap<u64, u64> = HashMap::new();
    let mut starts: Vec<u64> = vec![];
    for y in 0..=mask.height {
        for x in 0..=mask.width {
            let corners = [
                padded.value(x, y),
                padded.value(x + 1, y),
                padded.value(x + 1, y + 1),
                padded.value(x, y + 1),
            ];
            let case = (u8::from(corners[0] >= HALF) << 3)
                | (u8::from(corners[1] >= HALF) << 2)
                | (u8::from(corners[2] >= HALF) << 1)
                | u8::from(corners[3] >= HALF);
            if case == 0 || case == 15 {
                continue;
            }
            let centre_in = corners.iter().map(|value| u32::from(*value)).sum::<u32>() >= 510;
            for &(from, to) in pieces(case, centre_in) {
                let from = padded.edge(x, y, from);
                next.insert(from, padded.edge(x, y, to));
                starts.push(from);
            }
        }
    }
    let mut outlines = vec![];
    for start in starts {
        let mut points = vec![];
        let mut at = start;
        while let Some(to) = next.remove(&at) {
            points.push(padded.point(at));
            at = to;
        }
        if points.len() >= 3 {
            outlines.push(simplified(&points, tolerance));
        }
    }
    outlines
}

/// How far `point` is from the segment from `from` to `to`.
fn distance_to_segment(point: [f64; 2], from: [f64; 2], to: [f64; 2]) -> f64 {
    let (along_x, along_y) = (to[0] - from[0], to[1] - from[1]);
    let length = along_x * along_x + along_y * along_y;
    let share = if length > 0.0 {
        (((point[0] - from[0]) * along_x + (point[1] - from[1]) * along_y) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (off_x, off_y) = (
        from[0] + share * along_x - point[0],
        from[1] + share * along_y - point[1],
    );
    (off_x * off_x + off_y * off_y).sqrt()
}

/// The points of `points[first..=last]` that Douglas–Peucker keeps to `tolerance` marked in
/// `keep` (the two ends are marked already).
fn mark(points: &[[f64; 2]], first: usize, last: usize, tolerance: f64, keep: &mut [bool]) {
    let mut chains = vec![(first, last)];
    while let Some((from, to)) = chains.pop() {
        if to <= from + 1 {
            continue;
        }
        let mut farthest = (from, 0.0_f64);
        for at in from + 1..to {
            let away = distance_to_segment(points[at], points[from], points[to]);
            if away > farthest.1 {
                farthest = (at, away);
            }
        }
        if farthest.1 > tolerance {
            keep[farthest.0] = true;
            chains.push((from, farthest.0));
            chains.push((farthest.0, to));
        }
    }
}

/// The closed polyline `points` simplified by Douglas–Peucker to `tolerance`: cut in two at
/// its point farthest from its first, each half simplified. One that would keep fewer than three
/// points is kept as it is.
fn simplified(points: &[[f64; 2]], tolerance: f64) -> Vec<[f64; 2]> {
    let count = points.len();
    if count < 4 || tolerance.is_nan() || tolerance <= 0.0 {
        return points.to_vec();
    }
    let first = points[0];
    let squared = |point: [f64; 2]| {
        let (across, down) = (point[0] - first[0], point[1] - first[1]);
        across * across + down * down
    };
    let far = (1..count)
        .max_by(|one, other| squared(points[*one]).total_cmp(&squared(points[*other])))
        .unwrap_or(count / 2);
    let mut ring = points.to_vec();
    ring.push(first);
    let mut keep = vec![false; count + 1];
    keep[0] = true;
    keep[far] = true;
    mark(&ring, 0, far, tolerance, &mut keep);
    mark(&ring, far, count, tolerance, &mut keep);
    let kept: Vec<[f64; 2]> = ring[..count]
        .iter()
        .zip(&keep)
        .filter(|(_, kept)| **kept)
        .map(|(point, _)| *point)
        .collect();
    if kept.len() < 3 {
        points.to_vec()
    } else {
        kept
    }
}
