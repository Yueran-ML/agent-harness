//! The effects and the detail of a version of a photo (photo plan L1), as Lightroom's Detail panel
//! (sharpening, noise reduction) and Effects panel (post-crop vignetting, grain) have them: the
//! detail done to the picture before its grade, the vignette and the grain after it, on the photo
//! as it is cropped.
//!
//! Each group is written only where it is set, and is set whole; effects of no group are no
//! effects, which an operation keeps as none. Every setting is a share: Lightroom's 0 to 100 is 0
//! to 1 (its Amount of sharpening, 0 to 150, is 0 to 1.5), and its -100 to 100 is -1 to 1.

use serde::{Deserialize, Serialize};

use crate::ops::OpError;

/// The effects of a version, each group where it is set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    /// Sharpening.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharpen: Option<Sharpen>,
    /// Noise reduction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<Noise>,
    /// The vignette of the photo as it is cropped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vignette: Option<Vignette>,
    /// Grain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain: Option<Grain>,
}

/// Sharpening: an unsharp mask of the luma. `amount` from 0 to 1.5 (Lightroom's 0 to 150);
/// `radius` from 0.5 to 3 pixels of the output; `detail` and `masking` from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sharpen {
    /// How much the edges are made stronger.
    pub amount: f64,
    /// The reach of the edges, in pixels of the output.
    pub radius: f64,
    /// How much of the halos is let through.
    pub detail: f64,
    /// How much of the flat parts is left unsharpened.
    pub masking: f64,
}

/// Noise reduction of the luminance and of the colour, each setting from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Noise {
    /// How much of the noise of the luminance is taken away.
    pub luminance: f64,
    /// How much of the detail of the luminance is kept.
    pub luminance_detail: f64,
    /// How much of the contrast of the luminance is kept.
    pub luminance_contrast: f64,
    /// How much of the noise of the colour is taken away.
    pub color: f64,
    /// How much of the detail of the colour is kept near edges.
    pub color_detail: f64,
    /// How much of the mottling of the colour is smoothed.
    pub color_smoothness: f64,
}

/// How a vignette darkens or lightens the photo as it is cropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VignetteStyle {
    /// Darkening with the highlights kept.
    HighlightPriority,
    /// Darkening with the hue and the saturation kept.
    ColorPriority,
    /// Mixing towards black or white.
    PaintOverlay,
}

/// A vignette of the photo as it is cropped: `amount` from -1 to 1 (darker below 0); `midpoint`,
/// `feather` and `highlights` from 0 to 1; `roundness` from -1 (the crop's rectangle) to 1 (a
/// circle).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vignette {
    /// How it changes the picture.
    pub style: VignetteStyle,
    /// How much it darkens (below 0) or lightens.
    pub amount: f64,
    /// How far from the middle it begins.
    pub midpoint: f64,
    /// Its shape, between the crop's rectangle and a circle.
    pub roundness: f64,
    /// How softly it begins.
    pub feather: f64,
    /// How much of the highlights it keeps.
    pub highlights: f64,
}

/// Grain: `amount`, `size` and `roughness`, each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grain {
    /// How strong it is.
    pub amount: f64,
    /// How large its grains are.
    pub size: f64,
    /// How uneven it is.
    pub roughness: f64,
}

/// The sharpening that the Effects tab sets first (Lightroom's).
pub const SHARPEN_DEFAULT: Sharpen = Sharpen {
    amount: 0.4,
    radius: 1.0,
    detail: 0.25,
    masking: 0.0,
};

/// The noise reduction that the Effects tab sets first (Lightroom's).
pub const NOISE_DEFAULT: Noise = Noise {
    luminance: 0.0,
    luminance_detail: 0.5,
    luminance_contrast: 0.0,
    color: 0.25,
    color_detail: 0.5,
    color_smoothness: 0.5,
};

/// The vignette that the Effects tab sets first (Lightroom's).
pub const VIGNETTE_DEFAULT: Vignette = Vignette {
    style: VignetteStyle::HighlightPriority,
    amount: 0.0,
    midpoint: 0.5,
    roundness: 0.0,
    feather: 0.5,
    highlights: 0.0,
};

/// The grain that the Effects tab sets first (Lightroom's).
pub const GRAIN_DEFAULT: Grain = Grain {
    amount: 0.0,
    size: 0.25,
    roughness: 0.5,
};

/// The most of the amount of sharpening: Lightroom's 150.
pub const MOST_SHARPEN: f64 = 1.5;

/// The least and the most of the radius of sharpening, in pixels of the output.
pub const SHARPEN_RADIUS: (f64, f64) = (0.5, 3.0);

impl Effects {
    /// Whether it sets no group.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sharpen.is_none()
            && self.noise.is_none()
            && self.vignette.is_none()
            && self.grain.is_none()
    }

    /// Check that each setting of each group is a finite number within its bounds.
    ///
    /// # Errors
    /// One is not (`out_of_range`, `effects`).
    pub fn check(&self) -> Result<(), OpError> {
        let sharpen = self.sharpen.is_none_or(|s| {
            within(s.amount, 0.0, MOST_SHARPEN)
                && within(s.radius, SHARPEN_RADIUS.0, SHARPEN_RADIUS.1)
                && within(s.detail, 0.0, 1.0)
                && within(s.masking, 0.0, 1.0)
        });
        let noise = self.noise.is_none_or(|n| {
            [
                n.luminance,
                n.luminance_detail,
                n.luminance_contrast,
                n.color,
                n.color_detail,
                n.color_smoothness,
            ]
            .iter()
            .all(|&value| within(value, 0.0, 1.0))
        });
        let vignette = self.vignette.is_none_or(|v| {
            within(v.amount, -1.0, 1.0)
                && within(v.midpoint, 0.0, 1.0)
                && within(v.roundness, -1.0, 1.0)
                && within(v.feather, 0.0, 1.0)
                && within(v.highlights, 0.0, 1.0)
        });
        let grain = self.grain.is_none_or(|g| {
            [g.amount, g.size, g.roughness]
                .iter()
                .all(|&value| within(value, 0.0, 1.0))
        });
        if sharpen && noise && vignette && grain {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what: "effects" })
        }
    }
}

/// Whether `value` is a finite number from `low` to `high`.
fn within(value: f64, low: f64, high: f64) -> bool {
    value.is_finite() && (low..=high).contains(&value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_of_no_group_are_written_as_an_empty_object_and_are_empty() {
        let none = Effects::default();
        assert_eq!(serde_json::to_value(&none).unwrap(), serde_json::json!({}));
        let grain = Effects {
            grain: Some(GRAIN_DEFAULT),
            ..Effects::default()
        };
        assert_eq!([none.is_empty(), grain.is_empty()], [true, false]);
        assert_eq!(
            serde_json::to_value(&grain).unwrap(),
            serde_json::json!({"grain": {"amount": 0.0, "size": 0.25, "roughness": 0.5}})
        );
    }

    #[test]
    fn the_defaults_of_every_group_are_within_their_bounds() {
        let all = Effects {
            sharpen: Some(SHARPEN_DEFAULT),
            noise: Some(NOISE_DEFAULT),
            vignette: Some(VIGNETTE_DEFAULT),
            grain: Some(GRAIN_DEFAULT),
        };
        assert_eq!(all.check(), Ok(()));
        let written = serde_json::to_value(&all).unwrap();
        assert_eq!(written["vignette"]["style"], "highlight_priority");
        assert_eq!(serde_json::from_value::<Effects>(written).unwrap(), all);
    }
}
