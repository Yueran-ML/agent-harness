//! Frequency separation: the lightness split into three bands, the middle one taken away by the
//! strength and the fine one kept by the texture, and the colour smoothed by half the strength,
//! in `OKLab`, where a mask lets it. A smoothing layer does it to what is below it (spec §6.4
//! item 3) and the beauty layer to the skin of each face (§13.5 item 1).
//!
//! With L the lightness, `B1 = G(σ1) * L` and the low band B2 (`G(σ2) * L`, or the guided
//! filter of L by itself for large faces):
//!
//! - `H = L − B1`, the fine band: pores and fine texture, kept;
//! - `Mb = B1 − B2`, the middle band: blemish marks, uneven tone, fine lines, taken away;
//! - `L′ = B2 + (1 − s)·Mb + kH·H` and `a′ = a + ½·s·(G(σc) * a − a)`, b alike, with s the
//!   strength, kH the texture and σc the σ of the colour.
//!
//! Where the mask is m, the change is m times as much. It is written as the change,
//! `L′ = L + m·(−s·Mb + (kH − 1)·H)`, which at s = 0 and kH = 1, or at m = 0, is L itself to
//! the bit; and [`frequency_separation`] puts back into a pixel of RGBA only a colour that
//! changed, so that a smoothing that changes nothing gives its input to the bit.

use crate::{channel, filter, oklab, same_size, Plane};

/// How the lightness and the colour of a plane of `OKLab` are smoothed, in the plane's own
/// pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bands {
    /// s, 0..=1: how much of the middle band is taken away (1, all of it).
    pub strength: f32,
    /// kH: how much of the fine band is kept (1, all of it as it was).
    pub texture: f32,
    /// σ1: the fine band is the lightness less its Gaussian of this σ.
    pub fine: f32,
    /// How the low band B2 is made.
    pub low: Low,
    /// σc: the σ of the Gaussian that a and b are taken towards, by half the strength.
    pub colour: f32,
}

/// How the low band B2 of the lightness is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Low {
    /// The Gaussian of this σ.
    Gaussian(f32),
    /// The guided filter of the lightness by itself, which keeps its edges.
    Guided {
        /// The radius of its windows.
        radius: u32,
        /// Its ε.
        epsilon: f32,
        /// Whether it is made at half the size (the lightness resampled bicubically, the radius
        /// halved) and resampled back.
        halved: bool,
    },
}

impl Bands {
    /// The bands of a smoothing layer (§6.4 item 3): σ1 = min(σ2, max(1, σ2/5)), B2 the Gaussian of σ2,
    /// and a and b taken towards their Gaussian of σ2; σ2 in the pixels of the level drawn (the
    /// layer's radius times 2^−level).
    #[must_use]
    pub fn of_layer(strength: f32, texture: f32, sigma2: f32) -> Bands {
        Bands {
            strength,
            texture,
            fine: (sigma2 / 5.0).max(1.0).min(sigma2.max(0.0)),
            low: Low::Gaussian(sigma2),
            colour: sigma2,
        }
    }

    /// The bands of the beauty layer's smoothing of a face of width F in the plane's pixels
    /// (§13.5 item 1): σ1 = max(1, 0.003 F), B2 the Gaussian of σ2 = 0.015 F or, `guided`, the
    /// guided filter of radius 0.02 F and ε 0.002 made at half the size, and a and b taken
    /// towards their Gaussian of 0.03 F. `guided` is for a face wider than 1024 pixels of the
    /// picture: the caller tells it from the face's width at full size, so that every level of
    /// the pyramid smooths one face the same way.
    #[must_use]
    pub fn of_face(strength: f32, texture: f32, face_width: f32, guided: bool) -> Bands {
        let low = if guided {
            Low::Guided {
                radius: (0.02 * face_width).round().max(1.0) as u32,
                epsilon: 0.002,
                halved: true,
            }
        } else {
            Low::Gaussian(0.015 * face_width)
        };
        Bands {
            strength,
            texture,
            fine: (0.003 * face_width).max(1.0),
            low,
            colour: 0.03 * face_width,
        }
    }

    /// How far, in pixels each way, these bands read about a sample: what a caller that smooths
    /// part of a picture must have beyond it for the part to be as the whole is.
    #[must_use]
    pub fn reach(&self) -> u32 {
        let low = match self.low {
            Low::Gaussian(sigma) => filter::gaussian_reach(sigma),
            Low::Guided {
                radius,
                halved: false,
                ..
            } => 2 * radius,
            // Four pixels of each resampling, and the two box means at half the size.
            Low::Guided {
                radius,
                halved: true,
                ..
            } => 8 + 4 * (radius / 2).max(1),
        };
        low.max(filter::gaussian_reach(self.fine))
            .max(filter::gaussian_reach(self.colour))
    }
}

