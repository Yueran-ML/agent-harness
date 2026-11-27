//! The mathematics of retouching photographs, on the processor: what the healing, spot healing,
//! patch, content-aware fill and red eye tools of the Photo page do to pixels, what a smoothing
//! layer does, and the items of the beauty layer.
//!
//! Nothing here reads a file, draws on the card or knows a project. Every function takes planes
//! of samples ([`Plane`], the type of `columbina_pixels` that the server and the warping share)
//! and gives planes or changes one in place; every one is pure and deterministic: the same planes
//! and numbers give the same result to the bit, on one thread, in a fixed order.
//!
//! - [`oklab`]: linear Rec.2020 to `OKLab` and back, the space that smoothing and the beauty
//!   items work in.
//! - [`filter`]: the separable Gaussian, the box mean by summed areas, the guided filter, and
//!   bicubic resampling.
//! - [`smooth`]: frequency separation, of a smoothing layer and of the beauty layer's skin.
//! - [`inpaint`]: the exemplar inpainting of Criminisi, Pérez and Toyama, which content-aware
//!   spot healing and the `fill` job fill holes with.
//! - [`heal`]: the shifted source of healing, the boundary problem of its Laplace correction,
//!   the corrected source laid in, and spot healing's proximity match.
//! - [`redeye`]: the red pupil within a box found, grown and made a dark grey.
//! - [`tone`]: the beauty layer's brighten skin, bright eyes and white teeth, with the sclera
//!   found by its colour and catchlights compressed.
//! - [`skin`]: how much of a face the face-skin mask covers, and the mask made of the person's
//!   own colour of skin where it covers too little.
//! - [`blemish`]: the spots of a face's skin found by band-passes, and each repaired from the
//!   skin about it.
//!
//! # Conventions
//!
//! - Sample (x, y) of a plane is at index `y · width + x`, its centre at (x + ½, y + ½) in the
//!   plane's own pixels. The planes of one call are of one size and lie over the same pixels,
//!   unless a function says otherwise; a call given planes of different sizes does nothing (or
//!   gives what it says it gives then).
//! - Colours are linear Rec.2020 (1.0 the white of SDR, the engine's `photo::WORKING`) as
//!   premultiplied RGBA, unless a function says display values or `OKLab`.
//! - Masks of `f32` are 0..=1 and masks of `u8` 0..=255.
//! - Lengths (σ, radii, a face's width) are in the plane's own pixels: a caller that works at a
//!   level of the pyramid scales them to it.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "the numerical code counts samples in floats and steps to either side of them, and \
              names its quantities by the letters of their formulas"
)]

pub use columbina_pixels::Plane;

pub mod blemish;
pub mod filter;
pub mod heal;
pub mod inpaint;
pub mod oklab;
pub mod redeye;
pub mod skin;
pub mod smooth;
pub mod tone;

/// The luma of Rec.2020 (ITU-R BT.2020), here of linear colours.
pub(crate) const LUMA: [f32; 3] = [0.2627, 0.6780, 0.0593];

/// What [`distance_squared`] starts every sample that is no seed at: farther than any plane.
const FAR: f64 = 1e30;

/// Whether two planes are of one size.
pub(crate) fn same_size<A, B>(a: &Plane<A>, b: &Plane<B>) -> bool {
    a.width == b.width && a.height == b.height
}

/// Channel `index` of a plane of three channels (L, a or b of `OKLab`), as a plane of its own.
pub(crate) fn channel(plane: &Plane<[f32; 3]>, index: usize) -> Plane<f32> {
    Plane {
        width: plane.width,
        height: plane.height,
        data: plane.data.iter().map(|pixel| pixel[index]).collect(),
    }
}

/// A mask's value held to 0..=1, 0 for no number.
pub(crate) fn unit(m: f32) -> f32 {
    if m.is_nan() {
        0.0
    } else {
        m.clamp(0.0, 1.0)
    }
}

/// Hermite's smoothstep: 0 at or below `edge0`, 1 at or above `edge1` and `3t² − 2t³` between;
/// a step at `edge0` where the two edges are not apart.
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The value at `share` of the weight of `samples` (value, weight): the least value whose
/// running weight, the values in order, reaches `share` of the whole. Samples of no weight or of
/// no number are left out; none where no weight is left. The order of equal values is kept, so
/// that the running weight is summed alike at every run.
pub(crate) fn quantile(mut samples: Vec<(f32, f32)>, share: f32) -> Option<f32> {
    samples.retain(|&(value, weight)| weight > 0.0 && value.is_finite());
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = samples.iter().map(|&(_, weight)| f64::from(weight)).sum();
    if total <= 0.0 {
        return None;
    }
    let wanted = f64::from(share.clamp(0.0, 1.0)) * total;
    let mut running = 0.0;
    for &(value, weight) in &samples {
        running += f64::from(weight);
        if running >= wanted {
            return Some(value);
        }
    }
    samples.last().map(|&(value, _)| value)
}

