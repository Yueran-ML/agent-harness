//! The colours of a camera made those of the engine: the matrix from the three colours of a
//! sensor, balanced, to linear light of the primaries of BT.2020 ([`WORKING`]).
//!
//! A file says the colours of its camera in one of two ways ([`CameraColour`]):
//!
//! - `ProRes` RAW: one matrix in the header of each frame, from the balanced colours of the
//!   camera to CIE XYZ under D65. Nothing is to be found: the matrix is used as it is.
//! - DNG (and what `LibRaw` says of the raw files of photographs, which is the same model): a
//!   matrix from XYZ to the camera for each of two illuminants that the camera was calibrated
//!   under ([`Calibration`]), and perhaps a forward matrix for each. The matrices of the white
//!   that a picture was taken under lie between those of the two illuminants, by where the
//!   reciprocal of its colour temperature lies between the reciprocals of theirs
//!   ([`Calibration::weight`]); since that white is itself found through the matrix, it is found
//!   by going round until it stays ([`Calibration::white_of`]). This is the model of the
//!   chapter "Mapping Camera Color Space to CIE XYZ Space" of the DNG specification, written
//!   from it and from no code.
//!
//! The matrices are worked out in floats of 64 bits, once for a clip and a setting, and given
//! to the pixels in floats of 32 ([`narrowed`]).

use columbina_model::{Gamma, Gamut, InputSpace};

use crate::mosaic::RawError;

/// The space of a picture that this crate has developed: linear light of the primaries and the
/// white (D65) of BT.2020, the same as `columbina_media::photo::colour::WORKING`, so that it
/// comes into the pipeline as a photograph does.
pub const WORKING: InputSpace = InputSpace {
    gamut: Gamut::Rec2020,
    gamma: Gamma::Linear,
};

/// A matrix of three rows of three: `matrix[row][column]`.
pub type Matrix = [[f64; 3]; 3];

/// The matrix that changes nothing.
pub const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The chromaticity (x, y) of D65, as BT.2020 and BT.709 write it.
pub const D65: [f64; 2] = [0.3127, 0.3290];

/// The chromaticity (x, y) of D50, the white of the forward matrices of DNG.
pub const D50: [f64; 2] = [0.3457, 0.3585];

/// The chromaticities (x, y) of the red, the green and the blue of BT.2020.
pub const REC2020: [[f64; 2]; 3] = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]];

/// The matrix of Bradford: from XYZ to the responses of the cones that a white is adapted in.
const BRADFORD: Matrix = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

/// The least and the most colour temperature that is told of a white, in kelvins: beyond them
/// the formula of [`temperature_of`] means nothing.
const TEMPERATURES: (f64, f64) = (1667.0, 25000.0);

/// How many times the white of a neutral is sought through the matrix that depends on it, at
/// most ([`Calibration::white_of`]).
const ROUNDS: usize = 30;

/// How near two whites in turn are (in x and in y) when the search is over.
const SETTLED: f64 = 1e-9;

/// `a · b`.
#[must_use]
pub fn product(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 3]; 3];
    for (row, out_row) in out.iter_mut().enumerate() {
        for (column, value) in out_row.iter_mut().enumerate() {
            *value = (0..3).map(|k| a[row][k] * b[k][column]).sum();
        }
    }
    out
}

