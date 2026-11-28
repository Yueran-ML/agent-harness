//! The models of the video's pictures (§8.4 of the video AI spec, `frames/`): the in-betweens
//! of Speed Warp and of the Smooth Cut by RIFE 4.25 ([`rife`]), the pictures of Super Scale by
//! realesr-general-x4v3 ([`esrgan_general`]) and of `UltraNR` by `SCUNet` ([`scunet`]), how
//! likely each frame is to begin a shot by `TransNetV2` ([`transnet`]), the depth of Depth Map
//! by Depth Anything V2 Small and Video Depth Anything Small ([`depth`]), and the normals of
//! Relight by `MoGe`-2 or of a depth ([`normals`]).
//!
//! As the photos' models do ([`super`]), every function here is given its pictures as
//! [`Plane`]s of 0..1 (display sRGB, or the R'G'B' codes of a source where it says so), runs
//! its model through a [`Run`](super::Run) (or several, one a file), and gives back what it
//! makes in the pixels of the pictures that it was given. A run that fails or is cancelled
//! comes back as the [`InferError`] that the run gave, and an output that is not of the size
//! that the model's contract says (§8.2) is a failed run. Outputs of one size are told apart
//! by their names, else by their places in the registry's order, in which the runtime gives
//! them.
//!
//! A picture too large for one run is run in tiles that overlap: each tile's result weighed by
//! a ramp up from its edges where another tile lies, and the weighed results summed and
//! divided by the sum of the weights at each pixel, so that no seam shows and a model that
//! changes nothing gives the picture back.

pub mod depth;
pub mod esrgan_general;
pub mod normals;
pub mod rife;
pub mod scunet;
pub mod transnet;

use columbina_pixels::Plane;

use crate::error::InferError;
use crate::models::broken;
use crate::tensor::{Output, OutputData};

/// The means and the deviations of `ImageNet`'s colours, of 0..1, that the depth models are
/// given their pictures normalised by.
pub(crate) const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
pub(crate) const IMAGENET_DEVIATION: [f32; 3] = [0.229, 0.224, 0.225];

/// How the tiles of a picture lie along one of its sides: where each begins, in the picture's
/// samples (before 0 where the side is read past its start), how long each is, and over how
/// many samples from an end that meets another tile its weight rises from nothing to whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) starts: Vec<i64>,
    pub(crate) tile: u32,
    pub(crate) feather: u32,
}

impl Span {
    /// The tiles of `tile` samples over `length` samples of a side that begin at `from` (0, or
    /// before it where the side is read past its ends), each overlapping the one before by
    /// `overlap` or more ([`starts`]), feathered over `overlap`.
    pub(crate) fn over(from: i64, length: u32, tile: u32, overlap: u32) -> Span {
        Span {
            starts: starts(length, tile, overlap)
                .into_iter()
                .map(|start| from + i64::from(start))
                .collect(),
            tile,
            feather: overlap,
        }
    }

    /// The weight of each sample of tile `index`, its samples made `scale` samples each (by a
    /// model that enlarges): rising from its start where a tile lies before it and falling to
    /// its end where one lies after it, over `feather` samples of the picture, by
    /// `(k + 0.5) / ramp` at the k-th sample from such an end; whole elsewhere.
    pub(crate) fn weights(&self, index: usize, scale: u32) -> Vec<f32> {
        let length = self.tile * scale;
        let ramp = (self.feather * scale).max(1) as f32;
        let before = index > 0;
        let after = index + 1 < self.starts.len();
        (0..length)
            .map(|at| {
                let mut weight: f32 = 1.0;
                if before {
                    weight = weight.min((at as f32 + 0.5) / ramp);
                }
                if after {
                    weight = weight.min(((length - 1 - at) as f32 + 0.5) / ramp);
                }
                weight
            })
            .collect()
    }

    /// The sum of the weights of the tiles at each sample of a side `length` samples of the
    /// picture long, each made `scale` samples: what the weighed sum of the tiles' results is
    /// divided by there.
    pub(crate) fn sums(&self, length: u32, scale: u32) -> Vec<f32> {
        let mut sums = vec![0.0; (length * scale) as usize];
        for (index, &start) in self.starts.iter().enumerate() {
            let first = start * i64::from(scale);
            for (at, weight) in (0_i64..).zip(self.weights(index, scale)) {
                let Ok(place) = usize::try_from(first + at) else {
                    continue;
                };
                if let Some(sum) = sums.get_mut(place) {
                    *sum += weight;
                }
            }
        }
        sums
    }
}

/// Where tiles of `tile` samples begin along a side of `length`, each overlapping the one
/// before by `overlap` or more: the first at 0, then every `tile − overlap`, the last moved
/// back to end where the side ends; one tile where the side is no longer than a tile. (Of a
/// tile no longer than its overlap, the overlap is taken one less than the tile.)
pub(crate) fn starts(length: u32, tile: u32, overlap: u32) -> Vec<u32> {
    if length <= tile {
        return vec![0];
    }
    let overlap = overlap.min(tile.saturating_sub(1));
    let stride = (tile - overlap).max(1);
    let count = (length - overlap).div_ceil(stride);
    (0..count)
        .map(|index| (index * stride).min(length - tile))
        .collect()
}

