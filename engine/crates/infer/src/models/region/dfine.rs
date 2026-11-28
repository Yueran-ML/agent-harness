//! D-FINE-N of COCO (`dfine_n_coco.onnx`, converted by the author with D-FINE's own export,
//! spec §8.2): the objects of a picture, found on it letterboxed into the detector's square as
//! D-FINE's own script letterboxes it (as large as it fits, in the middle, black about it).
//!
//! The detector takes `images` `[1, 3, 640, 640]` (red, green and blue of 0..1) and
//! `orig_target_sizes` `[1, 2]` (64-bit integers: the size that its boxes are given in, here
//! the square's own, so that they are mapped back through the letterbox here); it gives, of
//! each of its 300 queries, `labels` `[1, 300]` (the class, of COCO's 80 counted from 0),
//! `boxes` `[1, 300, 4]` (x0, y0, x1, y1 in the size given) and `scores` `[1, 300]` (0..1).
//! It needs no suppression of boxes that overlap.

use columbina_pixels::Plane;

use super::{floats_named, integers_named, shares};
use crate::error::InferError;
use crate::models::letterbox::{letterboxed, Letterbox};
use crate::models::{nchw, Run};
use crate::tensor::Input;

/// The side of the detector's square.
pub const SIZE: u32 = 640;

/// The least score of an object that Smart Reframe keeps (spec §8.4).
pub const LEAST: f32 = 0.4;

/// The queries of the detector: the most objects it gives.
pub const QUERIES: usize = 300;

/// The class of a person, of COCO's 80.
pub const PERSON: u32 = 0;

/// What the outputs are of, in what a failed run says.
const WHAT: &str = "the objects of D-FINE";

/// An object that D-FINE found: its class (of COCO's 80, counted from 0), its box (x, y,
/// width, height) in shares of the picture, cut to the picture, and its score, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    pub class: u32,
    pub rect: [f32; 4],
    pub score: f32,
}

/// The objects of `picture` that score at least `least` ([`LEAST`] for Smart Reframe), the
/// best first: their boxes mapped back from the square into the picture and cut to it; a box
/// that holds nothing of the picture is left out. None of a picture of no pixels.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its outputs are not of the detector's sizes.
pub fn detect(
    picture: &Plane<[f32; 3]>,
    least: f32,
    run: Run<'_>,
) -> Result<Vec<Object>, InferError> {
    let (width, height) = (picture.width, picture.height);
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }
    let (square, letterbox) = letterboxed(picture, SIZE);
    let sizes = Input::I64 {
        shape: vec![1, 2],
        data: vec![i64::from(SIZE), i64::from(SIZE)],
    };
    let outputs = run(vec![nchw(&square, [0.0; 3], [1.0; 3]), sizes])?;
    let labels = integers_named(&outputs, "labels", 0, QUERIES, WHAT)?;
    let boxes = floats_named(&outputs, "boxes", 1, QUERIES * 4, WHAT)?;
    let scores = floats_named(&outputs, "scores", 2, QUERIES, WHAT)?;
    let mut objects = Vec::new();
    for ((&label, &corners), &score) in labels.iter().zip(boxes.as_chunks::<4>().0).zip(scores) {
        if score >= least {
            objects.extend(object(label, corners, score, letterbox, [width, height]));
        }
    }
    objects.sort_by(|a, b| b.score.total_cmp(&a.score));
    Ok(objects)
}

/// The object of one query: its corners in the square mapped back into the picture of `size`
/// (width, height), cut to it, in shares of it; none of a class that cannot be one or of a box
/// that is not finite or holds nothing of the picture.
fn object(
    label: i64,
    corners: [f32; 4],
    score: f32,
    letterbox: Letterbox,
    size: [u32; 2],
) -> Option<Object> {
    let class = u32::try_from(label).ok()?;
    if !corners.iter().all(|value| value.is_finite()) {
        return None;
    }
    let [x0, y0] = letterbox.picture_of([corners[0], corners[1]]);
    let [x1, y1] = letterbox.picture_of([corners[2], corners[3]]);
    let (wide, tall) = (size[0] as f32, size[1] as f32);
    let left = x0.min(x1).max(0.0);
    let right = x0.max(x1).min(wide);
    let top = y0.min(y1).max(0.0);
    let bottom = y0.max(y1).min(tall);
    (left < right && top < bottom).then(|| Object {
        class,
        rect: shares(
            [left, top, right - left, bottom - top],
            size[0],
            size[1],
        ),
        score,
    })
}
