//! A raw photograph read once and developed again and again, with the settings that a version
//! of a photo keeps (the Raw tab of the Photo page): its samples kept undeveloped, as a negative
//! is kept, so that a setting moved does not read the file again.
//!
//! # Sizes
//!
//! A picture of a photo is read from a pyramid of itself, each level half the one before; what
//! is drawn needs the level of about its size. A negative is developed as large as that
//! ([`Size`]): whole, with the demosaic that the settings say (Menon's where they say `auto`), for
//! level 0; at half of each side by a superpixel of each period of the pattern for level 1; and
//! at a quarter for level 2 and coarser, by a superpixel of a plane of a quarter of the sites,
//! each of them the mean of four sites of its colour two periods apart ([`binned`]), made once as
//! the file is read. On the processor, of a sensor of 60 megapixels, the quarter takes some tens
//! of milliseconds, the half some hundreds, and the whole, with Menon's demosaic, seconds.
//!
//! # A draft
//!
//! While a setting is dragged, a picture of the file developed with other settings is drawn with
//! its colours made those of the new ones ([`correction`]): a matrix of linear light that undoes
//! the matrix and the white balance of the one and does those of the other. It is exact of the
//! exposure, which is a factor of the matrix; near of the white balance, which is done on the
//! sites before the demosaic and the cut of the highlights; and blind to the recovery of
//! highlights and to the demosaic.
//!
//! Behind a pattern of X-Trans, six by six sites, the superpixels are its cells of three by
//! three, a third of each side ([`clavilux_raw::Demosaic::size_behind`]), and there is no binned
//! plane: its sites of a colour are not two periods apart. Levels 1 and 2 of it are its cells
//! made the size of the level between their pixels ([`resized`]).

#![allow(
    clippy::cast_possible_truncation,
    reason = "sizes of pictures in the integers of the model"
)]

use std::path::Path;
use std::sync::Arc;

use clavilux_raw::{demosaic, Cfa, Develop, Developed, Mosaic, Plane, Sensor};

use crate::raw::{RawSettings, SettingSpec, Tier};
use crate::MediaError;

/// How large a negative is developed: as a level of the pyramid of its picture needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Size {
    /// Whole, with its demosaic: level 0.
    Full,
    /// Half of each side, a superpixel of each period of the pattern: level 1.
    Half,
    /// A quarter of each side, a superpixel of the binned plane: level 2.
    Quarter,
}

impl Size {
    /// The level of the pyramid that it is.
    #[must_use]
    pub const fn level(self) -> u32 {
        match self {
            Self::Full => 0,
            Self::Half => 1,
            Self::Quarter => 2,
        }
    }

    /// The size that level `level` of a pyramid is read from: the largest that is not finer.
    #[must_use]
    pub const fn for_level(level: u32) -> Size {
        match level {
            0 => Self::Full,
            1 => Self::Half,
            _ => Self::Quarter,
        }
    }
}

/// What a raw file says of its sensor and of the white that it was shot under: what says how it
/// is developed with settings, without its samples.
#[derive(Clone, Debug)]
pub struct Sensing {
    /// What it says of its sensor and its colours.
    pub sensor: Arc<Sensor>,
    /// The colour temperature of the white balance that it was shot with, in kelvins; 0 where it
    /// cannot be told.
    pub temperature: u32,
    xtrans: bool,
}

pub(super) fn specs(temperature: u32, xtrans: bool) -> Vec<SettingSpec> {
    let mut specs = crate::cinema_dng::specs(temperature);
    if xtrans {
        specs.retain(|setting| setting.id != "debayer");
    }
    specs
}

impl Sensing {
    /// The settings that its developing takes, as `raw.get` tells them: those of `CinemaDNG`
    /// ([`crate::cinema_dng::specs`]).
    #[must_use]
    pub fn specs(&self) -> Vec<SettingSpec> {
        specs(self.temperature, self.xtrans)
    }

    /// How it is developed with `settings` at `size`: as a frame of `CinemaDNG` is
    /// ([`crate::cinema_dng::develop_of`]), the demosaic of the whole the best (`auto` is
    /// Menon's).
    ///
    /// # Errors
    /// The matrix of its sensor cannot be made that of the developing.
    pub fn develop(&self, settings: &RawSettings, size: Size) -> Result<Develop, MediaError> {
        let tier = if size == Size::Full || (self.xtrans && size == Size::Half) {
            Tier::Full
        } else {
            Tier::Half
        };
        let mut effective;
        let settings = if self.xtrans && settings.0.contains_key("debayer") {
            effective = settings.clone();
            effective.0.remove("debayer");
            &effective
        } else {
            settings
        };
        crate::cinema_dng::develop_of(&self.sensor, self.temperature, settings, tier, true)
    }
}

