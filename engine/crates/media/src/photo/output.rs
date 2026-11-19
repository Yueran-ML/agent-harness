//! The colours of a photograph as it is exported: from linear light of BT.2020 ([`WORKING`],
//! the space that the engine draws a photo back into for an export) into the codes of the space
//! that the file is written in, sRGB, Display P3 or Adobe RGB (1998), with `moxcms`; and the ICC
//! profile of that space, which the file embeds, so that what reads the file reads its codes as
//! they were made.
//!
//! The three are profiles of a matrix and curves of the white of D65, as `moxcms` makes them,
//! without the numbers of H.273 that it gives sRGB and Display P3 (of Display P3 it says the
//! primaries of DCI-P3, whose white is not D65): their colorants and curves alone say the space.
//! The conversion is of floats throughout, its curves evaluated as functions, and what is beyond
//! the gamut of the space or above its white is clipped to 0 and 1, as a file of integers holds
//! nothing else.
//!
//! [`WORKING`]: super::WORKING

use std::sync::Arc;

use moxcms::{ColorProfile, Layout, RenderingIntent, TransformF32Executor, TransformOptions};

use super::colour::linear_rec2020;
use crate::MediaError;

/// The space that a photograph is exported in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Space {
    /// sRGB (IEC 61966-2-1): the space that the web and most screens take a file to be in.
    #[default]
    Srgb,
    /// Display P3: the primaries of DCI-P3 with the white of D65 and the curve of sRGB, as
    /// Apple's screens and phones show.
    DisplayP3,
    /// Adobe RGB (1998): wider in its greens, for print; a power of 563/256.
    AdobeRgb,
}

impl Space {
    /// Its profile, as `moxcms` makes it, without numbers of H.273.
    fn profile(self) -> ColorProfile {
        let mut profile = match self {
            Space::Srgb => ColorProfile::new_srgb(),
            Space::DisplayP3 => ColorProfile::new_display_p3(),
            Space::AdobeRgb => ColorProfile::new_adobe_rgb(),
        };
        profile.cicp = None;
        profile
    }

