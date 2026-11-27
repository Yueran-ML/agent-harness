//! The longer legs of a reshape layer (§13.4.5, way A of the beauty research §2.5): the band of
//! rows of the upright picture from below the hips to the ankles is stretched, the rows above
//! it are left as they are, and those below it are shifted down by the rows that the picture
//! grows by. x is not changed. Nothing here makes a canvas: the stack stretches its composite
//! after zone L by these rows (§6.7).
//!
//! Along the band of length `L = y1 − y0`, the picture is stretched at the rate `s(y) = σ·b(y)`,
//! `b` 1 inside the band but for a smooth step of [`RAMP`]`·L` at each of its ends, inside it, so
//! that nothing above `y0` and nothing below `y1` (the feet) is stretched; σ is such that the
//! band grows by exactly [`grow`] rows, `round(0.12·v·L)`, the `grow()` of the model's reshape
//! layer. A row `y` of the picture is then at `y + σ·∫ b` of the grown picture, and the rows
//! table, for each row of the grown picture, the row of the picture it shows (`ysrc`, the
//! inverse, `∫ dy / (1 + s)` read along the grown rows).

use crate::falloff::smoothstep;

/// How much longer the band of the legs is made at a slider of 1 (`LEGS_LAMBDA` of the model).
pub const LAMBDA: f64 = 0.12;

/// The share of the band's length that each of its two ramps takes, inside the band.
pub const RAMP: f64 = 0.1;

/// The most rows a picture is grown by, over its height: a band beyond any picture's rows is
/// not let make an endless one.
const MOST: u32 = 4;

/// The rows of the grown upright picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Rows {
    /// For each row of the grown upright picture, the upright row of the picture that its centre
    /// shows, in rows of the picture (row j spans j to j + 1): increasing, the centre of row j
    /// (j + 0.5) above the band, `j + 0.5 − grow` below it.
    pub source: Vec<f64>,
    /// The rows added at the bottom of the upright picture.
    pub grow: u32,
}

impl Rows {
    /// The row of the picture (a position in rows) that position `grown_y` of the grown picture
    /// shows: the table read linearly between the centres of its rows, and beyond its first and
    /// last centres along its first and last steps.
    #[must_use]
    pub fn picture_of(&self, grown_y: f64) -> f64 {
        match self.source.len() {
            0 => grown_y,
            1 => self.source[0] + (grown_y - 0.5),
            count => {
                let position = grown_y - 0.5;
                let last = (count - 1) as f64;
                let below = position.floor().clamp(0.0, last - 1.0);
                let index = below as usize;
                let (from, to) = (self.source[index], self.source[index + 1]);
                from + (to - from) * (position - below)
            }
        }
    }

    /// The position of the grown picture that shows row position `picture_y` of the picture:
    /// the inverse of [`Rows::picture_of`].
    #[must_use]
    pub fn grown_of(&self, picture_y: f64) -> f64 {
        match self.source.len() {
            0 => picture_y,
            1 => picture_y - self.source[0] + 0.5,
            count => {
                let after = self.source.partition_point(|&row| row <= picture_y);
                let index = after.clamp(1, count - 1) - 1;
                let (from, to) = (self.source[index], self.source[index + 1]);
                let step = to - from;
                let share = if step > 0.0 {
                    (picture_y - from) / step
                } else {
                    0.0
                };
                index as f64 + share + 0.5
            }
        }
    }
}

/// The rows that the legs grow the upright picture by: `round(LAMBDA · legs · (y1 − y0))` of the
/// band `[y0, y1]` (upright rows) and the slider `legs` (0 to 1), 0 where that is not positive.
#[must_use]
pub fn grow(band: [f64; 2], legs: f64) -> u32 {
    let rows = (LAMBDA * legs * (band[1] - band[0])).round();
    if rows.is_nan() || rows <= 0.0 {
        0
    } else {
        rows.min(f64::from(u32::MAX)) as u32
    }
}

/// The rows of the grown upright picture of `upright_height` rows whose legs are stretched over
/// `band` (`[y0, y1]`, upright rows of the picture) by the slider `legs` (0 to 1): monotonic, the
/// identity above the band, shifted by [`grow`] below it. A band partly beyond the picture is
/// stretched where it lies in it, so that the picture still grows by `grow` rows; one wholly
/// beyond it stretches the whole picture evenly.
#[must_use]
pub fn rows(band: [f64; 2], legs: f64, upright_height: u32) -> Rows {
    let grow = grow(band, legs).min(upright_height.saturating_mul(MOST));
    let stretch = Stretch::of(band, grow, f64::from(upright_height));
    let total = upright_height.saturating_add(grow);
    let source = (0..total)
        .map(|row| stretch.picture_of(f64::from(row) + 0.5))
        .collect();
    Rows { source, grow }
}

