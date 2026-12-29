//! The dabs of the liquify tools (§10). A dab at centre `c` of radius `r` changes the field at
//! each of its corner samples `x` within the disc by its brush's change times the dab's weight
//! `s·w`, `s` its strength (the pressure times the rate) and `w` the falloff of the disc mixed by
//! the density ([`falloff::mixed`]), and times `1 − F/255` of the freeze mask there:
//!
//! - forward: `D ← D − s·w·δ`, the content following the brush, the movement `δ` since the dab
//!   before held so that no sample moves by more than [`HELD`] of the radius;
//! - reconstruct: `D ← D·(1 − s·w)`;
//! - smooth: `D ← lerp(D, G(r/2) * D, s·w)`, towards the field blurred by a Gaussian of half the
//!   radius;
//! - twirl clockwise and counter-clockwise: `D ← D + s·w·θ·R⊥(x − c)`, [`TWIRL`] radians a dab;
//! - pucker and bloat: `D ← D ± s·w·k·(x − c)`, k = [`PUCKER`];
//! - push left: `D ← D + s·w·rot90(δ)`, the content going to the left of the movement;
//! - freeze and thaw: the freeze mask painted towards 255 or 0 with the same weight.
//!
//! The rectangle that a dab changed is what [`jacobian::limit`](crate::jacobian::limit) is then
//! given, and what is drawn again.

use crate::falloff;
use crate::{Field, Plane, Window};

/// A brush of the liquify tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Brush {
    /// The content follows the brush.
    Forward,
    /// The displacement goes back towards none.
    Reconstruct,
    /// The displacement is smoothed.
    Smooth,
    /// The content turns clockwise about the centre, as the picture is seen.
    TwirlCw,
    /// The content turns counter-clockwise about the centre.
    TwirlCcw,
    /// The content is drawn in towards the centre.
    Pucker,
    /// The content swells out from the centre.
    Bloat,
    /// The content goes to the left of the movement (to the right when the brush moves down).
    PushLeft,
    /// The freeze mask is painted, holding what is under it.
    Freeze,
    /// The freeze mask is taken away.
    Thaw,
}

/// One dab of a brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    /// Its centre, picture pixels.
    pub centre: [f64; 2],
    /// How far the brush moved since the dab before, picture pixels.
    pub delta: [f64; 2],
    /// Its radius (half the brush's size), picture pixels.
    pub radius: f64,
    /// Its strength, 0 to 1: the pressure times the rate.
    pub strength: f64,
    /// How its weight falls from its centre to its edge, 0 (flat) to 1 (the falloff).
    pub density: f64,
}

/// The most that one forward dab moves the content, over its radius: below the 1/1.54 at which
/// the falloff would fold.
pub const HELD: f64 = 0.65;

/// The angle that a twirl dab turns its centre by, radians.
pub const TWIRL: f64 = 0.05;

/// The share of its distance from the centre that a pucker or bloat dab moves a point by.
pub const PUCKER: f64 = 0.05;

/// Do one dab of `brush` to `field` (or, for freeze and thaw, to `freeze`, the freeze mask of
/// the same corner samples), holding the field where `freeze` holds it. Returns the picture
/// rectangle that it changed, `[x, y, width, height]` in picture pixels: the corner samples
/// within the dab and one cell about them, which every point read from them lies in; of no size
/// at the dab's centre where the dab covers no sample.
pub fn apply(field: &mut Field, freeze: &mut Plane<u8>, brush: Brush, dab: &Dab) -> [f64; 4] {
    let cell = f64::from(field.cell);
    let size = (field.data.width, field.data.height);
    let Some(window) = footprint(dab, cell, size) else {
        return [dab.centre[0], dab.centre[1], 0.0, 0.0];
    };
    match brush {
        Brush::Freeze => paint(freeze, window, cell, dab, true),
        Brush::Thaw => paint(freeze, window, cell, dab, false),
        Brush::Smooth => {
            let blurred = Blurred::of(field, window, dab.radius / 2.0);
            displace(field, freeze, brush, dab, window, Some(&blurred));
        }
        _ => displace(field, freeze, brush, dab, window, None),
    }
    window.grown(1, size).picture(cell)
}

/// The corner samples of a field of `size` (columns, rows) with cells of `cell` that a dab's disc
/// may cover; none where it covers none, or its radius is not positive.
fn footprint(dab: &Dab, cell: f64, size: (u32, u32)) -> Option<Window> {
    let radius = dab.radius;
    if radius.is_nan() || radius <= 0.0 || radius.is_infinite() {
        return None;
    }
    let [x, y] = dab.centre;
    Window::within([x - radius, y - radius, x + radius, y + radius], cell, size)
}

