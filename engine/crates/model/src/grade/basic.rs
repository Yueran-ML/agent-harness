//! The node of the Photo tab: the basic adjustments of a photo, as Lightroom's Basic panel names
//! them, which the Photo page of `DaVinci Resolve` 21 puts on the first node of a photo's grade
//! (its curves, wheels, windows and qualifiers stay on the Color page).
//!
//! A node of this kind ([`super::NodeKind::Photo`]) is in the grade of a photo only, at most
//! once, and first: it is the first of the grade's nodes, and where it takes the picture it takes
//! it from the source, and no other node does (see [`super::check_photo_node`]). It has an RGB
//! input and an RGB output, no key and no palette but its own. A photo has no frames, so its
//! settings are numbers, never keys.
//!
//! Its settings are those of the Basic panel, in its order: White Balance (Temperature and
//! Tint), Exposure, Contrast, Highlights, Shadows, Whites, Blacks, Texture, Clarity, Dehaze,
//! Vibrance and Saturation. Each is 0 at first and changes nothing there; Exposure is in stops
//! from −5 to +5, and the rest from −100 to +100, as Lightroom shows them for a photo that is not
//! raw (its White Balance of such a photo is relative, not in kelvin). What each does to the
//! picture is the compositor's (`columbina_compose::grade::basic`).

use serde::{Deserialize, Serialize};

use super::Bounds;
use crate::ops::OpError;

/// Temperature (White Balance, Temp): warmer above 0, cooler below.
pub const TEMPERATURE: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Tint: towards magenta above 0, towards green below.
pub const TINT: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Exposure, in stops.
pub const EXPOSURE: Bounds = Bounds::new(0.0, -5.0, 5.0);
/// Contrast.
pub const CONTRAST: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Highlights: below 0 brings the light regions down (recovers them), above 0 brightens them.
pub const HIGHLIGHTS: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Shadows: above 0 lifts the dark regions, below 0 deepens them.
pub const SHADOWS: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Whites: moves the white end of the tones.
pub const WHITES: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Blacks: moves the black end of the tones.
pub const BLACKS: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Texture: the contrast of fine and middling detail, raised or smoothed.
pub const TEXTURE: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Clarity: the contrast of larger detail in the midtones, raised or softened.
pub const CLARITY: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Dehaze: above 0 takes haze away, below 0 adds it.
pub const DEHAZE: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Vibrance: the saturation of the less saturated colours most.
pub const VIBRANCE: Bounds = Bounds::new(0.0, -100.0, 100.0);
/// Saturation: of every colour alike; −100 is grey.
pub const SATURATION: Bounds = Bounds::new(0.0, -100.0, 100.0);

/// The names of the settings, as they are written, in the order of the Basic panel, with their
/// bounds.
pub const SETTINGS: [(&str, Bounds); 13] = [
    ("temperature", TEMPERATURE),
    ("tint", TINT),
    ("exposure", EXPOSURE),
    ("contrast", CONTRAST),
    ("highlights", HIGHLIGHTS),
    ("shadows", SHADOWS),
    ("whites", WHITES),
    ("blacks", BLACKS),
    ("texture", TEXTURE),
    ("clarity", CLARITY),
    ("dehaze", DEHAZE),
    ("vibrance", VIBRANCE),
    ("saturation", SATURATION),
];

/// The settings of the node of the Photo tab (see the module). Each is a number within its
/// bounds, 0 at first. It is written with every setting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Basic {
    /// Temperature.
    pub temperature: f64,
    /// Tint.
    pub tint: f64,
    /// Exposure, in stops.
    pub exposure: f64,
    /// Contrast.
    pub contrast: f64,
    /// Highlights.
    pub highlights: f64,
    /// Shadows.
    pub shadows: f64,
    /// Whites.
    pub whites: f64,
    /// Blacks.
    pub blacks: f64,
    /// Texture.
    pub texture: f64,
    /// Clarity.
    pub clarity: f64,
    /// Dehaze.
    pub dehaze: f64,
    /// Vibrance.
    pub vibrance: f64,
    /// Saturation.
    pub saturation: f64,
}