/// Sample `index` of a side of `length` samples, read in the side's mirror past either end
/// (the end's own sample not repeated, as often as it takes): what a tile past the edge of a
/// picture reads.
pub(crate) fn reflected(index: i64, length: u32) -> u32 {
    let last = i64::from(length) - 1;
    if last <= 0 {
        return 0;
    }
    let folded = index.rem_euclid(2 * last);
    (if folded > last {
        2 * last - folded
    } else {
        folded
    }) as u32
}

/// The result of one tile, laid into the sums of a picture: its values, channels first, of as
/// many columns as `across` holds weights and as many rows as `down`; where its top left
/// corner lies in the picture (before its start where the tile reaches past it); and the
/// weights of its columns and its rows.
pub(crate) struct Laid<'a> {
    pub(crate) values: &'a [f32],
    pub(crate) left: i64,
    pub(crate) top: i64,
    pub(crate) across: &'a [f32],
    pub(crate) down: &'a [f32],
}

/// The weighed sums of the tiles' results over the rows of a picture `width` wide that are
/// held: `rows` of them from row `top`.
pub(crate) struct Sums {
    pub(crate) width: u32,
    pub(crate) top: u32,
    pub(crate) rows: u32,
    pub(crate) data: Vec<[f32; 3]>,
}

impl Sums {
    /// The sums of `rows` rows of a picture `width` wide from its first, each nothing.
    pub(crate) fn new(width: u32, rows: u32) -> Sums {
        Sums {
            width,
            top: 0,
            rows,
            data: vec![[0.0; 3]; width as usize * rows as usize],
        }
    }

    /// The rows down to `bottom` (left out) held too, each nothing where it is new.
    pub(crate) fn reach(&mut self, bottom: u32) {
        let rows = bottom.saturating_sub(self.top);
        if rows > self.rows {
            self.rows = rows;
            self.data
                .resize(rows as usize * self.width as usize, [0.0; 3]);
        }
    }

    /// `laid` added, each of its values held to 0..1 and weighed by the weight of its column,
    /// that of its row and `share`; what lies outside the rows held is left out.
    pub(crate) fn add(&mut self, laid: &Laid<'_>, share: f32) {
        let (wide, tall) = (laid.across.len(), laid.down.len());
        let pixels = wide * tall;
        if laid.values.len() < 3 * pixels {
            return;
        }
        let width = i64::from(self.width);
        let rows = i64::from(self.top)..i64::from(self.top) + i64::from(self.rows);
        for (j, &down) in laid.down.iter().enumerate() {
            let y = laid.top + j as i64;
            if !rows.contains(&y) {
                continue;
            }
            let row = (y - rows.start) as usize * self.width as usize;
            for (i, &across) in laid.across.iter().enumerate() {
                let x = laid.left + i as i64;
                if !(0..width).contains(&x) {
                    continue;
                }
                let weight = across * down * share;
                let at = j * wide + i;
                let sum = &mut self.data[row + x as usize];
                for (channel, total) in sum.iter_mut().enumerate() {
                    *total += weight * laid.values[channel * pixels + at].clamp(0.0, 1.0);
                }
            }
        }
    }

    /// The rows held down to `bottom` (left out), each pixel divided by the sum of the weights
    /// there (`across` of its column times `down` of its row, by the picture's rows), given and
    /// let go: the next row held is `bottom`.
    pub(crate) fn take(&mut self, bottom: u32, across: &[f32], down: &[f32]) -> Plane<[f32; 3]> {
        let rows = bottom.saturating_sub(self.top).min(self.rows);
        let width = self.width as usize;
        let rest = self.data.split_off(rows as usize * width);
        let mut data = std::mem::replace(&mut self.data, rest);
        for (index, pixel) in data.iter_mut().enumerate() {
            let x = index % width;
            let y = self.top as usize + index / width;
            let total = across.get(x).copied().unwrap_or(0.0) * down.get(y).copied().unwrap_or(0.0);
            if total > 0.0 {
                *pixel = pixel.map(|value| value / total);
            }
        }
        self.top += rows;
        self.rows -= rows;
        Plane {
            width: self.width,
            height: rows,
            data,
        }
    }
}

/// The values of an output that holds `count` floats.
fn of_count(output: &Output, count: usize) -> Option<&[f32]> {
    match &output.data {
        OutputData::F32(values) if values.len() == count => Some(values.as_slice()),
        _ => None,
    }
}

/// The values of the output named `name` where it holds `count` floats; else of the `nth`
/// (from 0) of the outputs that hold `count` floats, in the registry's order: `what` they are
/// of.
pub(crate) fn named<'a>(
    outputs: &'a [Output],
    name: &str,
    nth: usize,
    count: usize,
    what: &str,
) -> Result<&'a [f32], InferError> {
    outputs
        .iter()
        .filter(|output| output.name == name)
        .find_map(|output| of_count(output, count))
        .or_else(|| {
            outputs
                .iter()
                .filter_map(|output| of_count(output, count))
                .nth(nth)
        })
        .ok_or_else(|| broken(format!("{what}: no output of {count} floats")))
}

#[cfg(test)]
mod tests;
