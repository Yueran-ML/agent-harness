//! Squares of a picture turned about their centres, as the face mesh and the pose landmarks are
//! shown them (`MediaPipe`'s rotated rectangles): the affine from a crop's pixels to the
//! picture's, its inverse, the crop sampled, and a plane of a crop laid back on the picture.

use std::f32::consts::{PI, TAU};

use columbina_pixels::Plane;

use super::at;
use super::letterbox::{sampled, Border, Sample};

/// An affine map of the plane: `x' = m[0][0]·x + m[0][1]·y + m[0][2]`,
/// `y' = m[1][0]·x + m[1][1]·y + m[1][2]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [[f32; 3]; 2]);

impl Affine {
    /// The map that moves nothing.
    pub const IDENTITY: Affine = Affine([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);

    /// The point that `point` is mapped to.
    #[must_use]
    pub fn apply(self, point: [f32; 2]) -> [f32; 2] {
        let [[a, b, c], [d, e, f]] = self.0;
        [
            a * point[0] + b * point[1] + c,
            d * point[0] + e * point[1] + f,
        ]
    }

    /// The map back; none where this one folds the plane onto a line or a point.
    #[must_use]
    pub fn inverse(self) -> Option<Affine> {
        let [[a, b, c], [d, e, f]] = self.0;
        let determinant = a * e - b * d;
        if determinant == 0.0 || !determinant.is_finite() {
            return None;
        }
        let (ia, ib) = (e / determinant, -b / determinant);
        let (id, ie) = (-d / determinant, a / determinant);
        Some(Affine([
            [ia, ib, -(ia * c + ib * f)],
            [id, ie, -(id * c + ie * f)],
        ]))
    }

    /// How much a length grows through it: the square root of the size of its determinant.
    #[must_use]
    pub fn scale(self) -> f32 {
        let [[a, b, _], [d, e, _]] = self.0;
        (a * e - b * d).abs().sqrt()
    }
}

/// A square of the picture turned about its centre: what a model of a face or of a body is
/// shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    /// Its centre, in the picture's pixels.
    pub centre: [f32; 2],
    /// Its side, in the picture's pixels.
    pub side: f32,
    /// How far it is turned, in radians, clockwise as the picture is seen (y down): its x axis
    /// lies along (cos, sin) of the picture, its y axis along (−sin, cos).
    pub angle: f32,
}

impl Crop {
    /// The square about the centre of `rect` (x, y, width, height) whose side is the longer
    /// side of `rect` times `scale`, turned by `angle`.
    #[must_use]
    pub fn around(rect: [f32; 4], scale: f32, angle: f32) -> Crop {
        Crop {
            centre: [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0],
            side: rect[2].max(rect[3]) * scale,
            angle,
        }
    }

    /// Whether it can be cut: a side above zero, and everything finite.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        self.side > 0.0
            && self.side.is_finite()
            && self.angle.is_finite()
            && self.centre.iter().all(|value| value.is_finite())
    }

    /// The affine from the pixels of the crop sampled at `size` × `size` (continuous, 0..size)
    /// to the picture's.
    #[must_use]
    pub fn to_picture(self, size: u32) -> Affine {
        let (sin, cos) = self.angle.sin_cos();
        let k = self.side / size.max(1) as f32;
        let half = self.side / 2.0;
        Affine([
            [k * cos, -k * sin, self.centre[0] - half * (cos - sin)],
            [k * sin, k * cos, self.centre[1] - half * (sin + cos)],
        ])
    }
}

/// The angle that a crop is turned by so that the line from `from` to `to` (picture pixels)
/// lies at `target` radians in it, measured as `MediaPipe` measures it (counter-clockwise as
/// seen, so that 90° points up): `target − atan2(−(to.y − from.y), to.x − from.x)`, within
/// −π..π.
#[must_use]
pub fn roll(from: [f32; 2], to: [f32; 2], target: f32) -> f32 {
    let angle = target - (from[1] - to[1]).atan2(to[0] - from[0]);
    angle - TAU * ((angle + PI) / TAU).floor()
}

/// `crop` of `picture` sampled into `size` × `size` pixels: each the mean of a few bilinear
/// samples spread over the pixel (more where the crop shrinks the picture more, at most 4 × 4),
/// what lies off the picture as `border` says.
#[must_use]
pub fn cropped<T: Sample>(picture: &Plane<T>, crop: Crop, size: u32, border: Border) -> Plane<T> {
    let map = crop.to_picture(size);
    let steps = (map.scale().ceil() as u32).clamp(1, 4);
    let weight = 1.0 / (steps * steps) as f32;
    let offsets: Vec<f32> = (0..steps)
        .map(|step| (step as f32 + 0.5) / steps as f32)
        .collect();
    let mut data = Vec::with_capacity(size as usize * size as usize);
    for v in 0..size {
        for u in 0..size {
            let mut sum = T::ZERO;
            for dy in &offsets {
                for dx in &offsets {
                    let [x, y] = map.apply([u as f32 + dx, v as f32 + dy]);
                    sum = sum.plus(sampled(picture, x, y, border), weight);
                }
            }
            data.push(sum);
        }
    }
    Plane {
        width: size,
        height: size,
        data,
    }
}

/// `plane`, the samples of the square `crop` (its own size its side's), laid back on a plane of
/// `width` × `height` (the picture's pixels): each pixel of the picture that the crop covers
/// sampled bilinearly from it, zero elsewhere.
#[must_use]
pub fn uncropped(plane: &Plane<f32>, crop: Crop, width: u32, height: u32) -> Plane<f32> {
    let mut laid = Plane {
        width,
        height,
        data: vec![0.0; width as usize * height as usize],
    };
    let side = plane.width.max(plane.height);
    let map = crop.to_picture(side);
    let Some(back) = map.inverse() else {
        return laid;
    };
    let length = side as f32;
    let corners = [[0.0, 0.0], [length, 0.0], [0.0, length], [length, length]]
        .map(|corner| map.apply(corner));
    let low = |axis: usize| {
        corners
            .iter()
            .map(|corner| corner[axis])
            .fold(f32::INFINITY, f32::min)
    };
    let high = |axis: usize| {
        corners
            .iter()
            .map(|corner| corner[axis])
            .fold(f32::NEG_INFINITY, f32::max)
    };
    let x0 = low(0).floor().clamp(0.0, width as f32) as u32;
    let x1 = high(0).ceil().clamp(0.0, width as f32) as u32;
    let y0 = low(1).floor().clamp(0.0, height as f32) as u32;
    let y1 = high(1).ceil().clamp(0.0, height as f32) as u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let [u, v] = back.apply([x as f32 + 0.5, y as f32 + 0.5]);
            laid.data[at(width, x, y)] = sampled(plane, u, v, Border::Zero);
        }
    }
    laid
}
