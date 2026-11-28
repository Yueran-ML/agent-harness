//! The models of the video's region vision (video spec §8.4 `region/`): the masks of objects
//! followed through a clip by `EdgeTAM` and SAM 2.1 Hiera-T, one loop for both ([`video_seg`]),
//! points followed from frame to frame by causal `BootsTAPIR` ([`tapir`]), a box followed by
//! `VitTrack` ([`vittrack`]), the faces of People found by `YuNet` ([`yunet`]) and told apart by
//! `SFace` ([`sface`], D30), and the objects of a picture found by D-FINE-N ([`dfine`]).
//!
//! As with the photos' models (`super`), every function here is given its pictures as
//! [`Plane`]s of display sRGB 0..1 and runs its models through `Run`s: in the server closures
//! over `Runtime::run` of the model's graph with the job's cancel, in the tests fakes. A run
//! that is cancelled or fails comes back as the error that it gave; outputs that are not of the
//! sizes of a model's contract are a failed run. Points and boxes that a caller gives and is
//! given are in shares of the picture (x right, y down, 0..1 over its width and its height:
//! spec §2), a box as x, y, width and height, except where a function says pixels.
//!
//! The outputs of a graph are found by the names that the registry assumes for them, else by
//! their place in the registry's order (the runtime gives them in that order: by name where the
//! file's names are the registry's, by place where they are not). Several outputs of these
//! graphs are of one size, so they cannot be told apart by their sizes as the photos' are.

use columbina_pixels::Plane;

use crate::error::InferError;
use crate::models::broken;
use crate::tensor::{Input, Output, OutputData};

pub mod dfine;
pub mod sface;
pub mod tapir;
pub mod video_seg;
pub mod vittrack;
pub mod yunet;

/// The channels of a picture in the order red, green, blue: for [`planar`].
pub(crate) const RGB: [usize; 3] = [0, 1, 2];

/// The channels of a picture in the order blue, green, red, as `OpenCV` reads pictures: for
/// [`planar`].
pub(crate) const BGR: [usize; 3] = [2, 1, 0];

/// `picture` as one tensor `[1, 3, height, width]` whose channel k holds, of each pixel, its
/// channel `order[k]` less `mean[k]`, times `gain[k]`.
pub(crate) fn planar(
    picture: &Plane<[f32; 3]>,
    order: [usize; 3],
    mean: [f32; 3],
    gain: [f32; 3],
) -> Input {
    let pixels = picture.width as usize * picture.height as usize;
    let mut data = vec![0.0; 3 * pixels];
    for (index, pixel) in picture.data.iter().take(pixels).enumerate() {
        for (channel, &from) in order.iter().enumerate() {
            data[channel * pixels + index] = (pixel[from] - mean[channel]) * gain[channel];
        }
    }
    Input::F32 {
        shape: vec![1, 3, picture.height as usize, picture.width as usize],
        data,
    }
}

/// The place in `outputs` of the output named `name`, else the place `at` where there is one.
fn place(outputs: &[Output], name: &str, at: usize) -> Option<usize> {
    outputs
        .iter()
        .position(|output| output.name == name)
        .or_else(|| (at < outputs.len()).then_some(at))
}

/// The floats of the output named `name` (else of the one at `at`), however many it holds:
/// `what` they are of.
pub(crate) fn any_floats<'a>(
    outputs: &'a [Output],
    name: &str,
    at: usize,
    what: &str,
) -> Result<&'a [f32], InferError> {
    let Some(index) = place(outputs, name, at) else {
        return Err(broken(format!("{what}: no output {name}")));
    };
    match &outputs[index].data {
        OutputData::F32(values) => Ok(values.as_slice()),
        _ => Err(broken(format!(
            "{what}: the output {name} is not of floats"
        ))),
    }
}

/// The floats of the output named `name` (else of the one at `at`), which must hold `count` of
/// them: `what` they are of.
pub(crate) fn floats_named<'a>(
    outputs: &'a [Output],
    name: &str,
    at: usize,
    count: usize,
    what: &str,
) -> Result<&'a [f32], InferError> {
    let values = any_floats(outputs, name, at, what)?;
    if values.len() == count {
        Ok(values)
    } else {
        Err(broken(format!(
            "{what}: the output {name} holds {} floats, not {count}",
            values.len()
        )))
    }
}

/// As [`floats_named`], the floats moved out of `outputs` (the output left empty), so that the
/// large outputs of the predictor are not copied.
pub(crate) fn taken(
    outputs: &mut [Output],
    name: &str,
    at: usize,
    count: usize,
    what: &str,
) -> Result<Vec<f32>, InferError> {
    let Some(index) = place(outputs, name, at) else {
        return Err(broken(format!("{what}: no output {name}")));
    };
    match &mut outputs[index].data {
        OutputData::F32(values) if values.len() == count => Ok(std::mem::take(values)),
        _ => Err(broken(format!(
            "{what}: the output {name} is not of {count} floats"
        ))),
    }
}

/// The integers of the output named `name` (else of the one at `at`), which must hold `count`
/// of them, of 64 bits or floats (rounded): `what` they are of.
pub(crate) fn integers_named(
    outputs: &[Output],
    name: &str,
    at: usize,
    count: usize,
    what: &str,
) -> Result<Vec<i64>, InferError> {
    let Some(index) = place(outputs, name, at) else {
        return Err(broken(format!("{what}: no output {name}")));
    };
    match &outputs[index].data {
        OutputData::I64(values) if values.len() == count => Ok(values.clone()),
        OutputData::F32(values) if values.len() == count => {
            Ok(values.iter().map(|value| value.round() as i64).collect())
        }
        _ => Err(broken(format!(
            "{what}: the output {name} is not of {count} integers"
        ))),
    }
}

/// A point of a picture of `width` × `height` pixels in shares of it.
pub(crate) fn share(point: [f32; 2], width: u32, height: u32) -> [f32; 2] {
    [
        point[0] / width.max(1) as f32,
        point[1] / height.max(1) as f32,
    ]
}

/// A rectangle of a picture of `width` × `height` pixels (x, y, width, height) in shares of it.
pub(crate) fn shares(rect: [f32; 4], width: u32, height: u32) -> [f32; 4] {
    let (wide, tall) = (width.max(1) as f32, height.max(1) as f32);
    [
        rect[0] / wide,
        rect[1] / tall,
        rect[2] / wide,
        rect[3] / tall,
    ]
}

/// A rectangle in shares of a picture of `width` × `height` pixels (x, y, width, height) in
/// its pixels.
pub(crate) fn pixels(rect: [f32; 4], width: u32, height: u32) -> [f32; 4] {
    let (wide, tall) = (width as f32, height as f32);
    [
        rect[0] * wide,
        rect[1] * tall,
        rect[2] * wide,
        rect[3] * tall,
    ]
}

#[cfg(test)]
mod tests;
