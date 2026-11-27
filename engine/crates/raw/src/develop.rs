//! The developing of a mosaic on the processor, a stage after another: the reference that the
//! shaders of the card are held to, and what the readers of pixels on the processor (the
//! thumbnails, the analyses) are given.

use std::cmp::Ordering;

use crate::colour::{narrowed, scaled, CameraColour};
use crate::demosaic;
use crate::mosaic::{
    mirror, Area, Cfa, Developed, Linearization, Mosaic, Plane, RawError, SensorLevels,
};

/// What is made of the sites that are full, where the light was more than the sensor measures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Highlights {
    /// Every site is cut, once balanced, to the least of the three gains: where the colour of
    /// that gain is full. What is burnt out is then equal parts of the three colours (white)
    /// and not the colour of the gains (magenta, of the usual gains of daylight).
    #[default]
    Clip,
    /// Nothing is cut: each colour keeps what its gain leaves above the others. A site that is
    /// full is made the mean of the balanced values of the eight sites about it that are not
    /// full, where that is more than its own balanced value (it is of other colours, and
    /// right where the light is neutral, as a light that burns out mostly is); and where all
    /// eight are full too, the most of the three gains, so that what is burnt out is white
    /// here as well.
    Recover,
}

/// How the two colours that a site lacks are made. Behind an X-Trans pattern the three are
/// two: [`Demosaic::Superpixel`] is a pixel of each three by three sites, at a third of the
/// width and of the height ([`demosaic::cells`]), and [`Demosaic::Directional`] and
/// [`Demosaic::Menon`] are both [`demosaic::xtrans`], at the whole size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Demosaic {
    /// A pixel of each period of the pattern, at half the width and half the height
    /// ([`demosaic::superpixel`]).
    Superpixel,
    /// Green along the direction that it changes least in, red and blue by their differences
    /// from it ([`demosaic::directional`]).
    Directional,
    /// The demosaicing of Menon, Andriani and Calvagno (2007), with its refining
    /// ([`demosaic::menon`]).
    Menon,
}

impl Demosaic {
    /// The three, the fastest first.
    pub const ALL: [Demosaic; 3] = [Demosaic::Superpixel, Demosaic::Directional, Demosaic::Menon];

    /// The width and the height of what it makes of a plane of a width and a height behind a
    /// Bayer pattern.
    #[must_use]
    pub const fn size(self, width: usize, height: usize) -> (usize, usize) {
        self.size_behind(Cfa::Rggb, width, height)
    }

    /// The width and the height of what it makes of a plane of a width and a height behind a
    /// pattern: of the superpixels, a half of each behind a Bayer pattern and a third behind
    /// X-Trans (rounded down).
    #[must_use]
    pub const fn size_behind(self, cfa: Cfa, width: usize, height: usize) -> (usize, usize) {
        match (self, cfa) {
            (Self::Superpixel, Cfa::XTrans(_)) => (width / 3, height / 3),
            (Self::Superpixel, _) => (width / 2, height / 2),
            (Self::Directional | Self::Menon, _) => (width, height),
        }
    }
}

/// What a file says of the sensor that a mosaic is of.
#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    /// Its black and its white, in the values that the table of the file gives (in its codes,
    /// where it has no table).
    pub levels: SensorLevels,
    /// The table that its codes are made linear by, where the file has one.
    pub linearization: Option<Linearization>,
    /// What of the mosaic holds the picture; all of it where none is said.
    pub area: Option<Area>,
    /// The white balance that the picture was taken with: the gains of red, green and blue
    /// (the factors of red and of blue of a frame of `ProRes` RAW about a green of 1;
    /// [`gains_of_neutral`] of the `AsShotNeutral` of DNG).
    pub as_shot: [f32; 3],
    /// The colours of its camera.
    pub colour: CameraColour,
    /// What the file has the developed picture multiplied by: the `GainFactor` of a frame of
    /// `ProRes` RAW; 2 to the power of the `BaselineExposure` of DNG; 1 where it says none.
    pub gain: f32,
}

/// How a mosaic is developed: what the stages after [`linear`] take. A setting of a clip (its
/// white balance, its exposure) changes these and nothing of the mosaic, so that a frame is
/// decoded once however often it is developed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Develop {
    /// The gains of red, green and blue: the white balance.
    pub gains: [f32; 3],
    /// What is made of the sites that are full.
    pub highlights: Highlights,
    /// How the colours that each site lacks are made.
    pub demosaic: Demosaic,
    /// From the colours of the camera, balanced, to [`crate::WORKING`], the exposure in it.
    pub matrix: [[f32; 3]; 3],
}

