//! Exemplar-based inpainting after Criminisi, Pérez and Toyama ("Region Filling and Object
//! Removal by Exemplar-Based Image Inpainting", IEEE Transactions on Image Processing 13 (9),
//! 2004), written from the paper: what the content-aware spot healing and the `fill` job fill a
//! hole with (spec §9.3, §9.5), patches of what lies about it, in an order that carries edges
//! into the hole before flat parts.
//!
//! The hole is filled from its front inward, a patch at a time:
//!
//! 1. Each pixel of the front (a pixel of the hole beside a known one) has the priority
//!    `P = C · D`. C, its confidence, is the sum of the confidences of the known pixels of the
//!    patch about it over the patch's area within the plane: 1 for a pixel known from the start,
//!    and for a filled one the confidence of the patch that filled it. D, the data term, is how
//!    strongly an edge runs into the hole there: the isophote (the gradient of the luma turned a
//!    quarter) of the known part of the patch where the gradient is strongest, along the
//!    front's normal, with [`DATA_FLOOR`] added so that a flat part is filled by confidence alone.
//! 2. The patch about the front pixel of the highest priority is matched against the patches
//!    whose centres lie within the search window about it and that lay wholly outside the hole
//!    at the start: the one of the least sum of squared differences over the known pixels of
//!    the patch (all four channels) is its exemplar. A window wider than [`GRID`] centres is
//!    tried at a stride first, then one pixel apart about the best of those. Where the window
//!    has no such patch the whole plane is searched, and where the plane has none the front
//!    pixel is the mean of the known pixels beside it.
//! 3. The pixels of the patch still unknown are copied from the exemplar and take the patch's
//!    confidence; the front and its priorities are made again about it.
//!
//! Ties go to the first in the order of the plane's samples, so that a fill is the same at
//! every run. `cancel` is asked before every patch. Filling a large hole at a smaller scale and
//! resampling it back (§9.3's 384 pixels, §9.5's 512) is the caller's.

use std::collections::BTreeSet;

use crate::{luma, same_size, Plane};

/// What is added to the data term, so that a flat part of the front is filled by confidence.
pub const DATA_FLOOR: f32 = 1e-3;

/// The most centres of exemplars tried each way at a stride, before those about the best.
pub const GRID: usize = 64;

/// `rgba` with its hole filled: `hole` (of its size) holds the pixels to fill where it is not 0.
/// A patch is `patch` pixels a side (odd: an even one is one more; at least 3); exemplars are
/// sought among the patches whose centres lie within the square of side `window` about the
/// patch being filled (the caller gives 3 × the longer side of the hole's bounding box, §9.3).
/// Every pixel outside the hole is given back as it was. None where `cancel` said so; the plane
/// as it is where `hole` is not of its size or nothing of it is known.
#[must_use]
pub fn criminisi(
    rgba: &Plane<[f32; 4]>,
    hole: &Plane<u8>,
    patch: u32,
    window: u32,
    cancel: &dyn Fn() -> bool,
) -> Option<Plane<[f32; 4]>> {
    if !same_size(rgba, hole) || rgba.data.is_empty() {
        return Some(rgba.clone());
    }
    let half = (patch / 2).max(1) as usize;
    let reach = (window / 2) as usize;
    let mut fill = Fill::new(rgba, hole, half);
    let whole = fill.width.max(fill.height);
    while fill.left > 0 {
        if cancel() {
            return None;
        }
        let Some(at) = fill.target() else {
            break;
        };
        let found = fill
            .exemplar(at, reach.max(half + 1))
            .or_else(|| fill.exemplar(at, whole));
        if let Some(centre) = found {
            fill.copy(at, centre);
        } else {
            fill.average(at);
        }
    }
    Some(Plane {
        width: rgba.width,
        height: rgba.height,
        data: fill.pixels,
    })
}

/// The state of a fill.
struct Fill {
    width: usize,
    height: usize,
    /// Half the side of a patch, whose side is `2·half + 1`.
    half: usize,
    pixels: Vec<[f32; 4]>,
    luma: Vec<f32>,
    unknown: Vec<bool>,
    confidence: Vec<f32>,
    /// Where an exemplar's centre may be: its patch lies within the plane and wholly outside the
    /// hole as it was at the start.
    exemplars: Vec<bool>,
    /// The pixels of the front, in the order of the plane.
    front: BTreeSet<usize>,
    /// The priority of each pixel of the front.
    priority: Vec<f32>,
    /// How many pixels of the hole are still unknown.
    left: usize,
}

