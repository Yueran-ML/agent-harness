//! The parts of healing (spec §9.2) and of spot healing's proximity match (§9.3) that work on
//! pixels alone, for the server's `photo/retouch.rs` and the tools.
//!
//! Healing lays a source S over the destination D within a mask M and corrects it by g, the
//! solution of Laplace's equation inside M that is D − S on M's boundary: the result S + g has
//! D's colour at the seam and S's texture inside. This module makes S ([`shifted`]), the problem
//! of g ([`boundary_problem`]: its values and which of them are known, what
//! `clavilux_compose::poisson` solves), and lays S + g into D ([`laid`]).
//!
//! M is the soft mask of a stroke: a pixel is in it where it is not 0, and S + g is laid in by
//! its value, so that the brush's soft edge stays soft.

use std::f64::consts::PI;

use crate::{distance_squared, same_size, Plane};

/// The lengths of the offsets that the proximity match tries, in the hole's radius.
pub const RING: [f64; 2] = [1.5, 3.0];

/// The band about the hole that the proximity match compares is half the hole's radius wide,
/// within these (pixels).
pub const BAND: [f64; 2] = [2.0, 8.0];

/// Offsets are tried one pixel apart while the hole's radius is at most this; beyond, at a
/// stride of its radius over this, and then one pixel apart about the best of those.
pub const DENSE: f64 = 16.0;

/// The most pixels of the band compared for one offset: a larger band is taken evenly.
pub const SAMPLES: usize = 4096;

/// The source S of a healing stroke over `rect` (`[x0, y0, x1, y1]`, exclusive at the end, in
/// the pixels of `source`): pixel (x, y) of the rectangle is `source` at (x, y) less `offset`
/// (the destination less the source, §9.2's Δ), the nearest edge pixel beyond its edges. Of
/// the rectangle's size; empty where the rectangle is, and transparent where `source` is.
#[must_use]
pub fn shifted(source: &Plane<[f32; 4]>, offset: (i64, i64), rect: [i64; 4]) -> Plane<[f32; 4]> {
    let [x0, y0, x1, y1] = rect;
    let (width, height) = ((x1 - x0).max(0), (y1 - y0).max(0));
    let count = (width * height) as usize;
    let mut data = Vec::with_capacity(count);
    if source.width == 0 || source.height == 0 {
        data.resize(count, [0.0; 4]);
    } else {
        let (last_x, last_y) = (i64::from(source.width) - 1, i64::from(source.height) - 1);
        let stride = source.width as usize;
        for y in y0..y0 + height {
            let row = &source.data[(y - offset.1).clamp(0, last_y) as usize * stride..][..stride];
            for x in x0..x0 + width {
                data.push(row[(x - offset.0).clamp(0, last_x) as usize]);
            }
        }
    }
    Plane {
        width: width as u32,
        height: height as u32,
        data,
    }
}

/// The problem of the Laplace correction g of `src` laid into `dest` within `mask` (§9.2), all
/// three of one size: the values of g and which of them are known, as
/// `clavilux_compose::poisson::Problem` takes them. Inside the mask (not 0) g is unknown
/// (known 0) and starts at 0; everywhere else it is known (1) and is `dest − src`, so that the
/// ring about the hole holds g's boundary values and nothing outside it is solved. Where the
/// sizes differ, everything is known and g is 0: no correction.
#[must_use]
pub fn boundary_problem(
    dest: &Plane<[f32; 4]>,
    src: &Plane<[f32; 4]>,
    mask: &Plane<u8>,
) -> (Vec<[f32; 4]>, Vec<u8>) {
    let n = dest.data.len();
    if !same_size(dest, src) || !same_size(dest, mask) {
        return (vec![[0.0; 4]; n], vec![1; n]);
    }
    dest.data
        .iter()
        .zip(&src.data)
        .zip(&mask.data)
        .map(|((d, s), &m)| -> ([f32; 4], u8) {
            if m == 0 {
                ([d[0] - s[0], d[1] - s[1], d[2] - s[2], d[3] - s[3]], 1)
            } else {
                ([0.0; 4], 0)
            }
        })
        .unzip()
}

