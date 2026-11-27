//! The pose (`pose_detector.onnx` and `pose_landmarks_detector.onnx` of
//! `pose_landmarker_full.task`, §12.6.3): the people of a picture, each with the 33 points of
//! the body and a mask of the person.
//!
//! The detector takes `[1, 224, 224, 3]` of −1..1 (assumed), the picture letterboxed; it gives
//! the regressors `[1, 2254, 12]` (a box and four points: the middle of the hips, a point on
//! the circle about the whole body, and two of the upper body) and the scores `[1, 2254, 1]`.
//! The landmarks take `[1, 256, 256, 3]` of 0..1 (assumed), a crop about the hips turned so
//! that the body stands upright in it; they give the landmarks `[1, 195]` (39 × 5: x, y and z
//! in the crop's pixels, then the visibility and the presence as logits; the first 33 are the
//! body's), the presence of a pose `[1, 1]` (a share, as `MediaPipe` reads it), the
//! segmentation `[1, 256, 256, 1]` (logits), a heatmap and the landmarks of the world (all
//! found by their sizes; the heatmap and the world are not read).

use std::f32::consts::FRAC_PI_2;

use columbina_pixels::Plane;

use super::affine::{cropped, roll, uncropped, Crop};
use super::anchors::{self, Decoding};
use super::letterbox::{letterboxed, Border};
use super::{floats, found_floats, nhwc, nms, sigmoid, Detection, Pose, Run};
use crate::error::InferError;
use crate::tensor::Output;

/// The side of the detector's square.
pub const DETECTOR: u32 = 224;

/// The side of the crop that the landmarks are found in.
pub const LANDMARKS: u32 = 256;

/// The points of the body (of the 39 that the model gives).
pub const BODY: usize = 33;

/// The least score of a person found (§12.6.3).
pub const THRESHOLD: f32 = 0.5;

/// The least presence of a pose kept, as `MediaPipe` keeps them.
pub const PRESENCE: f32 = 0.5;

/// How much larger than the circle about the body its crop is.
pub const SCALE: f32 = 1.25;

/// The landmarks that the model gives, and the values of each.
const ALL: usize = 39;
const VALUES: usize = 5;

/// The coordinates of a box of the detector: x, y, width, height, then x and y of four points.
const COORDS: usize = 12;

/// The values that the detector and the landmarks are given black and white as (assumed).
const DETECTOR_RANGE: [f32; 2] = [-1.0, 1.0];
const LANDMARKS_RANGE: [f32; 2] = [0.0, 1.0];

/// The people of `picture`, in its pixels: those that the detector finds ([`detections`]),
/// each looked at in the crop about it ([`region`]); a person whose pose is not there (a
/// presence below [`PRESENCE`]) or whose crop cannot be cut is left out. The best first.
///
/// # Errors
/// What a run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where its
/// outputs are not of the models' sizes.
pub fn people(
    picture: &Plane<[f32; 3]>,
    run_detector: Run<'_>,
    run_landmarks: Run<'_>,
) -> Result<Vec<Pose>, InferError> {
    let mut people = Vec::new();
    for found in detections(picture, run_detector)? {
        if let Some(pose) = landmarks(picture, &found, run_landmarks)? {
            people.push(pose);
        }
    }
    Ok(people)
}