/// `matrix · vector`.
#[must_use]
pub fn apply(matrix: &Matrix, vector: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

/// The matrix whose diagonal is a vector.
#[must_use]
pub fn diagonal(vector: [f64; 3]) -> Matrix {
    [
        [vector[0], 0.0, 0.0],
        [0.0, vector[1], 0.0],
        [0.0, 0.0, vector[2]],
    ]
}

/// A matrix, each of its values times a factor: an exposure put into the matrix of a camera
/// (2 to the power of its stops, times the gain that the file says).
#[must_use]
pub fn scaled(matrix: &Matrix, factor: f64) -> Matrix {
    matrix.map(|row| row.map(|value| value * factor))
}

/// The inverse of a matrix; none where its determinant is 0 or no number.
#[must_use]
pub fn inverse(matrix: &Matrix) -> Option<Matrix> {
    let m = matrix;
    let cofactor =
        |r1: usize, c1: usize, r2: usize, c2: usize| m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1];
    let first = [
        cofactor(1, 1, 2, 2),
        -cofactor(1, 0, 2, 2),
        cofactor(1, 0, 2, 1),
    ];
    let determinant = m[0][0] * first[0] + m[0][1] * first[1] + m[0][2] * first[2];
    if determinant == 0.0 || !determinant.is_finite() {
        return None;
    }
    // The transpose of the cofactors, over the determinant.
    Some([
        [
            first[0] / determinant,
            -cofactor(0, 1, 2, 2) / determinant,
            cofactor(0, 1, 1, 2) / determinant,
        ],
        [
            first[1] / determinant,
            cofactor(0, 0, 2, 2) / determinant,
            -cofactor(0, 0, 1, 2) / determinant,
        ],
        [
            first[2] / determinant,
            -cofactor(0, 0, 2, 1) / determinant,
            cofactor(0, 0, 1, 1) / determinant,
        ],
    ])
}

/// A matrix in floats of 32 bits, as the pixels are multiplied by it.
#[must_use]
pub fn narrowed(matrix: &Matrix) -> [[f32; 3]; 3] {
    matrix.map(|row| row.map(|value| value as f32))
}

/// The XYZ of a white of a chromaticity (x, y), its Y 1.
#[must_use]
pub fn white(xy: [f64; 2]) -> [f64; 3] {
    let [x, y] = xy;
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// The chromaticity (x, y) of an XYZ; that of D50 where the three sum to nothing.
#[must_use]
pub fn chromaticity(xyz: [f64; 3]) -> [f64; 2] {
    let sum = xyz[0] + xyz[1] + xyz[2];
    if sum == 0.0 || !sum.is_finite() {
        return D50;
    }
    [xyz[0] / sum, xyz[1] / sum]
}

/// The matrix that adapts XYZ seen under one white to XYZ seen under another, after Bradford:
/// the responses of the cones scaled by those of the two whites.
#[must_use]
pub fn adapted(from: [f64; 3], to: [f64; 3]) -> Matrix {
    let Some(back) = inverse(&BRADFORD) else {
        return IDENTITY;
    };
    let source = apply(&BRADFORD, from);
    let target = apply(&BRADFORD, to);
    let scale = diagonal([
        target[0] / source[0],
        target[1] / source[1],
        target[2] / source[2],
    ]);
    product(&back, &product(&scale, &BRADFORD))
}

/// The matrix from linear R, G and B of three primaries and a white, given by their
/// chromaticities, to XYZ: the white is the sum of the three primaries, and its Y is 1.
#[must_use]
pub fn xyz_from_rgb(primaries: [[f64; 2]; 3], white_xy: [f64; 2]) -> Matrix {
    let [red, green, blue] = primaries.map(white);
    // The primaries as columns, each of Y 1.
    let columns = [
        [red[0], green[0], blue[0]],
        [red[1], green[1], blue[1]],
        [red[2], green[2], blue[2]],
    ];
    let Some(back) = inverse(&columns) else {
        return IDENTITY;
    };
    // How much of each makes the white.
    let shares = apply(&back, white(white_xy));
    product(&columns, &diagonal(shares))
}

/// The matrix from XYZ (under D65) to [`WORKING`].
#[must_use]
pub fn working_from_xyz() -> Matrix {
    inverse(&xyz_from_rgb(REC2020, D65)).unwrap_or(IDENTITY)
}

/// The colour temperature, in kelvins, of a white of a chromaticity (x, y), after the formula
/// of `McCamy` (1992), which is within a few kelvins of the correlated colour temperature from
/// 2000 K to 12500 K; kept between 1667 K and 25000 K. It is only what a calibration is
/// weighted by, which a few kelvins do not move.
#[must_use]
pub fn temperature_of(xy: [f64; 2]) -> f64 {
    let [x, y] = xy;
    let below = 0.1858 - y;
    if below == 0.0 || !below.is_finite() {
        return TEMPERATURES.1;
    }
    let n = (x - 0.3320) / below;
    let kelvins = 449.0 * n * n * n + 3525.0 * n * n + 6823.3 * n + 5520.33;
    if kelvins.is_finite() {
        kelvins.clamp(TEMPERATURES.0, TEMPERATURES.1)
    } else {
        TEMPERATURES.1
    }
}

/// What a camera was calibrated to under one illuminant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Illuminant {
    /// The colour temperature of the illuminant, in kelvins (2856 of the standard illuminant
    /// A, 6504 of D65), which the reader tells from the code of the illuminant.
    pub temperature: f64,
    /// From XYZ to the colours of the camera (the `ColorMatrix` of DNG), with the calibration
    /// of the one camera and its analog balance already multiplied in by the reader where the
    /// file has them (`AnalogBalance · CameraCalibration · ColorMatrix`).
    pub from_xyz: Matrix,
    /// From the balanced colours of the camera to XYZ under D50 (the `ForwardMatrix` of DNG),
    /// where the file has one. It is applied to the balanced colours as they are, which is
    /// the model of DNG where the calibration of the one camera (its `CameraCalibration`) is
    /// a diagonal, as it nearly always is: a reader that finds it otherwise gives none.
    pub forward: Option<Matrix>,
}