/// The weight of `dab` at corner (column, row), with cells of `cell`, and the offset of the
/// corner from the dab's centre.
fn weight(dab: &Dab, cell: f64, column: u32, row: u32) -> (f64, [f64; 2]) {
    let offset = [
        f64::from(column) * cell - dab.centre[0],
        f64::from(row) * cell - dab.centre[1],
    ];
    let rho = offset[0].hypot(offset[1]) / dab.radius;
    let weight = falloff::unit(dab.strength) * falloff::mixed(rho, dab.density);
    (weight, offset)
}

/// The share of a change that `freeze` lets through at corner (column, row): `1 − F/255`, all of
/// it beyond the mask.
fn thawed(freeze: &Plane<u8>, column: u32, row: u32) -> f64 {
    if column < freeze.width && row < freeze.height {
        1.0 - f64::from(freeze.at(column, row)) / 255.0
    } else {
        1.0
    }
}

/// The movement of a forward dab, held so that the content moves by at most [`HELD`] of its
/// radius.
fn held(dab: &Dab) -> [f64; 2] {
    let moved = falloff::unit(dab.strength) * dab.delta[0].hypot(dab.delta[1]);
    // The flatter smoothstep reaches slope 2. The mixture's maximum
    // slope is bounded by the same mixture of the two slope bounds.
    let density = falloff::unit(dab.density);
    let most = dab.radius / (density / HELD + (1.0 - density) * 2.01);
    if moved > most && moved > 0.0 {
        let share = most / moved;
        [dab.delta[0] * share, dab.delta[1] * share]
    } else {
        dab.delta
    }
}

/// Change the displacements of `field` within `window` by `brush`'s change at each corner.
fn displace(
    field: &mut Field,
    freeze: &Plane<u8>,
    brush: Brush,
    dab: &Dab,
    window: Window,
    blurred: Option<&Blurred>,
) {
    let cell = f64::from(field.cell);
    let delta = if brush == Brush::Forward {
        held(dab)
    } else {
        dab.delta
    };
    for row in window.j0..=window.j1 {
        for column in window.i0..=window.i1 {
            let (weight, offset) = weight(dab, cell, column, row);
            let through = thawed(freeze, column, row);
            if weight <= 0.0 || through <= 0.0 {
                continue;
            }
            let old = field.sample(column, row);
            let change = match brush {
                Brush::Forward => [-weight * delta[0], -weight * delta[1]],
                Brush::Reconstruct => [-weight * old[0], -weight * old[1]],
                Brush::Smooth => {
                    let mean = blurred.map_or(old, |blurred| blurred.at(column, row));
                    [weight * (mean[0] - old[0]), weight * (mean[1] - old[1])]
                }
                Brush::TwirlCw | Brush::TwirlCcw => {
                    // R⊥(v) = (−v.y, v.x) turns clockwise as the picture is seen (y down), and
                    // the backward map turns the other way from the content.
                    let angle = if brush == Brush::TwirlCw {
                        -TWIRL
                    } else {
                        TWIRL
                    };
                    [-angle * weight * offset[1], angle * weight * offset[0]]
                }
                Brush::Pucker => [PUCKER * weight * offset[0], PUCKER * weight * offset[1]],
                Brush::Bloat => [-PUCKER * weight * offset[0], -PUCKER * weight * offset[1]],
                Brush::PushLeft => [-weight * dab.delta[1], weight * dab.delta[0]],
                Brush::Freeze | Brush::Thaw => [0.0, 0.0],
            };
            *field.data.at_mut(column, row) = [
                (old[0] + through * change[0]) as f32,
                (old[1] + through * change[1]) as f32,
            ];
        }
    }
}

/// Paint the freeze mask within `window` towards 255 (`freezing`) or towards 0 by the dab's
/// weight at each corner.
fn paint(freeze: &mut Plane<u8>, window: Window, cell: f64, dab: &Dab, freezing: bool) {
    if freeze.width == 0 || freeze.height == 0 {
        return;
    }
    let last_row = window.j1.min(freeze.height - 1);
    let last_column = window.i1.min(freeze.width - 1);
    for row in window.j0..=last_row {
        for column in window.i0..=last_column {
            let (weight, _) = weight(dab, cell, column, row);
            if weight <= 0.0 {
                continue;
            }
            let old = freeze.at(column, row);
            let value = f64::from(old);
            let painted = if freezing {
                value + (255.0 - value) * weight
            } else {
                value * (1.0 - weight)
            };
            let painted = painted.round().clamp(0.0, 255.0) as u8;
            *freeze.at_mut(column, row) = if freezing {
                painted.max(old)
            } else {
                painted.min(old)
            };
        }
    }
}

