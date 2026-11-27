//! The pictures that the models are given, and the way back from a model's pixels to the
//! picture's: planes resampled to a size (by the mean of what a pixel covers along a side that
//! shrinks, bilinearly along one that grows; or by the mean of what it covers either way), cut,
//! sampled at a point, or letterboxed into a square with black about them as `MediaPipe`'s
//! detectors take them.

use columbina_pixels::Plane;

use super::{at, Detection};

/// What a plane may hold to be resampled: samples summed with weights.
pub trait Sample: Copy {
    /// The sample of nothing (black, no mask).
    const ZERO: Self;
    /// `self + other · weight`.
    #[must_use]
    fn plus(self, other: Self, weight: f32) -> Self;
}

impl Sample for f32 {
    const ZERO: f32 = 0.0;

    fn plus(self, other: f32, weight: f32) -> f32 {
        self + other * weight
    }
}

impl<const N: usize> Sample for [f32; N] {
    const ZERO: [f32; N] = [0.0; N];

    fn plus(self, other: [f32; N], weight: f32) -> [f32; N] {
        let mut sum = self;
        for (value, more) in sum.iter_mut().zip(other) {
            *value += more * weight;
        }
        sum
    }
}

/// What lies about a plane's edges where it is sampled beyond them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Border {
    /// Nothing: zero (black, or no mask).
    Zero,
    /// The nearest sample of the edge.
    Edge,
}

/// How a line of samples is resampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    /// By the mean of what a sample covers where the line shrinks, bilinearly between the two
    /// nearest where it grows.
    Linear,
    /// By the mean of what a sample covers, each by how much of it is covered, whether the line
    /// shrinks or grows (near what `PyTorch`'s `area` gives, which `MODNet`'s script resizes
    /// by).
    Area,
}

/// The samples of one line that make one sample of the line resampled, from `first` on, with
/// their weights (which sum to 1).
struct Taps {
    first: usize,
    weights: Vec<f32>,
}

/// The taps of each of `target` samples made of `source` samples by `filter`, the pixel centres
/// of the one laid over those of the other.
fn taps(source: u32, target: u32, filter: Filter) -> Vec<Taps> {
    let ratio = f64::from(source) / f64::from(target);
    (0..target)
        .map(|t| {
            if ratio > 1.0 || filter == Filter::Area {
                covered(t, ratio, source)
            } else {
                between(t, ratio, source)
            }
        })
        .collect()
}

/// The mean of the samples that sample `t` covers (`ratio` samples of the line from `t · ratio`
/// on), each by how much of it is covered.
fn covered(t: u32, ratio: f64, source: u32) -> Taps {
    let start = f64::from(t) * ratio;
    let end = (start + ratio).min(f64::from(source));
    let first = (start.floor() as usize).min(source as usize - 1);
    let last = (end.ceil() as usize).clamp(first + 1, source as usize);
    let mut weights: Vec<f32> = (first..last)
        .map(|i| {
            let from = start.max(i as f64);
            let to = end.min((i + 1) as f64);
            (to - from).max(0.0) as f32
        })
        .collect();
    let sum: f32 = weights.iter().sum();
    if sum > 0.0 {
        for weight in &mut weights {
            *weight /= sum;
        }
    }
    Taps { first, weights }
}

/// Where the line grows (or keeps its length): the line between the two samples nearest the
/// centre of sample `t`, the edge sample beyond the edges.
fn between(t: u32, ratio: f64, source: u32) -> Taps {
    let centre = (f64::from(t) + 0.5) * ratio - 0.5;
    let below = centre.floor();
    let fraction = (centre - below) as f32;
    let last = i64::from(source) - 1;
    let lower = (below as i64).clamp(0, last) as usize;
    let upper = (below as i64 + 1).clamp(0, last) as usize;
    if lower == upper {
        return Taps {
            first: lower,
            weights: vec![1.0],
        };
    }
    Taps {
        first: lower,
        weights: vec![1.0 - fraction, fraction],
    }
}

