//! The nodes of a composition that models serve (the Fusion page of `DaVinci Resolve`, Reference
//! Manual 20): Magic Mask (pp. 2459–2463), Depth Map (pp. 2449–2451), Relight (pp. 2484–2488)
//! and Object Removal (pp. 2229–2232).
//!
//! A Depth Map, a Relight and an Object Removal are set as the effects of a node of the Color
//! page are ([`crate::grade::ai::DepthMap`], [`crate::grade::ai::Relight`],
//! [`crate::grade::ai::ObjectRemoval`]), and Fusion's Magic Mask holds the Magic Mask of the
//! Color page with the controls of its own Matte tab ([`FusionMagicMask`]): so one job and one
//! maker of planes serve both pages (D18). None of their settings takes keys: what changes from
//! frame to frame is what the models make of each picture, which the engine gives the compositor
//! as planes of the clip's source, by the id of the node.

use serde::{Deserialize, Serialize};

use crate::grade::ai::{is_source_frame, within, MagicMask};
use crate::ops::OpError;

/// The settings of Fusion's Magic Mask (pp. 2459–2463): the first version's Object mode, by
/// strokes on the viewer, which are kept as the clicks of the mask's objects, one every 2 % of the
/// height of the picture along each stroke; and the controls of its Matte tab, done to the matte
/// it makes. A new node has no object until its first stroke, and its matte is then nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FusionMagicMask {
    /// The mask: its objects and their clicks, Faster or Better (the Mode), and the rest of a
    /// Magic Mask of the Color page. It may have no object.
    pub mask: MagicMask,
    /// Post-Multiply Image: the colour of the picture multiplied by the alpha that the node makes.
    /// On at first, as the manual has it (p. 2462).
    pub post_multiply: bool,
    /// Reference Time: the source frame that the strokes were drawn on and the tracking begins
    /// at; none for the frame of the first click.
    pub reference: Option<i64>,
    /// The Filter that the matte is blurred by: a Gaussian at first.
    pub filter: MatteFilter,
    /// Blur of the matte, from 0 to 100: none at first.
    pub matte_blur: f64,
    /// Erode/Dilate, from -100 (erode) to 100 (dilate): none at first.
    pub erode: f64,
    /// Gamma of the matte, from 0.1 to 10: 1 at first.
    pub gamma: f64,
    /// Threshold: below the low the matte is made transparent, above the high solid; each from 0
    /// to 1, the low at most the high. From 0 to 1 at first, which changes nothing.
    pub threshold: [f64; 2],
    /// Restore Fringe: the edge of the matte brought back where the keying clipped it.
    pub restore_fringe: bool,
    /// Invert Matte.
    pub invert_matte: bool,
}

impl Default for FusionMagicMask {
    /// No object yet, the image post-multiplied, and a matte as the mask makes it.
    fn default() -> Self {
        Self {
            mask: MagicMask::default(),
            post_multiply: true,
            reference: None,
            filter: MatteFilter::Gaussian,
            matte_blur: 0.0,
            erode: 0.0,
            gamma: 1.0,
            threshold: [0.0, 1.0],
            restore_fringe: false,
            invert_matte: false,
        }
    }
}

impl FusionMagicMask {
    /// Check its settings: the mask as a mask of the Color page is checked but that it may have no
    /// object ([`MagicMask::check`]); the Reference Time a source frame; and the controls of the
    /// Matte tab within their bounds.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, `magic_mask`).
    pub fn check(&self) -> Result<(), OpError> {
        self.mask.check_settings()?;
        let [low, high] = self.threshold;
        let fine = self.reference.is_none_or(is_source_frame)
            && within(self.matte_blur, 0.0, 100.0)
            && within(self.erode, -100.0, 100.0)
            && within(self.gamma, 0.1, 10.0)
            && within(low, 0.0, 1.0)
            && within(high, 0.0, 1.0)
            && low <= high;
        if fine {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what: "magic_mask" })
        }
    }
}

/// The Filter of the Matte tab of Fusion's Magic Mask (p. 2463): how the matte is blurred.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatteFilter {
    /// A box.
    Box,
    /// A tent, which blurs more softly than a box.
    Linear,
    /// A Gaussian, at first.
    #[default]
    Gaussian,
    /// Mitchell's.
    Mitchell,
    /// Lanczos's.
    Lanczos,
}
