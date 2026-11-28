//! A picture drawn through a field (§6.2, §6.4 item 4): the warped picture at `x` is the picture
//! below it at `u(x) = x + k(x)·D(x)`, sampled bicubically (Catmull–Rom, which takes a sample
//! exactly where it falls on one), `k` the opacity times the mask of the warp's layer.
//!
//! At level n of the pyramid a pixel is `2^n` picture pixels: the field's cells are `cell / 2^n`
//! of its pixels and its displacements are scaled by `2^−n`. Beyond the picture below, its edge
//! pixels are repeated.

use crate::{Field, Plane};

/// The finest level a displacement is scaled for; the pyramids are never so deep.
const DEEPEST: u32 = 30;

/// The fewest pixels for which the rows are shared out over threads.
const SHARED: u64 = 1 << 16;

/// The picture `input` (its pixel (0, 0) at level pixel `origin`, its pixels premultiplied RGBA)
/// warped by `field` (over the whole picture, in picture pixels) scaled by `scale` (the share k
/// of each output pixel, a plane of the output's size; none for 1), over the rectangle `output`
/// of level pixels at `level`, `[x0, y0, x1, y1]`, the end not taken: a plane of
/// (x1 − x0) × (y1 − y0). Pixel centres are at `n + 0.5`; alpha is held within 0 to 1, the
/// colours are not held. The rows are made on as many threads as the processor has, up to
/// eight, where there are many.
#[must_use]
pub fn backward(
    input: &Plane<[f32; 4]>,
    origin: (i64, i64),
    field: &Field,
    scale: Option<&Plane<f32>>,
    output: [i64; 4],
    level: u32,
) -> Plane<[f32; 4]> {
    let [x0, y0, x1, y1] = output;
    let width = u32::try_from(x1.saturating_sub(x0)).unwrap_or(0);
    let height = u32::try_from(y1.saturating_sub(y0)).unwrap_or(0);
    let mut warped = Plane::new(width, height, [0.0_f32; 4]);
    if width == 0 || height == 0 || input.width == 0 || input.height == 0 {
        return warped;
    }
    let job = Job {
        input,
        origin,
        field,
        scale,
        x0,
        y0,
        width,
        unit: f64::from(level.min(DEEPEST)).exp2(),
    };
    let pixels = u64::from(width) * u64::from(height);
    let threads = if pixels < SHARED {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .clamp(1, 8) as u32
    };
    let rows_each = height.div_ceil(threads).max(1);
    let bands: Vec<Vec<[f32; 4]>> = if threads == 1 {
        vec![job.rows(0, height)]
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|band| {
                    let job = &job;
                    let first = (band * rows_each).min(height);
                    let end = (first + rows_each).min(height);
                    scope.spawn(move || job.rows(first, end))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap_or_default())
                .collect()
        })
    };
    for (band, values) in (0_u32..).zip(&bands) {
        let first = band * rows_each;
        for (row, line) in (first..).zip(values.chunks(width as usize)) {
            for (column, value) in (0_u32..).zip(line) {
                *warped.at_mut(column, row) = *value;
            }
        }
    }
    warped
}

/// What every row of one warp reads.
struct Job<'a> {
    input: &'a Plane<[f32; 4]>,
    origin: (i64, i64),
    field: &'a Field,
    scale: Option<&'a Plane<f32>>,
    x0: i64,
    y0: i64,
    width: u32,
    /// Picture pixels to a level pixel.
    unit: f64,
}

impl Job<'_> {
    /// The pixels of the output's rows from `first` to `end` (not taken), row after row.
    fn rows(&self, first: u32, end: u32) -> Vec<[f32; 4]> {
        let mut values =
            Vec::with_capacity(end.saturating_sub(first) as usize * self.width as usize);
        for row in first..end {
            for column in 0..self.width {
                values.push(self.pixel(column, row));
            }
        }
        values
    }

    /// The pixel at (column, row) of the output.
    fn pixel(&self, column: u32, row: u32) -> [f32; 4] {
        let point = [
            (self.x0 + i64::from(column)) as f64 + 0.5,
            (self.y0 + i64::from(row)) as f64 + 0.5,
        ];
        let displacement = self.field.at(point[0] * self.unit, point[1] * self.unit);
        let share = self.scale.map_or(1.0, |scale| {
            if column < scale.width && row < scale.height {
                f64::from(scale.at(column, row))
            } else {
                1.0
            }
        });
        let at = [
            point[0] + share * displacement[0] / self.unit,
            point[1] + share * displacement[1] / self.unit,
        ];
        bicubic(
            self.input,
            at[0] - self.origin.0 as f64 - 0.5,
            at[1] - self.origin.1 as f64 - 0.5,
        )
    }
}

/// `input` at (x, y) of its own pixels (pixel (i, j) at (i, j)), by the four by four pixels
/// about it weighed by Catmull–Rom, the edge pixels repeated beyond it; transparent for a point
/// that is not a number.
fn bicubic(input: &Plane<[f32; 4]>, x: f64, y: f64) -> [f32; 4] {
    if !x.is_finite() || !y.is_finite() {
        return [0.0; 4];
    }
    let (left, top) = (x.floor(), y.floor());
    let across = weights(x - left);
    let down = weights(y - top);
    let mut sum = [0.0_f64; 4];
    for (step_y, weight_y) in (-1_i64..).zip(down) {
        if weight_y == 0.0 {
            continue;
        }
        let row = clamped(top as i64 + step_y, input.height);
        for (step_x, weight_x) in (-1_i64..).zip(across) {
            if weight_x == 0.0 {
                continue;
            }
            let column = clamped(left as i64 + step_x, input.width);
            let weight = weight_x * weight_y;
            for (total, channel) in sum.iter_mut().zip(input.at(column, row)) {
                *total += weight * f64::from(channel);
            }
        }
    }
    [
        sum[0] as f32,
        sum[1] as f32,
        sum[2] as f32,
        (sum[3] as f32).clamp(0.0, 1.0),
    ]
}

/// The weights of the four samples about a point `t` (0 to 1) past the second of them, by
/// Catmull–Rom: (0, 1, 0, 0) at 0.
fn weights(t: f64) -> [f64; 4] {
    [
        ((-t + 2.0) * t - 1.0) * t * 0.5,
        f64::midpoint((3.0 * t - 5.0) * t * t, 2.0),
        ((-3.0 * t + 4.0) * t + 1.0) * t * 0.5,
        (t - 1.0) * t * t * 0.5,
    ]
}

/// `at` held within the `count` samples of an axis.
fn clamped(at: i64, count: u32) -> u32 {
    at.clamp(0, i64::from(count) - 1) as u32
}
