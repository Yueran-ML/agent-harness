//! The lens corrections of a version of a photo (photo plan P10), as Lightroom's Lens
//! Corrections and Transform panels have them: the distortion, the lateral chromatic aberration
//! (TCA) and the vignetting of its lens taken out by a profile, each by an amount; a distortion
//! and a vignetting of the photographer's own; and a Transform of the picture's perspective.
//!
//! A profile is found where the photo is drawn, not here: from the database of Lensfun that is
//! installed, by the camera and the lens that the file names, or else from the corrections that
//! a DNG holds ([`LensProfile::Auto`]); a profile named by its lens is taken where it is found
//! ([`LensProfile::Named`]); or none ([`LensProfile::None`]). The amounts and the Transform are
//! numbers; nothing of the pixels is worked out here.
//!
//! A look without lens settings is drawn as it was before they were known, to the bit; so is one
//! whose settings change nothing ([`Lens::is_identity`]) and that names no profile that is found.

use serde::{Deserialize, Serialize};

use crate::ops::OpError;

/// The most that an amount of a profile's correction is: twice what the profile measured.
pub const MOST_AMOUNT: f64 = 2.0;

/// The most of a manual distortion or vignetting, and of the perspective and aspect of a
/// Transform, either way: -1 to 1, as Lightroom's -100 to 100.
pub const MOST_MANUAL: f64 = 1.0;

/// The most that a Transform turns the picture, either way, in degrees.
pub const MOST_ROTATE: f64 = 10.0;

/// The least and the most that a Transform scales the picture by.
pub const SCALE_RANGE: (f64, f64) = (0.5, 1.5);

/// The most characters of the maker or the model of a lens named.
pub const LONGEST_NAME: usize = 256;

/// Which profile corrects the lens of a photo.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LensProfile {
    /// The one that the photo's file leads to: of the database of Lensfun that is installed, the
    /// lens that its camera and its lens name, else what its DNG holds, else none.
    #[default]
    Auto,
    /// None: the profile's amounts do nothing.
    None,
    /// The lens of the database of Lensfun named so, by its maker and its model as the database
    /// writes them (its names without a language).
    Named { maker: String, model: String },
}

/// A Transform of the picture's perspective, as Lightroom's Transform panel has it: done after
/// the lens is corrected, about the middle of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// How far lines that lean together upwards are made upright (more than 0) or made to lean
    /// more: from -1 to 1.
    pub vertical: f64,
    /// How far lines that lean together sideways are made level: from -1 to 1.
    pub horizontal: f64,
    /// How far the picture is turned clockwise, in degrees: from -[`MOST_ROTATE`] to
    /// [`MOST_ROTATE`].
    pub rotate: f64,
    /// How large the picture is made: from 0.5 to 1.5, 1 as it is.
    pub scale: f64,
    /// How much wider (more than 0) or higher the picture is made: from -1 to 1.
    pub aspect: f64,
    /// Which mode of Upright set its numbers last, or none: told, not used. Written only where
    /// there is one, and may be left out, as none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upright: Option<Upright>,
}

/// A mode of Upright, as Lightroom's Transform panel has them: the picture levelled, its upright
/// lines made upright, both, or as much of either as looks balanced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Upright {
    /// Level and upright, each held to half its range: a balanced look.
    Auto,
    /// Turned so that its level lines are level.
    Level,
    /// Turned and corrected so that its upright lines are upright.
    Vertical,
    /// Its upright and its level lines both corrected.
    Full,
}

impl Default for Transform {
    /// The picture as it is.
    fn default() -> Self {
        Self {
            vertical: 0.0,
            horizontal: 0.0,
            rotate: 0.0,
            scale: 1.0,
            aspect: 0.0,
            upright: None,
        }
    }
}

impl Transform {
    /// Whether it leaves the picture as it is: its five numbers, whichever mode of Upright set
    /// them.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        Transform {
            upright: None,
            ..*self
        } == Transform::default()
    }
}

/// The lens corrections of a version of a photo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lens {
    /// The profile that corrects it.
    pub profile: LensProfile,
    /// How much of the profile's distortion is taken out: from 0 to [`MOST_AMOUNT`], 1 as
    /// measured.
    pub distortion: f64,
    /// How much of the profile's lateral chromatic aberration is taken out: from 0 to
    /// [`MOST_AMOUNT`].
    pub tca: f64,
    /// How much of the profile's vignetting is taken out: from 0 to [`MOST_AMOUNT`].
    pub vignetting: f64,
    /// A distortion of the photographer's own: more than 0 pulls the middle in (takes out
    /// barrel distortion), less pushes it out; from -1 to 1.
    pub manual_distortion: f64,
    /// A vignetting of the photographer's own: more than 0 lightens the corners, less darkens
    /// them; from -1 to 1.
    pub manual_vignetting: f64,
    /// The Transform of the perspective.
    pub transform: Transform,
    /// Constrain Crop: the corrected picture made as large as it must be that no edge of nothing
    /// shows. False unless set; a lens written before it was known is read so.
    #[serde(default, skip_serializing_if = "is_false")]
    pub constrain: bool,
}