/// The calibration of a camera, under one illuminant or two.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    /// Under the first illuminant.
    pub first: Illuminant,
    /// Under the second, where the camera was calibrated under two.
    pub second: Option<Illuminant>,
}

impl Calibration {
    /// How much of the first illuminant a white of a colour temperature is, from 0 to 1, the
    /// rest being of the second: where the reciprocal of the temperature lies between the
    /// reciprocals of those of the two, and all of the nearer beyond either. 1 where there is
    /// one illuminant, or the two are of one temperature.
    #[must_use]
    pub fn weight(&self, temperature: f64) -> f64 {
        let Some(second) = &self.second else {
            return 1.0;
        };
        let (first, second) = (1.0 / self.first.temperature, 1.0 / second.temperature);
        let span = first - second;
        if span == 0.0 || !span.is_finite() || temperature <= 0.0 {
            return 1.0;
        }
        ((1.0 / temperature - second) / span).clamp(0.0, 1.0)
    }

    /// The matrix from XYZ to the camera for a white of a colour temperature.
    #[must_use]
    pub fn from_xyz(&self, temperature: f64) -> Matrix {
        let Some(second) = &self.second else {
            return self.first.from_xyz;
        };
        mixed(
            &self.first.from_xyz,
            &second.from_xyz,
            self.weight(temperature),
        )
    }

    /// The forward matrix for a white of a colour temperature, where every illuminant of the
    /// calibration has one.
    #[must_use]
    pub fn forward(&self, temperature: f64) -> Option<Matrix> {
        let first = self.first.forward?;
        let Some(second) = &self.second else {
            return Some(first);
        };
        Some(mixed(&first, &second.forward?, self.weight(temperature)))
    }

    /// The chromaticity (x, y) of the white that the camera sees as a neutral: three values
    /// of its colours, unbalanced, that are to be grey (the `AsShotNeutral` of DNG; the
    /// reciprocals of the gains of a white balance). The matrix that takes the neutral back to
    /// XYZ depends on the temperature of the white that is sought, so that it is sought from
    /// D50 until it stays.
    ///
    /// # Errors
    /// [`RawError::Singular`]: a matrix of the calibration has no inverse.
    pub fn white_of(&self, neutral: [f64; 3]) -> Result<[f64; 2], RawError> {
        let mut xy = D50;
        for _ in 0..ROUNDS {
            let to_xyz = inverse(&self.from_xyz(temperature_of(xy))).ok_or(RawError::Singular)?;
            let next = chromaticity(apply(&to_xyz, neutral));
            let moved = (next[0] - xy[0]).abs().max((next[1] - xy[1]).abs());
            xy = next;
            if moved < SETTLED {
                break;
            }
        }
        Ok(xy)
    }

