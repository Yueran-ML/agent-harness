//! The models of the photos' AI (spec §12.6): the picture that each model is given made into
//! the tensors that it takes, and what it gives back made into what the jobs use, in the pixels
//! of the picture that it was given (the jobs map them to the picture of the photo).
//!
//! Every function here is given its pictures as [`Plane`]s of display sRGB values 0..1 (of
//! bytes where it says so) and runs its model through a [`Run`]: in the server a closure over
//! `Runtime::run` of the model's file with the job's cancel, in the tests a fake. A run that is
//! cancelled, a file that is missing or corrupt and a run that fails come back as the
//! [`InferError`] that the run gave, so that they reach the job; outputs that are not of the
//! sizes that a model's contract says are a failed run.
//!
//! The inputs are made in the order of the registry. The outputs are found by their sizes, the
//! first of a size in the order that the run gives them, so that the order of a conversion does
//! not matter where the sizes differ.
//!
//! Nothing here touches the runtime: no type of `ort`, only the crate's [`Input`] and
//! [`Output`]; and nothing of `columbina-retouch` (the guided refinement of the parts and the
//! masks is the server's).

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::float_cmp,
    reason = "the processing of the models counts pixels in floats and back, names the \
              channels and the axes of a crop alike but for which they are of, and tells \
              values that floats hold exactly to the bit"
)]

pub mod affine;
pub mod anchors;
pub mod birefnet;
pub mod blazeface;
pub mod efficientsam;
pub mod esrgan;
pub mod face_mesh;
pub mod frames;
pub mod letterbox;
pub mod migan;
pub mod modnet;
pub mod nms;
pub mod pose;
pub mod region;
pub mod selfie;
pub mod sound;
pub mod speech;

use columbina_pixels::Plane;

use crate::error::InferError;
use crate::tensor::{Input, Output, OutputData};

// The functions of §12.6, also by their own names here, so that a job may call
// `models::detect` as well as `models::blazeface::detect`.
pub use birefnet::subject;
pub use blazeface::{detect, detect_tiled};
pub use efficientsam::{segment, sky};
pub use esrgan::upscale;
pub use face_mesh::landmarks;
pub use migan::fill;
pub use modnet::person;
pub use pose::people;
pub use selfie::parts;

/// A model's file run on its inputs, in the registry's order: in the server, a closure over
/// `Runtime::run(model, file, inputs, &context.cancel)`; in the tests, a fake.
pub type Run<'a> = &'a dyn Fn(Vec<Input>) -> Result<Vec<Output>, InferError>;

/// A box that a detector found, in the pixels of the picture that it was given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detection<const N: usize> {
    /// x, y, width and height.
    pub rect: [f32; 4],
    /// How sure the detector is, 0..1.
    pub score: f32,
    /// Its points, x and y, in the order of the model.
    pub points: [[f32; 2]; N],
}

/// A face that `BlazeFace` found ([`blazeface`]): its box, its score, and its six points: the
/// eye on the viewer's left, the eye on the viewer's right, the tip of the nose, the middle of
/// the mouth, the ear on the viewer's left and the ear on the viewer's right.
pub type FaceBox = Detection<6>;

/// The mesh of a face ([`face_mesh`]): 478 points (468 of the mesh, then 10 of the irises), x
/// and y in the pixels of the picture, z the depth in the same scale (larger is farther); and
/// how sure the model is that a face is there, 0..1.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub points: Vec<[f32; 3]>,
    pub presence: f32,
}

/// A person that the pose found ([`pose`]), in the pixels of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// The box of the body's points (x, y, width, height), inside the picture.
    pub rect: [f32; 4],
    /// How sure the detector is of the person, 0..1.
    pub score: f32,
    /// The 33 points of the body: x, y, and the visibility and the presence of each, 0..1.
    pub keypoints: Vec<[f32; 4]>,
    /// How much each pixel of the picture is of the person, 0..1, where the model gives it.
    pub mask: Option<Plane<f32>>,
}

/// The logistic function: a logit made a share, 0..1.
pub(crate) fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// The place of pixel (x, y) in the samples of a plane `width` wide.
pub(crate) fn at(width: u32, x: u32, y: u32) -> usize {
    y as usize * width as usize + x as usize
}

/// The pixel (x, y) whose place in the samples of a plane `width` wide is `index`.
pub(crate) fn pixel_at(index: usize, width: u32) -> (u32, u32) {
    let width = width.max(1) as usize;
    ((index % width) as u32, (index / width) as u32)
}

/// A run whose outputs are not what the model's contract says (§12.6): a failed run.
pub(crate) fn broken(message: String) -> InferError {
    InferError::Run(message)
}

/// `picture` as one tensor `[1, height, width, 3]`, each value v made `low + v · (high − low)`
/// of `range`.
pub(crate) fn nhwc(picture: &Plane<[f32; 3]>, range: [f32; 2]) -> Input {
    let span = range[1] - range[0];
    let mut data = Vec::with_capacity(picture.data.len() * 3);
    for pixel in &picture.data {
        data.extend(pixel.map(|value| range[0] + value * span));
    }
    Input::F32 {
        shape: vec![1, picture.height as usize, picture.width as usize, 3],
        data,
    }
}

/// `picture` as one tensor `[1, 3, height, width]`, each value of channel c made
/// `(v − mean[c]) / deviation[c]`.
pub(crate) fn nchw(picture: &Plane<[f32; 3]>, mean: [f32; 3], deviation: [f32; 3]) -> Input {
    let pixels = picture.data.len();
    let mut data = vec![0.0; 3 * pixels];
    for (index, pixel) in picture.data.iter().enumerate() {
        for (channel, value) in pixel.iter().enumerate() {
            data[channel * pixels + index] = (value - mean[channel]) / deviation[channel];
        }
    }
    Input::F32 {
        shape: vec![1, 3, picture.height as usize, picture.width as usize],
        data,
    }
}

/// The values of the first output of `outputs` that holds `count` floats, if any does.
fn found_floats(outputs: &[Output], count: usize) -> Option<&[f32]> {
    outputs.iter().find_map(|output| match &output.data {
        OutputData::F32(values) if values.len() == count => Some(values.as_slice()),
        _ => None,
    })
}

/// The values of the first output of `outputs` that holds `count` floats: `what` they are of.
pub(crate) fn floats<'a>(
    outputs: &'a [Output],
    count: usize,
    what: &str,
) -> Result<&'a [f32], InferError> {
    found_floats(outputs, count)
        .ok_or_else(|| broken(format!("{what}: no output of {count} floats")))
}

/// The values of the first output of `outputs` that holds `count` bytes, or `count` floats of
/// 0..255 (rounded): `what` they are of.
pub(crate) fn bytes(outputs: &[Output], count: usize, what: &str) -> Result<Vec<u8>, InferError> {
    for output in outputs {
        match &output.data {
            OutputData::U8(values) if values.len() == count => return Ok(values.clone()),
            OutputData::F32(values) if values.len() == count => {
                return Ok(values
                    .iter()
                    .map(|value| value.round().clamp(0.0, 255.0) as u8)
                    .collect());
            }
            _ => {}
        }
    }
    Err(broken(format!("{what}: no output of {count} bytes")))
}

#[cfg(test)]
mod tests;
