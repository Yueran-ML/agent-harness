//! The normals of Relight (§8.2, §14.4): of a picture by `MoGe`-2 ViT-S (`moge2_vits_normal`)
//! for Better, or of a depth (the series `depth`, §14.3) for Faster.
//!
//! Every normal given is a unit vector in the axes of the camera as a surface map draws them:
//! x to the right of the picture, y up, z towards the viewer, so that a surface that faces the
//! camera is (0, 0, 1) and `n × 0.5 + 0.5` is its colour. `MoGe`'s own (x right, y down, z
//! forward, the axes of `OpenCV`'s camera, a normal pointing back towards the camera) are
//! turned into these.
//!
//! The model takes `image` `[1, 3, h, w]` of 0..1 and `num_tokens`, an integer of no
//! dimensions ([`TOKENS`]); it gives `points` and `normal` `[1, h, w, 3]`, `mask` `[1, h, w]`
//! (how sure it is that each pixel is of a surface, 0..1) and `metric_scale` `[1]`, at the size
//! of the picture that it was given.

use columbina_pixels::Plane;

use super::named;
use crate::error::InferError;
use crate::models::{at, pixel_at, Run};
use crate::tensor::{nchw, Input};

/// The model's id in the registry.
pub const MODEL: &str = "moge2_vits_normal";

/// Its file.
pub const FILE: &str = "model.onnx";

/// The tokens that the model works at (its card suggests 1200 to 2500).
pub const TOKENS: i64 = 1800;

/// The horizontal field of view assumed of a picture whose normals are made of its depth, in
/// degrees.
pub const FIELD_OF_VIEW: f32 = 60.0;

/// The radius of the box that the normals made of a depth are smoothed by, in pixels.
pub const SMOOTHING: u32 = 2;

/// The share of the largest inverse depth that any is taken as at least, so that the far end
/// of a depth is at a finite distance.
pub const NEAREST_SHARE: f32 = 0.01;

/// The normal of a surface that faces the camera, which a pixel whose normal cannot be told is
/// given.
pub const FACING: [f32; 3] = [0.0, 0.0, 1.0];

/// What `MoGe`-2 tells of the surfaces of a picture: their normals (unit, in the axes of the
/// module's doc) and how sure it is that each pixel is of a surface, 0..1, in the pixels of the
/// picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub normals: Plane<[f32; 3]>,
    pub mask: Plane<f32>,
}

/// The normals of `picture` by `MoGe`-2 (`run`), unit, in the camera's axes (the module's
/// doc), in its pixels (`num_tokens` [`TOKENS`]).
///
/// # Errors
/// As [`moge_surface`].
pub fn moge(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Plane<[f32; 3]>, InferError> {
    moge_surface(picture, run).map(|surface| surface.normals)
}

/// The normals of `picture` by `MoGe`-2 (`run`), as [`moge`] gives them, and its mask, in the
/// picture's pixels. A picture of no pixels gives none, and nothing is run.
///
/// # Errors
/// What the run gives ([`InferError::Cancelled`] where it was cancelled); a failed run where
/// it gives no normals or no mask of the picture's size.
pub fn moge_surface(picture: &Plane<[f32; 3]>, run: Run<'_>) -> Result<Surface, InferError> {
    let (width, height) = (picture.width, picture.height);
    let pixels = width as usize * height as usize;
    if pixels == 0 {
        return Ok(Surface {
            normals: Plane {
                width,
                height,
                data: Vec::new(),
            },
            mask: Plane {
                width,
                height,
                data: Vec::new(),
            },
        });
    }
    let tokens = Input::I64 {
        shape: Vec::new(),
        data: vec![TOKENS],
    };
    let outputs = run(vec![nchw(picture), tokens])?;
    // `points` is of the size of `normal` too, and comes before it.
    let normal = named(&outputs, "normal", 1, 3 * pixels, "the normals of MoGe-2")?;
    let mask = named(&outputs, "mask", 0, pixels, "the mask of MoGe-2")?;
    let normals = normal
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[x, y, z]| unit([f64::from(x), -f64::from(y), -f64::from(z)]))
        .collect();
    Ok(Surface {
        normals: Plane {
            width,
            height,
            data: normals,
        },
        mask: Plane {
            width,
            height,
            data: mask.iter().map(|value| value.clamp(0.0, 1.0)).collect(),
        },
    })
}

