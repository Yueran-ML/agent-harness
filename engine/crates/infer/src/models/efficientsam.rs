//! `EfficientSAM-Ti` (`efficient_sam_vitt_encoder.onnx` and `efficient_sam_vitt_decoder.onnx`,
//! §12.6.6): the object of a picture at points that are given, and the sky (P21).
//!
//! The encoder takes `batched_images` `[1, 3, H, W]` of 0..1 (it resizes to 1024 and
//! normalises itself) and gives `image_embeddings` `[1, 256, 64, 64]`. The decoder takes them,
//! `batched_point_coords` `[1, 1, N, 2]` (in the picture's pixels), `batched_point_labels`
//! `[1, 1, N]` ([`POINT`], [`TOP_LEFT`] and [`BOTTOM_RIGHT`] of a box; no label of the
//! background) and `orig_im_size` `[2]` = [H, W] as 64-bit integers; it gives `output_masks`
//! `[1, 1, 3, H, W]` (logits) and `iou_predictions` `[1, 1, 3]` (found by their sizes): the
//! mask of the best predicted overlap is the object, where its logit is above 0.

use std::borrow::Cow;

use columbina_pixels::Plane;

use super::letterbox::resized;
use super::{at, floats, nchw, pixel_at, Run};
use crate::error::InferError;
use crate::tensor::Input;

/// The longest side of a picture that the encoder is given; a longer one is shrunk to it first.
pub const LONGEST: u32 = 1024;

/// The label of a point of the object.
pub const POINT: f32 = 1.0;
/// The labels of the top left and the bottom right corners of a box about the object.
pub const TOP_LEFT: f32 = 2.0;
pub const BOTTOM_RIGHT: f32 = 3.0;

/// The percentage of the picture's height, from its top, that the points of the sky are looked
/// for in when none is given (§12.6.6).
pub const BAND_PERCENT: u32 = 15;

/// How near in `OKLab` a pixel's colour must be to the sky's median colour for the sky to be
/// grown over it (§12.6.6).
pub const NEAR: f32 = 0.08;

/// The radius that the sky's mask is feathered by, in pixels (a Gaussian of half of it, as
/// `columbina_pixels::raster::feather` feathers).
pub const FEATHER: f32 = 2.0;

/// The shape of the embeddings of the encoder.
const EMBEDDINGS: [usize; 4] = [1, 256, 64, 64];

/// The masks that the decoder gives for each query.
const MASKS: usize = 3;

/// The object of `picture` at `points` (each a point in the picture's pixels and its label),
/// in the picture's pixels: 1 inside, 0 outside. A picture longer than [`LONGEST`] is shrunk to
/// it for the model (the points with it) and the mask resampled back before it is cut at 0.
/// No points, no object.
///
/// # Errors
/// What a run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where its
/// outputs are not of the models' sizes.
pub fn segment(
    picture: &Plane<[f32; 3]>,
    points: &[([f32; 2], f32)],
    run_encoder: Run<'_>,
    run_decoder: Run<'_>,
) -> Result<Plane<f32>, InferError> {
    let (width, height) = (picture.width, picture.height);
    if points.is_empty() || width == 0 || height == 0 {
        return Ok(empty(width, height));
    }
    let (small_width, small_height) = fitted(width, height);
    let same = (small_width, small_height) == (width, height);
    let image: Cow<'_, Plane<[f32; 3]>> = if same {
        Cow::Borrowed(picture)
    } else {
        Cow::Owned(resized(picture, small_width, small_height))
    };
    let scale = [
        small_width as f32 / width as f32,
        small_height as f32 / height as f32,
    ];
    let embeddings = encoded(&image, run_encoder)?;
    let logits = decoded(
        embeddings,
        points,
        scale,
        (small_width, small_height),
        run_decoder,
    )?;
    let logits = if same {
        logits
    } else {
        resized(&logits, width, height)
    };
    Ok(Plane {
        width,
        height,
        data: logits
            .data
            .iter()
            .map(|&logit| f32::from(logit > 0.0))
            .collect(),
    })
}

