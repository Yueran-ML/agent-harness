//! `SFace` of `OpenCV` Zoo (`face_recognition_sface_2021dec.onnx`): what tells one person's face
//! from another's (D30), of the face aligned by its five points as `OpenCV`'s
//! `FaceRecognizerSF` aligns it (`alignCrop` of `objdetect/src/face_recognize.cpp`, read, not
//! copied): the similarity (a turn, one scale and a move) that takes the five points of
//! `YuNet` nearest, by least squares, to those of the `ArcFace` reference, and the face sampled
//! through it into 112 × 112. No Face Mesh: the five points are `YuNet`'s.
//!
//! The model takes `data` `[1, 3, 112, 112]`: red, green and blue of 0..255 (spec §8.2,
//! assumed); it gives `fc1` `[1, 128]`, which is L2-normalised here, so that the cosine of two
//! faces is the dot product of their embeddings; two faces whose cosine is at least
//! [`SAME_PERSON`] are of one person, as `OpenCV` tells them.

use columbina_pixels::Plane;

use super::{floats_named, planar, RGB};
use crate::error::InferError;
use crate::models::affine::{cropped, Affine, Crop};
use crate::models::letterbox::Border;
use crate::models::{broken, Run};

/// The side of the aligned face.
pub const SIZE: u32 = 112;

/// The length of an embedding.
pub const LENGTH: usize = 128;

/// The `ArcFace` reference of 112 × 112: the five points of a face aligned, in `YuNet`'s
/// order (right eye, left eye, tip of the nose, right and left corner of the mouth), x and y of
/// the pixels of the aligned face as `OpenCV` counts them (from the centre of the first).
pub const REFERENCE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

/// The least cosine of the embeddings of two faces of one person (`OpenCV`'s threshold).
pub const SAME_PERSON: f32 = 0.363;

/// What the output is of, in what a failed run says.
const WHAT: &str = "the embedding of SFace";

/// The embedding of the face of `picture` whose five points are `points` (`YuNet`'s, in the
/// picture's pixels, centres at +0.5): the face [`aligned`], given to the model in red, green
/// and blue of 0..255, its output L2-normalised ([`normalised`]).
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its output is not of the model's size.
pub fn embedding(
    picture: &Plane<[f32; 3]>,
    points: &[[f32; 2]; 5],
    run: Run<'_>,
) -> Result<Vec<f32>, InferError> {
    embedding_of(&aligned(picture, points), run)
}