impl Develop {
    /// A mosaic developed as its file says: the white balance that it was taken with, its
    /// exposure not moved, its highlights cut.
    ///
    /// # Errors
    /// As [`CameraColour::to_working`].
    pub fn as_shot(sensor: &Sensor, demosaic: Demosaic) -> Result<Develop, RawError> {
        Self::with(sensor, sensor.as_shot, 0.0, Highlights::Clip, demosaic)
    }

    /// A mosaic developed with a white balance (the gains of red, green and blue) and an
    /// exposure moved by so many stops.
    ///
    /// # Errors
    /// As [`CameraColour::to_working`].
    pub fn with(
        sensor: &Sensor,
        gains: [f32; 3],
        stops: f32,
        highlights: Highlights,
        demosaic: Demosaic,
    ) -> Result<Develop, RawError> {
        let matrix = sensor.colour.to_working(gains)?;
        let factor = f64::from(sensor.gain) * 2_f64.powf(f64::from(stops));
        Ok(Develop {
            gains,
            highlights,
            demosaic,
            matrix: narrowed(&scaled(&matrix, factor)),
        })
    }
}

/// The gains of a white balance that make a neutral grey: three values of the colours of the
/// camera that are to be equal (the `AsShotNeutral` of DNG). Each is the reciprocal of its
/// value, over that of green, so that the gain of green is 1.
#[must_use]
pub fn gains_of_neutral(neutral: [f32; 3]) -> [f32; 3] {
    neutral.map(|value| neutral[1] / value)
}

/// The first stage: the samples of a mosaic made floats in which black is 0 and white is 1.
/// Each sample goes through the table of the file, where it has one; the black of its site is
/// taken from it, and it is divided by what is between that black and the white. What is above
/// the white is 1; what is below the black stays below 0. The area of the file is cut out, and
/// the pattern of the plane is that of the mosaic from where the area begins.
///
/// # Errors
/// [`RawError::TooSmall`], [`RawError::Samples`]: the mosaic, or its area, has not a period of
/// its pattern, or not a sample a site. [`RawError::Levels`]: the white is not above the black
/// of every site. [`RawError::Area`]: the area is not within the mosaic.
pub fn linear(mosaic: &Mosaic, sensor: &Sensor) -> Result<Plane, RawError> {
    let area = area_of(mosaic, sensor)?;
    let levels = sensor.levels;
    let (left, top) = (area.left as usize, area.top as usize);
    let (width, height) = (area.width as usize, area.height as usize);
    let row = mosaic.width as usize;
    let table = sensor.linearization.as_ref();
    let mut values = Vec::with_capacity(width * height);
    for y in top..top + height {
        for x in left..left + width {
            let code = mosaic.samples[y * row + x];
            let code = table.map_or(code, |table| table.value(code));
            let black = levels.black[Cfa::site(x, y)];
            values.push(((f32::from(code) - black) / (levels.white - black)).min(1.0));
        }
    }
    Ok(Plane {
        width,
        height,
        cfa: mosaic.cfa.shifted(left, top),
        values,
    })
}

/// The area of a mosaic that is developed (all of it where its sensor says none), once the
/// mosaic, the levels of its sensor and the area are seen to be what [`linear`] takes.
///
/// # Errors
/// As [`linear`].
pub fn area_of(mosaic: &Mosaic, sensor: &Sensor) -> Result<Area, RawError> {
    mosaic.check()?;
    let levels = sensor.levels;
    for black in levels.black {
        let above = levels.white.partial_cmp(&black) == Some(Ordering::Greater);
        if !above || !levels.white.is_finite() || !black.is_finite() {
            return Err(RawError::Levels {
                black,
                white: levels.white,
            });
        }
    }
    let area = sensor.area.unwrap_or(Area {
        left: 0,
        top: 0,
        width: mosaic.width,
        height: mosaic.height,
    });
    let within = area
        .left
        .checked_add(area.width)
        .is_some_and(|right| right <= mosaic.width)
        && area
            .top
            .checked_add(area.height)
            .is_some_and(|bottom| bottom <= mosaic.height);
    if !within {
        return Err(RawError::Area {
            area,
            width: mosaic.width,
            height: mosaic.height,
        });
    }
    let period = mosaic.cfa.period();
    if area.width < period || area.height < period {
        return Err(RawError::TooSmall {
            width: area.width,
            height: area.height,
        });
    }
    Ok(area)
}