impl Fill {
    fn new(rgba: &Plane<[f32; 4]>, hole: &Plane<u8>, half: usize) -> Fill {
        let (width, height) = (rgba.width as usize, rgba.height as usize);
        let unknown: Vec<bool> = hole.data.iter().map(|&value| value != 0).collect();
        let confidence = unknown
            .iter()
            .map(|&missing| if missing { 0.0 } else { 1.0 })
            .collect();
        let exemplars = exemplars(&unknown, width, height, half);
        let left = unknown.iter().filter(|&&missing| missing).count();
        let mut fill = Fill {
            width,
            height,
            half,
            pixels: rgba.data.clone(),
            luma: rgba.data.iter().copied().map(luma).collect(),
            unknown,
            confidence,
            exemplars,
            front: BTreeSet::new(),
            priority: vec![0.0; width * height],
            left,
        };
        fill.refresh(0, 0, width, height);
        fill
    }

    /// The patch about (x, y), cut to the plane: [x0, x1) × [y0, y1).
    fn span(&self, x: usize, y: usize) -> (usize, usize, usize, usize) {
        (
            x.saturating_sub(self.half),
            y.saturating_sub(self.half),
            (x + self.half + 1).min(self.width),
            (y + self.half + 1).min(self.height),
        )
    }

    /// The front and its priorities made again over [x0, x1) × [y0, y1).
    fn refresh(&mut self, x0: usize, y0: usize, x1: usize, y1: usize) {
        for y in y0..y1 {
            for x in x0..x1 {
                let at = y * self.width + x;
                if self.unknown[at] && self.beside_known(x, y) {
                    self.priority[at] = self.priority_at(x, y);
                    self.front.insert(at);
                } else {
                    self.front.remove(&at);
                }
            }
        }
    }

    /// The front and its priorities made again about (x, y), as far as a patch filled there can
    /// change them: a priority reads a patch and the gradients one pixel beyond it.
    fn refresh_about(&mut self, x: usize, y: usize) {
        let reach = 2 * self.half + 2;
        self.refresh(
            x.saturating_sub(reach),
            y.saturating_sub(reach),
            (x + reach + 1).min(self.width),
            (y + reach + 1).min(self.height),
        );
    }

    /// Whether one of the four pixels beside (x, y) is known.
    fn beside_known(&self, x: usize, y: usize) -> bool {
        let at = y * self.width + x;
        (x > 0 && !self.unknown[at - 1])
            || (x + 1 < self.width && !self.unknown[at + 1])
            || (y > 0 && !self.unknown[at - self.width])
            || (y + 1 < self.height && !self.unknown[at + self.width])
    }

    /// The confidence of the patch about (x, y): the confidences of its pixels (0 where unknown)
    /// over its area within the plane.
    fn confidence_of(&self, x: usize, y: usize) -> f32 {
        let (x0, y0, x1, y1) = self.span(x, y);
        let sum: f32 = (y0..y1)
            .map(|qy| {
                self.confidence[qy * self.width + x0..qy * self.width + x1]
                    .iter()
                    .sum::<f32>()
            })
            .sum();
        sum / ((x1 - x0) * (y1 - y0)) as f32
    }

    /// The gradient of the luma at (x, y) by central differences, where it and the four pixels
    /// beside it are known.
    fn gradient(&self, x: usize, y: usize) -> Option<[f32; 2]> {
        if x == 0 || y == 0 || x + 1 >= self.width || y + 1 >= self.height {
            return None;
        }
        let (at, w) = (y * self.width + x, self.width);
        if [at, at - 1, at + 1, at - w, at + w]
            .iter()
            .any(|&q| self.unknown[q])
        {
            return None;
        }
        Some([
            0.5 * (self.luma[at + 1] - self.luma[at - 1]),
            0.5 * (self.luma[at + w] - self.luma[at - w]),
        ])
    }

