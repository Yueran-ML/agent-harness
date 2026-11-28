//! The tensors that a model's file takes ([`Input`]) and gives back ([`Output`]), as plain
//! vectors that no type of ONNX Runtime is in, so that the code of the models (`crate::models`)
//! and its tests never touch the runtime; and the helpers that make inputs of pictures and
//! pictures of outputs: letterboxing, resampling, normalising, and the two layouts of a picture's
//! samples (channels first, `nchw`, or each pixel's channels together, `nhwc`).
//!
//! Pictures are [`Plane`]s of display sRGB values 0..1 (§12.6 of the photo tiers spec), row
//! after row; points are in pixels with the centres at `+0.5`.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sizes of pictures are counted in u32 and usize and worked out in f32, far below \
              where f32 loses a pixel"
)]

use columbina_pixels::Plane;

use crate::registry::{Element, Layout};
use crate::InferError;

/// An input of a model's file: its dimensions and its samples, in the order of its layout.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    F32 { shape: Vec<usize>, data: Vec<f32> },
    U8 { shape: Vec<usize>, data: Vec<u8> },
    I64 { shape: Vec<usize>, data: Vec<i64> },
    I32 { shape: Vec<usize>, data: Vec<i32> },
    Bool { shape: Vec<usize>, data: Vec<bool> },
}

/// An output of a model's file, copied out of the runtime: its name as the file gives it, its
/// dimensions and its samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub shape: Vec<i64>,
    pub data: OutputData,
}

/// The samples of an output.
#[derive(Clone, Debug, PartialEq)]
pub enum OutputData {
    F32(Vec<f32>),
    U8(Vec<u8>),
    I64(Vec<i64>),
    I32(Vec<i32>),
    Bool(Vec<bool>),
}

impl Input {
    /// Its dimensions.
    #[must_use]
    pub fn shape(&self) -> &[usize] {
        match self {
            Input::F32 { shape, .. }
            | Input::U8 { shape, .. }
            | Input::I64 { shape, .. }
            | Input::I32 { shape, .. }
            | Input::Bool { shape, .. } => shape,
        }
    }

    /// The type of its samples.
    #[must_use]
    pub fn element(&self) -> Element {
        match self {
            Input::F32 { .. } => Element::F32,
            Input::U8 { .. } => Element::U8,
            Input::I64 { .. } => Element::I64,
            Input::I32 { .. } => Element::I32,
            Input::Bool { .. } => Element::Bool,
        }
    }

    /// How many samples it holds.
    #[must_use]
    pub fn samples(&self) -> usize {
        match self {
            Input::F32 { data, .. } => data.len(),
            Input::U8 { data, .. } => data.len(),
            Input::I64 { data, .. } => data.len(),
            Input::I32 { data, .. } => data.len(),
            Input::Bool { data, .. } => data.len(),
        }
    }
}

impl Output {
    /// Its samples, where they are floats.
    ///
    /// # Errors
    /// [`InferError::Run`] where they are of another type.
    pub fn f32(&self) -> Result<&[f32], InferError> {
        match &self.data {
            OutputData::F32(data) => Ok(data),
            _ => Err(self.not_of("f32")),
        }
    }

    /// Its samples, where they are bytes.
    ///
    /// # Errors
    /// [`InferError::Run`] where they are of another type.
    pub fn u8(&self) -> Result<&[u8], InferError> {
        match &self.data {
            OutputData::U8(data) => Ok(data),
            _ => Err(self.not_of("u8")),
        }
    }

    /// Its samples, where they are integers of 64 bits.
    ///
    /// # Errors
    /// [`InferError::Run`] where they are of another type.
    pub fn i64(&self) -> Result<&[i64], InferError> {
        match &self.data {
            OutputData::I64(data) => Ok(data),
            _ => Err(self.not_of("i64")),
        }
    }

    /// Its samples, where they are integers of 32 bits.
    ///
    /// # Errors
    /// [`InferError::Run`] where they are of another type.
    pub fn i32(&self) -> Result<&[i32], InferError> {
        match &self.data {
            OutputData::I32(data) => Ok(data),
            _ => Err(self.not_of("i32")),
        }
    }

    /// Its samples, where they are booleans.
    ///
    /// # Errors
    /// [`InferError::Run`] where they are of another type.
    pub fn bool(&self) -> Result<&[bool], InferError> {
        match &self.data {
            OutputData::Bool(data) => Ok(data),
            _ => Err(self.not_of("bool")),
        }
    }

