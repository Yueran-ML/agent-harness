//! The field of a warp: displacements at the corners of cells over a picture (§5.1, §10).

use crate::Plane;

/// A backward map over a picture: the warped picture at `x` shows the picture below it at
/// `u(x) = x + D(x)`. `D` is kept at the corners of square cells, sample (i, j) at picture point
/// (i·cell, j·cell), so that a picture of W × H has `ceil(W / cell) + 1` by `ceil(H / cell) + 1`
/// samples ([`samples`]), and is read bilinearly between them ([`Field::at`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The picture pixels of a cell, each way.
    pub cell: f32,
    /// The displacement (dx, dy) at each corner, in picture pixels.
    pub data: Plane<[f32; 2]>,
}

impl Field {
    /// The field that moves nothing over a picture of `picture` pixels (width, height), with
    /// cells of `cell` picture pixels (of 1 where 0 is given).
    #[must_use]
    pub fn zero(picture: (u32, u32), cell: u32) -> Field {
        let cell = cell.max(1);
        let (columns, rows) = samples(picture, cell);
        Field {
            cell: cell as f32,
            data: Plane::new(columns, rows, [0.0, 0.0]),
        }
    }

    /// The displacement at picture point (x, y), in picture pixels: bilinear between the four
    /// corners about it; a point beyond the corners takes the nearest edge's.
    #[must_use]
    pub fn at(&self, x: f64, y: f64) -> [f64; 2] {
        let cell = f64::from(self.cell);
        let (columns, rows) = (self.data.width, self.data.height);
        if columns == 0 || rows == 0 || cell.is_nan() || cell <= 0.0 {
            return [0.0, 0.0];
        }
        let (column, tx) = between(x / cell, columns);
        let (row, ty) = between(y / cell, rows);
        let right = (column + 1).min(columns - 1);
        let below = (row + 1).min(rows - 1);
        let top_left = self.data.at(column, row);
        let top_right = self.data.at(right, row);
        let bottom_left = self.data.at(column, below);
        let bottom_right = self.data.at(right, below);
        let mut value = [0.0; 2];
        for (axis, out) in value.iter_mut().enumerate() {
            let top = lerp(top_left[axis], top_right[axis], tx);
            let bottom = lerp(bottom_left[axis], bottom_right[axis], tx);
            *out = top + (bottom - top) * ty;
        }
        value
    }

    /// The displacement at corner (column, row), picture pixels; none (0) beyond the corners.
    #[must_use]
    pub fn sample(&self, column: u32, row: u32) -> [f64; 2] {
        if column < self.data.width && row < self.data.height {
            let value = self.data.at(column, row);
            [f64::from(value[0]), f64::from(value[1])]
        } else {
            [0.0, 0.0]
        }
    }

    /// The length of its longest displacement, picture pixels: how far about a point a warp by
    /// it reads the picture below it.
    #[must_use]
    pub fn largest(&self) -> f64 {
        self.data
            .data
            .iter()
            .map(|value| f64::from(value[0]).hypot(f64::from(value[1])))
            .fold(0.0, f64::max)
    }

    /// Whether it moves nothing.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.data
            .data
            .iter()
            .all(|value| value[0] == 0.0 && value[1] == 0.0)
    }
}

/// The samples each way (columns, rows) of a set of cells of `cell` picture pixels with its
/// samples on their corners, over a picture of `picture` pixels: `ceil(W / cell) + 1` by
/// `ceil(H / cell) + 1` (§5.1).
#[must_use]
pub fn samples(picture: (u32, u32), cell: u32) -> (u32, u32) {
    let cell = cell.max(1);
    (
        picture.0.div_ceil(cell).saturating_add(1),
        picture.1.div_ceil(cell).saturating_add(1),
    )
}

/// A rectangle of the samples of a field, a freeze mask or a mask of cells: the columns from
/// `i0` to `i1` and the rows from `j0` to `j1`, both ends taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// Its first column.
    pub i0: u32,
    /// Its first row.
    pub j0: u32,
    /// Its last column.
    pub i1: u32,
    /// Its last row.
    pub j1: u32,
}