/// A raw file read and not developed.
pub struct Negative {
    /// What it says of its sensor.
    pub sensing: Sensing,
    /// Its samples.
    mosaic: Mosaic,
    /// Its samples made linear, a quarter of them, each the mean of four of its colour.
    quarter: Plane,
    /// The size of the picture developed whole: that of the area of its sensor.
    size: (u32, u32),
}

impl std::fmt::Debug for Negative {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Negative")
            .field("size", &self.size)
            .field("temperature", &self.sensing.temperature)
            .finish_non_exhaustive()
    }
}

/// A developing that failed, as media fails.
fn undeveloped(error: &clavilux_raw::RawError) -> MediaError {
    MediaError::Unsupported(format!("the raw file cannot be developed: {error}"))
}

impl Negative {
    /// The negative of a mosaic and of what its file says of it.
    ///
    /// # Errors
    /// The mosaic is not as its sensor says (its levels, its area).
    pub fn of(mosaic: Mosaic, sensor: Sensor) -> Result<Negative, MediaError> {
        let linear =
            clavilux_raw::develop::linear(&mosaic, &sensor).map_err(|error| undeveloped(&error))?;
        let size = (linear.width as u32, linear.height as u32);
        let quarter = if matches!(linear.cfa, Cfa::XTrans(_)) {
            Plane {
                width: 0,
                height: 0,
                cfa: linear.cfa,
                values: Vec::new(),
            }
        } else {
            binned(&linear)
        };
        drop(linear);
        let temperature = crate::cinema_dng::shot_temperature(&sensor);
        Ok(Negative {
            sensing: Sensing {
                sensor: Arc::new(sensor),
                xtrans: matches!(mosaic.cfa, Cfa::XTrans(_)),
                temperature,
            },
            mosaic,
            quarter,
            size,
        })
    }

    /// The width and the height of its picture developed whole.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The bytes that it holds.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.mosaic.samples.len() as u64 * 2 + self.quarter.values.len() as u64 * 4
    }

    /// Develop it with `settings` at `size`, into linear light of BT.2020 (the working space of
    /// photographs), and say how it was developed. This blocks: see the head of the module for
    /// how long.
    ///
    /// # Errors
    /// The matrix of its sensor cannot be made that of the developing, or the mosaic is not as
    /// its sensor says.
    pub fn develop(
        &self,
        settings: &RawSettings,
        size: Size,
    ) -> Result<(Developed, Develop), MediaError> {
        // Below the whole, the demosaic is the superpixels (`Tier::Half`).
        let develop = self.sensing.develop(settings, size)?;
        let developed = if size == Size::Quarter && self.quarter.values.len() >= 4 {
            let plane =
                clavilux_raw::develop::balanced(&self.quarter, develop.gains, develop.highlights);
            let mut picture = demosaic::superpixel(&plane);
            picture.transform(&develop.matrix);
            picture
        } else {
            let picture = clavilux_raw::develop(&self.mosaic, &self.sensing.sensor, &develop)
                .map_err(|error| undeveloped(&error))?;
            if matches!(self.mosaic.cfa, Cfa::XTrans(_)) && size != Size::Full {
                let factor = 1_u32 << size.level();
                let (width, height) = (self.size.0.div_ceil(factor), self.size.1.div_ceil(factor));
                resized(&picture, width as usize, height as usize)
            } else {
                picture
            }
        };
        Ok((developed, develop))
    }
}

/// A raw file read whole, not developed: the negative of its samples, and how it is turned as
/// its camera says (as `LibRaw` says it). This blocks while `LibRaw` unpacks it.
///
/// # Errors
/// As [`super::decode`].
pub fn read(path: &Path) -> Result<(Negative, i32), MediaError> {
    crate::probe::checked(path)?;
    let size = std::fs::metadata(path)?.len();
    if size > clavilux_libraw::MOST_FILE_BYTES {
        return Err(MediaError::Unsupported(format!(
            "the raw file is {size} bytes, more than a raw file is read with"
        )));
    }
    let raw = clavilux_libraw::read(std::fs::read(path)?).map_err(super::failed)?;
    let flip = raw.described.flip;
    Ok((Negative::of(raw.mosaic, raw.sensor)?, flip))
}