/// The second stage: each site of a plane of [`linear`] times the gain of its colour, and its
/// highlights made what `highlights` says.
#[must_use]
pub fn balanced(plane: &Plane, gains: [f32; 3], highlights: Highlights) -> Plane {
    let least = gains[0].min(gains[1]).min(gains[2]);
    let most = gains[0].max(gains[1]).max(gains[2]);
    let mut values = Vec::with_capacity(plane.values.len());
    for y in 0..plane.height {
        for x in 0..plane.width {
            let gain = gains[plane.channel(x, y).index()];
            let value = plane.values[y * plane.width + x];
            values.push(match highlights {
                Highlights::Clip => (value * gain).min(least),
                Highlights::Recover if value < 1.0 => value * gain,
                Highlights::Recover => {
                    about(plane, gains, x, y).map_or(most, |mean| mean.max(gain))
                }
            });
        }
    }
    Plane {
        width: plane.width,
        height: plane.height,
        cfa: plane.cfa,
        values,
    }
}

/// The mean of the balanced values of the eight sites about a site that are not full; none
/// where all are full. Beyond an edge a site is read as in a mirror ([`mirror`]).
fn about(plane: &Plane, gains: [f32; 3], x: usize, y: usize) -> Option<f32> {
    let mut sum = 0.0_f32;
    let mut count = 0_u8;
    for down in -1..=1_isize {
        for across in -1..=1_isize {
            if across == 0 && down == 0 {
                continue;
            }
            let beside_x = mirror(x as isize + across, plane.width);
            let beside_y = mirror(y as isize + down, plane.height);
            let value = plane.values[beside_y * plane.width + beside_x];
            if value < 1.0 {
                sum += value * gains[plane.channel(beside_x, beside_y).index()];
                count += 1;
            }
        }
    }
    (count > 0).then(|| sum / f32::from(count))
}