/// The sky of `picture` (§12.6.6), in its pixels, 0..1: the object at `point` where one is
/// given, else at the three [`candidates`]; then grown over the pixels 4-connected to it whose
/// `OKLab` colour lies within [`NEAR`] of its median colour, none of them below its lowest row
/// (the band below the horizon that it found held off); then feathered by [`FEATHER`].
///
/// # Errors
/// As [`segment`].
pub fn sky(
    picture: &Plane<[f32; 3]>,
    point: Option<[f32; 2]>,
    run_encoder: Run<'_>,
    run_decoder: Run<'_>,
) -> Result<Plane<f32>, InferError> {
    let points = point.map_or_else(|| candidates(picture), |given| vec![(given, POINT)]);
    let seed = segment(picture, &points, run_encoder, run_decoder)?;
    Ok(feathered(&grown(picture, &seed), FEATHER))
}

/// Three points in the top [`BAND_PERCENT`] % of the rows of `picture` (at least one row) where
/// the sky is likeliest, labelled [`POINT`]: in each third of its width, the pixel whose blue
/// and brightness are highest together (the first of the highest). None of a picture of no
/// pixels.
#[must_use]
pub fn candidates(picture: &Plane<[f32; 3]>) -> Vec<([f32; 2], f32)> {
    let (width, height) = (picture.width, picture.height);
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let band = (u64::from(height) * u64::from(BAND_PERCENT)).div_ceil(100);
    let rows = (band as u32).clamp(1, height);
    (0..3)
        .map(|third| {
            let start = width * third / 3;
            let end = (width * (third + 1) / 3).max(start + 1).min(width);
            let mut best = (f32::NEG_INFINITY, [0.0, 0.0]);
            for y in 0..rows {
                for x in start..end {
                    let [r, g, b] = picture.data[at(width, x, y)];
                    let likely = b + 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    if likely > best.0 {
                        best = (likely, [x as f32 + 0.5, y as f32 + 0.5]);
                    }
                }
            }
            (best.1, POINT)
        })
        .collect()
}

/// The `OKLab` colour of a display sRGB colour (Björn Ottosson's matrices of linear sRGB).
#[must_use]
pub fn oklab(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|value| linear(f64::from(value)));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        (0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s) as f32,
        (1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s) as f32,
        (0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s) as f32,
    ]
}

/// A display sRGB value made linear.
fn linear(value: f64) -> f64 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// A plane of zeros.
fn empty(width: u32, height: u32) -> Plane<f32> {
    Plane {
        width,
        height,
        data: vec![0.0; width as usize * height as usize],
    }
}

/// The size that a picture of `width` × `height` is given to the encoder at: itself, or shrunk
/// to [`LONGEST`] on its long side.
fn fitted(width: u32, height: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= LONGEST {
        return (width, height);
    }
    let scale = f64::from(LONGEST) / f64::from(long);
    let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    (side(width), side(height))
}