    /// Its dimensions as sizes.
    ///
    /// # Errors
    /// [`InferError::Run`] where one is negative.
    pub fn dims(&self) -> Result<Vec<usize>, InferError> {
        self.shape
            .iter()
            .map(|&dimension| {
                usize::try_from(dimension).map_err(|_| {
                    InferError::Run(format!("the output {} is of {:?}", self.name, self.shape))
                })
            })
            .collect()
    }

    fn not_of(&self, element: &str) -> InferError {
        InferError::Run(format!("the output {} is not of {element}", self.name))
    }
}

/// Items of floats of one `shape` stacked along a new dimension 0: one input of
/// `[items, ...shape]`. An item of more samples than `shape` holds is cut and one of fewer is
/// padded with zeros, so that the input holds what its dimensions say.
#[must_use]
pub fn batched(items: &[Vec<f32>], shape: &[usize]) -> Input {
    let each: usize = shape.iter().product();
    let mut data = Vec::with_capacity(items.len() * each);
    for item in items {
        let taken = item.len().min(each);
        data.extend_from_slice(&item[..taken]);
        data.resize(data.len() + (each - taken), 0.0);
    }
    let mut dims = Vec::with_capacity(shape.len() + 1);
    dims.push(items.len());
    dims.extend_from_slice(shape);
    Input::F32 { shape: dims, data }
}

/// An output split along its dimension 0: one output for each of its items, of its name, of the
/// dimensions after the first and of that item's samples (as [`batched`] stacked them). An output
/// of no dimension, or of a dimension that is not a size, gives none, and an item whose samples
/// are not all there is left out.
#[must_use]
pub fn unbatched(output: &Output) -> Vec<Output> {
    let Some((&first, rest)) = output.shape.split_first() else {
        return Vec::new();
    };
    let each = rest
        .iter()
        .map(|&dimension| usize::try_from(dimension))
        .product::<Result<usize, _>>();
    let (Ok(count), Ok(each)) = (usize::try_from(first), each) else {
        return Vec::new();
    };
    (0..count)
        .filter_map(|at| {
            let data = part_of(&output.data, at * each..(at + 1) * each)?;
            Some(Output {
                name: output.name.clone(),
                shape: rest.to_vec(),
                data,
            })
        })
        .collect()
}

/// The samples of `data` in `range`, where they are all there.
fn part_of(data: &OutputData, range: std::ops::Range<usize>) -> Option<OutputData> {
    Some(match data {
        OutputData::F32(values) => OutputData::F32(values.get(range)?.to_vec()),
        OutputData::U8(values) => OutputData::U8(values.get(range)?.to_vec()),
        OutputData::I64(values) => OutputData::I64(values.get(range)?.to_vec()),
        OutputData::I32(values) => OutputData::I32(values.get(range)?.to_vec()),
        OutputData::Bool(values) => OutputData::Bool(values.get(range)?.to_vec()),
    })
}

/// Where a picture sits in the square input of a model that it is letterboxed into: scaled to
/// fit the side whole and keep its aspect, centred, the rest filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    /// The side of the input, in its samples.
    pub side: u32,
    /// The input's samples per pixel of the picture, across and down (they differ by the
    /// rounding of the scaled picture to whole samples).
    pub scale: [f32; 2],
    /// Where the picture's top left corner is in the input.
    pub offset: [f32; 2],
}

impl Letterbox {
    /// Where a picture of `width` × `height` sits in an input of `side` × `side`.
    #[must_use]
    pub fn of(width: u32, height: u32, side: u32) -> Letterbox {
        let fitted = fitted(width, height, side);
        let scale = [
            fitted[0] as f32 / width.max(1) as f32,
            fitted[1] as f32 / height.max(1) as f32,
        ];
        let offset = [
            (side.saturating_sub(fitted[0]) / 2) as f32,
            (side.saturating_sub(fitted[1]) / 2) as f32,
        ];
        Letterbox {
            side,
            scale,
            offset,
        }
    }

    /// A point of the picture (pixels) in the input's samples.
    #[must_use]
    pub fn to_input(self, point: [f32; 2]) -> [f32; 2] {
        [
            point[0] * self.scale[0] + self.offset[0],
            point[1] * self.scale[1] + self.offset[1],
        ]
    }

    /// A point of the input (samples) in the picture's pixels.
    #[must_use]
    pub fn to_picture(self, point: [f32; 2]) -> [f32; 2] {
        [
            (point[0] - self.offset[0]) / self.scale[0],
            (point[1] - self.offset[1]) / self.scale[1],
        ]
    }
}

