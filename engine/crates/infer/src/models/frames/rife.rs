//! RIFE 4.25 (`rife_425`, §8.2, §10.2): the in-between of two pictures at a time between them,
//! for Speed Warp and the Smooth Cut. The author exports its head ([`HEAD`]: a picture's
//! feature, made once for each picture and given to both pairs that the picture is in) and its
//! flow at three scales, each a file of its own with the scale fixed in it ([`Scale::file`]).
//!
//! The head takes `image` `[1, 3, h, w]` of 0..1 and gives `feature` `[1, 4, h, w]`; the flow
//! takes `image0` and `image1` `[1, 3, h, w]`, `feature0` and `feature1` `[1, 4, h, w]` and
//! `time` `[1, 1, 1, 1]`, and gives `image` `[1, 3, h, w]`. As Practical-RIFE's own script pads
//! them, the pictures are padded with zeros on their right and their bottom to sides that are
//! multiples of [`Scale::multiple`] (128 at the full scale, 256 at half and 512 at a quarter),
//! and the in-between is cut back to the pictures' size and held to 0..1. The pictures are the
//! R'G'B' codes of their source, as the in-between is mixed of them.

use columbina_pixels::Plane;

use crate::error::InferError;
use crate::models::{broken, floats, Run};
use crate::tensor::Input;

/// The model's id in the registry.
pub const MODEL: &str = "rife_425";

/// The file of the head, which makes a picture's feature.
pub const HEAD: &str = "rife425_head.onnx";

/// The most lines of a picture whose in-betweens are made at the full scale by Better.
pub const FULL_LINES: u32 = 1080;

/// The channels of a feature.
pub const FEATURE_CHANNELS: usize = 4;

/// The scale that the flow of RIFE works at: smaller for large pictures and large motions, as
/// Practical-RIFE's `--scale` (1, 0.5, 0.25).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scale {
    Full,
    Half,
    Quarter,
}

/// The scales from the finest, one step apart.
const SCALES: [Scale; 3] = [Scale::Full, Scale::Half, Scale::Quarter];

impl Scale {
    /// What the sides of the pictures are padded to a multiple of at this scale.
    #[must_use]
    pub fn multiple(self) -> u32 {
        match self {
            Scale::Full => 128,
            Scale::Half => 256,
            Scale::Quarter => 512,
        }
    }

    /// The file of the flow at this scale.
    #[must_use]
    pub fn file(self) -> &'static str {
        match self {
            Scale::Full => "rife425_flow_s100.onnx",
            Scale::Half => "rife425_flow_s050.onnx",
            Scale::Quarter => "rife425_flow_s025.onnx",
        }
    }

    /// Its name in the settings of the series that keep the in-betweens (§10.2).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Scale::Full => "full",
            Scale::Half => "half",
            Scale::Quarter => "quarter",
        }
    }

    /// The size (width, height) that a picture of `width` × `height` is padded to.
    #[must_use]
    pub fn padded(self, width: u32, height: u32) -> (u32, u32) {
        let multiple = self.multiple();
        (
            width.next_multiple_of(multiple),
            height.next_multiple_of(multiple),
        )
    }
}

/// How far things move in a clip, as the project's or the clip's Motion Range says (the
/// model's `MotionRange`, which the server maps to this: the crate does not depend on the
/// model's).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Range {
    Small,
    Medium,
    Large,
}

/// What the head of RIFE makes of one picture, which every pair that the picture is in takes:
/// its values (`[1, 4, h, w]`, channels first) and the size (width, height) of the picture
/// padded, which they are of.
#[derive(Clone, Debug, PartialEq)]
pub struct Feature(pub Vec<f32>, pub (u32, u32));

/// The scale that the in-betweens of pictures of `height` lines are made at: by Better
/// (`better`), the full scale at [`FULL_LINES`] or fewer, else half; by Faster one step
/// smaller; a Large motion range one step smaller again and a Small one a step larger, never
/// larger than the full scale nor smaller than a quarter.
#[must_use]
pub fn scale_for(height: u32, better: bool, range: Range) -> Scale {
    let moved = match range {
        Range::Small => -1,
        Range::Medium => 0,
        Range::Large => 1,
    };
    let step = i32::from(height > FULL_LINES) + i32::from(!better) + moved;
    SCALES[step.clamp(0, 2) as usize]
}