impl Default for Lens {
    /// The profile that the file leads to, all of it, and nothing of one's own.
    fn default() -> Self {
        Self {
            profile: LensProfile::Auto,
            distortion: 1.0,
            tca: 1.0,
            vignetting: 1.0,
            manual_distortion: 0.0,
            manual_vignetting: 0.0,
            transform: Transform::default(),
            constrain: false,
        }
    }
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

impl Lens {
    /// Whether it changes no pixel whatever profile is found: no profile, or amounts of 0, and
    /// nothing of one's own (whether it constrains the crop or not).
    #[must_use]
    pub fn is_identity(&self) -> bool {
        let unprofiled = self.profile == LensProfile::None
            || (self.distortion == 0.0 && self.tca == 0.0 && self.vignetting == 0.0);
        unprofiled
            && self.manual_distortion == 0.0
            && self.manual_vignetting == 0.0
            && self.transform.is_identity()
    }

    /// Check that it is within its bounds.
    ///
    /// # Errors
    /// It is not (`out_of_range`, `lens`).
    pub fn check(&self) -> Result<(), OpError> {
        let within =
            |value: f64, low: f64, high: f64| value.is_finite() && (low..=high).contains(&value);
        let named = match &self.profile {
            LensProfile::Named { maker, model } => {
                !model.trim().is_empty()
                    && maker.chars().count() <= LONGEST_NAME
                    && model.chars().count() <= LONGEST_NAME
            }
            LensProfile::Auto | LensProfile::None => true,
        };
        let transform = &self.transform;
        let ok = named
            && within(self.distortion, 0.0, MOST_AMOUNT)
            && within(self.tca, 0.0, MOST_AMOUNT)
            && within(self.vignetting, 0.0, MOST_AMOUNT)
            && within(self.manual_distortion, -MOST_MANUAL, MOST_MANUAL)
            && within(self.manual_vignetting, -MOST_MANUAL, MOST_MANUAL)
            && within(transform.vertical, -MOST_MANUAL, MOST_MANUAL)
            && within(transform.horizontal, -MOST_MANUAL, MOST_MANUAL)
            && within(transform.aspect, -MOST_MANUAL, MOST_MANUAL)
            && within(transform.rotate, -MOST_ROTATE, MOST_ROTATE)
            && within(transform.scale, SCALE_RANGE.0, SCALE_RANGE.1);
        if ok {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what: "lens" })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_of_a_new_lens_are_the_profile_found_whole_and_nothing_of_ones_own() {
        let lens = Lens::default();
        assert_eq!(lens.profile, LensProfile::Auto);
        assert!(!lens.is_identity());
        assert_eq!(lens.check(), Ok(()));
    }

    #[test]
    fn no_profile_and_nothing_of_ones_own_changes_no_pixel() {
        let none = Lens {
            profile: LensProfile::None,
            ..Lens::default()
        };
        assert!(none.is_identity());
        let zero = Lens {
            distortion: 0.0,
            tca: 0.0,
            vignetting: 0.0,
            ..Lens::default()
        };
        assert!(zero.is_identity());
        let turned = Lens {
            transform: Transform {
                rotate: 2.0,
                ..Transform::default()
            },
            ..none
        };
        assert!(!turned.is_identity());
    }

    #[test]
    fn amounts_out_of_their_ranges_are_refused() {
        let refused = OpError::OutOfRange { what: "lens" };
        for lens in [
            Lens {
                distortion: 2.5,
                ..Lens::default()
            },
            Lens {
                manual_vignetting: -1.5,
                ..Lens::default()
            },
            Lens {
                tca: f64::NAN,
                ..Lens::default()
            },
            Lens {
                transform: Transform {
                    scale: 0.2,
                    ..Transform::default()
                },
                ..Lens::default()
            },
            Lens {
                transform: Transform {
                    rotate: 11.0,
                    ..Transform::default()
                },
                ..Lens::default()
            },
            Lens {
                profile: LensProfile::Named {
                    maker: "Canon".into(),
                    model: " ".into(),
                },
                ..Lens::default()
            },
        ] {
            assert_eq!(lens.check(), Err(refused.clone()), "{lens:?}");
        }
    }

    #[test]
    fn a_lens_is_written_with_its_profile_by_its_kind() {
        let lens = Lens {
            profile: LensProfile::Named {
                maker: "Canon".into(),
                model: "Canon EF 50mm f/1.8 STM".into(),
            },
            ..Lens::default()
        };
        let written = serde_json::to_value(&lens).expect("written");
        assert_eq!(
            written["profile"],
            serde_json::json!({"kind": "named", "maker": "Canon", "model": "Canon EF 50mm f/1.8 STM"})
        );
        assert_eq!(written["transform"]["scale"], 1.0);
        let read: Lens = serde_json::from_value(written).expect("read");
        assert_eq!(read, lens);
        assert_eq!(
            serde_json::to_value(LensProfile::Auto).expect("written"),
            serde_json::json!({"kind": "auto"})
        );
    }
}
