//! The depth of Depth Map (§8.2, §14.3): Depth Anything V2 Small (`da2_small`), a picture at a
//! time, for Faster; Video Depth Anything Small (`vda_small`), windows of up to
//! [`VDA_WINDOW`] pictures, for Better. Both give a relative inverse depth, larger nearer, of a
//! scale and a shift that each run chooses for itself; consecutive frames are made to agree by
//! least squares, of each frame with the one before it for DA2-S ([`align`]) and of each window
//! with the one before it on the frames that they share for VDA-S ([`vda`]).
//!
//! DA2-S takes `pixel_values` `[1, 3, h, w]`, the picture normalised by the means and the
//! deviations of `ImageNet` at the size of [`da2_size`] (its short side 518 and each side a
//! multiple of 14, as the model's own `image2tensor` sizes it), and gives `predicted_depth`
//! `[1, h, w]`. VDA-S's encoder takes `image` `[1, 3, 518, 910]`, the picture (padded for portrait)
//! and normalised alike, and gives four features `f0` to `f3` `[1, 2405, 384]`; its head takes
//! those of 32 pictures at once (`[32, 2405, 384]` each) and gives `depth` `[32, 1, 518, 910]`.
//! Every depth is resized back to the size of its picture.

use clavilux_pixels::Plane;

use super::{named, IMAGENET_DEVIATION, IMAGENET_MEAN};
use crate::error::InferError;
use crate::models::letterbox::resized;
use crate::models::{at, broken, floats, nchw, Run};
use crate::tensor::Input;

/// The id of Depth Anything V2 Small in the registry.
pub const DA2_MODEL: &str = "da2_small";

/// Its file.
pub const DA2_FILE: &str = "model.onnx";

/// The id of Video Depth Anything Small in the registry.
pub const VDA_MODEL: &str = "vda_small";

/// The graph of its encoder, run once for each picture.
pub const VDA_ENCODER: &str = "encoder";

/// The graph of its head, run once for each window.
pub const VDA_HEAD: &str = "head";

/// The pictures of a window of VDA-S.
pub const VDA_WINDOW: usize = 32;

/// The pictures that a window shares with the one before it.
pub const VDA_OVERLAP: usize = 10;

/// The short side of the pictures that DA2-S is given.
pub const DA2_SHORT: u32 = 518;

/// What each side of them is a multiple of: the side of a patch of their transformer.
pub const PATCH: u32 = 14;

/// The share of the width and of the height at each edge of a depth that [`align`] leaves out
/// (the flow that moves the frame before is least sure there).
pub const BORDER: f32 = 0.1;

/// The graphs of VDA-S as they are exported: the size (width, height) of the picture that the
/// encoder takes, the tokens of each of its four features and the values of each token, and
/// the pictures that the head takes at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VdaGraphs {
    pub(crate) size: (u32, u32),
    pub(crate) tokens: usize,
    pub(crate) channels: usize,
    pub(crate) window: usize,
}

/// The graphs of the files of VDA-S: 518 / 14 × 910 / 14 tokens (37 × 65) of 384 values.
pub(crate) const VDA: VdaGraphs = VdaGraphs {
    size: (910, 518),
    tokens: 2405,
    channels: 384,
    window: VDA_WINDOW,
};

/// The names of the four features of the encoder, in its order.
const FEATURES: [&str; 4] = ["f0", "f1", "f2", "f3"];

/// The size that DA2-S is given a picture of `width` × `height` at: its short side
/// [`DA2_SHORT`], its long side in proportion, rounded to a multiple of [`PATCH`] (and no
/// shorter than the short one).
#[must_use]
pub fn da2_size(width: u32, height: u32) -> (u32, u32) {
    let short = width.min(height).max(1);
    let side = |length: u32| -> u32 {
        let scaled = f64::from(length) * f64::from(DA2_SHORT) / f64::from(short);
        let patches = (scaled / f64::from(PATCH)).round() as u32;
        (patches * PATCH).max(DA2_SHORT)
    };
    (side(width), side(height))
}