/// The embeddings of `image`.
fn encoded(image: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Vec<f32>, InferError> {
    let outputs = run(vec![nchw(image, [0.0; 3], [1.0; 3])])?;
    let count: usize = EMBEDDINGS.iter().product();
    Ok(floats(&outputs, count, "the image embeddings of EfficientSAM")?.to_vec())
}

/// The logits of the mask of the best predicted overlap at `points` (scaled by `scale` into the
/// pixels of the picture encoded, of `size`).
fn decoded(
    embeddings: Vec<f32>,
    points: &[([f32; 2], f32)],
    scale: [f32; 2],
    size: (u32, u32),
    run: Run<'_>,
) -> Result<Plane<f32>, InferError> {
    let (width, height) = size;
    let count = points.len();
    let coordinates: Vec<f32> = points
        .iter()
        .flat_map(|&([x, y], _)| [x * scale[0], y * scale[1]])
        .collect();
    let labels: Vec<f32> = points.iter().map(|&(_, label)| label).collect();
    let inputs = vec![
        Input::F32 {
            shape: EMBEDDINGS.to_vec(),
            data: embeddings,
        },
        Input::F32 {
            shape: vec![1, 1, count, 2],
            data: coordinates,
        },
        Input::F32 {
            shape: vec![1, 1, count],
            data: labels,
        },
        Input::I64 {
            shape: vec![2],
            data: vec![i64::from(height), i64::from(width)],
        },
    ];
    let outputs = run(inputs)?;
    let pixels = width as usize * height as usize;
    let masks = floats(&outputs, MASKS * pixels, "the masks of EfficientSAM")?;
    let overlaps = floats(&outputs, MASKS, "the predicted overlaps of EfficientSAM")?;
    let best = best_of(overlaps);
    Ok(Plane {
        width,
        height,
        data: masks[best * pixels..(best + 1) * pixels].to_vec(),
    })
}

/// The place of the largest of `values` (the first of them).
fn best_of(values: &[f32]) -> usize {
    let mut best = 0;
    for (index, value) in values.iter().enumerate() {
        if *value > values[best] {
            best = index;
        }
    }
    best
}

/// `seed` (above 0.5 inside) grown over the pixels 4-connected to it whose `OKLab` colour lies
/// within [`NEAR`] of the seed's median colour, none of them below the seed's lowest row: 1
/// inside, 0 outside.
fn grown(picture: &Plane<[f32; 3]>, seed: &Plane<f32>) -> Plane<f32> {
    let (width, height) = (picture.width, picture.height);
    let mut region: Vec<bool> = seed.data.iter().map(|&value| value > 0.5).collect();
    let Some(last) = region.iter().rposition(|&inside| inside) else {
        return empty(width, height);
    };
    let horizon = (last / width.max(1) as usize) as u32;
    let colours: Vec<[f32; 3]> = picture.data.iter().copied().map(oklab).collect();
    let median = median_of(&colours, &region);
    let mut stack: Vec<usize> = (0..region.len()).filter(|&index| region[index]).collect();
    while let Some(index) = stack.pop() {
        let (x, y) = pixel_at(index, width);
        for (nx, ny) in neighbours(x, y, width, height) {
            let next = at(width, nx, ny);
            if ny <= horizon && !region[next] && distance(colours[next], median) < NEAR {
                region[next] = true;
                stack.push(next);
            }
        }
    }
    Plane {
        width,
        height,
        data: region.into_iter().map(f32::from).collect(),
    }
}

/// The four neighbours of (x, y) inside a plane of `width` × `height`.
fn neighbours(x: u32, y: u32, width: u32, height: u32) -> impl Iterator<Item = (u32, u32)> {
    [
        (x.wrapping_sub(1), y),
        (x + 1, y),
        (x, y.wrapping_sub(1)),
        (x, y + 1),
    ]
    .into_iter()
    .filter(move |&(nx, ny)| nx < width && ny < height)
}

/// The median of each channel of the colours inside `region`.
fn median_of(colours: &[[f32; 3]], region: &[bool]) -> [f32; 3] {
    std::array::from_fn(|channel| {
        let mut values: Vec<f32> = colours
            .iter()
            .zip(region)
            .filter(|(_, inside)| **inside)
            .map(|(colour, _)| colour[channel])
            .collect();
        median(&mut values)
    })
}

/// The median of `values` (the upper of the two middle ones of an even count); 0 of none.
fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let middle = values.len() / 2;
    let (_, value, _) = values.select_nth_unstable_by(middle, f32::total_cmp);
    *value
}

/// The distance between two colours.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let [x, y, z] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (x * x + y * y + z * z).sqrt()
}

/// `mask` blurred by a Gaussian of `radius / 2`, its edges held beyond them.
fn feathered(mask: &Plane<f32>, radius: f32) -> Plane<f32> {
    if mask.width == 0 || mask.height == 0 {
        return mask.clone();
    }
    let sigma = radius / 2.0;
    let reach = (3.0 * sigma).ceil() as i64;
    let raw: Vec<f32> = (-reach..=reach)
        .map(|offset| (-((offset * offset) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = raw.iter().sum();
    let weights: Vec<f32> = raw.iter().map(|weight| weight / total).collect();
    let across = blurred(mask, &weights, reach, [1, 0]);
    blurred(&across, &weights, reach, [0, 1])
}

/// `plane` blurred along `step` (one pixel across or down) by `weights` about each pixel,
/// `reach` each way.
fn blurred(plane: &Plane<f32>, weights: &[f32], reach: i64, step: [i64; 2]) -> Plane<f32> {
    let (width, height) = (i64::from(plane.width), i64::from(plane.height));
    let mut data = Vec::with_capacity(plane.data.len());
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            for (offset, weight) in (-reach..=reach).zip(weights) {
                let sx = (x + offset * step[0]).clamp(0, width - 1);
                let sy = (y + offset * step[1]).clamp(0, height - 1);
                sum += plane.data[(sy * width + sx) as usize] * weight;
            }
            data.push(sum);
        }
    }
    Plane {
        width: plane.width,
        height: plane.height,
        data,
    }
}
