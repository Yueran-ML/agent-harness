//! Where a warp folds (§10, §13.3). Inside a cell the field is bilinear, so the map
//! `u(x) = x + D(x)` is bilinear there too, and the determinant of its Jacobian, `det(∂u/∂x)`,
//! is affine across the cell: it is least at one of the four corners, where it is the cross
//! product of the two edges of the cell that meet there, as `u` moves them, over the cell's
//! area. A warp folds nowhere in a cell whose four corner determinants are positive; it is held
//! to at least [`LEAST`](crate::LEAST) so that nothing is squeezed to a sliver either.
//!
//! A change scaled by `t` moves each corner determinant along a quadratic in `t`, so the share
//! of a change that keeps every corner at or above the least is found exactly, corner by corner.

use crate::{Field, Window};

/// What a bound lets rounding take below it.
const SLACK: f64 = 1e-9;

/// What a change is held above its least by, so that the rounding of the samples to `f32` leaves
/// it there.
const MARGIN: f64 = 1e-6;

/// The least determinant of the Jacobian of `u(x) = x + D(x)` over `field`: the least of the four
/// corner determinants of every cell; 1 for a field of fewer than two corners either way.
#[must_use]
pub fn least(field: &Field) -> f64 {
    let cell = f64::from(field.cell);
    let (columns, rows) = (field.data.width, field.data.height);
    if columns < 2 || rows < 2 {
        return 1.0;
    }
    let none = [[0.0; 2]; 4];
    let mut least = f64::INFINITY;
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let corners = corners(field, column, row);
            for polynomial in polynomials(cell, none, corners) {
                least = least.min(polynomial[0] + polynomial[1] + polynomial[2]);
            }
        }
    }
    least
}

/// Scale down the change of one dab, `after − before`, within the picture rectangle `rect`
/// (`[x, y, width, height]`, picture pixels, as [`brush::apply`](crate::brush::apply) gives it;
/// the change must lie within it) until the determinant is at least `least` at every corner of
/// every cell about it, or, where it was below that before the dab, no lower than it was: the
/// whole change by one share, the largest that holds all along the way from none of it.
pub fn limit(before: &Field, after: &mut Field, rect: [f64; 4], least: f64) {
    let size = (before.data.width, before.data.height);
    if size != (after.data.width, after.data.height) || size.0 < 2 || size.1 < 2 {
        return;
    }
    let cell = f64::from(before.cell);
    let [x, y, width, height] = rect;
    let Some(window) = Window::within([x, y, x + width, y + height], cell, size) else {
        return;
    };
    let window = window.grown(1, size);
    let mut share = 1.0_f64;
    for row in window.j0..window.j1 {
        for column in window.i0..window.i1 {
            let base = corners(before, column, row);
            let moved = corners(after, column, row);
            let change = difference(moved, base);
            if change == [[0.0; 2]; 4] {
                continue;
            }
            for polynomial in polynomials(cell, base, change) {
                let bound = (least + MARGIN).min(polynomial[0] - SLACK);
                share = share.min(reach(polynomial, bound));
            }
        }
    }
    if share >= 1.0 {
        return;
    }
    for row in window.j0..=window.j1 {
        for column in window.i0..=window.i1 {
            let old = before.sample(column, row);
            let new = after.sample(column, row);
            *after.data.at_mut(column, row) = [
                (old[0] + share * (new[0] - old[0])) as f32,
                (old[1] + share * (new[1] - old[1])) as f32,
            ];
        }
    }
}

/// The largest share `t` of `field`, at most 1, for which the warp by `t·D` keeps the
/// determinant at or above `least` at every corner of every cell (all along the way from no
/// warp): 1 where the field does so whole, less where it folds or comes near folding. A field
/// whose sample (0, 0) is not at the picture's corner (the window of a reshaper) is measured
/// alike: the determinant reads only the differences between corners.
#[must_use]
pub fn share(field: &Field, least: f64) -> f64 {
    let cell = f64::from(field.cell);
    let (columns, rows) = (field.data.width, field.data.height);
    if columns < 2 || rows < 2 {
        return 1.0;
    }
    let none = [[0.0; 2]; 4];
    let mut share = 1.0_f64;
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let change = corners(field, column, row);
            if change == none {
                continue;
            }
            for polynomial in polynomials(cell, none, change) {
                let bound = (least + MARGIN).min(polynomial[0] - SLACK);
                share = share.min(reach(polynomial, bound));
            }
        }
    }
    share
}

