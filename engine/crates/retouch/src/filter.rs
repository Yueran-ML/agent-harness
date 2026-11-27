//! Filters of planes: the separable Gaussian, the box mean by summed areas, the guided filter of
//! He, Sun and Tang ("Guided Image Filtering", ECCV 2010), and bicubic resampling.
//!
//! The Gaussian and the resampling read beyond a plane's edge its nearest edge sample. The box
//! mean leaves out what is beyond the edge instead: its window is cut to the plane and divided
//! by what is left of it, as the guided filter takes its means.
//!
//! # The Gaussian
//!
//! Up to a σ of [`EXACT`] pixels it is the Gaussian itself: weights to [`REACH`] σ each side,
//! made to sum to 1, across every row and then down every column. Beyond that it is four box
//! means one after another, across and then down (Kovesi, "Fast Almost-Gaussian Filtering",
//! 2010): their widths are odd and chosen so that their variances add up to σ² as nearly as odd
//! widths can, and the cost of a sample no longer grows with σ (a smoothing layer's radius goes
//! up to 500 pixels of the picture). Either way a constant stays that constant and a plane's sum
//! is kept where nothing reaches its edges; [`gaussian_reach`] says how far a sample is read.

use crate::{same_size, Plane};

/// How far the Gaussian's own weights reach, in σ: the weights beyond are left out and the rest
/// made to sum to 1.
pub const REACH: f32 = 3.0;

/// The largest σ, in pixels, that the Gaussian is made of its own weights for; above it is four
/// box means.
pub const EXACT: f32 = 8.0;

/// The σ, in pixels, below which a Gaussian blurs nothing (the plane is given back as it is).
const SHARP: f32 = 1e-3;

/// How many box means make a Gaussian above [`EXACT`].
const BOXES: usize = 4;

/// The least the guided filter divides a variance by, where its ε is 0 or less.
const TINY: f32 = 1e-12;

/// The parameter of Keys' cubic: −½, Catmull and Rom's, which reproduces a quadratic.
const KEYS: f64 = -0.5;

/// A plane of samples of `f32` blurred by a Gaussian of `sigma` pixels, separably, its edges
/// read as the nearest edge sample.
#[must_use]
pub fn gaussian(plane: &Plane<f32>, sigma: f32) -> Plane<f32> {
    let data = blurred(
        &plane.data,
        plane.width as usize,
        plane.height as usize,
        1,
        sigma,
    );
    Plane {
        width: plane.width,
        height: plane.height,
        data,
    }
}

/// A plane of RGBA blurred by a Gaussian of `sigma` pixels, each channel alike (premultiplied
/// colours are blurred as they are, which is what blurring them means).
#[must_use]
pub fn gaussian_rgba(plane: &Plane<[f32; 4]>, sigma: f32) -> Plane<[f32; 4]> {
    let flat = blurred(
        plane.data.as_flattened(),
        plane.width as usize,
        plane.height as usize,
        4,
        sigma,
    );
    Plane {
        width: plane.width,
        height: plane.height,
        data: unflattened(&flat),
    }
}

/// How far, in pixels each way, [`gaussian`] of `sigma` reads about a sample: what a caller
/// that blurs part of a picture must have beyond it for the part to be as the whole is.
#[must_use]
pub fn gaussian_reach(sigma: f32) -> u32 {
    if sigma.is_nan() || sigma < SHARP {
        0
    } else if sigma <= EXACT {
        kernel_radius(sigma) as u32
    } else {
        box_widths(sigma)
            .iter()
            .map(|width| (width / 2) as u32)
            .sum()
    }
}

