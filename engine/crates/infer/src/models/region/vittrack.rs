//! `VitTrack` of `OpenCV` Zoo (`object_tracking_vittrack_2023sep.onnx`): a box followed from
//! frame to frame, as `OpenCV`'s `TrackerVit` follows it (`video/src/tracking/tracker_vit.cpp`,
//! read, not copied).
//!
//! The template is the square about the box whose side is twice the root of its area, cut of
//! the first frame and sampled into 128 × 128; the search, the square of four times that root
//! about the box of the frame before, sampled into 256 × 256; black beyond the picture. Both
//! are given as `OpenCV` gives them: blue, green and red, each channel k less the mean of
//! `ImageNet`'s channel k and over its deviation, in the order of `OpenCV`'s blob (which keeps
//! the picture's blue first; spec §8.2 assumed red, green and blue of 0..255, which the
//! tracker that the model was published with does not give). The model gives the score map
//! `[1, 1, 16, 16]`, the size map and the offset map `[1, 2, 16, 16]`, which the file names
//! `output1`, `output2` and `output3` and which are found by their places; the best cell is
//! that of the highest score weighed by a Hann window of 16 each way, its box centred at
//! `(column + offset, row + offset) / 16` of the search and of its size, both mapped back into
//! the picture, then held within it, at least 10 pixels of it a side.

use columbina_pixels::Plane;

use super::{floats_named, pixels, planar, shares, BGR};
use crate::error::InferError;
use crate::models::affine::{cropped, Crop};
use crate::models::letterbox::Border;
use crate::models::Run;
use crate::tensor::Input;

/// The side of the template.
pub const TEMPLATE: u32 = 128;

/// The side of the search.
pub const SEARCH: u32 = 256;

/// The cells of the maps, each way.
pub const CELLS: usize = 16;

/// The side of the template's square and of the search's, in roots of the box's area.
pub const TEMPLATE_FACTOR: f32 = 2.0;
pub const SEARCH_FACTOR: f32 = 4.0;

/// The least score of a box found that `OpenCV`'s tracker takes: below it, a caller keeps the
/// box of the frame before.
pub const THRESHOLD: f32 = 0.2;

/// The least side of a box held within the picture, in its pixels (and the least distance of
/// its top left corner from the picture's right and bottom edges).
pub const MARGIN: f32 = 10.0;

/// The means of the channels, in the order of the blob.
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];

/// One over the deviations of the channels, in the order of the blob.
const GAIN: [f32; 3] = [1.0 / 0.229, 1.0 / 0.224, 1.0 / 0.225];

/// What the outputs are of, in what a failed run says.
const WHAT: &str = "the maps of VitTrack";

/// The template of a box: the square about it sampled into [`TEMPLATE`] × [`TEMPLATE`], as the
/// model takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    input: Input,
}

/// The template of the box `rect` (x, y, width, height in shares) of `picture`: the square of
/// [`TEMPLATE_FACTOR`] times the root of the box's area about the box's centre.
#[must_use]
pub fn template(picture: &Plane<[f32; 3]>, rect: [f32; 4]) -> Template {
    let crop = square(pixels(rect, picture.width, picture.height), TEMPLATE_FACTOR);
    let image = cropped(picture, crop, TEMPLATE, Border::Zero);
    Template {
        input: planar(&image, BGR, MEAN, GAIN),
    }
}

/// The box (x, y, width, height in shares) of `template`'s object in `picture`, searched in
/// the square of [`SEARCH_FACTOR`] times the root of the area of `previous` (the box of the
/// frame before, in shares) about its centre; and its score, the best of the windowed score
/// map. Where the score is below [`THRESHOLD`], `OpenCV`'s tracker keeps `previous`: so may the
/// caller.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its outputs are not of the model's sizes.
pub fn track(
    picture: &Plane<[f32; 3]>,
    template: &Template,
    previous: [f32; 4],
    run: Run<'_>,
) -> Result<([f32; 4], f32), InferError> {
    let (width, height) = (picture.width, picture.height);
    let crop = square(pixels(previous, width, height), SEARCH_FACTOR);
    let image = cropped(picture, crop, SEARCH, Border::Zero);
    let outputs = run(vec![
        template.input.clone(),
        planar(&image, BGR, MEAN, GAIN),
    ])?;
    let cells = CELLS * CELLS;
    let scores = floats_named(&outputs, "score_map", 0, cells, WHAT)?;
    let sizes = floats_named(&outputs, "size_map", 1, 2 * cells, WHAT)?;
    let offsets = floats_named(&outputs, "offset_map", 2, 2 * cells, WHAT)?;
    let (best, score) = peak(scores);
    let (column, row) = ((best % CELLS) as f32, (best / CELLS) as f32);
    let count = CELLS as f32;
    let centre = [
        (column + offsets[best]) / count,
        (row + offsets[cells + best]) / count,
    ];
    let size = [sizes[best], sizes[cells + best]];
    let origin = [
        crop.centre[0] - crop.side / 2.0,
        crop.centre[1] - crop.side / 2.0,
    ];
    let found = [
        origin[0] + (centre[0] - size[0] / 2.0) * crop.side,
        origin[1] + (centre[1] - size[1] / 2.0) * crop.side,
        size[0] * crop.side,
        size[1] * crop.side,
    ];
    Ok((shares(held(found, width, height), width, height), score))
}

/// The Hann window of `cells` that the score map is weighed by along each way:
/// `0.5 · (1 − cos(2π (i + 1) / (cells + 1)))` of cell i.
#[must_use]
pub fn window(cells: usize) -> Vec<f32> {
    let span = (cells + 1) as f32;
    (0..cells)
        .map(|cell| 0.5 * (1.0 - (std::f32::consts::TAU * (cell + 1) as f32 / span).cos()))
        .collect()
}

/// The cell of the highest score of `scores` (16 × 16, row by row) weighed by the window along
/// its row and its column, and that score; the first of the highest.
fn peak(scores: &[f32]) -> (usize, f32) {
    let weights = window(CELLS);
    let mut best = (0, f32::NEG_INFINITY);
    for (cell, &value) in scores.iter().enumerate() {
        let weighed = value * weights[cell / CELLS] * weights[cell % CELLS];
        if weighed > best.1 {
            best = (cell, weighed);
        }
    }
    best
}

/// The square that a box of the picture's pixels (x, y, width, height) is searched in, not
/// turned: `factor` times the root of its area, made whole upwards (at least a pixel), about
/// its centre.
fn square(rect: [f32; 4], factor: f32) -> Crop {
    let side = ((rect[2] * rect[3]).max(0.0).sqrt() * factor).ceil();
    Crop {
        centre: [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0],
        side: side.max(1.0),
        angle: 0.0,
    }
}

/// A box of a picture of `width` × `height` pixels held within it as `OpenCV`'s tracker holds
/// it: its top left corner within the picture and at least [`MARGIN`] (or the picture's side)
/// from its right and bottom edges, its far corner within the picture and at least that far
/// from its top and left edges, and the box at least that large each way.
fn held(rect: [f32; 4], width: u32, height: u32) -> [f32; 4] {
    let (wide, tall) = (width as f32, height as f32);
    let (least_x, least_y) = (MARGIN.min(wide), MARGIN.min(tall));
    let x = rect[0].max(0.0).min(wide - least_x);
    let y = rect[1].max(0.0).min(tall - least_y);
    let right = (rect[0] + rect[2]).max(least_x).min(wide);
    let bottom = (rect[1] + rect[3]).max(least_y).min(tall);
    [x, y, (right - x).max(least_x), (bottom - y).max(least_y)]
}