/// The samples of channel `index` of `lab`, each weighed by `mask` held to 0..=1, for
/// [`quantile`].
pub(crate) fn weighed(lab: &Plane<[f32; 3]>, index: usize, mask: &Plane<f32>) -> Vec<(f32, f32)> {
    lab.data
        .iter()
        .zip(&mask.data)
        .map(|(pixel, &m)| (pixel[index], unit(m)))
        .collect()
}

/// The luma of a linear colour of RGBA (of a premultiplied one, the luma times its alpha).
pub(crate) fn luma(pixel: [f32; 4]) -> f32 {
    LUMA[0] * pixel[0] + LUMA[1] * pixel[1] + LUMA[2] * pixel[2]
}

/// The 8-connected regions of the samples of a plane of `width × height` where `inside` is
/// true: the indices of the samples of each, the regions in the order of their first samples.
pub(crate) fn regions(inside: &[bool], width: usize, height: usize) -> Vec<Vec<usize>> {
    let n = (width * height).min(inside.len());
    let mut seen = vec![false; n];
    let mut found = Vec::new();
    let mut stack = Vec::new();
    for start in 0..n {
        if !inside[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut region = Vec::new();
        while let Some(at) = stack.pop() {
            region.push(at);
            let (x, y) = (at % width, at / width);
            for ny in y.saturating_sub(1)..(y + 2).min(height) {
                for nx in x.saturating_sub(1)..(x + 2).min(width) {
                    let next = ny * width + nx;
                    if next < n && inside[next] && !seen[next] {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }
        }
        found.push(region);
    }
    found
}

/// The squared distance, in samples, from each sample of a plane of `width × height` to the
/// nearest sample where `seeds` is true: the exact Euclidean distance transform of Felzenszwalb
/// and Huttenlocher ("Distance Transforms of Sampled Functions", 2012), down every column and
/// then along every row. Infinite everywhere where there is no seed (or `seeds` is not of the
/// plane's size).
pub(crate) fn distance_squared(seeds: &[bool], width: usize, height: usize) -> Vec<f32> {
    let n = width * height;
    if n == 0 || seeds.len() != n {
        return vec![f32::INFINITY; n];
    }
    let mut grid: Vec<f64> = seeds
        .iter()
        .map(|&seed| if seed { 0.0 } else { FAR })
        .collect();
    let longest = width.max(height);
    let (mut line, mut out) = (vec![0.0_f64; longest], vec![0.0_f64; longest]);
    let (mut sites, mut bounds) = (vec![0_usize; longest], vec![0.0_f64; longest + 1]);
    for x in 0..width {
        for (y, value) in line[..height].iter_mut().enumerate() {
            *value = grid[y * width + x];
        }
        lower_envelope(&line[..height], &mut out[..height], &mut sites, &mut bounds);
        for (y, &value) in out[..height].iter().enumerate() {
            grid[y * width + x] = value;
        }
    }
    for row in grid.chunks_exact_mut(width) {
        line[..width].copy_from_slice(row);
        lower_envelope(&line[..width], &mut out[..width], &mut sites, &mut bounds);
        row.copy_from_slice(&out[..width]);
    }
    grid.iter()
        .map(|&value| {
            if value >= 0.5 * FAR {
                f32::INFINITY
            } else {
                value as f32
            }
        })
        .collect()
}

/// The one-dimensional transform of Felzenszwalb and Huttenlocher: `out[q]` is the least of
/// `(q − p)² + f[p]` over every p, by the lower envelope of the parabolas rooted at each p.
/// `sites` holds at least `f.len()` places and `bounds` one more.
fn lower_envelope(f: &[f64], out: &mut [f64], sites: &mut [usize], bounds: &mut [f64]) {
    if f.is_empty() {
        return;
    }
    let meet = |q: usize, p: usize| {
        ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q - p) as f64)
    };
    let mut k = 0;
    sites[0] = 0;
    bounds[0] = f64::NEG_INFINITY;
    bounds[1] = f64::INFINITY;
    for q in 1..f.len() {
        let mut s = meet(q, sites[k]);
        // The first bound is −∞, below every meeting point, so that k never passes 0.
        while s <= bounds[k] {
            k -= 1;
            s = meet(q, sites[k]);
        }
        k += 1;
        sites[k] = q;
        bounds[k] = s;
        bounds[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, value) in out.iter_mut().enumerate() {
        while bounds[k + 1] < q as f64 {
            k += 1;
        }
        let p = sites[k];
        let apart = q.abs_diff(p) as f64;
        *value = apart * apart + f[p];
    }
}

#[cfg(test)]
mod tests;