impl Basic {
    /// Its settings, in the order of [`SETTINGS`].
    #[must_use]
    pub fn values(&self) -> [f64; 13] {
        [
            self.temperature,
            self.tint,
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.whites,
            self.blacks,
            self.texture,
            self.clarity,
            self.dehaze,
            self.vibrance,
            self.saturation,
        ]
    }

    /// The setting named `name`; none where there is no such setting.
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<f64> {
        SETTINGS
            .iter()
            .position(|(each, _)| *each == name)
            .map(|at| self.values()[at])
    }

    /// The setting named `name`, to be changed; none where there is no such setting.
    pub fn setting_mut(&mut self, name: &str) -> Option<&mut f64> {
        Some(match name {
            "temperature" => &mut self.temperature,
            "tint" => &mut self.tint,
            "exposure" => &mut self.exposure,
            "contrast" => &mut self.contrast,
            "highlights" => &mut self.highlights,
            "shadows" => &mut self.shadows,
            "whites" => &mut self.whites,
            "blacks" => &mut self.blacks,
            "texture" => &mut self.texture,
            "clarity" => &mut self.clarity,
            "dehaze" => &mut self.dehaze,
            "vibrance" => &mut self.vibrance,
            "saturation" => &mut self.saturation,
            _ => return None,
        })
    }

    /// Whether it changes nothing: every setting is at its default, 0.
    #[must_use]
    pub fn is_neutral(&self) -> bool {
        #[allow(
            clippy::float_cmp,
            reason = "a setting compared with its neutral value"
        )]
        let neutral = self
            .values()
            .iter()
            .zip(SETTINGS)
            .all(|(value, (_, bounds))| *value == bounds.default);
        neutral
    }

    /// Check that each setting is a finite number within its bounds.
    ///
    /// # Errors
    /// One is not (`out_of_range`, named as it is written: `exposure`, `dehaze`).
    pub fn check(&self) -> Result<(), OpError> {
        for (value, (name, bounds)) in self.values().iter().zip(SETTINGS) {
            if !(value.is_finite() && (bounds.low..=bounds.high).contains(value)) {
                return Err(OpError::OutOfRange { what: name });
            }
        }
        Ok(())
    }
}

/// What the edit `set_photo_basic` changes of the settings of the node of the Photo tab: each
/// that is given; those that are left out stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BasicChange {
    /// Temperature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    /// Tint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<f64>,
    /// Exposure, in stops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f64>,
    /// Contrast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f64>,
    /// Highlights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlights: Option<f64>,
    /// Shadows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows: Option<f64>,
    /// Whites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whites: Option<f64>,
    /// Blacks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blacks: Option<f64>,
    /// Texture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<f64>,
    /// Clarity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clarity: Option<f64>,
    /// Dehaze.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dehaze: Option<f64>,
    /// Vibrance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrance: Option<f64>,
    /// Saturation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f64>,
}

impl BasicChange {
    /// What it gives, in the order of [`SETTINGS`].
    #[must_use]
    pub fn given(&self) -> [Option<f64>; 13] {
        [
            self.temperature,
            self.tint,
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.whites,
            self.blacks,
            self.texture,
            self.clarity,
            self.dehaze,
            self.vibrance,
            self.saturation,
        ]
    }