/// One sample of a line resampled.
fn weighed<T: Sample>(line: &[T], tap: &Taps) -> T {
    tap.weights
        .iter()
        .zip(&line[tap.first..])
        .fold(T::ZERO, |sum, (weight, sample)| sum.plus(*sample, *weight))
}

/// `plane` resampled to `width` × `height`, its pixel centres laid over the new ones: by the
/// mean of what a new pixel covers along a side that shrinks, bilinearly along one that grows
/// (the edge pixel beyond the edges). A size of 0 gives a plane of no pixels; a plane of no
/// pixels (or of fewer samples than its size) gives zeros.
#[must_use]
pub fn resized<T: Sample>(plane: &Plane<T>, width: u32, height: u32) -> Plane<T> {
    resampled(plane, width, height, Filter::Linear)
}

/// `plane` resampled to `width` × `height` by the mean of what each new pixel covers, each old
/// pixel by how much of it is covered, whether a side shrinks or grows (where it grows, a new
/// pixel inside one old pixel is that pixel). Of no pixels as [`resized`].
#[must_use]
pub fn area<T: Sample>(plane: &Plane<T>, width: u32, height: u32) -> Plane<T> {
    resampled(plane, width, height, Filter::Area)
}

/// `plane` resampled to `width` × `height` by `filter`: each row to the new width, then each
/// column of those to the new height.
fn resampled<T: Sample>(plane: &Plane<T>, width: u32, height: u32, filter: Filter) -> Plane<T> {
    let wide = width as usize;
    if width == 0 || height == 0 {
        return Plane {
            width,
            height,
            data: Vec::new(),
        };
    }
    let pixels = plane.width as usize * plane.height as usize;
    if pixels == 0 || plane.data.len() < pixels {
        return Plane {
            width,
            height,
            data: vec![T::ZERO; wide * height as usize],
        };
    }
    if plane.width == width && plane.height == height {
        return Plane {
            width,
            height,
            data: plane.data[..pixels].to_vec(),
        };
    }
    let across = taps(plane.width, width, filter);
    let down = taps(plane.height, height, filter);
    let mut rows = Vec::with_capacity(wide * plane.height as usize);
    for line in plane.data[..pixels].chunks_exact(plane.width as usize) {
        rows.extend(across.iter().map(|tap| weighed(line, tap)));
    }
    let mut data = Vec::with_capacity(wide * height as usize);
    for tap in &down {
        for x in 0..wide {
            let mut sum = T::ZERO;
            for (k, weight) in tap.weights.iter().enumerate() {
                sum = sum.plus(rows[(tap.first + k) * wide + x], *weight);
            }
            data.push(sum);
        }
    }
    Plane {
        width,
        height,
        data,
    }
}

/// The pixels of `plane` inside `rect` (x, y, width, height), the rectangle cut to the plane.
#[must_use]
pub fn cut<T: Copy>(plane: &Plane<T>, rect: [u32; 4]) -> Plane<T> {
    let x = rect[0].min(plane.width);
    let y = rect[1].min(plane.height);
    let width = rect[2].min(plane.width - x);
    let height = rect[3].min(plane.height - y);
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for row in y..y + height {
        let start = at(plane.width, x, row);
        data.extend_from_slice(&plane.data[start..start + width as usize]);
    }
    Plane {
        width,
        height,
        data,
    }
}

/// The sample of `plane` at pixel (x, y), as `border` says beyond its edges.
fn texel<T: Sample>(plane: &Plane<T>, x: i64, y: i64, border: Border) -> T {
    let (width, height) = (i64::from(plane.width), i64::from(plane.height));
    if width == 0 || height == 0 {
        return T::ZERO;
    }
    let inside = (0..width).contains(&x) && (0..height).contains(&y);
    if border == Border::Zero && !inside {
        return T::ZERO;
    }
    let (x, y) = (x.clamp(0, width - 1), y.clamp(0, height - 1));
    plane.data[(y * width + x) as usize]
}