/// The mean of the samples of the square of side `2·radius + 1` about each sample, cut to the
/// plane (so that a sample near an edge is the mean of fewer), made from the plane's summed
/// areas in floats of 64 bits. A radius of 0 gives the plane back.
#[must_use]
pub fn box_mean(plane: &Plane<f32>, radius: u32) -> Plane<f32> {
    let (width, height) = (plane.width as usize, plane.height as usize);
    if radius == 0 || width == 0 || height == 0 {
        return plane.clone();
    }
    let sums = summed(&plane.data, width, height);
    let stride = width + 1;
    let r = radius as usize;
    let mut data = vec![0.0_f32; width * height];
    for (y, row) in data.chunks_exact_mut(width).enumerate() {
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(height));
        for (x, out) in row.iter_mut().enumerate() {
            let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(width));
            let sum = sums[y1 * stride + x1] - sums[y0 * stride + x1] - sums[y1 * stride + x0]
                + sums[y0 * stride + x0];
            *out = (sum / ((x1 - x0) * (y1 - y0)) as f64) as f32;
        }
    }
    Plane {
        width: plane.width,
        height: plane.height,
        data,
    }
}

/// The guided filter of `input` by `guide` (He, Sun and Tang): within each window of side
/// `2·radius + 1` the output is a linear function `a·guide + b` of the guide, fitted to the
/// input by least squares with `epsilon` holding `a` back, `a = cov(guide, input) / (ε +
/// var(guide))` and `b = mean(input) − a·mean(guide)`; each sample takes the means of the `a`
/// and `b` of the windows over it. It smooths where the guide is flat and keeps the guide's
/// edges where its variance is well above ε. Where the two planes are not of one size, `input`
/// is given back.
#[must_use]
pub fn guided(guide: &Plane<f32>, input: &Plane<f32>, radius: u32, epsilon: f32) -> Plane<f32> {
    if !same_size(guide, input) {
        return input.clone();
    }
    let mean_guide = box_mean(guide, radius);
    let mean_input = box_mean(input, radius);
    let squares = product(guide, guide);
    let products = product(guide, input);
    let mean_squares = box_mean(&squares, radius);
    let mean_products = box_mean(&products, radius);
    let n = guide.data.len();
    let mut a = vec![0.0_f32; n];
    let mut b = vec![0.0_f32; n];
    for (i, (slope, offset)) in a.iter_mut().zip(&mut b).enumerate() {
        let (mg, mi) = (mean_guide.data[i], mean_input.data[i]);
        let variance = (mean_squares.data[i] - mg * mg).max(0.0);
        let covariance = mean_products.data[i] - mg * mi;
        *slope = covariance / (variance + epsilon).max(TINY);
        *offset = mi - *slope * mg;
    }
    let mean_a = box_mean(&like(guide, a), radius);
    let mean_b = box_mean(&like(guide, b), radius);
    let data = guide
        .data
        .iter()
        .zip(&mean_a.data)
        .zip(&mean_b.data)
        .map(|((&g, &slope), &offset)| slope * g + offset)
        .collect();
    like(guide, data)
}

/// A plane of RGBA resampled to `width × height` by Keys' cubic (a = −½), separably, the
/// centres of the samples of both sizes laid over each other (sample i of the new size at
/// `(i + ½)·old/new − ½` of the old), the edges read as the nearest edge sample. Where it shrinks,
/// the cubic is widened by the ratio, so that it averages what it leaves out rather than skip it.
/// The alpha is held to 0..=1 (the cubic overshoots by a little at sharp edges); the colours are
/// kept as they come, values above 1 included.
#[must_use]
pub fn bicubic(plane: &Plane<[f32; 4]>, width: u32, height: u32) -> Plane<[f32; 4]> {
    let flat = resampled(
        plane.data.as_flattened(),
        (plane.width as usize, plane.height as usize),
        4,
        (width as usize, height as usize),
    );
    let mut data: Vec<[f32; 4]> = unflattened(&flat);
    for pixel in &mut data {
        pixel[3] = pixel[3].clamp(0.0, 1.0);
    }
    Plane {
        width,
        height,
        data,
    }
}

/// A plane of `f32` (a mask, a lightness) resampled to `width × height` as [`bicubic`] resamples,
/// nothing held.
#[must_use]
pub fn resample(plane: &Plane<f32>, width: u32, height: u32) -> Plane<f32> {
    let data = resampled(
        &plane.data,
        (plane.width as usize, plane.height as usize),
        1,
        (width as usize, height as usize),
    );
    Plane {
        width,
        height,
        data,
    }
}

