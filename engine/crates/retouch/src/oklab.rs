//! `OKLab` (Björn Ottosson, 2020), the perceptual space that smoothing and the beauty items work
//! in, from the engine's linear Rec.2020 and back.
//!
//! L is lightness (0 black, 1 the white of SDR), a runs from green to red and b from blue to
//! yellow. A colour's chroma is `C = √(a² + b²)` and its hue the angle of (a, b), so that a and b
//! scaled alike change the chroma and keep the hue.
//!
//! # The matrices
//!
//! `OKLab` is two matrices with a cube root between them: M1 from linear light to the responses
//! L, M, S, then, after the cube root of each, M2 to L, a, b ([`LMS_TO_LAB`], Ottosson's). Ottosson
//! publishes M1 for linear sRGB; for linear Rec.2020 it is [`TO_LMS`]: his matrix of linear sRGB
//! to LMS times the matrix of Rec.2020 to Rec.709 (both made from their primaries and the white
//! of D65), worked out in exact fractions and rounded to 12 decimals. So a colour within Rec.709
//! has the `OKLab` that every implementation of it over sRGB gives, and white, (1, 1, 1), has
//! L, M and S of 1, so L = 1 and a = b = 0 (to 4e-8, M2 as published). [`FROM_LMS`] and
//! [`LAB_TO_LMS`] are the exact inverses of [`TO_LMS`] and of M2 as written, rounded alike: a
//! colour goes there and back within 1e-11 in floats of 64 bits.
//!
//! The arithmetic is in floats of 64 bits and only the result is narrowed, so that a colour of
//! `f32` comes back within a few units of its last place. Negative values (colours outside
//! Rec.2020) keep their sign through the cube root: nothing is clipped, every colour comes back.

use crate::{same_size, Plane};

/// Linear Rec.2020 to the responses L, M, S of `OKLab`, before their cube roots.
pub const TO_LMS: [[f64; 3]; 3] = [
    [0.616_755_787_199, 0.360_198_399_393, 0.023_045_813_408],
    [0.265_133_063_983, 0.635_839_364_078, 0.099_027_571_839],
    [0.100_102_634_233, 0.203_906_519_402, 0.695_990_846_365],
];

/// The inverse of [`TO_LMS`]: the responses L, M, S (their cubes again) to linear Rec.2020.
pub const FROM_LMS: [[f64; 3]; 3] = [
    [2.139_906_735_695, -1.246_389_508_785, 0.106_482_772_965],
    [-0.884_735_862_457, 2.163_230_982_107, -0.278_495_119_434],
    [-0.048_573_758_016, -0.454_503_142_917, 1.503_076_900_887],
];

/// M2 of Ottosson: the cube roots of L, M, S to L, a, b.
pub const LMS_TO_LAB: [[f64; 3]; 3] = [
    [0.210_454_255_3, 0.793_617_785, -0.004_072_046_8],
    [1.977_998_495_1, -2.428_592_205, 0.450_593_709_9],
    [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766],
];

/// The inverse of [`LMS_TO_LAB`]: L, a, b to the cube roots of L, M, S.
pub const LAB_TO_LMS: [[f64; 3]; 3] = [
    [0.999_999_998_451, 0.396_337_792_174, 0.215_803_758_061],
    [1.000_000_008_882, -0.105_561_342_324, -0.063_854_174_772],
    [1.000_000_054_672, -0.089_484_182_095, -1.291_485_537_864],
];

/// `matrix · vector`.
fn times(matrix: &[[f64; 3]; 3], vector: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

/// The `OKLab` (L, a, b) of a colour of linear Rec.2020.
#[must_use]
pub fn from_linear_2020(rgb: [f32; 3]) -> [f32; 3] {
    let lms = times(&TO_LMS, rgb.map(f64::from));
    times(&LMS_TO_LAB, lms.map(f64::cbrt)).map(|value| value as f32)
}

/// The colour of linear Rec.2020 of an `OKLab` (L, a, b).
#[must_use]
pub fn to_linear_2020(lab: [f32; 3]) -> [f32; 3] {
    let roots = times(&LAB_TO_LMS, lab.map(f64::from));
    let lms = roots.map(|root| root * root * root);
    times(&FROM_LMS, lms).map(|value| value as f32)
}

/// The chroma `√(a² + b²)` of an `OKLab`.
#[must_use]
pub fn chroma(lab: [f32; 3]) -> f32 {
    lab[1].hypot(lab[2])
}

/// The `OKLab` of every pixel of a plane of premultiplied linear Rec.2020: of its colour with
/// the alpha taken out, and (0, 0, 0), black, where the alpha is 0.
#[must_use]
pub fn of_premultiplied(rgba: &Plane<[f32; 4]>) -> Plane<[f32; 3]> {
    let data = rgba
        .data
        .iter()
        .map(|&[r, g, b, alpha]| {
            if alpha > 0.0 {
                from_linear_2020([r / alpha, g / alpha, b / alpha])
            } else {
                [0.0; 3]
            }
        })
        .collect();
    Plane {
        width: rgba.width,
        height: rgba.height,
        data,
    }
}

/// The colours of `after` put back into `rgba`, premultiplied by its own alphas: `before` is
/// what [`of_premultiplied`] made of `rgba`, and a pixel whose `OKLab` is the same in both is
/// left as it was, to the bit (so that what changes nothing there changes nothing at all, not
/// even by the rounding of the way there and back). Nothing is done where the three planes are
/// not of one size.
#[allow(
    clippy::float_cmp,
    reason = "a colour that did not change at all is kept to the bit"
)]
pub fn put_into(rgba: &mut Plane<[f32; 4]>, before: &Plane<[f32; 3]>, after: &Plane<[f32; 3]>) {
    if !same_size(rgba, before) || !same_size(rgba, after) {
        return;
    }
    for ((pixel, old), new) in rgba.data.iter_mut().zip(&before.data).zip(&after.data) {
        if old == new {
            continue;
        }
        let [r, g, b] = to_linear_2020(*new);
        let alpha = pixel[3];
        *pixel = [r * alpha, g * alpha, b * alpha, alpha];
    }
}