    /// Whether it gives no setting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.given().iter().all(Option::is_none)
    }

    /// The setting named `name`, given or not, to be changed; none where there is no such
    /// setting.
    pub fn setting_mut(&mut self, name: &str) -> Option<&mut Option<f64>> {
        Some(match name {
            "temperature" => &mut self.temperature,
            "tint" => &mut self.tint,
            "exposure" => &mut self.exposure,
            "contrast" => &mut self.contrast,
            "highlights" => &mut self.highlights,
            "shadows" => &mut self.shadows,
            "whites" => &mut self.whites,
            "blacks" => &mut self.blacks,
            "texture" => &mut self.texture,
            "clarity" => &mut self.clarity,
            "dehaze" => &mut self.dehaze,
            "vibrance" => &mut self.vibrance,
            "saturation" => &mut self.saturation,
            _ => return None,
        })
    }

    /// `basic` with the settings that it gives put in.
    #[must_use]
    pub fn applied_to(&self, basic: &Basic) -> Basic {
        let mut out = basic.clone();
        for (value, (name, _)) in self.given().iter().zip(SETTINGS) {
            if let (Some(value), Some(setting)) = (value, out.setting_mut(name)) {
                *setting = *value;
            }
        }
        out
    }

    /// The patch of the `params` of a node of the Photo tab that sets what it gives, as
    /// `set_node` takes it.
    #[must_use]
    pub fn patch(&self) -> serde_json::Value {
        let mut patch = serde_json::Map::new();
        for (value, (name, _)) in self.given().iter().zip(SETTINGS) {
            if let Some(value) = value {
                patch.insert(name.to_owned(), serde_json::Value::from(*value));
            }
        }
        patch.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_node_of_the_photo_tab_changes_nothing_and_is_written_with_every_setting() {
        let basic = Basic::default();
        assert!(basic.is_neutral());
        assert_eq!(basic.check(), Ok(()));
        let written = serde_json::to_value(&basic).unwrap();
        let names: Vec<&str> = written
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut listed: Vec<&str> = SETTINGS.iter().map(|(name, _)| *name).collect();
        listed.sort_unstable();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, listed);
        assert!(written
            .as_object()
            .unwrap()
            .values()
            .all(|v| *v == serde_json::json!(0.0)));
        assert_eq!(serde_json::from_value::<Basic>(written).unwrap(), basic);
        // Each setting must be written, and nothing else.
        let mut short = serde_json::to_value(&basic).unwrap();
        short.as_object_mut().unwrap().remove("dehaze");
        assert!(serde_json::from_value::<Basic>(short).is_err());
        let mut more = serde_json::to_value(&basic).unwrap();
        more["sharpness"] = 1.into();
        assert!(serde_json::from_value::<Basic>(more).is_err());
        // A photo has no frames: a setting is a number, never keys.
        let mut keyed = serde_json::to_value(&basic).unwrap();
        keyed["exposure"] =
            serde_json::json!({"keys": [{"frame": 0, "value": 1.0, "interp": "linear"}]});
        assert!(serde_json::from_value::<Basic>(keyed).is_err());
    }

    #[test]
    fn each_setting_is_held_to_its_bounds_and_named_as_it_is_written() {
        for (name, bounds) in SETTINGS {
            let mut basic = Basic::default();
            for value in [bounds.low, bounds.high, bounds.default] {
                *basic.setting_mut(name).unwrap() = value;
                assert_eq!(basic.check(), Ok(()), "{name} {value}");
            }
            for value in [
                bounds.low - 0.001,
                bounds.high + 0.001,
                f64::NAN,
                f64::INFINITY,
            ] {
                *basic.setting_mut(name).unwrap() = value;
                assert_eq!(
                    basic.check(),
                    Err(OpError::OutOfRange { what: name }),
                    "{name} {value}"
                );
            }
            *basic.setting_mut(name).unwrap() = bounds.high;
            assert!(!basic.is_neutral(), "{name}");
        }
        assert_eq!((EXPOSURE.low, EXPOSURE.high), (-5.0, 5.0));
        assert!(Basic::default().setting_mut("sharpness").is_none());
    }

    #[test]
    fn a_change_sets_what_it_gives_and_patches_that_alone() {
        let change = BasicChange {
            exposure: Some(1.5),
            shadows: Some(40.0),
            ..BasicChange::default()
        };
        assert!(!change.is_empty());
        assert!(BasicChange::default().is_empty());
        let set = change.applied_to(&Basic {
            contrast: 10.0,
            ..Basic::default()
        });
        assert_eq!(
            set,
            Basic {
                exposure: 1.5,
                shadows: 40.0,
                contrast: 10.0,
                ..Basic::default()
            }
        );
        assert_eq!(
            change.patch(),
            serde_json::json!({"exposure": 1.5, "shadows": 40.0})
        );
        assert_eq!(
            serde_json::to_value(&change).unwrap(),
            serde_json::json!({"exposure": 1.5, "shadows": 40.0})
        );
        assert!(serde_json::from_value::<BasicChange>(serde_json::json!({"gamma": 1})).is_err());
    }
}