/// How far, in pixels each way, [`frequency_separation`] of `sigma2` reads about a sample.
#[must_use]
pub fn reach(sigma2: f32) -> u32 {
    Bands::of_layer(0.0, 1.0, sigma2).reach()
}

/// `lab` smoothed by `bands` where `mask` (0..=1, of the size of `lab`) lets it. Nothing is done
/// where the two are not of one size, or where s is 0 and kH is 1.
pub fn separate(lab: &mut Plane<[f32; 3]>, mask: &Plane<f32>, bands: Bands) {
    filtered(lab, mask, bands, None);
}

fn filtered(
    lab: &mut Plane<[f32; 3]>,
    mask: &Plane<f32>,
    bands: Bands,
    alpha: Option<&Plane<f32>>,
) {
    let strength = bands.strength.clamp(0.0, 1.0);
    let texture = bands.texture;
    if !same_size(lab, mask) || (strength == 0.0 && texture - 1.0 == 0.0) {
        return;
    }
    let blur = |index: usize, band: Low| {
        let mut values = channel(lab, index);
        let Some(alpha) = alpha else {
            return low_band(&values, band);
        };
        for (v, weight) in values.data.iter_mut().zip(&alpha.data) {
            *v *= weight;
        }
        let mut mean = low_band(&values, band);
        let weights = low_band(alpha, band);
        for (v, weight) in mean.data.iter_mut().zip(weights.data) {
            if weight > 0.0 {
                *v /= weight;
            }
        }
        mean
    };
    let fine = blur(0, Low::Gaussian(bands.fine));
    let low = blur(0, bands.low);
    let colour = (strength > 0.0).then(|| {
        (
            blur(1, Low::Gaussian(bands.colour)),
            blur(2, Low::Gaussian(bands.colour)),
        )
    });
    for (i, pixel) in lab.data.iter_mut().enumerate() {
        let m = mask.data[i];
        if m.is_nan() || m <= 0.0 {
            continue;
        }
        let m = m.min(1.0);
        let l = pixel[0];
        let high = l - fine.data[i];
        let middle = fine.data[i] - low.data[i];
        pixel[0] = l + m * (-strength * middle + (texture - 1.0) * high);
        if let Some((a, b)) = &colour {
            let k = 0.5 * strength * m;
            pixel[1] += k * (a.data[i] - pixel[1]);
            pixel[2] += k * (b.data[i] - pixel[2]);
        }
    }
}

/// Frequency separation of a plane of premultiplied linear Rec.2020 (§6.4 item 3): taken into
/// `OKLab`, smoothed by [`Bands::of_layer`] of `strength` (s), `texture` (kH) and `sigma2` (σ2,
/// pixels of the plane) where `mask` lets it, and put back with its alphas. A pixel whose colour
/// does not change is given back to the bit; so is the whole plane where s is 0 and kH is 1, or
/// where the mask is not of its size.
#[must_use]
pub fn frequency_separation(
    rgba: &Plane<[f32; 4]>,
    mask: &Plane<f32>,
    strength: f32,
    texture: f32,
    sigma2: f32,
) -> Plane<[f32; 4]> {
    let bands = Bands::of_layer(strength, texture, sigma2);
    if !same_size(rgba, mask) || (strength.clamp(0.0, 1.0) == 0.0 && texture - 1.0 == 0.0) {
        return rgba.clone();
    }
    let before = oklab::of_premultiplied(rgba);
    let mut after = before.clone();
    let alpha = rgba.data.iter().any(|p| p[3] < 1.0).then(|| Plane {
        width: rgba.width,
        height: rgba.height,
        data: rgba.data.iter().map(|p| p[3].clamp(0.0, 1.0)).collect(),
    });
    filtered(&mut after, mask, bands, alpha.as_ref());
    let mut out = rgba.clone();
    oklab::put_into(&mut out, &before, &after);
    out
}

/// The low band B2 of a lightness.
fn low_band(lightness: &Plane<f32>, low: Low) -> Plane<f32> {
    match low {
        Low::Gaussian(sigma) => filter::gaussian(lightness, sigma),
        Low::Guided {
            radius,
            epsilon,
            halved,
        } => {
            if halved && lightness.width > 1 && lightness.height > 1 {
                let (width, height) = (lightness.width.div_ceil(2), lightness.height.div_ceil(2));
                let small = filter::resample(lightness, width, height);
                let smooth = filter::guided(&small, &small, (radius / 2).max(1), epsilon);
                filter::resample(&smooth, lightness.width, lightness.height)
            } else {
                filter::guided(lightness, lightness, radius, epsilon)
            }
        }
    }
}