/// The whole samples that a picture of `width` × `height` takes in a square of `side`, its
/// aspect kept: at least one each way.
fn fitted(width: u32, height: u32, side: u32) -> [u32; 2] {
    let long = width.max(height).max(1) as f32;
    let across = (width as f32 * side as f32 / long).round() as u32;
    let down = (height as f32 * side as f32 / long).round() as u32;
    [across.clamp(1, side.max(1)), down.clamp(1, side.max(1))]
}

/// The picture letterboxed into a square input of `side` samples (resampled as [`resized`]
/// does, centred, the rest `fill`), and where it sits in it.
#[must_use]
pub fn letterboxed(
    picture: &Plane<[f32; 3]>,
    side: u32,
    fill: [f32; 3],
) -> (Plane<[f32; 3]>, Letterbox) {
    let place = Letterbox::of(picture.width, picture.height, side);
    let [across, down] = fitted(picture.width, picture.height, side);
    let scaled = resized(picture, across, down);
    let side_samples = side as usize;
    let mut data = vec![fill; side_samples * side_samples];
    let left = place.offset[0] as usize;
    let top = place.offset[1] as usize;
    for (row, samples) in scaled.data.chunks(across as usize).enumerate() {
        let start = (top + row) * side_samples + left;
        if let Some(target) = data.get_mut(start..start + samples.len()) {
            target.copy_from_slice(samples);
        }
    }
    (
        Plane {
            width: side,
            height: side,
            data,
        },
        place,
    )
}

/// The picture resampled to `width` × `height`, each way on its own: by the mean of the pixels
/// that an output pixel covers where the picture shrinks, bilinearly between the centres of the
/// pixels where it grows.
#[must_use]
pub fn resized(picture: &Plane<[f32; 3]>, width: u32, height: u32) -> Plane<[f32; 3]> {
    resample(picture, width, height)
}

/// A plane of one value a pixel (a mask, a channel of an output) resampled as [`resized`] does.
#[must_use]
pub fn resized_plane(plane: &Plane<f32>, width: u32, height: u32) -> Plane<f32> {
    resample(plane, width, height)
}

/// Each value of the picture less the channel's `mean`, over its `deviation`: the normalisation
/// that models trained on `ImageNet` take.
#[must_use]
pub fn normalised(
    picture: &Plane<[f32; 3]>,
    mean: [f32; 3],
    deviation: [f32; 3],
) -> Plane<[f32; 3]> {
    map_pixels(picture, |pixel| {
        [
            (pixel[0] - mean[0]) / deviation[0],
            (pixel[1] - mean[1]) / deviation[1],
            (pixel[2] - mean[2]) / deviation[2],
        ]
    })
}

/// Each value of the picture (0..1) taken to `range` (low, high): `[-1, 1]` for the models that
/// take it so.
#[must_use]
pub fn ranged(picture: &Plane<[f32; 3]>, range: [f32; 2]) -> Plane<[f32; 3]> {
    let [low, high] = range;
    map_pixels(picture, |pixel| {
        pixel.map(|value| low + value * (high - low))
    })
}

fn map_pixels(picture: &Plane<[f32; 3]>, each: impl Fn([f32; 3]) -> [f32; 3]) -> Plane<[f32; 3]> {
    Plane {
        width: picture.width,
        height: picture.height,
        data: picture.data.iter().map(|&pixel| each(pixel)).collect(),
    }
}

/// The picture as an input of floats, channels first: `[1, 3, H, W]`.
#[must_use]
pub fn nchw(picture: &Plane<[f32; 3]>) -> Input {
    let pixels = picture.width as usize * picture.height as usize;
    let mut data = vec![0.0; 3 * pixels];
    for (at, pixel) in picture.data.iter().take(pixels).enumerate() {
        for (channel, value) in pixel.iter().enumerate() {
            data[channel * pixels + at] = *value;
        }
    }
    Input::F32 {
        shape: vec![1, 3, picture.height as usize, picture.width as usize],
        data,
    }
}

/// The picture as an input of floats, each pixel's channels together: `[1, H, W, 3]`.
#[must_use]
pub fn nhwc(picture: &Plane<[f32; 3]>) -> Input {
    let pixels = picture.width as usize * picture.height as usize;
    Input::F32 {
        shape: vec![1, picture.height as usize, picture.width as usize, 3],
        data: picture
            .data
            .iter()
            .take(pixels)
            .flatten()
            .copied()
            .collect(),
    }
}