/// The embedding of a face already [`aligned`] ([`SIZE`] × [`SIZE`]), so that a caller that
/// looks at the aligned face too (People's sharpness of it) aligns it once: given to the model
/// in red, green and blue of 0..255, its output L2-normalised ([`normalised`]).
///
/// # Errors
/// A failed run where `face` is not of [`SIZE`] × [`SIZE`] pixels or the output is not of the
/// model's size; what the run gives ([`InferError::Cancelled`] where it was cancelled).
pub fn embedding_of(face: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Vec<f32>, InferError> {
    let pixels = SIZE as usize * SIZE as usize;
    if face.width != SIZE || face.height != SIZE || face.data.len() < pixels {
        return Err(broken(format!(
            "{WHAT}: a face of {} × {} is not aligned",
            face.width, face.height
        )));
    }
    let outputs = run(vec![planar(face, RGB, [0.0; 3], [255.0; 3])])?;
    let values = floats_named(&outputs, "fc1", 0, LENGTH, WHAT)?;
    Ok(normalised(values))
}

/// The face of `picture` whose five points are `points` (in its pixels) aligned into
/// [`SIZE`] × [`SIZE`]: sampled through the [`alignment`] of the points (black beyond the
/// picture), each pixel the mean of a few bilinear samples where the face shrinks. Points that
/// tell no turn and no scale (one point, five times) give the square of the reference's scale
/// about them.
#[must_use]
pub fn aligned(picture: &Plane<[f32; 3]>, points: &[[f32; 2]; 5]) -> Plane<[f32; 3]> {
    let crop = alignment(points)
        .and_then(crop_of)
        .unwrap_or_else(|| about(picture, points));
    cropped(picture, crop, SIZE, Border::Zero)
}

/// The similarity that takes `points` (a face's five points, in the pixels of its picture)
/// nearest, by least squares, to the [`REFERENCE`] taken at the centres of its pixels (each
/// point + 0.5), as a map from the picture's pixels to those of the aligned face; none where
/// the points are one point, or not finite.
///
/// Of the points p and the reference q, both less their means: the map's turn and scale are
/// `(Σ p·q, Σ p×q) / Σ |p|²` (the cosine and the sine of its turn, times its scale), as the
/// least squares of a similarity of the plane give them, a reflection never taken.
#[must_use]
pub fn alignment(points: &[[f32; 2]; 5]) -> Option<Affine> {
    let source = points.map(|[x, y]| [f64::from(x), f64::from(y)]);
    let target = REFERENCE.map(|[x, y]| [f64::from(x) + 0.5, f64::from(y) + 0.5]);
    let (from, to) = (mean(&source), mean(&target));
    let (mut along, mut across, mut spread) = (0.0, 0.0, 0.0);
    for (p, q) in source.iter().zip(&target) {
        let (px, py) = (p[0] - from[0], p[1] - from[1]);
        let (qx, qy) = (q[0] - to[0], q[1] - to[1]);
        along += px * qx + py * qy;
        across += px * qy - py * qx;
        spread += px * px + py * py;
    }
    if !spread.is_finite() || spread <= 0.0 {
        return None;
    }
    let (cos, sin) = (along / spread, across / spread);
    let x = to[0] - (cos * from[0] - sin * from[1]);
    let y = to[1] - (sin * from[0] + cos * from[1]);
    let map = Affine([
        [cos as f32, (-sin) as f32, x as f32],
        [sin as f32, cos as f32, y as f32],
    ]);
    map.0
        .iter()
        .flatten()
        .all(|value| value.is_finite())
        .then_some(map)
}

/// `values` divided by their length (L2); as they are where their length is 0 or not finite.
#[must_use]
pub fn normalised(values: &[f32]) -> Vec<f32> {
    let length = values
        .iter()
        .map(|value| f64::from(*value) * f64::from(*value))
        .sum::<f64>()
        .sqrt();
    if length > 0.0 && length.is_finite() {
        values
            .iter()
            .map(|value| (f64::from(*value) / length) as f32)
            .collect()
    } else {
        values.to_vec()
    }
}

/// The mean of five points.
fn mean(points: &[[f64; 2]; 5]) -> [f64; 2] {
    let mut sum = [0.0; 2];
    for point in points {
        sum[0] += point[0];
        sum[1] += point[1];
    }
    [sum[0] / 5.0, sum[1] / 5.0]
}

/// The crop that `map` (from the picture's pixels to the aligned face's) cuts of the picture:
/// the square whose pixels the map takes onto the face's, turned and scaled as the map's inverse
/// is; none where it cannot be cut.
fn crop_of(map: Affine) -> Option<Crop> {
    let [[cos, _, _], [sin, _, _]] = map.0;
    let scale = cos.hypot(sin);
    let back = map.inverse()?;
    let middle = SIZE as f32 / 2.0;
    let crop = Crop {
        centre: back.apply([middle, middle]),
        side: SIZE as f32 / scale,
        angle: (-sin).atan2(cos),
    };
    crop.is_usable().then_some(crop)
}

/// The square of the reference's scale (one pixel of the picture a pixel of the face), not
/// turned, about the mean of the finite ones of `points`, or about the middle of `picture`
/// where none is.
fn about(picture: &Plane<[f32; 3]>, points: &[[f32; 2]; 5]) -> Crop {
    let finite: Vec<[f32; 2]> = points
        .iter()
        .copied()
        .filter(|point| point.iter().all(|value| value.is_finite()))
        .collect();
    let centre = if finite.is_empty() {
        [picture.width as f32 / 2.0, picture.height as f32 / 2.0]
    } else {
        let count = finite.len() as f32;
        let [x, y] = finite.iter().fold([0.0, 0.0], |sum, point| {
            [sum[0] + point[0], sum[1] + point[1]]
        });
        [x / count, y / count]
    };
    Crop {
        centre,
        side: SIZE as f32,
        angle: 0.0,
    }
}
