//! The face mesh (`face_landmarks_detector.onnx` of `face_landmarker.task`, §12.6.2): the 478
//! points of a face that `BlazeFace` found, from a square crop of it turned so that its eyes
//! are level, found twice: the second time from a crop made of the first time's points, as
//! `MediaPipe`'s face landmarker follows a face from its landmarks.
//!
//! The model takes `[1, 256, 256, 3]` of 0..1 (assumed); it gives the landmarks
//! `[1, 1, 1, 1434]` (478 × 3 in the crop's pixels, z in the same scale) and the face flag
//! `[1, 1, 1, 1]`, a logit of whether a face is there (found by their sizes).

use columbina_pixels::Plane;

use super::affine::{cropped, roll, Crop};
use super::letterbox::Border;
use super::{floats, nhwc, sigmoid, FaceBox, Mesh, Run};
use crate::error::InferError;

/// The side of the crop that the model is given.
pub const SIZE: u32 = 256;

/// The points of the mesh: 468 of the face and 10 of the irises.
pub const POINTS: usize = 478;

/// How much larger than the face (the long side of its box) its crop is.
pub const SCALE: f32 = 1.5;

/// The least presence of a face whose mesh is kept (§13.2.2).
pub const PRESENCE: f32 = 0.5;

/// The values that the model is given black and white as (assumed).
const RANGE: [f32; 2] = [0.0, 1.0];

/// The outer corners of the eyes, on the viewer's left and on the viewer's right, whose line
/// the second crop is turned by.
const EYE_CORNERS: [usize; 2] = [33, 263];

/// The mesh of `face` in `picture`, in its pixels. The first crop is the face's box made square
/// on its long side times [`SCALE`], turned so that the line between its eyes is level; the
/// second, the box of the first one's points made square so, turned so that points 33 and 263
/// are level. Its presence is the second's. None where a crop cannot be cut or either finds no
/// face (a presence below [`PRESENCE`]).
///
/// # Errors
/// What a run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where its
/// outputs are not of the model's sizes.
pub fn landmarks(
    picture: &Plane<[f32; 3]>,
    face: &FaceBox,
    run: Run<'_>,
) -> Result<Option<Mesh>, InferError> {
    let first = Crop::around(face.rect, SCALE, roll(face.points[0], face.points[1], 0.0));
    let Some(rough) = pass(picture, first, run)? else {
        return Ok(None);
    };
    let [from, to] = EYE_CORNERS.map(|index| {
        let [x, y, _] = rough.points[index];
        [x, y]
    });
    let second = Crop::around(bounds(&rough.points), SCALE, roll(from, to, 0.0));
    pass(picture, second, run)
}

/// The mesh of what `crop` holds, mapped back into the picture's pixels; none where it cannot
/// be cut or holds no face. What the crop holds beyond the picture's edges is the edge's nearest
/// pixel, as `MediaPipe` crops for its landmark models by default (`BORDER_REPLICATE`).
fn pass(picture: &Plane<[f32; 3]>, crop: Crop, run: Run<'_>) -> Result<Option<Mesh>, InferError> {
    if !crop.is_usable() {
        return Ok(None);
    }
    let image = cropped(picture, crop, SIZE, Border::Edge);
    let outputs = run(vec![nhwc(&image, RANGE)])?;
    let values = floats(&outputs, POINTS * 3, "the landmarks of the face mesh")?;
    let flag = floats(&outputs, 1, "the face flag of the face mesh")?;
    let presence = sigmoid(flag[0]);
    if presence < PRESENCE {
        return Ok(None);
    }
    let map = crop.to_picture(SIZE);
    let depth = crop.side / SIZE as f32;
    let points = values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[x, y, z]| {
            let [across, down] = map.apply([x, y]);
            [across, down, z * depth]
        })
        .collect();
    Ok(Some(Mesh { points, presence }))
}

/// The box of `points` (x, y, width, height), by their x and y.
fn bounds(points: &[[f32; 3]]) -> [f32; 4] {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for point in points {
        low = [low[0].min(point[0]), low[1].min(point[1])];
        high = [high[0].max(point[0]), high[1].max(point[1])];
    }
    [low[0], low[1], high[0] - low[0], high[1] - low[1]]
}