/// A plane of the size of `plane` holding `data`.
fn like<T>(plane: &Plane<T>, data: Vec<f32>) -> Plane<f32> {
    Plane {
        width: plane.width,
        height: plane.height,
        data,
    }
}

/// The products of two planes of one size, sample by sample.
fn product(a: &Plane<f32>, b: &Plane<f32>) -> Plane<f32> {
    like(a, a.data.iter().zip(&b.data).map(|(x, y)| x * y).collect())
}

/// Samples of `N` channels from a flat run of them.
fn unflattened<const N: usize>(flat: &[f32]) -> Vec<[f32; N]> {
    flat.as_chunks::<N>().0.to_vec()
}

/// The summed areas of a plane, in floats of 64 bits, with a row and a column of zeros before
/// it: `sums[y · (width + 1) + x]` is the sum of the samples above and to the left of (x, y).
fn summed(data: &[f32], width: usize, height: usize) -> Vec<f64> {
    let stride = width + 1;
    let mut sums = vec![0.0_f64; stride * (height + 1)];
    for (y, row) in data.chunks_exact(width).take(height).enumerate() {
        let mut running = 0.0;
        for (x, &value) in row.iter().enumerate() {
            running += f64::from(value);
            sums[(y + 1) * stride + x + 1] = sums[y * stride + x + 1] + running;
        }
    }
    sums
}

/// The radius of the Gaussian's own weights for `sigma`: [`REACH`] σ, at least 1.
fn kernel_radius(sigma: f32) -> usize {
    (REACH * sigma).ceil().max(1.0) as usize
}

/// The weights of a Gaussian of `sigma` from its centre outward: the first at the centre, each
/// of the others on both sides; all of them together sum to 1.
fn kernel(sigma: f32) -> Vec<f32> {
    let radius = kernel_radius(sigma);
    let k = -0.5 / (f64::from(sigma) * f64::from(sigma));
    let weights: Vec<f64> = (0..=radius).map(|i| (k * (i * i) as f64).exp()).collect();
    let total = weights[0] + 2.0 * weights[1..].iter().sum::<f64>();
    weights
        .iter()
        .map(|weight| (weight / total) as f32)
        .collect()
}

/// The odd widths of the [`BOXES`] box means whose variances, `(w² − 1)/12` each, add up to σ²
/// as nearly as odd widths can (Kovesi 2010): some of the odd width just below the ideal one,
/// the rest of the odd width above it.
fn box_widths(sigma: f32) -> Vec<usize> {
    let n = BOXES as f64;
    let twelve = 12.0 * f64::from(sigma) * f64::from(sigma);
    let ideal = (twelve / n + 1.0).sqrt();
    let mut lower = (ideal.floor() as usize).max(1);
    if lower.is_multiple_of(2) {
        lower -= 1;
    }
    let wl = lower as f64;
    let below = ((twelve - n * wl * wl - 4.0 * n * wl - 3.0 * n) / (-4.0 * wl - 4.0)).round();
    let below = (below.max(0.0) as usize).min(BOXES);
    (0..BOXES)
        .map(|i| if i < below { lower } else { lower + 2 })
        .collect()
}

/// A flat plane of `channels` interleaved channels blurred by a Gaussian of `sigma` (see the
/// module's notes); given back as it is where `sigma` blurs nothing or the plane is empty or
/// not of its size.
fn blurred(data: &[f32], width: usize, height: usize, channels: usize, sigma: f32) -> Vec<f32> {
    let len = width * height * channels;
    if sigma.is_nan() || sigma < SHARP || len == 0 || data.len() != len {
        return data.to_vec();
    }
    if sigma <= EXACT {
        let weights = kernel(sigma);
        let across = across_by_weights(data, width, channels, &weights);
        down_by_weights(&across, width * channels, height, &weights)
    } else {
        let widths = box_widths(sigma);
        let mut out = data.to_vec();
        for &box_width in &widths {
            out = across_by_box(&out, width, channels, box_width / 2);
        }
        for &box_width in &widths {
            out = down_by_box(&out, width * channels, height, box_width / 2);
        }
        out
    }
}