/// A picture of 8 bits a channel as an input of bytes, channels first: `[1, 3, H, W]`.
#[must_use]
pub fn nchw_u8(picture: &Plane<[u8; 3]>) -> Input {
    let pixels = picture.width as usize * picture.height as usize;
    let mut data = vec![0; 3 * pixels];
    for (at, pixel) in picture.data.iter().take(pixels).enumerate() {
        for (channel, value) in pixel.iter().enumerate() {
            data[channel * pixels + at] = *value;
        }
    }
    Input::U8 {
        shape: vec![1, 3, picture.height as usize, picture.width as usize],
        data,
    }
}

/// A mask of 8 bits as an input of bytes of one channel: `[1, 1, H, W]`.
#[must_use]
pub fn mask_u8(mask: &Plane<u8>) -> Input {
    let pixels = mask.width as usize * mask.height as usize;
    Input::U8 {
        shape: vec![1, 1, mask.height as usize, mask.width as usize],
        data: mask.data.iter().take(pixels).copied().collect(),
    }
}

/// Channel `index` of an output of floats that is one picture laid out as `layout`
/// (`[1, C, H, W]` or `[1, H, W, C]`), as a plane.
///
/// # Errors
/// [`InferError::Run`] where the output is not of floats, is not one picture of four
/// dimensions, holds fewer samples than its dimensions say, or has no such channel.
pub fn output_channel(
    output: &Output,
    layout: Layout,
    index: usize,
) -> Result<Plane<f32>, InferError> {
    let data = output.f32()?;
    let [channels, height, width] = picture_dims(output, layout, data.len())?;
    if index >= channels {
        return Err(InferError::Run(format!(
            "the output {} has no channel {index}",
            output.name
        )));
    }
    let pixels = height * width;
    let samples = match layout {
        Layout::Nchw => data[index * pixels..(index + 1) * pixels].to_vec(),
        Layout::Nhwc => data
            .iter()
            .skip(index)
            .step_by(channels)
            .take(pixels)
            .copied()
            .collect(),
    };
    plane_of(output, width, height, samples)
}

/// An output of floats that is one picture of three channels laid out as `layout`, as a
/// picture.
///
/// # Errors
/// [`InferError::Run`] where the output is not of floats, is not one picture of four dimensions
/// and three channels, or holds fewer samples than its dimensions say.
pub fn output_picture(output: &Output, layout: Layout) -> Result<Plane<[f32; 3]>, InferError> {
    let data = output.f32()?;
    let [channels, height, width] = picture_dims(output, layout, data.len())?;
    if channels != 3 {
        return Err(InferError::Run(format!(
            "the output {} is not of three channels",
            output.name
        )));
    }
    let pixels = height * width;
    let samples = (0..pixels)
        .map(|at| match layout {
            Layout::Nchw => [data[at], data[pixels + at], data[2 * pixels + at]],
            Layout::Nhwc => [data[3 * at], data[3 * at + 1], data[3 * at + 2]],
        })
        .collect();
    plane_of(output, width, height, samples)
}

/// An output of bytes that is one picture of three channels, channels first (`[1, 3, H, W]`),
/// as a picture of 8 bits a channel.
///
/// # Errors
/// [`InferError::Run`] where the output is not of bytes, is not one picture of four dimensions
/// and three channels, or holds fewer samples than its dimensions say.
pub fn output_picture_u8(output: &Output) -> Result<Plane<[u8; 3]>, InferError> {
    let data = output.u8()?;
    let [channels, height, width] = picture_dims(output, Layout::Nchw, data.len())?;
    if channels != 3 {
        return Err(InferError::Run(format!(
            "the output {} is not of three channels",
            output.name
        )));
    }
    let pixels = height * width;
    let samples = (0..pixels)
        .map(|at| [data[at], data[pixels + at], data[2 * pixels + at]])
        .collect();
    plane_of(output, width, height, samples)
}

/// The channels, height and width of an output that is one picture laid out as `layout`, whose
/// samples are `samples` many.
fn picture_dims(output: &Output, layout: Layout, samples: usize) -> Result<[usize; 3], InferError> {
    let dims = output.dims()?;
    let &[batch, first, second, third] = dims.as_slice() else {
        return Err(InferError::Run(format!(
            "the output {} is of {:?}, not one picture",
            output.name, output.shape
        )));
    };
    let [channels, height, width] = match layout {
        Layout::Nchw => [first, second, third],
        Layout::Nhwc => [third, first, second],
    };
    if batch != 1 || channels * height * width > samples {
        return Err(InferError::Run(format!(
            "the output {} is of {:?}, with {samples} samples",
            output.name, output.shape
        )));
    }
    Ok([channels, height, width])
}