    /// The gains of the white balance that makes a white of a chromaticity (x, y) neutral, as
    /// a setting of a white balance is made gains once it is a chromaticity: the reciprocals
    /// of what the camera sees of that white, over that of green, so that the gain of green is
    /// 1. [`Calibration::white_of`] of their reciprocals is the white again.
    #[must_use]
    pub fn gains_of(&self, xy: [f64; 2]) -> [f32; 3] {
        let seen = apply(&self.from_xyz(temperature_of(xy)), white(xy));
        seen.map(|value| (seen[1] / value) as f32)
    }
}

/// `weight` of one matrix and the rest of another.
fn mixed(first: &Matrix, second: &Matrix, weight: f64) -> Matrix {
    let mut out = [[0.0; 3]; 3];
    for (row, out_row) in out.iter_mut().enumerate() {
        for (column, value) in out_row.iter_mut().enumerate() {
            *value = weight * first[row][column] + (1.0 - weight) * second[row][column];
        }
    }
    out
}

/// What a file says of the colours of its camera.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one of them is made for a file and kept by value: a box would take `Copy` from it"
)]
pub enum CameraColour {
    /// One matrix from the balanced colours of the camera to XYZ under D65: `ProRes` RAW.
    ToXyzD65(Matrix),
    /// A calibration under one illuminant or two: DNG, and the raw files of photographs.
    Calibrated(Calibration),
}