/// A row of `channels` interleaved channels laid into `padded` with `radius` copies of its first
/// pixel before it and of its last after it.
fn pad(row: &[f32], channels: usize, radius: usize, padded: &mut [f32]) {
    let edge = radius * channels;
    let (first, last) = (&row[..channels], &row[row.len() - channels..]);
    for pixel in padded[..edge].chunks_exact_mut(channels) {
        pixel.copy_from_slice(first);
    }
    padded[edge..edge + row.len()].copy_from_slice(row);
    for pixel in padded[edge + row.len()..].chunks_exact_mut(channels) {
        pixel.copy_from_slice(last);
    }
}

/// Every row convolved with the symmetric `weights` (centre first), across.
fn across_by_weights(data: &[f32], width: usize, channels: usize, weights: &[f32]) -> Vec<f32> {
    let stride = width * channels;
    let radius = weights.len() - 1;
    let centre = radius * channels;
    let mut padded = vec![0.0_f32; stride + 2 * centre];
    let mut out = vec![0.0_f32; data.len()];
    for (row, dst) in data.chunks_exact(stride).zip(out.chunks_exact_mut(stride)) {
        pad(row, channels, radius, &mut padded);
        for (o, &value) in dst.iter_mut().zip(&padded[centre..centre + stride]) {
            *o = weights[0] * value;
        }
        for (k, &weight) in weights.iter().enumerate().skip(1) {
            let left = &padded[centre - k * channels..][..stride];
            let right = &padded[centre + k * channels..][..stride];
            for ((o, &l), &r) in dst.iter_mut().zip(left).zip(right) {
                *o += weight * (l + r);
            }
        }
    }
    out
}

/// Every column convolved with the symmetric `weights` (centre first), down, a row at a time;
/// rows beyond the edges are the edge rows.
fn down_by_weights(data: &[f32], stride: usize, height: usize, weights: &[f32]) -> Vec<f32> {
    let row = |y: usize| &data[y * stride..][..stride];
    let mut out = vec![0.0_f32; data.len()];
    for (y, dst) in out.chunks_exact_mut(stride).enumerate() {
        for (o, &value) in dst.iter_mut().zip(row(y)) {
            *o = weights[0] * value;
        }
        for (k, &weight) in weights.iter().enumerate().skip(1) {
            let (above, below) = (row(y.saturating_sub(k)), row((y + k).min(height - 1)));
            for ((o, &a), &b) in dst.iter_mut().zip(above).zip(below) {
                *o += weight * (a + b);
            }
        }
    }
    out
}

/// Every row the mean of the `2·radius + 1` samples about each (edges repeated outward), across,
/// by a running sum in floats of 64 bits.
fn across_by_box(data: &[f32], width: usize, channels: usize, radius: usize) -> Vec<f32> {
    let stride = width * channels;
    let span = 2 * radius + 1;
    let scale = 1.0 / span as f64;
    let mut padded = vec![0.0_f32; stride + 2 * radius * channels];
    let mut out = vec![0.0_f32; data.len()];
    for (row, dst) in data.chunks_exact(stride).zip(out.chunks_exact_mut(stride)) {
        pad(row, channels, radius, &mut padded);
        for channel in 0..channels {
            let at = |i: usize| f64::from(padded[i * channels + channel]);
            let mut sum: f64 = (0..span).map(at).sum();
            for (x, o) in dst.iter_mut().skip(channel).step_by(channels).enumerate() {
                *o = (sum * scale) as f32;
                if x + 1 < width {
                    sum += at(x + span) - at(x);
                }
            }
        }
    }
    out
}