/// A plane of a quarter of the sites of `plane`, of the same pattern: the site at (x, y) is the
/// mean of the four sites of its colour at (4⌊x/2⌋ + x mod 2 + 2i, 4⌊y/2⌋ + y mod 2 + 2j), i and
/// j 0 or 1, which are two periods of the pattern apart. What is left over at the right and the
/// bottom, less than two periods, is left out.
#[must_use]
pub fn binned(plane: &Plane) -> Plane {
    let (width, height) = (plane.width / 4 * 2, plane.height / 4 * 2);
    let mut values = Vec::with_capacity(width * height);
    for y in 0..height {
        let top = (y / 2) * 4 + y % 2;
        for x in 0..width {
            let left = (x / 2) * 4 + x % 2;
            let at = |dx: usize, dy: usize| plane.values[(top + dy) * plane.width + left + dx];
            values.push((at(0, 0) + at(2, 0) + at(0, 2) + at(2, 2)) / 4.0);
        }
    }
    Plane {
        width,
        height,
        cfa: plane.cfa,
        values,
    }
}

/// `picture` made `width` × `height` by sampling it between its pixels, bilinearly, at the centres
/// of the pixels: how the cells of a picture of X-Trans, a third of each side, are made the size of
/// a level of the pyramid. A picture of no pixels, or of that size already, is as it is.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "places in pictures far smaller than 2^24, and floors of numbers not below 0"
)]
pub fn resized(picture: &Developed, width: usize, height: usize) -> Developed {
    if picture.width == 0
        || picture.height == 0
        || (picture.width, picture.height) == (width, height)
    {
        return picture.clone();
    }
    let (across, down) = (
        picture.width as f32 / width as f32,
        picture.height as f32 / height as f32,
    );
    let (last_column, last_row) = (picture.width - 1, picture.height - 1);
    let at = |column: usize, row: usize| picture.pixels[row * picture.width + column];
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let row = ((y as f32 + 0.5) * down - 0.5).clamp(0.0, last_row as f32);
        let upper = row.floor() as usize;
        let lower = (upper + 1).min(last_row);
        let below = row - upper as f32;
        for x in 0..width {
            let column = ((x as f32 + 0.5) * across - 0.5).clamp(0.0, last_column as f32);
            let left = column.floor() as usize;
            let right = (left + 1).min(last_column);
            let beyond = column - left as f32;
            let (top_left, top_right) = (at(left, upper), at(right, upper));
            let (bottom_left, bottom_right) = (at(left, lower), at(right, lower));
            pixels.push(std::array::from_fn(|channel| {
                let top = top_left[channel] + (top_right[channel] - top_left[channel]) * beyond;
                let bottom =
                    bottom_left[channel] + (bottom_right[channel] - bottom_left[channel]) * beyond;
                top + (bottom - top) * below
            }));
        }
    }
    Developed {
        width,
        height,
        pixels,
    }
}

/// The matrix of linear light (by its rows) that takes the colours of a picture developed as
/// `from` says to those that it has developed as `to` says: `to.matrix · diag(to.gains /
/// from.gains) · from.matrix⁻¹`, the matrix of `from` undone, its white balance taken off the
/// colours of the camera and that of `to` put on, and the matrix of `to` done. None where the
/// matrix of `from` has no inverse or a gain is not a positive number.
#[must_use]
pub fn correction(from: &Develop, to: &Develop) -> Option<[[f64; 3]; 3]> {
    let widened = |matrix: &[[f32; 3]; 3]| matrix.map(|row| row.map(f64::from));
    let back = inverse(&widened(&from.matrix))?;
    let mut ratios = [0.0_f64; 3];
    for (ratio, (to, from)) in ratios.iter_mut().zip(to.gains.iter().zip(&from.gains)) {
        let (to, from) = (f64::from(*to), f64::from(*from));
        if !(to.is_finite() && from.is_finite() && to > 0.0 && from > 0.0) {
            return None;
        }
        *ratio = to / from;
    }
    let forward = widened(&to.matrix);
    // diag(ratios) · back, then forward · that.
    let balanced = std::array::from_fn::<_, 3, _>(|row| back[row].map(|value| value * ratios[row]));
    Some(std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            (0..3)
                .map(|k| forward[row][k] * balanced[k][column])
                .sum::<f64>()
        })
    }))
}