/// What the detector finds in `picture`, in its pixels: boxes that score at least
/// [`THRESHOLD`], those that overlap made one ([`nms::weighted`] at [`nms::IOU`]), the best
/// first; each with the middle of the hips (point 0) and a point on the circle about the body
/// (point 1).
///
/// # Errors
/// As [`people`].
pub fn detections(
    picture: &Plane<[f32; 3]>,
    run: Run<'_>,
) -> Result<Vec<Detection<4>>, InferError> {
    if picture.width == 0 || picture.height == 0 {
        return Ok(Vec::new());
    }
    let (square, letterbox) = letterboxed(picture, DETECTOR);
    let outputs = run(vec![nhwc(&square, DETECTOR_RANGE)])?;
    let priors = anchors::anchors(&anchors::POSE);
    let count = priors.len();
    let regressors = floats(
        &outputs,
        count * COORDS,
        "the regressors of the pose detector",
    )?;
    let scores = floats(&outputs, count, "the scores of the pose detector")?;
    let decoding = Decoding {
        size: DETECTOR as f32,
        threshold: THRESHOLD,
    };
    let found: Vec<Detection<4>> = anchors::decoded::<4>(regressors, scores, &priors, decoding)
        .into_iter()
        .map(|detection| letterbox.detection(detection))
        .collect();
    Ok(nms::weighted(&found, nms::IOU))
}

/// The crop that the landmarks of `found` are looked for in: about the middle of the hips
/// (point 0), its side twice the distance from there to the circle about the body (point 1)
/// times [`SCALE`], turned so that the line from the one to the other points up.
#[must_use]
pub fn region(found: &Detection<4>) -> Crop {
    let [centre, edge] = [found.points[0], found.points[1]];
    let radius = (edge[0] - centre[0]).hypot(edge[1] - centre[1]);
    Crop {
        centre,
        side: 2.0 * radius * SCALE,
        angle: roll(centre, edge, FRAC_PI_2),
    }
}

/// The pose of the person that `found` is, in the picture's pixels; none where its crop cannot
/// be cut or it holds no pose.
fn landmarks(
    picture: &Plane<[f32; 3]>,
    found: &Detection<4>,
    run: Run<'_>,
) -> Result<Option<Pose>, InferError> {
    let crop = region(found);
    if !crop.is_usable() {
        return Ok(None);
    }
    let image = cropped(picture, crop, LANDMARKS, Border::Edge);
    let outputs = run(vec![nhwc(&image, LANDMARKS_RANGE)])?;
    let values = floats(&outputs, ALL * VALUES, "the landmarks of the pose")?;
    let flag = floats(&outputs, 1, "the presence of the pose")?;
    if flag[0] < PRESENCE {
        return Ok(None);
    }
    let map = crop.to_picture(LANDMARKS);
    let keypoints: Vec<[f32; 4]> = values
        .as_chunks::<VALUES>()
        .0
        .iter()
        .take(BODY)
        .map(|&[x, y, _, visibility, there]| {
            let [across, down] = map.apply([x, y]);
            [across, down, sigmoid(visibility), sigmoid(there)]
        })
        .collect();
    let mask =
        segmentation(&outputs).map(|plane| uncropped(&plane, crop, picture.width, picture.height));
    Ok(Some(Pose {
        rect: extent(&keypoints, picture.width, picture.height),
        score: found.score,
        keypoints,
        mask,
    }))
}

/// The segmentation that the landmarks gave, in the crop's pixels (a share of each pixel that
/// is of the person); none where they gave none.
fn segmentation(outputs: &[Output]) -> Option<Plane<f32>> {
    let side = LANDMARKS as usize;
    let logits = found_floats(outputs, side * side)?;
    Some(Plane {
        width: LANDMARKS,
        height: LANDMARKS,
        data: logits.iter().copied().map(sigmoid).collect(),
    })
}

/// The box of the points (x, y, width, height), inside a picture of `width` × `height`.
fn extent(points: &[[f32; 4]], width: u32, height: u32) -> [f32; 4] {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for point in points {
        low = [low[0].min(point[0]), low[1].min(point[1])];
        high = [high[0].max(point[0]), high[1].max(point[1])];
    }
    let (right, bottom) = (width as f32, height as f32);
    let x0 = low[0].clamp(0.0, right);
    let y0 = low[1].clamp(0.0, bottom);
    let x1 = high[0].clamp(0.0, right);
    let y1 = high[1].clamp(0.0, bottom);
    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
}