/// The normals of a relative inverse depth (larger nearer, as DA2-S and VDA-S give it), unit,
/// in the camera's axes (the module's doc): each pixel seen at the distance `1 / d` (`d` taken
/// as at least [`NEAREST_SHARE`] of the largest) through a camera of a horizontal field of
/// view of [`FIELD_OF_VIEW`], the normal of the surface through it and its neighbours (the
/// cross product of the steps to them across and down), then smoothed by the mean of the
/// normals in a box of [`SMOOTHING`] about each pixel. Where no normal can be told (a picture
/// one pixel wide or high), [`FACING`].
#[must_use]
pub fn of_depth(depth: &Plane<f32>) -> Plane<[f32; 3]> {
    let (width, height) = (depth.width, depth.height);
    let pixels = width as usize * height as usize;
    if pixels == 0 || depth.data.len() < pixels {
        return Plane {
            width,
            height,
            data: vec![FACING; pixels],
        };
    }
    let points = points_of(depth);
    let normals = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| normal_at(&points, width, height, x, y))
        .collect();
    smoothed(
        &Plane {
            width,
            height,
            data: normals,
        },
        SMOOTHING,
    )
}

/// The point that each pixel of `depth` sees, in the axes of `OpenCV`'s camera (x right, y
/// down, z forward): at the distance `1 / d` along the ray through the pixel's centre.
fn points_of(depth: &Plane<f32>) -> Vec<[f64; 3]> {
    let largest = depth
        .data
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .fold(0.0_f32, f32::max);
    let least = if largest > 0.0 {
        f64::from(largest * NEAREST_SHARE)
    } else {
        1.0
    };
    let width = f64::from(depth.width);
    let focal = width / 2.0 / (f64::from(FIELD_OF_VIEW).to_radians() / 2.0).tan();
    let (middle_x, middle_y) = (width / 2.0, f64::from(depth.height) / 2.0);
    let pixels = depth.width as usize * depth.height as usize;
    depth.data[..pixels]
        .iter()
        .enumerate()
        .map(|(index, &value)| {
            let (x, y) = pixel_at(index, depth.width);
            let value = f64::from(value);
            let inverse = if value.is_finite() {
                value.max(least)
            } else {
                least
            };
            let distance = 1.0 / inverse;
            [
                (f64::from(x) + 0.5 - middle_x) * distance / focal,
                (f64::from(y) + 0.5 - middle_y) * distance / focal,
                distance,
            ]
        })
        .collect()
}

/// The normal at pixel (x, y) of the surface through `points` (a plane `width` × `height` of
/// them, `OpenCV`'s axes): the cross product of the step down and the step across between its
/// neighbours (one side of it at an edge), pointing back at the camera, in the module's axes.
fn normal_at(points: &[[f64; 3]], width: u32, height: u32, x: u32, y: u32) -> [f32; 3] {
    let point = |x: u32, y: u32| points[at(width, x, y)];
    let across = minus(
        point((x + 1).min(width - 1), y),
        point(x.saturating_sub(1), y),
    );
    let down = minus(
        point(x, (y + 1).min(height - 1)),
        point(x, y.saturating_sub(1)),
    );
    let [nx, ny, nz] = cross(down, across);
    unit([nx, -ny, -nz])
}

/// `a − b`.
fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a × b`.
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `vector` made of length 1; [`FACING`] where it has no length or is not finite.
fn unit(vector: [f64; 3]) -> [f32; 3] {
    let length = (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
    if length > 0.0 && length.is_finite() {
        vector.map(|value| (value / length) as f32)
    } else {
        FACING
    }
}

/// `normals` smoothed: each the mean of those within `radius` of it across and down (those of
/// the plane), made of length 1 again.
fn smoothed(normals: &Plane<[f32; 3]>, radius: u32) -> Plane<[f32; 3]> {
    let (width, height) = (normals.width, normals.height);
    let data = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let mut sum = [0.0_f64; 3];
            for row in y.saturating_sub(radius)..=(y + radius).min(height - 1) {
                for column in x.saturating_sub(radius)..=(x + radius).min(width - 1) {
                    let normal = normals.data[at(width, column, row)];
                    for (total, value) in sum.iter_mut().zip(normal) {
                        *total += f64::from(value);
                    }
                }
            }
            unit(sum)
        })
        .collect();
    Plane {
        width,
        height,
        data,
    }
}