/// The inverse of a matrix of 3 × 3 by its cofactors; none where it is singular.
fn inverse(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let cofactor =
        |r0: usize, r1: usize, c0: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    let c00 = cofactor(1, 2, 1, 2);
    let c01 = -cofactor(1, 2, 0, 2);
    let c02 = cofactor(1, 2, 0, 1);
    let determinant = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    if !determinant.is_finite() || determinant.abs() < 1e-12 {
        return None;
    }
    let adjugate = [
        [c00, -cofactor(0, 2, 1, 2), cofactor(0, 1, 1, 2)],
        [c01, cofactor(0, 2, 0, 2), -cofactor(0, 1, 0, 2)],
        [c02, -cofactor(0, 2, 0, 1), cofactor(0, 1, 0, 1)],
    ];
    Some(adjugate.map(|row| row.map(|value| value / determinant)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use clavilux_libraw::synthetic::Dng;

    use super::*;
    use crate::raw::SettingValue;

    /// Settings of the pairs given.
    fn settings(pairs: &[(&str, SettingValue)]) -> RawSettings {
        RawSettings(
            pairs
                .iter()
                .map(|(id, value)| ((*id).to_owned(), value.clone()))
                .collect::<BTreeMap<_, _>>(),
        )
    }

    /// The negative of a DNG of 64 × 48 sites, every sample at `sample` of 12 bits, behind a
    /// camera whose colours are XYZ.
    fn negative(sample: u16) -> Negative {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.dng");
        let mut dng = Dng::plain(64, 48);
        dng.samples = vec![sample; 64 * 48];
        std::fs::write(&path, dng.bytes()).unwrap();
        read(&path).unwrap().0
    }

    #[test]
    fn a_negative_of_x_trans_is_developed_from_its_cells_at_the_sizes_of_its_levels() {
        // The layout of the X-Trans sensors from a site where a period begins: 0 red, 1 green,
        // 2 blue, as `CFAPattern` writes them.
        let letters = ["ggrggb", "ggbggr", "brgrbg", "ggbggr", "ggrggb", "rbgbrg"];
        let colours: Vec<u8> = letters
            .iter()
            .flat_map(|row| row.bytes())
            .map(|letter| match letter {
                b'r' => 0,
                b'g' => 1,
                _ => 2,
            })
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.dng");
        let mut dng = Dng::plain(36, 30);
        dng.samples = vec![1024; 36 * 30];
        dng.pattern = Some((6, 6, colours));
        std::fs::write(&path, dng.bytes()).unwrap();
        let negative = read(&path).unwrap().0;
        assert_eq!(negative.size(), (36, 30));
        assert_eq!(negative.bytes(), 36 * 30 * 2);
        for (size, wanted) in [
            (Size::Full, (36, 30)),
            (Size::Half, (18, 15)),
            (Size::Quarter, (9, 8)),
        ] {
            let (developed, _) = negative.develop(&RawSettings::default(), size).unwrap();
            assert_eq!((developed.width, developed.height), wanted, "{size:?}");
            let first = developed.pixels[0];
            let off = developed
                .pixels
                .iter()
                .flatten()
                .zip(first.iter().cycle())
                .map(|(value, of_first)| (value - of_first).abs())
                .fold(0.0_f32, f32::max);
            assert!(off < 1e-4, "{size:?}: a flat field is {off} off flat");
        }
    }

    #[test]
    fn a_picture_is_resized_between_its_pixels_and_one_of_its_size_is_as_it_is() {
        let picture = Developed {
            width: 2,
            height: 1,
            pixels: vec![[0.0, 0.0, 0.0], [1.0, 2.0, 4.0]],
        };
        assert_eq!(resized(&picture, 2, 1), picture);
        let wider = resized(&picture, 4, 1);
        assert_eq!((wider.width, wider.height), (4, 1));
        assert_eq!(wider.pixels[0], [0.0, 0.0, 0.0]);
        assert_eq!(wider.pixels[3], [1.0, 2.0, 4.0]);
        assert_eq!(wider.pixels[1], [0.25, 0.5, 1.0]);
        assert_eq!(wider.pixels[2], [0.75, 1.5, 3.0]);
    }

    #[test]
    fn a_negative_is_developed_at_the_sizes_of_the_first_three_levels_of_its_pyramid() {
        let negative = negative(1024);
        assert_eq!(negative.size(), (64, 48));
        for (size, wanted) in [
            (Size::Full, (64, 48)),
            (Size::Half, (32, 24)),
            (Size::Quarter, (16, 12)),
        ] {
            let (developed, develop) = negative.develop(&RawSettings::default(), size).unwrap();
            assert_eq!((developed.width, developed.height), wanted, "{size:?}");
            assert_eq!(Size::for_level(size.level()), size);
            let superpixels = develop.demosaic == clavilux_raw::Demosaic::Superpixel;
            assert_eq!(superpixels, size != Size::Full, "{size:?}");
        }
        assert_eq!(Size::for_level(7), Size::Quarter);
        assert_eq!(negative.bytes(), 64 * 48 * 2 + 32 * 24 * 4);
    }

    #[test]
    fn a_photograph_developed_a_stop_brighter_is_twice_as_bright_in_linear_light() {
        // A quarter of the white, so that twice it is not cut.
        let negative = negative(1024);
        let brighter = settings(&[("exposure", SettingValue::Number(1.0))]);
        for size in [Size::Full, Size::Half, Size::Quarter] {
            let (plain, _) = negative.develop(&RawSettings::default(), size).unwrap();
            let (bright, _) = negative.develop(&brighter, size).unwrap();
            assert_eq!(plain.pixels.len(), bright.pixels.len());
            assert!(
                plain.pixels[0].iter().any(|value| *value > 0.01),
                "{size:?}"
            );
            for (one, two) in plain.pixels.iter().zip(&bright.pixels) {
                for (one, two) in one.iter().zip(two) {
                    assert!(
                        (two - 2.0 * one).abs() <= 1e-4 * one.abs().max(1e-3),
                        "{size:?}: {one} {two}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_correction_takes_a_picture_of_one_developing_to_the_colours_of_another() {
        let negative = negative(800);
        let other = settings(&[
            ("white_balance", SettingValue::Choice("custom".to_owned())),
            ("temperature", SettingValue::Number(4000.0)),
            ("tint", SettingValue::Number(10.0)),
            ("exposure", SettingValue::Number(0.5)),
        ]);
        let (from, from_develop) = negative
            .develop(&RawSettings::default(), Size::Quarter)
            .unwrap();
        let (to, to_develop) = negative.develop(&other, Size::Quarter).unwrap();
        assert_ne!(
            from_develop.gains, to_develop.gains,
            "a white balance of its own"
        );
        let matrix = correction(&from_develop, &to_develop).unwrap();
        for (one, two) in from.pixels.iter().zip(&to.pixels) {
            let corrected: [f64; 3] = std::array::from_fn(|row| {
                (0..3)
                    .map(|k| matrix[row][k] * f64::from(one[k]))
                    .sum::<f64>()
            });
            for (made, wanted) in corrected.iter().zip(two) {
                let wanted = f64::from(*wanted);
                assert!(
                    (made - wanted).abs() <= 1e-4 * wanted.abs().max(1e-3),
                    "{corrected:?} {two:?}"
                );
            }
        }
        // Of a developing to itself, the identity.
        let same = correction(&from_develop, &from_develop).unwrap();
        for (row, values) in same.iter().enumerate() {
            for (column, value) in values.iter().enumerate() {
                let wanted = if row == column { 1.0 } else { 0.0 };
                assert!((value - wanted).abs() < 1e-6, "{same:?}");
            }
        }
    }

    #[test]
    fn a_binned_site_is_the_mean_of_the_four_of_its_colour_two_periods_apart() {
        let values: Vec<f32> = (0..4_u16)
            .flat_map(|y| (0..9_u16).map(move |x| f32::from(x + 10 * y)))
            .collect();
        let plane = Plane {
            width: 9,
            height: 4,
            cfa: Cfa::Grbg,
            values,
        };
        let binned = binned(&plane);
        // The ninth column is left over.
        assert_eq!((binned.width, binned.height, binned.cfa), (4, 2, Cfa::Grbg));
        // (2, 1): the sites (4, 1), (6, 1), (4, 3) and (6, 3), 14, 16, 34 and 36.
        assert_eq!(binned.values[4 + 2], 25.0);
        // (1, 0): (1, 0), (3, 0), (1, 2) and (3, 2).
        assert_eq!(binned.values[1], (1.0 + 3.0 + 21.0 + 23.0) / 4.0);
    }

    #[test]
    fn a_matrix_is_inverted_and_one_with_no_inverse_is_not() {
        let m = [[2.0, 1.0, 0.0], [0.0, 1.0, 3.0], [1.0, 0.0, 1.0]];
        let back = inverse(&m).unwrap();
        for (row, values) in m.iter().enumerate() {
            for column in [0, 1, 2] {
                let product: f64 = values
                    .iter()
                    .zip(&back)
                    .map(|(value, under)| value * under[column])
                    .sum();
                let wanted = if row == column { 1.0 } else { 0.0 };
                assert!((product - wanted).abs() < 1e-12, "{back:?}");
            }
        }
        assert_eq!(
            inverse(&[[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 1.0]]),
            None
        );
    }
}
