//! The skin-coverage fallback of the beauty layer (spec §13.5, "Skin coverage"): where the
//! face-skin mask of the parts model covers less than [`COVERED`] of the face's oval without its
//! features (the model misses more on some skin tones), the face's skin mask is the oval
//! without the features, weighed by the person's own colour of skin.
//!
//! The colour is a Gaussian of a and b of `OKLab` (the lightness left out, so that shade and
//! light do not count): their mean and covariance over the pixels that the mask did take (where
//! it is at least ½), or over the cheeks' polygons where it took fewer than [`LEAST`]. A pixel
//! weighs `exp(−½·d²)` by its Mahalanobis distance d to that colour. Where there is nothing to
//! model (neither mask nor cheeks), the oval without the features is taken as it is.

use crate::{filter, same_size, unit, Plane};

/// The share of the oval without its features that the face-skin mask must cover; below it the
/// caller takes [`fallback`].
pub const COVERED: f32 = 0.6;

/// The fewest pixels that the mask must have taken for the colour to be modelled on them.
pub const LEAST: usize = 200;

/// The feather of the fallback, in face widths: a Gaussian of σ half of it, as
/// `clavilux_pixels::raster::feather` feathers by a radius.
pub const FEATHER: f32 = 0.01;

/// What is added to the variances of the colour, so that a skin of exactly one colour (or a
/// model of few pixels) is not a point.
const FLOOR: f64 = 1e-5;

/// The share of the face's oval without its features (`oval` times one less `features`, all
/// three planes 0..=1 of one size) that the face-skin `mask` covers: 0 where there is no such
/// area or the sizes differ.
#[must_use]
pub fn coverage(mask: &Plane<f32>, oval: &Plane<f32>, features: &Plane<f32>) -> f32 {
    if !same_size(mask, oval) || !same_size(mask, features) {
        return 0.0;
    }
    let (mut covered, mut whole) = (0.0_f64, 0.0_f64);
    for ((&m, &o), &f) in mask.data.iter().zip(&oval.data).zip(&features.data) {
        let face = f64::from(unit(o) * (1.0 - unit(f)));
        whole += face;
        covered += face * f64::from(unit(m));
    }
    if whole > 0.0 {
        (covered / whole) as f32
    } else {
        0.0
    }
}

/// The fallback skin mask of a face (§13.5, "Skin coverage"): `oval` times one less `features`,
/// each pixel weighed by `exp(−½·d²)` of the Mahalanobis distance of its a and b to the colour of
/// the pixels that `taken` (the face-skin mask that covered too little) took, or of the pixels
/// of `cheeks` (the cheeks' polygons) where it took fewer than [`LEAST`]; feathered by
/// [`FEATHER`] of `face_width` (the plane's pixels) and held to 0..=1. All the planes are of the
/// size of `lab`; zeros where one is not.
#[must_use]
pub fn fallback(
    lab: &Plane<[f32; 3]>,
    oval: &Plane<f32>,
    features: &Plane<f32>,
    taken: &Plane<f32>,
    cheeks: &Plane<f32>,
    face_width: f32,
) -> Plane<f32> {
    let like = |data: Vec<f32>| Plane {
        width: lab.width,
        height: lab.height,
        data,
    };
    if !same_size(lab, oval)
        || !same_size(lab, features)
        || !same_size(lab, taken)
        || !same_size(lab, cheeks)
    {
        return like(vec![0.0; lab.data.len()]);
    }
    let colour = Colour::of(lab, taken)
        .filter(|colour| colour.count >= LEAST)
        .or_else(|| Colour::of(lab, cheeks));
    let weighed = lab
        .data
        .iter()
        .zip(&oval.data)
        .zip(&features.data)
        .map(|((pixel, &o), &f)| {
            let face = unit(o) * (1.0 - unit(f));
            if face == 0.0 {
                return 0.0;
            }
            colour
                .as_ref()
                .map_or(face, |colour| face * colour.weight(pixel[1], pixel[2]))
        })
        .collect();
    let feathered = filter::gaussian(&like(weighed), 0.5 * FEATHER * face_width);
    like(
        feathered
            .data
            .iter()
            .map(|value| value.clamp(0.0, 1.0))
            .collect(),
    )
}

/// A Gaussian of a and b: its mean, the inverse of its covariance, and how many pixels it was
/// made of.
struct Colour {
    mean: [f64; 2],
    inverse: [[f64; 2]; 2],
    count: usize,
}

impl Colour {
    /// The colour of the pixels of `lab` where `mask` is at least ½; none where fewer than two.
    fn of(lab: &Plane<[f32; 3]>, mask: &Plane<f32>) -> Option<Colour> {
        let chosen: Vec<[f64; 2]> = lab
            .data
            .iter()
            .zip(&mask.data)
            .filter(|&(_, &m)| m >= 0.5)
            .map(|(pixel, _)| [f64::from(pixel[1]), f64::from(pixel[2])])
            .collect();
        if chosen.len() < 2 {
            return None;
        }
        let n = chosen.len() as f64;
        let mean = [
            chosen.iter().map(|ab| ab[0]).sum::<f64>() / n,
            chosen.iter().map(|ab| ab[1]).sum::<f64>() / n,
        ];
        let (mut aa, mut ab, mut bb) = (0.0, 0.0, 0.0);
        for colour in &chosen {
            let (da, db) = (colour[0] - mean[0], colour[1] - mean[1]);
            aa += da * da;
            ab += da * db;
            bb += db * db;
        }
        let (aa, ab, bb) = (aa / n + FLOOR, ab / n, bb / n + FLOOR);
        let determinant = aa * bb - ab * ab;
        if determinant <= 0.0 {
            return None;
        }
        Some(Colour {
            mean,
            inverse: [
                [bb / determinant, -ab / determinant],
                [-ab / determinant, aa / determinant],
            ],
            count: chosen.len(),
        })
    }

    /// `exp(−½·d²)` of the Mahalanobis distance d of (a, b) to this colour.
    fn weight(&self, a: f32, b: f32) -> f32 {
        let (da, db) = (f64::from(a) - self.mean[0], f64::from(b) - self.mean[1]);
        let [[p, q], [r, s]] = self.inverse;
        let squared = da * (p * da + q * db) + db * (r * da + s * db);
        let t = ((squared.max(0.0).sqrt() - 2.0) * 0.5).clamp(0.0, 1.0);
        (1.0 - t * t * (3.0 - 2.0 * t)) as f32
    }
}