impl CameraColour {
    /// The matrix from the colours of the camera, balanced by `gains` (those of red, green
    /// and blue: [`crate::develop::balanced`]), to [`WORKING`]. What the camera sees as
    /// neutral under those gains becomes equal parts of red, green and blue.
    ///
    /// Of a calibration, the white is the one that the gains make neutral
    /// ([`Calibration::white_of`]). With forward matrices, the matrix is the forward matrix of
    /// that white, adapted from D50 to D65. Without, it is the inverse of the matrix from XYZ
    /// of that white, after the gains are taken off again, adapted from that white to D65, and
    /// scaled so that the neutral whose balanced values are 1 has a luminance of 1, as a
    /// forward matrix has it.
    ///
    /// # Errors
    /// [`RawError::Singular`]: a matrix of the calibration has no inverse, or a gain is 0 or
    /// no number.
    pub fn to_working(&self, gains: [f32; 3]) -> Result<Matrix, RawError> {
        let to_working = working_from_xyz();
        let calibration = match self {
            Self::ToXyzD65(matrix) => return Ok(product(&to_working, matrix)),
            Self::Calibrated(calibration) => calibration,
        };
        let gains = gains.map(f64::from);
        if gains.iter().any(|gain| *gain == 0.0 || !gain.is_finite()) {
            return Err(RawError::Singular);
        }
        let neutral = gains.map(|gain| 1.0 / gain);
        let xy = calibration.white_of(neutral)?;
        let temperature = temperature_of(xy);
        if let Some(forward) = calibration.forward(temperature) {
            let to_d65 = adapted(white(D50), white(D65));
            return Ok(product(&to_working, &product(&to_d65, &forward)));
        }
        let from_xyz = calibration.from_xyz(temperature);
        let to_xyz = inverse(&from_xyz).ok_or(RawError::Singular)?;
        // The white as the camera sees it is the neutral but for a scale, told by its green.
        let seen = apply(&from_xyz, white(xy));
        let scale = seen[1] * gains[1];
        let unbalanced = product(&to_xyz, &diagonal(neutral));
        let to_d65 = adapted(white(xy), white(D65));
        Ok(scaled(
            &product(&to_working, &product(&to_d65, &unbalanced)),
            scale,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far two matrices are apart at most.
    fn apart(a: &Matrix, b: &Matrix) -> f64 {
        a.iter()
            .flatten()
            .zip(b.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max)
    }

    /// A matrix that is no identity and has an inverse.
    const SOME: Matrix = [[0.9, 0.2, -0.1], [0.1, 1.1, 0.05], [-0.05, 0.3, 0.8]];

    #[test]
    fn a_matrix_times_its_inverse_is_the_identity() {
        let back = inverse(&SOME).unwrap();
        assert!(apart(&product(&SOME, &back), &IDENTITY) < 1e-12);
        assert!(apart(&product(&back, &SOME), &IDENTITY) < 1e-12);
        assert_eq!(
            inverse(&[[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 0.0]]),
            None
        );
        assert_eq!(
            inverse(&diagonal([2.0, 4.0, 8.0])),
            Some(diagonal([0.5, 0.25, 0.125]))
        );
    }

    #[test]
    fn the_white_of_the_working_space_is_equal_parts_of_its_primaries() {
        let to_working = working_from_xyz();
        let grey = apply(&to_working, white(D65));
        for value in grey {
            assert!((value - 1.0).abs() < 1e-12, "{grey:?}");
        }
        // The luminance of BT.2020: the middle row of the matrix to XYZ, as BT.2020 writes it.
        let to_xyz = xyz_from_rgb(REC2020, D65);
        for (value, written) in to_xyz[1].iter().zip([0.2627, 0.6780, 0.0593]) {
            assert!((value - written).abs() < 5e-5, "{:?}", to_xyz[1]);
        }
    }

    #[test]
    fn an_adaptation_takes_one_white_to_the_other_and_none_changes_nothing() {
        let adapted_white = apply(&adapted(white(D50), white(D65)), white(D50));
        for (value, wanted) in adapted_white.iter().zip(white(D65)) {
            assert!((value - wanted).abs() < 1e-12, "{adapted_white:?}");
        }
        assert!(apart(&adapted(white(D65), white(D65)), &IDENTITY) < 1e-12);
    }

    #[test]
    fn the_temperature_of_d65_is_told_within_ten_kelvins() {
        assert!(
            (temperature_of(D65) - 6504.0).abs() < 10.0,
            "{}",
            temperature_of(D65)
        );
        assert!(temperature_of(D50) < temperature_of(D65));
        assert!(
            (temperature_of(D50) - 5003.0).abs() < 20.0,
            "{}",
            temperature_of(D50)
        );
    }

    #[test]
    fn a_calibration_is_weighted_by_the_reciprocal_of_the_temperature() {
        let illuminant = |temperature, scale: f64| Illuminant {
            temperature,
            from_xyz: diagonal([scale; 3]),
            forward: None,
        };
        let two = Calibration {
            first: illuminant(2856.0, 1.0),
            second: Some(illuminant(6504.0, 3.0)),
        };
        assert_eq!(two.weight(2856.0), 1.0);
        assert_eq!(two.weight(6504.0), 0.0);
        assert_eq!(two.weight(2000.0), 1.0);
        assert_eq!(two.weight(9000.0), 0.0);
        // The temperature whose reciprocal is midway between the two.
        let midway = 2.0 / (1.0 / 2856.0 + 1.0 / 6504.0);
        assert!((two.weight(midway) - 0.5).abs() < 1e-12);
        assert!(apart(&two.from_xyz(midway), &diagonal([2.0; 3])) < 1e-12);
        assert_eq!(two.forward(midway), None);
        let one = Calibration {
            first: illuminant(2856.0, 1.0),
            second: None,
        };
        assert_eq!(one.weight(9000.0), 1.0);
        assert_eq!(one.from_xyz(9000.0), diagonal([1.0; 3]));
    }

    #[test]
    fn the_one_matrix_of_a_frame_is_followed_by_the_matrix_to_the_working_space() {
        let to_xyz = xyz_from_rgb(REC2020, D65);
        let matrix = CameraColour::ToXyzD65(to_xyz)
            .to_working([2.0, 1.0, 1.5])
            .unwrap();
        assert!(apart(&matrix, &IDENTITY) < 1e-12);
    }

    #[test]
    fn a_camera_whose_colours_are_the_working_space_is_developed_by_the_identity() {
        let calibration = Calibration {
            first: Illuminant {
                temperature: 6504.0,
                from_xyz: working_from_xyz(),
                forward: None,
            },
            second: None,
        };
        let colour = CameraColour::Calibrated(calibration);
        let xy = calibration.white_of([1.0, 1.0, 1.0]).unwrap();
        assert!(
            (xy[0] - D65[0]).abs() < 1e-9 && (xy[1] - D65[1]).abs() < 1e-9,
            "{xy:?}"
        );
        let matrix = colour.to_working([1.0, 1.0, 1.0]).unwrap();
        assert!(apart(&matrix, &IDENTITY) < 1e-9, "{matrix:?}");
    }

    #[test]
    fn the_gains_of_a_white_make_that_white_neutral() {
        let from_xyz = product(&SOME, &working_from_xyz());
        let calibration = Calibration {
            first: Illuminant {
                temperature: 2856.0,
                from_xyz,
                forward: None,
            },
            second: Some(Illuminant {
                temperature: 6504.0,
                from_xyz: product(&diagonal([1.1, 1.0, 0.9]), &from_xyz),
                forward: None,
            }),
        };
        for xy in [D65, D50, [0.38, 0.38]] {
            let gains = calibration.gains_of(xy);
            assert_eq!(gains[1], 1.0);
            let neutral = gains.map(|gain| 1.0 / f64::from(gain));
            let found = calibration.white_of(neutral).unwrap();
            assert!(
                (found[0] - xy[0]).abs() < 1e-5 && (found[1] - xy[1]).abs() < 1e-5,
                "{xy:?} came back as {found:?}"
            );
        }
        // A camera whose colours are the working space sees its white as equal parts.
        let plain = Calibration {
            first: Illuminant {
                temperature: 6504.0,
                from_xyz: working_from_xyz(),
                forward: None,
            },
            second: None,
        };
        for gain in plain.gains_of(D65) {
            assert!((gain - 1.0).abs() < 1e-6, "{gain}");
        }
    }

    #[test]
    fn what_the_gains_make_neutral_is_grey_in_the_working_space() {
        // A camera of some matrix, without forward matrices and with them.
        let from_xyz = product(&SOME, &working_from_xyz());
        let gains = [1.9_f32, 1.0, 1.4];
        let without = CameraColour::Calibrated(Calibration {
            first: Illuminant {
                temperature: 2856.0,
                from_xyz,
                forward: None,
            },
            second: Some(Illuminant {
                temperature: 6504.0,
                from_xyz: product(&diagonal([1.1, 1.0, 0.9]), &from_xyz),
                forward: None,
            }),
        });
        let grey = apply(&without.to_working(gains).unwrap(), [1.0, 1.0, 1.0]);
        for value in grey {
            assert!((value - 1.0).abs() < 1e-6, "{grey:?}");
        }
        // A forward matrix takes equal parts to D50, whatever the gains.
        let forward = product(
            &adapted(white(D65), white(D50)),
            &xyz_from_rgb(REC2020, D65),
        );
        let with = CameraColour::Calibrated(Calibration {
            first: Illuminant {
                temperature: 6504.0,
                from_xyz,
                forward: Some(forward),
            },
            second: None,
        });
        let matrix = with.to_working(gains).unwrap();
        assert!(apart(&matrix, &IDENTITY) < 1e-9, "{matrix:?}");
        assert_eq!(with.to_working([0.0, 1.0, 1.0]), Err(RawError::Singular));
    }
}