/// The relative inverse depth of `picture` by DA2-S (`run`), in its pixels: larger nearer, of
/// the scale and shift that the model gives (make it agree with the frame before by
/// [`align`]). A picture of no pixels gives a depth of none, and nothing is run.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its output is not of the size that the picture was given at.
pub fn da2(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Plane<f32>, InferError> {
    if picture.width == 0 || picture.height == 0 {
        return Ok(Plane {
            width: picture.width,
            height: picture.height,
            data: Vec::new(),
        });
    }
    let (width, height) = da2_size(picture.width, picture.height);
    let image = resized(picture, width, height);
    let outputs = run(vec![nchw(&image, IMAGENET_MEAN, IMAGENET_DEVIATION)])?;
    let values = floats(
        &outputs,
        width as usize * height as usize,
        "the depth of Depth Anything V2",
    )?;
    let depth = Plane {
        width,
        height,
        data: values.to_vec(),
    };
    Ok(resized(&depth, picture.width, picture.height))
}

/// `depth` made to agree with `previous` (the depth of the frame before, moved along the flow
/// to this frame), by the scale and the shift that make it nearest to it by least squares, each
/// pixel weighed by `weights` (0 where the flow is not to be trusted) and the pixels within
/// [`BORDER`] of the edges left out; held at 0 and above. Where the three are not of one size,
/// nothing is weighed, or the scale found is not above 0, `depth` is left as it is; where every
/// depth weighed is alike, only the shift is found.
pub fn align(depth: &mut Plane<f32>, previous: &Plane<f32>, weights: &Plane<f32>) {
    let (width, height) = (depth.width, depth.height);
    let pixels = width as usize * height as usize;
    let alike = (previous.width, previous.height) == (width, height)
        && (weights.width, weights.height) == (width, height);
    if !alike
        || depth.data.len() < pixels
        || previous.data.len() < pixels
        || weights.data.len() < pixels
    {
        return;
    }
    let left = (BORDER * width as f32) as u32;
    let top = (BORDER * height as f32) as u32;
    let mut fit = Fit::default();
    for y in top..height - top {
        for x in left..width - left {
            let index = at(width, x, y);
            fit.add(depth.data[index], previous.data[index], weights.data[index]);
        }
    }
    if let Some((scale, shift)) = fit.solve() {
        scaled(&mut depth.data, scale, shift);
    }
}

/// The relative inverse depths of a window of `pictures` (up to [`VDA_WINDOW`], in order) by
/// VDA-S (`run_encoder` once for each picture, `run_head` once), each in the pixels of its
/// picture. Where the window shares its first pictures with the window before (`overlap`: the
/// depths given of those, as many as they are), the window's depths are all made to agree with
/// those by the scale and the shift of least squares over every pixel of the frames shared
/// (held at 0 and above), and the depths of the frames shared go from the ones given to the
/// window's own, the k-th of m taking k + 1 shares of m + 1 of its own, so that no seam shows;
/// they are to be written again. A window of fewer pictures than the head takes is filled with
/// the last; no pictures give no depths, and nothing is run.
///
/// # Errors
/// What a run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where the
/// window holds more than [`VDA_WINDOW`] pictures or shares more than it holds, or an output is
/// not of the size of the graph's.
pub fn vda(
    pictures: &[Plane<[f32; 3]>],
    overlap: &[Plane<f32>],
    run_encoder: Run<'_>,
    run_head: Run<'_>,
) -> Result<Vec<Plane<f32>>, InferError> {
    vda_with(VDA, pictures, overlap, run_encoder, run_head)
}

/// [`vda`] by graphs of the sizes of `graphs`.
pub(crate) fn vda_with(
    graphs: VdaGraphs,
    pictures: &[Plane<[f32; 3]>],
    overlap: &[Plane<f32>],
    run_encoder: Run<'_>,
    run_head: Run<'_>,
) -> Result<Vec<Plane<f32>>, InferError> {
    if pictures.len() > graphs.window {
        return Err(broken(format!(
            "Video Depth Anything takes windows of at most {} pictures, not {}",
            graphs.window,
            pictures.len()
        )));
    }
    if overlap.len() > pictures.len() {
        return Err(broken(format!(
            "a window of {} pictures shares {} with the one before it",
            pictures.len(),
            overlap.len()
        )));
    }
    if pictures.is_empty() {
        return Ok(Vec::new());
    }
    let shape = vec![graphs.window, graphs.tokens, graphs.channels];
    let inputs: Vec<Input> = encoded(graphs, pictures, run_encoder)?
        .into_iter()
        .map(|data| Input::F32 {
            shape: shape.clone(),
            data,
        })
        .collect();
    let outputs = run_head(inputs)?;
    let (width, height) = graphs.size;
    let each = width as usize * height as usize;
    let values = floats(
        &outputs,
        graphs.window * each,
        "the depths of Video Depth Anything",
    )?;
    let mut depths: Vec<Plane<f32>> = pictures
        .iter()
        .zip(values.chunks_exact(each))
        .map(|(picture, depth)| {
            let depth = Plane {
                width,
                height,
                data: depth.to_vec(),
            };
            let (x, active) = portrait_width(picture, graphs.size);
            let depth = if active < width {
                crate::models::letterbox::cut(&depth, [x, 0, active, height])
            } else {
                depth
            };
            resized(&depth, picture.width, picture.height)
        })
        .collect();
    agree(&mut depths, overlap);
    Ok(depths)
}

fn portrait_width<T>(picture: &Plane<T>, (width, height): (u32, u32)) -> (u32, u32) {
    if picture.width >= picture.height || width <= height {
        return (0, width);
    }
    let scaled = (f64::from(picture.width) * f64::from(height) / f64::from(picture.height)).round();
    let active = (scaled as u32).clamp(1, width);
    ((width - active) / 2, active)
}

/// The four features of each of `pictures` by the encoder of VDA-S (`run`), each feature of
/// every picture after the one before, the last picture's repeated to fill the window.
fn encoded(
    graphs: VdaGraphs,
    pictures: &[Plane<[f32; 3]>],
    run: Run<'_>,
) -> Result<[Vec<f32>; 4], InferError> {
    let count = graphs.tokens * graphs.channels;
    let mut features: [Vec<f32>; 4] =
        std::array::from_fn(|_| Vec::with_capacity(graphs.window * count));
    for picture in pictures {
        let (x, active) = portrait_width(picture, graphs.size);
        let mut stretched = resized(picture, active, graphs.size.1);
        if active < graphs.size.0 {
            let mut padded = Plane::new(graphs.size.0, graphs.size.1, IMAGENET_MEAN);
            for (from, to) in stretched
                .data
                .chunks_exact(active as usize)
                .zip(padded.data.chunks_exact_mut(graphs.size.0 as usize))
            {
                to[x as usize..][..from.len()].copy_from_slice(from);
            }
            stretched = padded;
        }
        let outputs = run(vec![nchw(&stretched, IMAGENET_MEAN, IMAGENET_DEVIATION)])?;
        for (nth, (feature, name)) in features.iter_mut().zip(FEATURES).enumerate() {
            let values = named(
                &outputs,
                name,
                nth,
                count,
                "a feature of Video Depth Anything",
            )?;
            feature.extend_from_slice(values);
        }
    }
    for feature in &mut features {
        let last = feature.len().saturating_sub(count);
        while feature.len() < graphs.window * count {
            feature.extend_from_within(last..last + count);
        }
    }
    Ok(features)
}

/// The depths of a window made to agree with the depths given of the frames that it shares
/// with the window before (`overlap`, its first frames), as [`vda`] says.
fn agree(depths: &mut [Plane<f32>], overlap: &[Plane<f32>]) {
    if overlap.is_empty() {
        return;
    }
    let given: Vec<Plane<f32>> = overlap
        .iter()
        .zip(depths.iter())
        .map(|(given, own)| resized(given, own.width, own.height))
        .collect();
    let mut fit = Fit::default();
    for (own, given) in depths.iter().zip(&given) {
        for (&value, &wanted) in own.data.iter().zip(&given.data) {
            fit.add(value, wanted, 1.0);
        }
    }
    if let Some((scale, shift)) = fit.solve() {
        for depth in &mut *depths {
            scaled(&mut depth.data, scale, shift);
        }
    }
    let shared = given.len() as f32;
    for (index, (own, given)) in depths.iter_mut().zip(&given).enumerate() {
        let towards = (index as f32 + 1.0) / (shared + 1.0);
        for (value, &before) in own.data.iter_mut().zip(&given.data) {
            *value = before + towards * (*value - before);
        }
    }
}

/// Each of `values` made `scale × value + shift`, held at 0 and above.
fn scaled(values: &mut [f32], scale: f32, shift: f32) {
    for value in values {
        *value = (scale * *value + shift).max(0.0);
    }
}

/// The sums of weighed pairs of a depth and the value that it should be, whose scale and shift
/// of least squares are wanted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fit {
    weight: f64,
    own: f64,
    wanted: f64,
    own_squared: f64,
    product: f64,
}

