//! Causal `BootsTAPIR` of tapnet (`bootstapir_query.onnx` and `bootstapir_step.onnx`, converted
//! by the author: spec §8.2): points of one frame followed through the frames after it, one step
//! a frame, its recurrent state carried from each step to the next, as tapnet's online `TAPIR`
//! follows them (read, not copied).
//!
//! Both graphs are given the frame stretched to 256 × 256, `[1, 256, 256, 3]` of −1..1, as
//! tapnet's demonstrations give it. The query graph takes the points, `[1, n, 2]` (x and y in
//! the pixels of 256), and gives their `features` `[1, n, 256]`; the step graph takes the frame,
//! the features and the `state` `[1, n, 512]` (zeros at the first step) and gives the points'
//! `tracks` `[1, n, 2]`, the logits of their `occlusion` and of their `uncertainty` (`[1, n]`)
//! and the `state` of the next step. A point is hidden where it is not seen as tapnet sees it:
//! `(1 − σ(occlusion)) · (1 − σ(uncertainty))` not above one half.

use columbina_pixels::Plane;

use super::{floats_named, taken};
use crate::error::InferError;
use crate::models::letterbox::resized;
use crate::models::{nhwc, sigmoid, Run};
use crate::tensor::Input;

/// The side of the square that both graphs are given a frame stretched to.
pub const SIDE: u32 = 256;

/// The features of a point that the query gives.
pub const FEATURES: usize = 256;

/// The recurrent state of a point that the step takes and gives.
pub const STATE: usize = 512;

/// The values that both graphs are given black and white as.
const RANGE: [f32; 2] = [-1.0, 1.0];

/// What the step's outputs are of, in what a failed run says.
const WHAT: &str = "the step of BootsTAPIR";

/// The points that are followed: the features of each, which the query gave, and their
/// recurrent state, which each step gives the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Points {
    count: usize,
    features: Vec<f32>,
    state: Vec<f32>,
}

impl Points {
    /// How many points are followed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether no point is followed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// Where a point is at a frame: x and y in shares of the frame; whether it is hidden; and how
/// unsure the model is of where it is, 0..1 (the logistic of its logit of uncertainty).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tracked {
    pub at: [f32; 2],
    pub occluded: bool,
    pub uncertainty: f32,
}

/// The points `points` (x and y in shares) of `frame` made ready to be followed: their
/// features, of the query graph, and a state of zeros. No points run nothing.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its output is not of the model's size.
pub fn query(
    frame: &Plane<[f32; 3]>,
    points: &[[f32; 2]],
    run: Run<'_>,
) -> Result<Points, InferError> {
    let count = points.len();
    if count == 0 {
        return Ok(Points {
            count,
            features: Vec::new(),
            state: Vec::new(),
        });
    }
    let side = SIDE as f32;
    let at = Input::F32 {
        shape: vec![1, count, 2],
        data: points
            .iter()
            .flat_map(|&[x, y]| [x * side, y * side])
            .collect(),
    };
    let mut outputs = run(vec![picture(frame), at])?;
    let features = taken(
        &mut outputs,
        "features",
        0,
        count * FEATURES,
        "the query of BootsTAPIR",
    )?;
    Ok(Points {
        count,
        features,
        state: vec![0.0; count * STATE],
    })
}

/// Where `points` are at `frame`, the next frame after the last they were followed to (or the
/// frame of their query, at the first step), in their order; their state made the step's.
/// No points run nothing.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its outputs are not of the model's sizes. The points keep the state they had.
pub fn step(
    frame: &Plane<[f32; 3]>,
    points: &mut Points,
    run: Run<'_>,
) -> Result<Vec<Tracked>, InferError> {
    let count = points.count;
    if count == 0 {
        return Ok(Vec::new());
    }
    let width = points.state.len() / count;
    let inputs = vec![
        picture(frame),
        Input::F32 {
            shape: vec![1, count, FEATURES],
            data: points.features.clone(),
        },
        Input::F32 {
            shape: vec![1, count, width],
            data: points.state.clone(),
        },
    ];
    let mut outputs = run(inputs)?;
    let state = taken(&mut outputs, "state", 3, count * width, WHAT)?;
    let tracks = floats_named(&outputs, "tracks", 0, 2 * count, WHAT)?;
    let occlusion = floats_named(&outputs, "occlusion", 1, count, WHAT)?;
    let uncertainty = floats_named(&outputs, "uncertainty", 2, count, WHAT)?;
    let side = SIDE as f32;
    let tracked = tracks
        .as_chunks::<2>()
        .0
        .iter()
        .zip(occlusion)
        .zip(uncertainty)
        .map(|((&[x, y], &hidden), &unsure)| {
            let (hidden, unsure) = (sigmoid(hidden), sigmoid(unsure));
            Tracked {
                at: [x / side, y / side],
                occluded: (1.0 - hidden) * (1.0 - unsure) <= 0.5,
                uncertainty: unsure,
            }
        })
        .collect();
    points.state = state;
    Ok(tracked)
}

/// A frame as both graphs take it: stretched to [`SIDE`] × [`SIDE`], each pixel's channels
/// together, of −1..1.
fn picture(frame: &Plane<[f32; 3]>) -> Input {
    nhwc(&resized(frame, SIDE, SIDE), RANGE)
}