    /// The unit normal of the front at (x, y): the gradient of what is known (1) and not (0) by
    /// Sobel's weights, the plane's edges repeated outward; none where it is flat.
    fn normal(&self, x: usize, y: usize) -> [f32; 2] {
        let known = |dx: i64, dy: i64| {
            let qx = (x as i64 + dx).clamp(0, self.width as i64 - 1) as usize;
            let qy = (y as i64 + dy).clamp(0, self.height as i64 - 1) as usize;
            if self.unknown[qy * self.width + qx] {
                0.0_f32
            } else {
                1.0
            }
        };
        let across = known(1, -1) + 2.0 * known(1, 0) + known(1, 1)
            - known(-1, -1)
            - 2.0 * known(-1, 0)
            - known(-1, 1);
        let down = known(-1, 1) + 2.0 * known(0, 1) + known(1, 1)
            - known(-1, -1)
            - 2.0 * known(0, -1)
            - known(1, -1);
        let length = across.hypot(down);
        if length > 0.0 {
            [across / length, down / length]
        } else {
            [0.0; 2]
        }
    }

    /// The priority `C · D` of the front pixel (x, y).
    fn priority_at(&self, x: usize, y: usize) -> f32 {
        let (x0, y0, x1, y1) = self.span(x, y);
        let mut strongest = [0.0_f32; 2];
        let mut most = 0.0_f32;
        for qy in y0..y1 {
            for qx in x0..x1 {
                if let Some(gradient) = self.gradient(qx, qy) {
                    let size = gradient[0] * gradient[0] + gradient[1] * gradient[1];
                    if size > most {
                        most = size;
                        strongest = gradient;
                    }
                }
            }
        }
        let normal = self.normal(x, y);
        // The isophote is the gradient turned a quarter, (−gy, gx).
        let data = (-strongest[1] * normal[0] + strongest[0] * normal[1]).abs() + DATA_FLOOR;
        self.confidence_of(x, y) * data
    }