/// `source` corrected by `correction` (g, made harmonic from [`boundary_problem`]) laid into
/// `dest` by `mask`: each pixel `(1 − m)·D + m·(S + g)` with m the mask over 255, so D itself
/// where the mask is 0 and S + g itself where it is 255. `dest` as it is where the sizes differ.
#[must_use]
pub fn laid(
    dest: &Plane<[f32; 4]>,
    source: &Plane<[f32; 4]>,
    correction: &[[f32; 4]],
    mask: &Plane<u8>,
) -> Plane<[f32; 4]> {
    if !same_size(dest, source) || !same_size(dest, mask) || correction.len() != dest.data.len() {
        return dest.clone();
    }
    let data = dest
        .data
        .iter()
        .zip(&source.data)
        .zip(correction)
        .zip(&mask.data)
        .map(|(((d, s), g), &m)| {
            if m == 0 {
                return *d;
            }
            let k = f32::from(m) / 255.0;
            std::array::from_fn(|c| (1.0 - k) * d[c] + k * (s[c] + g[c]))
        })
        .collect();
    Plane {
        width: dest.width,
        height: dest.height,
        data,
    }
}

/// The proximity match of spot healing (§9.3): the offset Δ (the destination less the source,
/// as [`shifted`] takes it) whose source fits best about the hole of `mask` (not 0) in `rgba`,
/// both of one size. The hole's radius R is that of a disc of its area; the offsets tried are
/// the whole ones of length 1.5 R to 3 R ([`RING`]), whose source of the hole and of the band
/// about it lies within the plane, and whose source of the hole does not fall into the hole
/// (where none does, that is let go); the best has the least sum of squared differences between
/// the band about the hole (the pixels within half R of it, [`BAND`]) and its source. The first
/// of equals, row by row; (0, 0) where no offset fits within the plane or there is no hole.
#[must_use]
pub fn proximity_offset(rgba: &Plane<[f32; 4]>, mask: &Plane<u8>) -> (i64, i64) {
    if !same_size(rgba, mask) {
        return (0, 0);
    }
    let (width, height) = (rgba.width as usize, rgba.height as usize);
    let hole: Vec<bool> = mask.data.iter().map(|&value| value != 0).collect();
    let pixels: Vec<usize> = hole
        .iter()
        .enumerate()
        .filter_map(|(i, &inside)| inside.then_some(i))
        .collect();
    if pixels.is_empty() {
        return (0, 0);
    }
    let radius = (pixels.len() as f64 / PI).sqrt();
    let band_width = (0.5 * radius).clamp(BAND[0], BAND[1]);
    let within = (band_width * band_width) as f32;
    let band: Vec<usize> = distance_squared(&hole, width, height)
        .iter()
        .enumerate()
        .filter_map(|(i, &d)| (d > 0.0 && d <= within).then_some(i))
        .collect();
    let step = band.len().div_ceil(SAMPLES).max(1);
    let compared = band.iter().step_by(step).copied().collect();
    let search = Proximity::new(rgba, &hole, &pixels, &band, compared, radius);
    search
        .best(false)
        .or_else(|| search.best(true))
        .unwrap_or((0, 0))
}

/// What the proximity match compares.
struct Proximity<'a> {
    rgba: &'a Plane<[f32; 4]>,
    hole: &'a [bool],
    /// The pixels of the hole.
    pixels: &'a [usize],
    /// The pixels of the band that are compared.
    compared: Vec<usize>,
    /// The bounds of the hole and its band: [x0, y0, x1, y1), exclusive at the end.
    bounds: [i64; 4],
    /// The radius of a disc of the hole's area.
    radius: f64,
    /// How far the hole's farthest pixel is from its centre, with half a pixel more.
    farthest: f64,
}