    /// Its ICC profile, the bytes that an exported file embeds.
    ///
    /// # Errors
    /// `moxcms` cannot write it (which it can).
    pub fn icc(self) -> Result<Vec<u8>, MediaError> {
        let mut icc = self.profile().encode().map_err(|error| {
            MediaError::Unsupported(format!(
                "the profile of {self:?} cannot be written: {error:?}"
            ))
        })?;
        // The same bytes at every export, not the moment that `moxcms` wrote them: two exports of
        // a photo are one file, and a profile is known by its bytes. Its header is dated
        // 2026-01-01 00:00:00 (bytes 24 to 36); it has no ID of its bytes to say otherwise.
        if let Some(date) = icc.get_mut(24..36) {
            date.copy_from_slice(&[0x07, 0xea, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
        }
        Ok(icc)
    }
}

/// What makes R, G and B of [`super::WORKING`] the codes of a [`Space`].
pub struct Converter {
    space: Space,
    transform: Arc<TransformF32Executor>,
}

impl Converter {
    /// What converts into `space`.
    ///
    /// # Errors
    /// `moxcms` cannot make the transform (which it can, of these profiles).
    pub fn new(space: Space) -> Result<Converter, MediaError> {
        // Relative colorimetric, as the gamut of each is within that of BT.2020 and their whites
        // are one: a colour within the gamut is that colour, and one beyond it is clipped.
        let options = TransformOptions {
            rendering_intent: RenderingIntent::RelativeColorimetric,
            prefer_fixed_point: false,
            allow_extended_range_rgb_xyz: true,
            ..TransformOptions::default()
        };
        let transform = linear_rec2020()
            .create_transform_f32(Layout::Rgb, &space.profile(), Layout::Rgb, options)
            .map_err(|error| {
                MediaError::Unsupported(format!(
                    "colours cannot be converted into {space:?}: {error:?}"
                ))
            })?;
        Ok(Converter { space, transform })
    }

    /// The space that it converts into.
    #[must_use]
    pub fn space(&self) -> Space {
        self.space
    }

    /// Make `rgb`, R, G and B a pixel of linear BT.2020, the codes of its space into `into`, of
    /// as many values: from 0 to 1, clipped where they are beyond (and 0 where one is not a
    /// number).
    ///
    /// # Errors
    /// The two are not of as many values, or not of whole pixels.
    pub fn convert(&self, rgb: &[f32], into: &mut [f32]) -> Result<(), MediaError> {
        if rgb.len() != into.len() || !rgb.len().is_multiple_of(3) {
            return Err(MediaError::Unsupported(format!(
                "{} values cannot be converted into {}",
                rgb.len(),
                into.len()
            )));
        }
        self.transform.transform(rgb, into).map_err(|error| {
            MediaError::Unsupported(format!("colours cannot be converted: {error:?}"))
        })?;
        for value in into.iter_mut() {
            *value = if value.is_nan() {
                0.0
            } else {
                value.clamp(0.0, 1.0)
            };
        }
        Ok(())
    }
}

/// A code of 8 bits of `unit`, from 0 to 1: the nearest.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=255 before it is made a byte"
)]
pub fn code8(unit: f32) -> u8 {
    (unit.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A code of 16 bits of `unit`, from 0 to 1: the nearest.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=65535 before it is made a word"
)]
pub fn code16(unit: f32) -> u16 {
    (unit.clamp(0.0, 1.0) * 65535.0).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_black_and_grey_of_working_are_those_of_each_space() {
        for space in [Space::Srgb, Space::DisplayP3, Space::AdobeRgb] {
            let converter = Converter::new(space).unwrap();
            let rgb = [
                1.0,
                1.0,
                1.0,
                0.0,
                0.0,
                0.0,
                0.18,
                0.18,
                0.18,
                2.0,
                -0.5,
                f32::NAN,
            ];
            let mut codes = [0.0; 12];
            converter.convert(&rgb, &mut codes).unwrap();
            for at in 0..3 {
                assert!((codes[at] - 1.0).abs() < 1e-4, "{space:?} white {codes:?}");
                assert!(codes[3 + at].abs() < 1e-4, "{space:?} black {codes:?}");
            }
            // Grey of 18 % is the same code in each channel: the curve of sRGB makes it 0.4614,
            // the power of 563/256 of Adobe RGB 0.4587.
            let grey = if space == Space::AdobeRgb {
                0.18_f32.powf(256.0 / 563.0)
            } else {
                1.055 * 0.18_f32.powf(1.0 / 2.4) - 0.055
            };
            for at in 6..9 {
                assert!((codes[at] - grey).abs() < 1e-3, "{space:?} grey {codes:?}");
            }
            // Beyond the gamut and above white, or not a number, clipped.
            assert!(codes[9..].iter().all(|code| (0.0..=1.0).contains(code)));
        }
    }

    #[test]
    fn the_profiles_say_no_numbers_of_h273_and_differ() {
        let icc: Vec<Vec<u8>> = [Space::Srgb, Space::DisplayP3, Space::AdobeRgb]
            .into_iter()
            .map(|space| space.icc().unwrap())
            .collect();
        for profile in &icc {
            assert_eq!(&profile[36..40], b"acsp", "an ICC profile");
            assert!(!profile.windows(4).any(|tag| tag == b"cicp"));
        }
        assert_ne!(icc[0], icc[1]);
        assert_ne!(icc[1], icc[2]);
    }

    #[test]
    fn codes_are_the_nearest() {
        assert_eq!(code8(0.0), 0);
        assert_eq!(code8(1.0), 255);
        assert_eq!(code8(0.5), 128);
        assert_eq!(code8(2.0), 255);
        assert_eq!(code16(0.5), 32768);
        assert_eq!(code16(1.0), 65535);
        assert_eq!(code16(-1.0), 0);
    }
}