/// A stretch of the rows of a picture: where a row of the picture goes in the grown picture.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    /// The band.
    start: f64,
    end: f64,
    /// The length of each ramp.
    ramp: f64,
    /// The rate σ.
    rate: f64,
    /// The integral of the band's weight up to the top of the picture.
    before: f64,
    /// The rows of the picture.
    height: f64,
    /// The rows grown by.
    grow: f64,
    /// Whether the band misses the picture, which is then stretched evenly.
    even: bool,
}

impl Stretch {
    fn of(band: [f64; 2], grow: u32, height: f64) -> Stretch {
        let [start, end] = band;
        let finite = start.is_finite() && end.is_finite() && end > start;
        let ramp = if finite { RAMP * (end - start) } else { 0.0 };
        let mut stretch = Stretch {
            start,
            end,
            ramp,
            rate: 0.0,
            before: 0.0,
            height,
            grow: f64::from(grow),
            even: false,
        };
        if grow == 0 {
            return stretch;
        }
        if finite {
            stretch.before = stretch.integral(0.0);
            let inside = stretch.integral(height) - stretch.before;
            if inside > 1e-9 {
                stretch.rate = stretch.grow / inside;
                return stretch;
            }
        }
        stretch.even = height > 0.0;
        stretch
    }

    /// The integral of the band's weight `b` from above the band down to row position `t`.
    fn integral(&self, t: f64) -> f64 {
        let ramp = self.ramp;
        let (rise, fall) = (self.start + ramp, self.end - ramp);
        if ramp <= 0.0 || t <= self.start {
            0.0
        } else if t < rise {
            let u = (t - self.start) / ramp;
            ramp * (u * u * u - 0.5 * u * u * u * u)
        } else if t <= fall {
            0.5 * ramp + (t - rise)
        } else if t < self.end {
            let u = (t - fall) / ramp;
            0.5 * ramp + (fall - rise) + ramp * (u - u * u * u + 0.5 * u * u * u * u)
        } else {
            (fall - rise) + ramp
        }
    }

    /// The weight `b` of the band at row position `t`.
    fn weight(&self, t: f64) -> f64 {
        let ramp = self.ramp;
        if ramp <= 0.0 {
            return 0.0;
        }
        smoothstep(self.start, self.start + ramp, t)
            * (1.0 - smoothstep(self.end - ramp, self.end, t))
    }

    /// Where row position `t` of the picture is in the grown picture.
    fn grown_of(&self, t: f64) -> f64 {
        if self.even {
            return if t <= 0.0 {
                t
            } else if t >= self.height {
                t + self.grow
            } else {
                t * (self.height + self.grow) / self.height
            };
        }
        if self.rate <= 0.0 {
            return t;
        }
        let held = t.clamp(0.0, self.height);
        t + self.rate * (self.integral(held) - self.before)
    }

    /// The row position of the picture that position `y` of the grown picture shows: the
    /// identity above the band, `y − grow` below it, and between, found by bisection on the
    /// increasing [`Stretch::grown_of`].
    fn picture_of(&self, y: f64) -> f64 {
        if self.grow <= 0.0 || (self.rate <= 0.0 && !self.even) {
            return y;
        }
        let (above, below) = if self.even {
            (0.0, self.height)
        } else {
            (
                self.start.clamp(0.0, self.height),
                self.end.clamp(0.0, self.height),
            )
        };
        if y <= above {
            return y;
        }
        if y >= below + self.grow {
            return y - self.grow;
        }
        let (mut low, mut high) = (y - self.grow, y);
        for _ in 0..64 {
            let middle = f64::midpoint(low, high);
            if self.grown_of(middle) < y {
                low = middle;
            } else {
                high = middle;
            }
        }
        f64::midpoint(low, high)
    }
}

/// Whether the rows of the upright rectangle `rect` (`[x, y, width, height]`) cross `band`: a
/// face there is stretched with the legs (`legs_faces`, §13.4.5).
#[must_use]
pub fn crosses(band: [f64; 2], rect: [f64; 4]) -> bool {
    let (top, bottom) = (rect[1], rect[1] + rect[3]);
    bottom > band[0] && top < band[1]
}

/// The rate of stretch of row position `t` of the picture, `s = σ·b`: how much taller a row
/// there becomes (0 above and below the band).
#[must_use]
pub fn rate(band: [f64; 2], legs: f64, upright_height: u32, t: f64) -> f64 {
    let grow = grow(band, legs).min(upright_height.saturating_mul(MOST));
    let stretch = Stretch::of(band, grow, f64::from(upright_height));
    if stretch.even {
        stretch.grow / stretch.height
    } else {
        stretch.rate * stretch.weight(t)
    }
}