fn plane_of<T>(
    output: &Output,
    width: usize,
    height: usize,
    data: Vec<T>,
) -> Result<Plane<T>, InferError> {
    let side = |size: usize| {
        u32::try_from(size)
            .map_err(|_| InferError::Run(format!("the output {} is too large", output.name)))
    };
    Ok(Plane {
        width: side(width)?,
        height: side(height)?,
        data,
    })
}

/// A sample that resampling weighs and adds.
trait Sample: Copy {
    const ZERO: Self;
    /// `self` with `other` weighed by `weight` added.
    fn plus(self, other: Self, weight: f32) -> Self;
}

impl Sample for f32 {
    const ZERO: f32 = 0.0;

    fn plus(self, other: f32, weight: f32) -> f32 {
        self + other * weight
    }
}

impl Sample for [f32; 3] {
    const ZERO: [f32; 3] = [0.0; 3];

    fn plus(self, other: [f32; 3], weight: f32) -> [f32; 3] {
        [
            self[0] + other[0] * weight,
            self[1] + other[1] * weight,
            self[2] + other[2] * weight,
        ]
    }
}

/// `plane` resampled to `width` × `height`, across then down ([`taps`]). An empty plane, or one
/// that holds fewer samples than its size says, gives zeros.
fn resample<T: Sample>(plane: &Plane<T>, width: u32, height: u32) -> Plane<T> {
    let (from_width, from_height) = (plane.width as usize, plane.height as usize);
    let (to_width, to_height) = (width as usize, height as usize);
    if from_width == 0 || from_height == 0 || plane.data.len() < from_width * from_height {
        return Plane {
            width,
            height,
            data: vec![T::ZERO; to_width * to_height],
        };
    }
    let across = taps(plane.width, width);
    let down = taps(plane.height, height);
    let mut rows = Vec::with_capacity(to_width * from_height);
    for row in plane.data.chunks(from_width).take(from_height) {
        rows.extend(across.iter().map(|weights| weighed(row, weights)));
    }
    let mut data = Vec::with_capacity(to_width * to_height);
    for weights in &down {
        for x in 0..to_width {
            let value = weights.iter().fold(T::ZERO, |value, &(y, weight)| {
                value.plus(rows[y * to_width + x], weight)
            });
            data.push(value);
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

fn weighed<T: Sample>(samples: &[T], weights: &[(usize, f32)]) -> T {
    weights.iter().fold(T::ZERO, |value, &(at, weight)| {
        value.plus(samples[at], weight)
    })
}

/// For each of `to` samples along one way of a picture of `from`, the samples of `from` that it
/// is made of and their weights, which sum to 1: the samples that it covers, each by how much of
/// it is covered, where it shrinks; the two centres around its own, where it grows.
fn taps(from: u32, to: u32) -> Vec<Vec<(usize, f32)>> {
    if from == 0 || to == 0 {
        return Vec::new();
    }
    let last = from as usize - 1;
    let ratio = from as f32 / to as f32;
    (0..to)
        .map(|out| {
            if ratio > 1.0 {
                let start = out as f32 * ratio;
                let end = start + ratio;
                let first = (start.floor() as usize).min(last);
                let after = (end.ceil() as usize).clamp(first + 1, last + 1);
                let covered: Vec<(usize, f32)> = (first..after)
                    .map(|at| {
                        let left = start.max(at as f32);
                        let right = end.min(at as f32 + 1.0);
                        (at, (right - left).max(0.0))
                    })
                    .filter(|&(_, weight)| weight > 0.0)
                    .collect();
                let total: f32 = covered.iter().map(|&(_, weight)| weight).sum();
                if total > 0.0 {
                    covered
                        .into_iter()
                        .map(|(at, weight)| (at, weight / total))
                        .collect()
                } else {
                    vec![(first, 1.0)]
                }
            } else {
                let centre = ((out as f32 + 0.5) * ratio - 0.5).max(0.0);
                let first = (centre.floor() as usize).min(last);
                let second = (first + 1).min(last);
                let towards = centre - first as f32;
                if second == first || towards <= 0.0 {
                    vec![(first, 1.0)]
                } else {
                    vec![(first, 1.0 - towards), (second, towards)]
                }
            }
        })
        .collect()
}