/// The field blurred by a Gaussian about a window: three box blurs of the widths that give its
/// sigma (Kovesi's "fast almost-Gaussian filtering"), the edges of the field repeated.
struct Blurred {
    /// The samples blurred, of the window grown by three sigmas.
    window: Window,
    /// Their displacements blurred, row after row.
    values: Vec<[f64; 2]>,
}

impl Blurred {
    /// `field` about `window` blurred by a Gaussian of `sigma` picture pixels.
    fn of(field: &Field, window: Window, sigma: f64) -> Blurred {
        let cell = f64::from(field.cell);
        let size = (field.data.width, field.data.height);
        let sigma = if sigma.is_finite() && cell > 0.0 {
            (sigma / cell).max(0.0)
        } else {
            0.0
        };
        let reach = (3.0 * sigma).ceil().min(f64::from(u16::MAX)) as u32;
        let window = window.grown(reach, size);
        let mut values = Vec::with_capacity(window.columns() as usize * window.rows() as usize);
        for row in window.j0..=window.j1 {
            for column in window.i0..=window.i1 {
                values.push(field.sample(column, row));
            }
        }
        let columns = window.columns() as usize;
        for width in box_widths(sigma) {
            let radius = width / 2;
            blur_rows(&mut values, columns, radius);
            blur_columns(&mut values, columns, radius);
        }
        Blurred { window, values }
    }

    /// The blurred displacement at corner (column, row), which is in its window.
    fn at(&self, column: u32, row: u32) -> [f64; 2] {
        if self.window.holds(column, row) {
            self.values[self.window.index(column, row)]
        } else {
            [0.0, 0.0]
        }
    }
}

/// The odd widths of three box blurs whose sequence is near a Gaussian of `sigma` samples; none
/// for a sigma too small to blur.
fn box_widths(sigma: f64) -> Vec<usize> {
    if sigma < 0.3 {
        return Vec::new();
    }
    let passes = 3.0;
    let ideal = (12.0 * sigma * sigma / passes + 1.0).sqrt();
    let mut lower = ideal.floor() as usize;
    if lower.is_multiple_of(2) {
        lower = lower.saturating_sub(1).max(1);
    }
    let upper = lower + 2;
    let lower_f = lower as f64;
    let taken = ((12.0 * sigma * sigma
        - passes * lower_f * lower_f
        - 4.0 * passes * lower_f
        - 3.0 * passes)
        / (-4.0 * lower_f - 4.0))
        .round()
        .clamp(0.0, passes) as usize;
    (0..3)
        .map(|pass| if pass < taken { lower } else { upper })
        .collect()
}

/// Each row (of `columns` samples) of `values` blurred by a box of `radius` either side.
fn blur_rows(values: &mut [[f64; 2]], columns: usize, radius: usize) {
    if radius == 0 || columns == 0 {
        return;
    }
    for line in values.chunks_mut(columns) {
        let blurred = box_line(line, radius);
        line.copy_from_slice(&blurred);
    }
}

/// Each column of `values` (rows of `columns` samples) blurred by a box of `radius` either side.
fn blur_columns(values: &mut [[f64; 2]], columns: usize, radius: usize) {
    if radius == 0 || columns == 0 {
        return;
    }
    let rows = values.len() / columns;
    let mut line = Vec::with_capacity(rows);
    for column in 0..columns {
        line.clear();
        line.extend((0..rows).map(|row| values[row * columns + column]));
        let blurred = box_line(&line, radius);
        for (row, value) in blurred.into_iter().enumerate() {
            values[row * columns + column] = value;
        }
    }
}

/// A line of values blurred by a box of `radius` either side, its ends repeated beyond it.
fn box_line(values: &[[f64; 2]], radius: usize) -> Vec<[f64; 2]> {
    let count = values.len();
    if count == 0 {
        return Vec::new();
    }
    let width = (2 * radius + 1) as f64;
    let mut sums = Vec::with_capacity(count + 2 * radius + 1);
    let mut total = [0.0, 0.0];
    sums.push(total);
    for step in 0..count + 2 * radius {
        let value = values[step.saturating_sub(radius).min(count - 1)];
        total = [total[0] + value[0], total[1] + value[1]];
        sums.push(total);
    }
    (0..count)
        .map(|at| {
            let (before, after) = (sums[at], sums[at + 2 * radius + 1]);
            [
                (after[0] - before[0]) / width,
                (after[1] - before[1]) / width,
            ]
        })
        .collect()
}