impl<'a> Proximity<'a> {
    fn new(
        rgba: &'a Plane<[f32; 4]>,
        hole: &'a [bool],
        pixels: &'a [usize],
        band: &[usize],
        compared: Vec<usize>,
        radius: f64,
    ) -> Proximity<'a> {
        let width = rgba.width as usize;
        let place = |p: usize| ((p % width) as i64, (p / width) as i64);
        let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        for &p in pixels.iter().chain(band) {
            let (x, y) = place(p);
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x + 1),
                bounds[3].max(y + 1),
            ];
        }
        let n = pixels.len() as f64;
        let (cx, cy) = pixels.iter().fold((0.0, 0.0), |(sx, sy), &p| {
            let (x, y) = place(p);
            (sx + x as f64 / n, sy + y as f64 / n)
        });
        let farthest = pixels
            .iter()
            .map(|&p| {
                let (x, y) = place(p);
                (x as f64 - cx).hypot(y as f64 - cy)
            })
            .fold(0.0, f64::max)
            + 0.5;
        Proximity {
            rgba,
            hole,
            pixels,
            compared,
            bounds,
            radius,
            farthest,
        }
    }

    /// The best offset of the ring; with `overlap`, also of those whose source of the hole
    /// falls into it.
    fn best(&self, overlap: bool) -> Option<(i64, i64)> {
        let lengths = [RING[0] * self.radius, RING[1] * self.radius];
        let stride = ((self.radius / DENSE).ceil() as i64).max(1);
        let reach = lengths[1].floor() as i64;
        let mut best: Option<(f64, (i64, i64))> = None;
        let axis = |start: i64, end: i64| {
            let mut steps = vec![start, end];
            for n in (0..=reach).step_by(stride as usize) {
                if n <= end {
                    steps.push(n);
                }
                if -n >= start {
                    steps.push(-n);
                }
            }
            steps.sort_unstable();
            steps.dedup();
            steps
        };
        let [x0, y0, x1, y1] = self.bounds;
        let xs = axis(x1 - i64::from(self.rgba.width), x0);
        for dy in axis(y1 - i64::from(self.rgba.height), y0) {
            for &dx in &xs {
                self.consider((dx, dy), lengths, overlap, &mut best);
            }
        }
        if stride > 1 {
            if let Some((_, (bx, by))) = best {
                for dy in by - stride + 1..by + stride {
                    for dx in bx - stride + 1..bx + stride {
                        self.consider((dx, dy), lengths, overlap, &mut best);
                    }
                }
            }
        }
        best.map(|(_, offset)| offset)
    }

    /// `best` made `offset` where it is of the ring, fits and matches the band better.
    fn consider(
        &self,
        offset: (i64, i64),
        lengths: [f64; 2],
        overlap: bool,
        best: &mut Option<(f64, (i64, i64))>,
    ) {
        let length = (offset.0 as f64).hypot(offset.1 as f64);
        if !(lengths[0]..=lengths[1]).contains(&length) {
            return;
        }
        let (width, height) = (i64::from(self.rgba.width), i64::from(self.rgba.height));
        let [x0, y0, x1, y1] = self.bounds;
        if x0 - offset.0 < 0 || y0 - offset.1 < 0 || x1 - offset.0 > width || y1 - offset.1 > height
        {
            return;
        }
        let shift = offset.1 * width + offset.0;
        let source = |p: usize| (p as i64 - shift) as usize;
        if !overlap
            && length <= 2.0 * self.farthest
            && self.pixels.iter().any(|&p| self.hole[source(p)])
        {
            return;
        }
        let bound = best.map_or(f64::INFINITY, |(ssd, _)| ssd);
        let mut ssd = 0.0;
        for &p in &self.compared {
            let (a, b) = (self.rgba.data[p], self.rgba.data[source(p)]);
            ssd += (0..4).map(|c| f64::from(a[c] - b[c]).powi(2)).sum::<f64>();
            if ssd >= bound {
                return;
            }
        }
        *best = Some((ssd, offset));
    }
}