/// A mosaic developed: [`linear`], [`balanced`], the demosaic that `develop` names (behind
/// X-Trans, the one of [`Demosaic`] that stands for it), and its matrix. The picture is linear
/// light in [`crate::WORKING`]: of the size of the area of the mosaic, or of half of it (the
/// halves rounded down) by [`Demosaic::Superpixel`], of a third of it behind X-Trans
/// ([`Demosaic::size_behind`]).
///
/// # Errors
/// As [`linear`].
pub fn develop(mosaic: &Mosaic, sensor: &Sensor, develop: &Develop) -> Result<Developed, RawError> {
    let plane = balanced(&linear(mosaic, sensor)?, develop.gains, develop.highlights);
    let xtrans = plane.cfa.xtrans().is_some();
    let mut picture = match develop.demosaic {
        Demosaic::Superpixel if xtrans => demosaic::cells(&plane),
        Demosaic::Directional | Demosaic::Menon if xtrans => demosaic::xtrans(&plane),
        Demosaic::Superpixel => demosaic::superpixel(&plane),
        Demosaic::Directional => demosaic::directional(&plane),
        Demosaic::Menon => demosaic::menon(&plane),
    };
    picture.transform(&develop.matrix);
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::{xyz_from_rgb, D65, REC2020};

    /// A sensor of levels, with nothing else said of it: no table, no area, gains of 1, and
    /// colours that are those of the working space.
    fn sensor(levels: SensorLevels) -> Sensor {
        Sensor {
            levels,
            linearization: None,
            area: None,
            as_shot: [1.0; 3],
            colour: CameraColour::ToXyzD65(xyz_from_rgb(REC2020, D65)),
            gain: 1.0,
        }
    }

    fn mosaic(width: u32, height: u32, cfa: Cfa, samples: &[u16]) -> Mosaic {
        Mosaic {
            width,
            height,
            cfa,
            bits: 12,
            samples: samples.to_vec(),
        }
    }

    #[test]
    fn a_sample_less_the_black_of_its_site_over_the_range_is_its_linear_value() {
        // A black for each site of the period: each of the four samples is 512 above the
        // black of its site.
        let levels = SensorLevels {
            black: [64.0, 80.0, 96.0, 112.0],
            white: 1088.0,
        };
        let ranged = SensorLevels::uniform(64.0, 1088.0);
        let plane = linear(
            &mosaic(2, 2, Cfa::Rggb, &[576, 592, 608, 624]),
            &sensor(levels),
        )
        .unwrap();
        // (576 − 64) / 1024, (592 − 80) / 1008, (608 − 96) / 992, (624 − 112) / 976.
        assert_eq!(
            plane.values,
            [0.5, 512.0 / 1008.0, 512.0 / 992.0, 512.0 / 976.0]
        );
        // At the black, 0; below it, below 0; at the white, 1; above it, 1.
        let plane = linear(
            &mosaic(2, 2, Cfa::Rggb, &[64, 0, 1088, 4095]),
            &sensor(ranged),
        )
        .unwrap();
        assert_eq!(plane.values, [0.0, -0.0625, 1.0, 1.0]);
        assert_eq!(plane.cfa, Cfa::Rggb);
        assert_eq!(plane.size(), (2, 2));
    }

    #[test]
    fn a_code_goes_through_the_table_before_its_black_is_taken_from_it() {
        let read = Sensor {
            linearization: Some(Linearization(vec![0, 100, 400, 900])),
            ..sensor(SensorLevels::uniform(100.0, 900.0))
        };
        let plane = linear(&mosaic(2, 2, Cfa::Gbrg, &[1, 2, 3, 200]), &read).unwrap();
        assert_eq!(plane.values, [0.0, 0.375, 1.0, 1.0]);
    }

    #[test]
    fn an_area_that_begins_at_an_odd_site_is_cut_out_with_the_pattern_that_begins_there() {
        let samples: Vec<u16> = (0..16).collect();
        let read = Sensor {
            area: Some(Area {
                left: 1,
                top: 1,
                width: 2,
                height: 2,
            }),
            ..sensor(SensorLevels::uniform(0.0, 16.0))
        };
        let plane = linear(&mosaic(4, 4, Cfa::Rggb, &samples), &read).unwrap();
        assert_eq!(plane.cfa, Cfa::Bggr);
        assert_eq!(
            plane.values,
            [5.0 / 16.0, 6.0 / 16.0, 9.0 / 16.0, 10.0 / 16.0]
        );
        // The black of a site is that of its place in the whole mosaic, not in the area.
        let read = Sensor {
            levels: SensorLevels {
                black: [0.0, 1.0, 2.0, 3.0],
                white: 19.0,
            },
            ..read
        };
        let plane = linear(&mosaic(4, 4, Cfa::Rggb, &samples), &read).unwrap();
        // Sites (1, 1), (2, 1), (1, 2), (2, 2) are the fourth, third, second and first of the
        // period: (5 − 3) / 16, (6 − 2) / 17, (9 − 1) / 18, (10 − 0) / 19.
        assert_eq!(
            plane.values,
            [2.0 / 16.0, 4.0 / 17.0, 8.0 / 18.0, 10.0 / 19.0]
        );
    }

    #[test]
    fn a_mosaic_whose_levels_or_whose_area_cannot_be_is_refused() {
        let four = mosaic(4, 4, Cfa::Rggb, &[0; 16]);
        assert_eq!(
            linear(&four, &sensor(SensorLevels::uniform(100.0, 100.0))),
            Err(RawError::Levels {
                black: 100.0,
                white: 100.0
            })
        );
        assert!(linear(&four, &sensor(SensorLevels::uniform(f32::NAN, 100.0))).is_err());
        let area = Area {
            left: 3,
            top: 0,
            width: 2,
            height: 2,
        };
        let read = Sensor {
            area: Some(area),
            ..sensor(SensorLevels::uniform(0.0, 100.0))
        };
        assert_eq!(
            linear(&four, &read),
            Err(RawError::Area {
                area,
                width: 4,
                height: 4
            })
        );
        let read = Sensor {
            area: Some(Area { width: 1, ..area }),
            ..read
        };
        assert_eq!(
            linear(&four, &read),
            Err(RawError::TooSmall {
                width: 1,
                height: 2
            })
        );
    }

    #[test]
    fn each_site_is_multiplied_by_the_gain_of_its_colour() {
        let plane = Plane {
            width: 2,
            height: 2,
            cfa: Cfa::Grbg,
            values: vec![0.25; 4],
        };
        let gains = [2.0, 1.0, 1.5];
        for highlights in [Highlights::Clip, Highlights::Recover] {
            let out = balanced(&plane, gains, highlights);
            // Green, red, blue, green.
            assert_eq!(out.values, [0.25, 0.5, 0.375, 0.25], "{highlights:?}");
            assert_eq!(out.cfa, Cfa::Grbg);
        }
        assert_eq!(gains_of_neutral([0.5, 1.0, 0.25]), [2.0, 1.0, 4.0]);
        assert_eq!(gains_of_neutral([0.25, 0.5, 0.5]), [2.0, 1.0, 1.0]);
    }

    #[test]
    fn highlights_that_are_cut_are_white_and_not_the_colour_of_the_gains() {
        let gains = [2.0, 1.0, 1.5];
        let full = Plane {
            width: 4,
            height: 4,
            cfa: Cfa::Rggb,
            values: vec![1.0; 16],
        };
        assert_eq!(balanced(&full, gains, Highlights::Clip).values, [1.0; 16]);
        // Not cut, and nothing about them to make them up from: the most of the gains.
        assert_eq!(
            balanced(&full, gains, Highlights::Recover).values,
            [2.0; 16]
        );
        // Below the white the red is cut where it would be above the least gain.
        let bright = Plane {
            values: vec![0.75; 16],
            ..full
        };
        let cut = balanced(&bright, gains, Highlights::Clip);
        assert_eq!(cut.values[..2], [1.0, 0.75]);
        assert_eq!(cut.values[4..6], [0.75, 1.0]);
    }

    #[test]
    fn a_full_site_is_recovered_from_the_sites_about_it_that_are_not_full() {
        // Green is full everywhere; red and blue, of gains 2 and 1.5, are at 0.9 and 0.8: about
        // a green site are two reds of 1.8, two blues of 1.2 and four greens that are full.
        let gains = [2.0, 1.0, 1.5];
        let cfa = Cfa::Rggb;
        let mut values = Vec::new();
        for y in 0..6 {
            for x in 0..6 {
                values.push(match cfa.channel(x, y).index() {
                    0 => 0.9,
                    1 => 1.0,
                    _ => 0.8,
                });
            }
        }
        let plane = Plane {
            width: 6,
            height: 6,
            cfa,
            values,
        };
        let recovered = balanced(&plane, gains, Highlights::Recover);
        let green = recovered.values[6 + 2];
        assert_eq!(cfa.channel(2, 1).index(), 1);
        assert!((green - 1.5).abs() < 1e-6, "{green}");
        // The red and the blue, which are not full, are only balanced.
        assert_eq!(recovered.values[0], 0.9 * 2.0);
        assert_eq!(recovered.values[7], 0.8 * 1.5);
    }

    #[test]
    fn the_settings_of_a_clip_become_gains_and_a_matrix_with_its_exposure() {
        let read = Sensor {
            as_shot: [2.0, 1.0, 1.5],
            gain: 2.0,
            ..sensor(SensorLevels::of_bits(12))
        };
        let as_shot = Develop::as_shot(&read, Demosaic::Menon).unwrap();
        assert_eq!(as_shot.gains, [2.0, 1.0, 1.5]);
        assert_eq!(as_shot.highlights, Highlights::Clip);
        assert_eq!(as_shot.demosaic, Demosaic::Menon);
        // The colours of the camera are the working space: the matrix is the gain of the file.
        for (row, values) in as_shot.matrix.iter().enumerate() {
            for (column, value) in values.iter().enumerate() {
                let wanted = if row == column { 2.0 } else { 0.0 };
                assert!((value - wanted).abs() < 1e-6, "{:?}", as_shot.matrix);
            }
        }
        // A stop more is twice as much.
        let brighter = Develop::with(
            &read,
            [1.0; 3],
            1.0,
            Highlights::Recover,
            Demosaic::Superpixel,
        )
        .unwrap();
        assert!((brighter.matrix[1][1] - 4.0).abs() < 1e-6);
        assert_eq!(Demosaic::Superpixel.size(7, 5), (3, 2));
        assert_eq!(Demosaic::Menon.size(7, 5), (7, 5));
    }
}