/// Every column the mean of the `2·radius + 1` samples about each (edge rows repeated outward),
/// down, by running sums of whole rows in floats of 64 bits.
fn down_by_box(data: &[f32], stride: usize, height: usize, radius: usize) -> Vec<f32> {
    let row = |y: i64| {
        let y = y.clamp(0, height as i64 - 1) as usize;
        &data[y * stride..][..stride]
    };
    let scale = 1.0 / (2 * radius + 1) as f64;
    let r = radius as i64;
    let mut sums = vec![0.0_f64; stride];
    for k in -r..=r {
        for (sum, &value) in sums.iter_mut().zip(row(k)) {
            *sum += f64::from(value);
        }
    }
    let mut out = vec![0.0_f32; data.len()];
    for (y, dst) in out.chunks_exact_mut(stride).enumerate() {
        for (o, &sum) in dst.iter_mut().zip(&sums) {
            *o = (sum * scale) as f32;
        }
        let y = y as i64;
        for ((sum, &leaving), &coming) in sums.iter_mut().zip(row(y - r)).zip(row(y + r + 1)) {
            *sum += f64::from(coming) - f64::from(leaving);
        }
    }
    out
}

/// Keys' cubic at `t`, zero from |t| = 2 on.
fn keys(t: f64) -> f64 {
    let t = t.abs();
    if t < 1.0 {
        ((KEYS + 2.0) * t - (KEYS + 3.0)) * t * t + 1.0
    } else if t < 2.0 {
        ((KEYS * t - 5.0 * KEYS) * t + 8.0 * KEYS) * t - 4.0 * KEYS
    } else {
        0.0
    }
}

/// For each of the `target` samples of a side, the samples of the `source` side it is made of
/// (the nearest edge sample beyond an edge) and their weights, which sum to 1.
fn taps(source: usize, target: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = source as f64 / target as f64;
    let widen = scale.max(1.0);
    let reach = 2.0 * widen;
    let last = source as i64 - 1;
    (0..target)
        .map(|i| {
            let centre = (i as f64 + 0.5) * scale - 0.5;
            let first = (centre - reach).floor() as i64 + 1;
            let end = (centre + reach).ceil() as i64;
            let mut weighed: Vec<(usize, f64)> = (first..end)
                .map(|j| (j.clamp(0, last) as usize, keys((j as f64 - centre) / widen)))
                .filter(|&(_, weight)| weight != 0.0)
                .collect();
            let total: f64 = weighed.iter().map(|&(_, weight)| weight).sum();
            if total == 0.0 {
                weighed = vec![(centre.round().clamp(0.0, last as f64) as usize, 1.0)];
            } else {
                for (_, weight) in &mut weighed {
                    *weight /= total;
                }
            }
            weighed
                .into_iter()
                .map(|(at, weight)| (at, weight as f32))
                .collect()
        })
        .collect()
}

/// A flat plane of `channels` interleaved channels and of `size` (width, height) resampled to
/// `target` by [`taps`], across and then down; empty where the target is, zeros where the
/// source is (or is not of its size).
fn resampled(
    data: &[f32],
    size: (usize, usize),
    channels: usize,
    target: (usize, usize),
) -> Vec<f32> {
    let ((width, height), (to_width, to_height)) = (size, target);
    if to_width == 0 || to_height == 0 {
        return Vec::new();
    }
    if width == 0 || height == 0 || data.len() != width * height * channels {
        return vec![0.0; to_width * to_height * channels];
    }
    let across = taps(width, to_width);
    let down = taps(height, to_height);
    let wide_stride = to_width * channels;
    let mut wide = vec![0.0_f32; wide_stride * height];
    for (row, dst) in data
        .chunks_exact(width * channels)
        .zip(wide.chunks_exact_mut(wide_stride))
    {
        for (weights, sample) in across.iter().zip(dst.chunks_exact_mut(channels)) {
            for &(at, weight) in weights {
                for (o, &value) in sample.iter_mut().zip(&row[at * channels..][..channels]) {
                    *o += weight * value;
                }
            }
        }
    }
    let mut out = vec![0.0_f32; wide_stride * to_height];
    for (weights, dst) in down.iter().zip(out.chunks_exact_mut(wide_stride)) {
        for &(at, weight) in weights {
            for (o, &value) in dst.iter_mut().zip(&wide[at * wide_stride..][..wide_stride]) {
                *o += weight * value;
            }
        }
    }
    out
}