impl Window {
    /// Every sample of a plane of `size` (columns, rows); none for an empty one.
    #[must_use]
    pub fn whole(size: (u32, u32)) -> Option<Window> {
        (size.0 > 0 && size.1 > 0).then(|| Window {
            i0: 0,
            j0: 0,
            i1: size.0 - 1,
            j1: size.1 - 1,
        })
    }

    /// The samples of a plane of `size` (columns, rows) of cells of `cell` picture pixels whose
    /// points lie in the picture rectangle from (x0, y0) to (x1, y1) (`corners`); none where no
    /// sample does.
    #[must_use]
    pub fn within(corners: [f64; 4], cell: f64, size: (u32, u32)) -> Option<Window> {
        let [x0, y0, x1, y1] = corners;
        let finite = corners.iter().all(|value| value.is_finite());
        if !finite || size.0 == 0 || size.1 == 0 || cell.is_nan() || cell <= 0.0 {
            return None;
        }
        let last = (f64::from(size.0 - 1), f64::from(size.1 - 1));
        let (i0, i1) = ((x0 / cell).ceil().max(0.0), (x1 / cell).floor().min(last.0));
        let (j0, j1) = ((y0 / cell).ceil().max(0.0), (y1 / cell).floor().min(last.1));
        if i0 <= i1 && j0 <= j1 {
            Some(Window {
                i0: i0 as u32,
                j0: j0 as u32,
                i1: i1 as u32,
                j1: j1 as u32,
            })
        } else {
            None
        }
    }

    /// It grown by `by` samples each way, held within a plane of `size` (columns, rows).
    #[must_use]
    pub fn grown(self, by: u32, size: (u32, u32)) -> Window {
        Window {
            i0: self.i0.saturating_sub(by),
            j0: self.j0.saturating_sub(by),
            i1: self.i1.saturating_add(by).min(size.0.saturating_sub(1)),
            j1: self.j1.saturating_add(by).min(size.1.saturating_sub(1)),
        }
    }

    /// The smallest window that holds both.
    #[must_use]
    pub fn union(self, other: Window) -> Window {
        Window {
            i0: self.i0.min(other.i0),
            j0: self.j0.min(other.j0),
            i1: self.i1.max(other.i1),
            j1: self.j1.max(other.j1),
        }
    }

    /// Its columns.
    #[must_use]
    pub fn columns(self) -> u32 {
        self.i1 - self.i0 + 1
    }

    /// Its rows.
    #[must_use]
    pub fn rows(self) -> u32 {
        self.j1 - self.j0 + 1
    }

    /// Whether sample (column, row) is in it.
    #[must_use]
    pub fn holds(self, column: u32, row: u32) -> bool {
        (self.i0..=self.i1).contains(&column) && (self.j0..=self.j1).contains(&row)
    }

    /// The place of sample (column, row), which is in it, among its samples row after row.
    #[must_use]
    pub fn index(self, column: u32, row: u32) -> usize {
        (row - self.j0) as usize * self.columns() as usize + (column - self.i0) as usize
    }

    /// The picture rectangle that its samples span, `[x, y, width, height]` in picture pixels
    /// with cells of `cell`.
    #[must_use]
    pub fn picture(self, cell: f64) -> [f64; 4] {
        let (x, y) = (f64::from(self.i0) * cell, f64::from(self.j0) * cell);
        [
            x,
            y,
            f64::from(self.i1) * cell - x,
            f64::from(self.j1) * cell - y,
        ]
    }
}

/// The sample before `position` (in samples) along an axis of `count` samples and how far past
/// it the position lies, the position held within the samples.
fn between(position: f64, count: u32) -> (u32, f64) {
    if count < 2 {
        return (0, 0.0);
    }
    let last = f64::from(count - 1);
    let position = if position.is_nan() {
        0.0
    } else {
        position.clamp(0.0, last)
    };
    let below = position.floor().min(last - 1.0);
    (below as u32, position - below)
}

/// `a` towards `b` by `t`, exactly `a` where the two are one.
fn lerp(a: f32, b: f32, t: f64) -> f64 {
    let a = f64::from(a);
    a + (f64::from(b) - a) * t
}