impl Fit {
    /// The pair of `own` and `wanted` weighed by `weight`; left out where either is not finite
    /// or the weight is not above 0.
    pub(crate) fn add(&mut self, own: f32, wanted: f32, weight: f32) {
        let usable = own.is_finite() && wanted.is_finite() && weight > 0.0;
        if !usable {
            return;
        }
        let (own, wanted, weight) = (f64::from(own), f64::from(wanted), f64::from(weight));
        self.weight += weight;
        self.own += weight * own;
        self.wanted += weight * wanted;
        self.own_squared += weight * own * own;
        self.product += weight * own * wanted;
    }

    /// The scale and the shift that take the depths weighed nearest to the values wanted: only
    /// a shift (the scale 1) where the depths weighed are all alike; none where nothing was
    /// weighed or the scale is not above 0.
    pub(crate) fn solve(self) -> Option<(f32, f32)> {
        if self.weight <= 0.0 {
            return None;
        }
        let spread = self.weight * self.own_squared - self.own * self.own;
        let scale = if spread > 1e-9 * self.weight * self.own_squared {
            (self.weight * self.product - self.own * self.wanted) / spread
        } else {
            1.0
        };
        let shift = (self.wanted - scale * self.own) / self.weight;
        (scale.is_finite() && shift.is_finite() && scale > 0.0)
            .then_some((scale as f32, shift as f32))
    }
}