/// The feature of `picture` by the head of RIFE (`run_head`), the picture padded as `scale`
/// pads it; the feature of a picture of no pixels is empty and nothing is run.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// its output is not of the size of a feature of the picture padded.
pub fn feature(
    picture: &Plane<[f32; 3]>,
    scale: Scale,
    run_head: Run<'_>,
) -> Result<Feature, InferError> {
    let (width, height) = scale.padded(picture.width, picture.height);
    if width == 0 || height == 0 {
        return Ok(Feature(Vec::new(), (width, height)));
    }
    let outputs = run_head(vec![padded(picture, width, height)])?;
    let count = FEATURE_CHANNELS * width as usize * height as usize;
    let values = floats(&outputs, count, "the feature of RIFE")?;
    Ok(Feature(values.to_vec(), (width, height)))
}

/// The in-between of `a` and `b` (pictures of one size, R'G'B' 0..1) at time `t`, 0 < t < 1
/// from `a` to `b`, by the flow of RIFE at `scale` (`run_flow`), given the features of the two
/// pictures (`fa`, `fb`, of [`feature`] at a scale that pads them alike); of the pictures' size,
/// held to 0..1. Pictures of no pixels give one of no pixels and nothing is run.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// the pictures are not of one size, `t` is not between 0 and 1, a feature is not of the size
/// that the pictures are padded to, or the output is not of the size of the pictures padded.
pub fn between(
    a: &Plane<[f32; 3]>,
    b: &Plane<[f32; 3]>,
    fa: &Feature,
    fb: &Feature,
    t: f32,
    scale: Scale,
    run_flow: Run<'_>,
) -> Result<Plane<[f32; 3]>, InferError> {
    if (a.width, a.height) != (b.width, b.height) {
        return Err(broken(format!(
            "RIFE is given pictures of {} × {} and {} × {}",
            a.width, a.height, b.width, b.height
        )));
    }
    let inside = t > 0.0 && t < 1.0;
    if !inside {
        return Err(broken(format!(
            "RIFE makes in-betweens at times between 0 and 1, not at {t}"
        )));
    }
    let (width, height) = scale.padded(a.width, a.height);
    if width == 0 || height == 0 {
        return Ok(Plane {
            width: a.width,
            height: a.height,
            data: Vec::new(),
        });
    }
    let pixels = width as usize * height as usize;
    for Feature(values, size) in [fa, fb] {
        if *size != (width, height) || values.len() != FEATURE_CHANNELS * pixels {
            let (wide, tall) = *size;
            return Err(broken(format!(
                "a feature of RIFE of {wide} × {tall} is given for pictures padded to {width} × \
                 {height}"
            )));
        }
    }
    let shape = vec![1, FEATURE_CHANNELS, height as usize, width as usize];
    let inputs = vec![
        padded(a, width, height),
        padded(b, width, height),
        Input::F32 {
            shape: shape.clone(),
            data: fa.0.clone(),
        },
        Input::F32 {
            shape,
            data: fb.0.clone(),
        },
        Input::F32 {
            shape: vec![1, 1, 1, 1],
            data: vec![t],
        },
    ];
    let outputs = run_flow(inputs)?;
    let values = floats(&outputs, 3 * pixels, "the in-between of RIFE")?;
    Ok(cut_back(values, (width, height), a.width, a.height))
}

/// `picture` as one tensor `[1, 3, height, width]` of its values, padded with zeros on its
/// right and its bottom to `width` × `height` (no smaller than it).
fn padded(picture: &Plane<[f32; 3]>, width: u32, height: u32) -> Input {
    let (wide, tall) = (width as usize, height as usize);
    let pixels = wide * tall;
    let mut data = vec![0.0; 3 * pixels];
    let own = picture.width as usize;
    if own > 0 {
        for (y, row) in picture.data.chunks_exact(own).take(tall).enumerate() {
            for (x, pixel) in row.iter().take(wide).enumerate() {
                for (channel, value) in pixel.iter().enumerate() {
                    data[channel * pixels + y * wide + x] = *value;
                }
            }
        }
    }
    Input::F32 {
        shape: vec![1, 3, tall, wide],
        data,
    }
}

/// The picture of `width` × `height` at the top left of `values` (channels first, of a picture
/// `padded` large), each value held to 0..1.
fn cut_back(values: &[f32], padded: (u32, u32), width: u32, height: u32) -> Plane<[f32; 3]> {
    let wide = padded.0 as usize;
    let pixels = wide * padded.1 as usize;
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let at = y * wide + x;
            data.push(
                [values[at], values[pixels + at], values[2 * pixels + at]]
                    .map(|value| value.clamp(0.0, 1.0)),
            );
        }
    }
    Plane {
        width,
        height,
        data,
    }
}