/// The displacements at the corners of cell (column, row): its top left, top right, bottom left
/// and bottom right.
fn corners(field: &Field, column: u32, row: u32) -> [[f64; 2]; 4] {
    [
        field.sample(column, row),
        field.sample(column + 1, row),
        field.sample(column, row + 1),
        field.sample(column + 1, row + 1),
    ]
}

/// The four corners' displacements of `a` less those of `b`.
fn difference(a: [[f64; 2]; 4], b: [[f64; 2]; 4]) -> [[f64; 2]; 4] {
    let mut out = [[0.0; 2]; 4];
    for ((out, a), b) in out.iter_mut().zip(a).zip(b) {
        *out = [a[0] - b[0], a[1] - b[1]];
    }
    out
}

/// An edge of a cell as a change scales it: where it is at no change, and what a whole change
/// adds to it.
type Edge = ([f64; 2], [f64; 2]);

/// The determinant at the four corners of a cell of `cell` pixels (top left, top right, bottom
/// left, bottom right), its corners displaced by `base + t·change`, as polynomials in `t`:
/// `[constant, linear, square]` of each.
fn polynomials(cell: f64, base: [[f64; 2]; 4], change: [[f64; 2]; 4]) -> [[f64; 3]; 4] {
    let [b00, b10, b01, b11] = base;
    let [c00, c10, c01, c11] = change;
    let top: Edge = (
        [cell + b10[0] - b00[0], b10[1] - b00[1]],
        [c10[0] - c00[0], c10[1] - c00[1]],
    );
    let bottom: Edge = (
        [cell + b11[0] - b01[0], b11[1] - b01[1]],
        [c11[0] - c01[0], c11[1] - c01[1]],
    );
    let left: Edge = (
        [b01[0] - b00[0], cell + b01[1] - b00[1]],
        [c01[0] - c00[0], c01[1] - c00[1]],
    );
    let right: Edge = (
        [b11[0] - b10[0], cell + b11[1] - b10[1]],
        [c11[0] - c10[0], c11[1] - c10[1]],
    );
    let area = cell * cell;
    [
        product(top, left, area),
        product(top, right, area),
        product(bottom, left, area),
        product(bottom, right, area),
    ]
}

/// The cross product of two edges as a change scales them, over `area`, as a polynomial in the
/// share of the change.
fn product(a: Edge, b: Edge, area: f64) -> [f64; 3] {
    [
        cross(a.0, b.0) / area,
        (cross(a.0, b.1) + cross(a.1, b.0)) / area,
        cross(a.1, b.1) / area,
    ]
}

/// The cross product of two vectors of the plane.
fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// The largest `t` of 0 to 1 up to which `q0 + q1·t + q2·t²` stays at or above `bound`: 0 where
/// it starts below it.
fn reach(polynomial: [f64; 3], bound: f64) -> f64 {
    let [q0, q1, q2] = polynomial;
    let start = q0 - bound;
    if start.is_nan() || start < 0.0 {
        return 0.0;
    }
    let end = start + q1 + q2;
    let dips = q2 > 0.0 && {
        let top = -q1 / (2.0 * q2);
        top > 0.0 && top < 1.0 && start - q1 * q1 / (4.0 * q2) < 0.0
    };
    let falls = end < 0.0 || dips;
    if !falls {
        return 1.0;
    }
    if q2.abs() <= f64::EPSILON * (q1.abs() + start.abs() + 1.0) {
        return if q1 < 0.0 {
            (start / -q1).clamp(0.0, 1.0)
        } else {
            1.0
        };
    }
    let root = (q1 * q1 - 4.0 * q2 * start).max(0.0).sqrt();
    let first = if q1 <= 0.0 {
        let below = root - q1;
        if below > 0.0 {
            2.0 * start / below
        } else {
            0.0
        }
    } else {
        (-q1 - root) / (2.0 * q2)
    };
    if first.is_nan() {
        0.0
    } else {
        first.clamp(0.0, 1.0)
    }
}