/// `plane` sampled bilinearly at the point (x, y) of its pixels (pixel centres at `i + 0.5`),
/// as `border` says beyond its edges.
#[must_use]
pub fn sampled<T: Sample>(plane: &Plane<T>, x: f32, y: f32, border: Border) -> T {
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (left, top) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - left, fy - top);
    let (i, j) = (left as i64, top as i64);
    T::ZERO
        .plus(texel(plane, i, j, border), (1.0 - tx) * (1.0 - ty))
        .plus(texel(plane, i + 1, j, border), tx * (1.0 - ty))
        .plus(texel(plane, i, j + 1, border), (1.0 - tx) * ty)
        .plus(texel(plane, i + 1, j + 1, border), tx * ty)
}

/// Where a picture lies in the square that it was letterboxed into: a point of the picture is
/// `pad + point · scale` of the square, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    /// The side of the square.
    pub side: u32,
    /// The size of the picture in the square, whole pixels.
    pub inner: [u32; 2],
    /// Where the picture begins in the square, x and y.
    pub pad: [u32; 2],
    /// The scale of each axis (they differ by the rounding of `inner`).
    pub scale: [f32; 2],
}

impl Letterbox {
    /// How a picture of `width` × `height` is letterboxed into a square of `side`: as large as
    /// it fits, its size rounded to whole pixels, in the middle.
    #[must_use]
    pub fn of(width: u32, height: u32, side: u32) -> Letterbox {
        let side = side.max(1);
        let long = width.max(height).max(1);
        let fit = |length: u32| -> u32 {
            let scaled = (f64::from(length) * f64::from(side) / f64::from(long)).round();
            (scaled as u32).clamp(1, side)
        };
        let inner = [fit(width), fit(height)];
        Letterbox {
            side,
            inner,
            pad: [(side - inner[0]) / 2, (side - inner[1]) / 2],
            scale: [
                inner[0] as f32 / width.max(1) as f32,
                inner[1] as f32 / height.max(1) as f32,
            ],
        }
    }

    /// A point of the picture (its pixels, continuous) in the square's.
    #[must_use]
    pub fn square_of(self, point: [f32; 2]) -> [f32; 2] {
        [
            self.pad[0] as f32 + point[0] * self.scale[0],
            self.pad[1] as f32 + point[1] * self.scale[1],
        ]
    }

    /// A point of the square (its pixels, continuous) in the picture's.
    #[must_use]
    pub fn picture_of(self, point: [f32; 2]) -> [f32; 2] {
        [
            (point[0] - self.pad[0] as f32) / self.scale[0],
            (point[1] - self.pad[1] as f32) / self.scale[1],
        ]
    }

    /// A rectangle of the square (x, y, width, height) in the picture's pixels.
    #[must_use]
    pub fn rect_of(self, rect: [f32; 4]) -> [f32; 4] {
        let [x, y] = self.picture_of([rect[0], rect[1]]);
        [x, y, rect[2] / self.scale[0], rect[3] / self.scale[1]]
    }

    /// A detection in the square made one in the picture's pixels.
    #[must_use]
    pub fn detection<const N: usize>(self, found: Detection<N>) -> Detection<N> {
        Detection {
            rect: self.rect_of(found.rect),
            score: found.score,
            points: found.points.map(|point| self.picture_of(point)),
        }
    }
}

/// `picture` letterboxed into a square of `side`: resized to fit as large as it can (by the
/// mean of what a pixel covers where it shrinks), in the middle, black (0) about it; and where
/// it lies there.
#[must_use]
pub fn letterboxed(picture: &Plane<[f32; 3]>, side: u32) -> (Plane<[f32; 3]>, Letterbox) {
    let letterbox = Letterbox::of(picture.width, picture.height, side);
    let side = letterbox.side;
    let inner = resized(picture, letterbox.inner[0], letterbox.inner[1]);
    let mut square = Plane {
        width: side,
        height: side,
        data: vec![[0.0; 3]; side as usize * side as usize],
    };
    let wide = letterbox.inner[0] as usize;
    for (row, line) in (0..).zip(inner.data.chunks_exact(wide)) {
        let start = at(side, letterbox.pad[0], letterbox.pad[1] + row);
        square.data[start..start + wide].copy_from_slice(line);
    }
    (square, letterbox)
}