    /// The front pixel of the highest priority, the first of equals.
    fn target(&self) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for &at in &self.front {
            let priority = self.priority[at];
            if best.is_none_or(|(_, most)| priority > most) {
                best = Some((at, priority));
            }
        }
        best.map(|(at, _)| at)
    }

    /// The known pixels of the patch about (x, y), each with its step from (x, y) in the
    /// plane's samples.
    fn known_about(&self, x: usize, y: usize) -> Vec<(usize, isize)> {
        let (x0, y0, x1, y1) = self.span(x, y);
        let at = (y * self.width + x) as isize;
        let mut known = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for qy in y0..y1 {
            for qx in x0..x1 {
                let q = qy * self.width + qx;
                if !self.unknown[q] {
                    known.push((q, q as isize - at));
                }
            }
        }
        known
    }

    /// The centre of the exemplar of the patch about `at`, among the centres within `reach` of
    /// it each way; none where no exemplar is there.
    fn exemplar(&self, at: usize, reach: usize) -> Option<usize> {
        let half = self.half;
        if self.width <= 2 * half || self.height <= 2 * half {
            return None;
        }
        let (x, y) = (at % self.width, at / self.width);
        let (low_x, high_x) = (
            x.saturating_sub(reach).max(half),
            (x + reach).min(self.width - 1 - half),
        );
        let (low_y, high_y) = (
            y.saturating_sub(reach).max(half),
            (y + reach).min(self.height - 1 - half),
        );
        if low_x > high_x || low_y > high_y {
            return None;
        }
        let known = self.known_about(x, y);
        let stride = (high_x - low_x + 1)
            .max(high_y - low_y + 1)
            .div_ceil(GRID)
            .max(1);
        let mut best = None;
        for cy in (low_y..=high_y).step_by(stride) {
            for cx in (low_x..=high_x).step_by(stride) {
                self.try_exemplar(&known, cy * self.width + cx, &mut best);
            }
        }
        if stride > 1 {
            if let Some((_, centre)) = best {
                let (bx, by) = (centre % self.width, centre / self.width);
                let (from_x, to_x) = (
                    bx.saturating_sub(stride - 1).max(low_x),
                    (bx + stride - 1).min(high_x),
                );
                let (from_y, to_y) = (
                    by.saturating_sub(stride - 1).max(low_y),
                    (by + stride - 1).min(high_y),
                );
                for cy in from_y..=to_y {
                    for cx in from_x..=to_x {
                        self.try_exemplar(&known, cy * self.width + cx, &mut best);
                    }
                }
            }
        }
        best.map(|(_, centre)| centre)
    }

    /// `best` (the least sum of squared differences and its centre) made the patch about
    /// `centre` where that may be an exemplar and matches the `known` pixels better.
    fn try_exemplar(
        &self,
        known: &[(usize, isize)],
        centre: usize,
        best: &mut Option<(f32, usize)>,
    ) {
        if !self.exemplars[centre] {
            return;
        }
        let bound = best.map_or(f32::INFINITY, |(ssd, _)| ssd);
        let mut ssd = 0.0;
        for &(q, step) in known {
            let (p, e) = (
                self.pixels[q],
                self.pixels[centre.wrapping_add_signed(step)],
            );
            ssd += (p[0] - e[0]).powi(2)
                + (p[1] - e[1]).powi(2)
                + (p[2] - e[2]).powi(2)
                + (p[3] - e[3]).powi(2);
            if ssd >= bound {
                return;
            }
        }
        *best = Some((ssd, centre));
    }

    /// The unknown pixels of the patch about `at` copied from the patch about `centre`.
    fn copy(&mut self, at: usize, centre: usize) {
        let (x, y) = (at % self.width, at / self.width);
        let confidence = self.confidence_of(x, y);
        let (x0, y0, x1, y1) = self.span(x, y);
        for qy in y0..y1 {
            for qx in x0..x1 {
                let q = qy * self.width + qx;
                if !self.unknown[q] {
                    continue;
                }
                let source = centre + q - at;
                self.pixels[q] = self.pixels[source];
                self.luma[q] = self.luma[source];
                self.confidence[q] = confidence;
                self.unknown[q] = false;
                self.left -= 1;
            }
        }
        self.refresh_about(x, y);
    }

    /// The front pixel `at` made the mean of the known pixels about it, where no exemplar is.
    fn average(&mut self, at: usize) {
        let (x, y) = (at % self.width, at / self.width);
        let mut sum = [0.0_f32; 4];
        let mut count = 0.0_f32;
        for qy in y.saturating_sub(1)..(y + 2).min(self.height) {
            for qx in x.saturating_sub(1)..(x + 2).min(self.width) {
                let q = qy * self.width + qx;
                if !self.unknown[q] {
                    for (total, value) in sum.iter_mut().zip(self.pixels[q]) {
                        *total += value;
                    }
                    count += 1.0;
                }
            }
        }
        if count > 0.0 {
            self.pixels[at] = sum.map(|total| total / count);
        }
        self.luma[at] = luma(self.pixels[at]);
        self.confidence[at] = self.confidence_of(x, y);
        self.unknown[at] = false;
        self.left -= 1;
        self.refresh_about(x, y);
    }
}

/// Where a patch of side `2·half + 1` about a pixel lies within the plane and wholly outside
/// the hole: by the summed areas of the hole.
fn exemplars(unknown: &[bool], width: usize, height: usize, half: usize) -> Vec<bool> {
    let mut out = vec![false; width * height];
    if width <= 2 * half || height <= 2 * half {
        return out;
    }
    let stride = width + 1;
    let mut sums = vec![0_u32; stride * (height + 1)];
    for (y, row) in unknown.chunks_exact(width).take(height).enumerate() {
        let mut running = 0;
        for (x, &inside) in row.iter().enumerate() {
            running += u32::from(inside);
            sums[(y + 1) * stride + x + 1] = sums[y * stride + x + 1] + running;
        }
    }
    for y in half..height - half {
        for x in half..width - half {
            let (x0, y0, x1, y1) = (x - half, y - half, x + half + 1, y + half + 1);
            let count = sums[y1 * stride + x1] + sums[y0 * stride + x0]
                - sums[y0 * stride + x1]
                - sums[y1 * stride + x0];
            out[y * width + x] = count == 0;
        }
    }
    out
}
