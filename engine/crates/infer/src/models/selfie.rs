//! Selfie Multiclass (`selfie_multiclass_256x256.onnx`, §12.6.4): how much each pixel of a
//! picture is of each of six parts (background, hair, body skin, face skin, clothes, others),
//! the shares summing to 1.
//!
//! The model takes `[1, 256, 256, 3]` of 0..1 (assumed), the picture stretched over it; it
//! gives `[1, 256, 256, 6]`, a score of each part (no softmax in the model, assumed: it is
//! applied here). The parts are upsampled bilinearly to the size asked; their refinement by the
//! picture's luma (the guided filter) is the server's, as this crate depends on
//! `columbina-pixels` alone.

use columbina_pixels::Plane;

use super::letterbox::{cut, resized};
use super::{at, floats, nhwc, Run};
use crate::error::InferError;

/// The side of the model's square.
pub const SIZE: u32 = 256;

/// The parts, in the model's order.
pub const CLASSES: usize = 6;
pub const BACKGROUND: usize = 0;
pub const HAIR: usize = 1;
pub const BODY_SKIN: usize = 2;
pub const FACE_SKIN: usize = 3;
pub const CLOTHES: usize = 4;
pub const OTHERS: usize = 5;

/// A person whose box's long side is below this share of the picture's long side is looked at
/// again in a crop of their own (§12.6.4).
pub const SMALL: f32 = 1.0 / 3.0;

/// How much a small person's crop is grown about their box on each side, as a share of the
/// box's long side.
const MARGIN: f32 = 0.25;

/// The values that the model is given black and white as (assumed).
const RANGE: [f32; 2] = [0.0, 1.0];

/// The parts of the picture, one plane each.
pub type Parts = [Plane<f32>; CLASSES];

/// The six parts of `picture` in its pixels: the shares of [`scores`] upsampled bilinearly to
/// its size.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its output is not of the model's size.
pub fn parts(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Parts, InferError> {
    parts_sized(picture, run, picture.width, picture.height)
}

/// The six parts of `picture`, the shares of [`scores`] resampled to `width` × `height` (the
/// picture's extent stretched over it, pixel centres over pixel centres).
///
/// # Errors
/// As [`parts`].
pub fn parts_sized(
    picture: &Plane<[f32; 3]>,
    run: Run<'_>,
    width: u32,
    height: u32,
) -> Result<Parts, InferError> {
    Ok(scores(picture, run)?.map(|plane| resized(&plane, width, height)))
}

/// The six parts of `picture` at the model's own 256 × 256 (the picture stretched over it, by
/// the mean of what each pixel covers): each pixel's scores made shares by [`softmax`].
///
/// # Errors
/// As [`parts`].
pub fn scores(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Parts, InferError> {
    let image = resized(picture, SIZE, SIZE);
    let outputs = run(vec![nhwc(&image, RANGE)])?;
    let pixels = SIZE as usize * SIZE as usize;
    let values = floats(&outputs, pixels * CLASSES, "the parts of Selfie Multiclass")?;
    let mut planes: Parts = std::array::from_fn(|_| Plane {
        width: SIZE,
        height: SIZE,
        data: Vec::with_capacity(pixels),
    });
    for pixel in values.as_chunks::<CLASSES>().0 {
        for (plane, share) in planes.iter_mut().zip(softmax(*pixel)) {
            plane.data.push(share);
        }
    }
    Ok(planes)
}

/// The six parts as [`parts`] gives them, and each person of `people` (boxes x, y, width and
/// height in the picture's pixels) whose box's long side is below [`SMALL`] of the picture's
/// looked at again in a crop about them: the crop's parts laid over the picture's, wholly
/// inside the person's box and less and less from there to the crop's edges.
///
/// # Errors
/// As [`parts`].
pub fn parts_with_people(
    picture: &Plane<[f32; 3]>,
    people: &[[f32; 4]],
    run: Run<'_>,
) -> Result<Parts, InferError> {
    let mut whole = parts(picture, run)?;
    let long = picture.width.max(picture.height) as f32;
    for &person in people {
        if person[2].max(person[3]) >= SMALL * long {
            continue;
        }
        let Some(crop) = grown(person, picture.width, picture.height) else {
            continue;
        };
        let near = parts(&cut(picture, crop), run)?;
        laid(&mut whole, &near, crop, person);
    }
    Ok(whole)
}

/// The shares of `scores`: `e^s / Σ e^s` (the largest taken from each first, so that nothing
/// overflows); equal shares where the scores give none.
#[must_use]
pub fn softmax<const N: usize>(scores: [f32; N]) -> [f32; N] {
    let top = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let powers = scores.map(|score| (score - top).exp());
    let sum: f32 = powers.iter().sum();
    if sum > 0.0 && sum.is_finite() {
        powers.map(|power| power / sum)
    } else {
        [1.0 / N as f32; N]
    }
}

/// The crop about a person's box: the box grown by [`MARGIN`] of its long side on each side,
/// cut to the picture, in whole pixels (x, y, width, height); none where nothing is left.
fn grown(person: [f32; 4], width: u32, height: u32) -> Option<[u32; 4]> {
    let margin = person[2].max(person[3]) * MARGIN;
    let x0 = (person[0] - margin).floor().clamp(0.0, width as f32) as u32;
    let y0 = (person[1] - margin).floor().clamp(0.0, height as f32) as u32;
    let x1 = (person[0] + person[2] + margin)
        .ceil()
        .clamp(0.0, width as f32) as u32;
    let y1 = (person[1] + person[3] + margin)
        .ceil()
        .clamp(0.0, height as f32) as u32;
    if x1 > x0 && y1 > y0 {
        Some([x0, y0, x1 - x0, y1 - y0])
    } else {
        None
    }
}

/// The parts of a crop (`near`, of the crop's size) laid over those of the whole picture: each
/// pixel of the crop by a weight of 1 inside the person's box, falling to 0 at the crop's edges.
fn laid(whole: &mut Parts, near: &Parts, crop: [u32; 4], person: [f32; 4]) {
    let [x0, y0, width, height] = crop;
    let stride = whole[0].width;
    let across = [x0 as f32, (x0 + width) as f32];
    let down = [y0 as f32, (y0 + height) as f32];
    for y in 0..height {
        let weight_y = ramp(
            (y0 + y) as f32 + 0.5,
            down,
            [person[1], person[1] + person[3]],
        );
        for x in 0..width {
            let weight_x = ramp(
                (x0 + x) as f32 + 0.5,
                across,
                [person[0], person[0] + person[2]],
            );
            let weight = weight_x * weight_y;
            let (inner, outer) = (at(width, x, y), at(stride, x0 + x, y0 + y));
            for (plane, part) in whole.iter_mut().zip(near) {
                let value = &mut plane.data[outer];
                *value += (part.data[inner] - *value) * weight;
            }
        }
    }
}

/// 1 inside `inner`, falling to 0 at the ends of `outer` (each a span from..to), at `place`.
fn ramp(place: f32, outer: [f32; 2], inner: [f32; 2]) -> f32 {
    let rise = if inner[0] > outer[0] {
        (place - outer[0]) / (inner[0] - outer[0])
    } else {
        1.0
    };
    let fall = if outer[1] > inner[1] {
        (outer[1] - place) / (outer[1] - inner[1])
    } else {
        1.0
    };
    rise.min(fall).clamp(0.0, 1.0)
}
