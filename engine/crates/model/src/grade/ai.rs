//! What a corrector of a grade has of the Neural Engine of `DaVinci Resolve` (Reference Manual
//! 20): Motion Effects, whose Spatial NR is `UltraNR` (pp. 3446–3451); Magic Mask (pp. 3201–3228);
//! and the one effect of a node (p. 3421), a Depth Map, a Relight, an Object Removal or a Face
//! Refinement. A [`Corrector`] holds each in a field of its own, none at first, written only where
//! the node has it, so that a node without them is written as it always was.
//!
//! # Where each works
//!
//! - Motion Effects is done to the source of the clip, before everything else, its retime, its
//!   composition and its grade: it is honoured only on the node that the grade's source goes into
//!   first ([`source_node`], [`source_nr`]); on any other node it is kept, and does nothing.
//! - The matte of a Magic Mask multiplies the key of its node: the key of the node's qualifier
//!   and windows where it has them, or the whole picture where it has neither.
//! - The effect is done first in its node, before Shadows and Highlights, and what it makes of
//!   its alpha multiplies the key of the node too, as an effect's alpha does in `DaVinci`
//!   (p. 3421, p. 3532).
//!
//! What the models make of the pictures for them, the mattes, the depths, the surfaces, the
//! fills and the regions of a face, is not in the project: jobs make it from these settings, and
//! the engine keeps it apart, by the media and its frames.
//!
//! They are all of the picture of a clip. The grade of a timeline and the grades of a group, which
//! work on more than one clip, and the grades of a photo and of its adjustment layers, hold none
//! ([`check_none`]); `Grade::check` cannot tell which grade it checks, so the operations that do
//! call it.
//!
//! # Fields written where they are set
//!
//! A field of these settings that is written only where it is not at its default is read as that
//! default where it is left out, and where it is `null` too: a patch of the settings of a node
//! that sets such a field gives back `null` for it as its inverse (what the field was, as the
//! patch of the settings finds it), and that puts the default back.

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Deserializer, Serialize};

use super::{Corrector, Grade, Node, Port, SOURCE};
use crate::ops::{OpError, LARGEST};
use crate::project::Clip;

/// The most objects of a Magic Mask: its matte is their union.
pub const MOST_OBJECTS: usize = 8;

/// The most characters of the id of an object of a Magic Mask.
pub const LONGEST_OBJECT_ID: usize = 32;

/// The most clicks of an object of a Magic Mask.
pub const MOST_CLICKS: usize = 64;

/// The most source frames that the clicks of a Magic Mask are on, of all its objects together:
/// the frames that its tracking is primed with.
pub const MOST_CLICK_FRAMES: usize = 64;

/// The most points of a stroke of the paint of a Magic Mask.
pub const MOST_STROKE_POINTS: usize = 4096;

/// The most landmarks of a face that Face Refinement has moved by hand.
pub const MOST_CORRECTIONS: usize = 4096;

/// How many landmarks the mesh of a face has: a correction moves one of them, numbered from 0.
pub const LANDMARKS: u16 = 478;

/// The least and the most of a place of a click, a stroke or a face, in shares of the upright
/// picture: a little beyond its edges, where a pointer may land.
pub const SHARES: (f64, f64) = (-0.1, 1.1);

const fn yes() -> bool {
    true
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// Read a field that is written only where it is not at its default: as that default where it
/// is `null`, as the inverse of a patch that set it puts it (see the [module](self)).
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// Whether `value` is a number from `low` to `high`: not a NaN, and not beyond either.
pub(crate) fn within(value: f64, low: f64, high: f64) -> bool {
    (low..=high).contains(&value)
}

/// Whether `frame` is a source frame: from 0, within [`LARGEST`].
pub(crate) fn is_source_frame(frame: i64) -> bool {
    (0..=LARGEST).contains(&frame)
}

/// Whether a place is within [`SHARES`] of the upright picture, across and down.
fn in_shares([x, y]: [f64; 2]) -> bool {
    within(x, SHARES.0, SHARES.1) && within(y, SHARES.0, SHARES.1)
}

/// `Ok` where `holds`, else refused as `what`.
fn checked(holds: bool, what: &'static str) -> Result<(), OpError> {
    if holds {
        Ok(())
    } else {
        Err(OpError::OutOfRange { what })
    }
}

// ---------------------------------------------------------------------------------------------
// Motion Effects
// ---------------------------------------------------------------------------------------------

/// The Motion Effects palette of a corrector (pp. 3446–3451): its Spatial NR, of which this round
/// makes the `UltraNR` mode alone. Temporal NR and Motion Blur are not made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionEffects {
    /// Spatial NR, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial: Option<SpatialNr>,
}

impl MotionEffects {
    /// Check its settings.
    ///
    /// # Errors
    /// A setting of its Spatial NR is out of its range (`out_of_range`, `motion`).
    pub fn check(&self) -> Result<(), OpError> {
        self.spatial.as_ref().map_or(Ok(()), SpatialNr::check)
    }
}

/// Spatial NR (pp. 3446–3449): the picture of the source denoised by a model, `UltraNR`, and mixed
/// back with the picture as it came by the thresholds and the blend. Analyze sets the thresholds
/// from the patch of the picture that it samples, which Show Patch shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpatialNr {
    /// The mode: `ultra` alone this round, as the classic modes are not made.
    pub mode: SpatialMode,
    /// Radius: kept and shown, and it does not change `UltraNR` this round (D21).
    #[serde(default)]
    pub radius: NrRadius,
    /// Luma Threshold, from 0 to 100: how much of the denoised luma is taken.
    pub luma: f64,
    /// Chroma Threshold, from 0 to 100: how much of the denoised colour is taken.
    pub chroma: f64,
    /// Whether the two thresholds are moved together. On at first.
    #[serde(default = "yes")]
    pub linked: bool,
    /// NR Blend, from 0 to 100: how much of the picture as it came is mixed back.
    #[serde(default)]
    pub blend: f64,
    /// The patch that Analyze sampled, `[x, y, width, height]` in shares of the upright picture,
    /// or none where it has sampled none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<[f64; 4]>,
}

impl SpatialNr {
    /// Check its settings: the thresholds and the blend from 0 to 100, and its patch within the
    /// picture and not empty.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, `motion`).
    pub fn check(&self) -> Result<(), OpError> {
        let patch = self.patch.is_none_or(|[x, y, width, height]| {
            within(x, 0.0, 1.0)
                && within(y, 0.0, 1.0)
                && within(width, 0.0, 1.0)
                && within(height, 0.0, 1.0)
                && width > 0.0
                && height > 0.0
        });
        let levels = [self.luma, self.chroma, self.blend]
            .into_iter()
            .all(|level| within(level, 0.0, 100.0));
        checked(levels && patch, "motion")
    }
}

/// The mode of Spatial NR: `UltraNR` (p. 3446), the only one that this round makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpatialMode {
    /// `UltraNR`: the picture denoised by a model.
    Ultra,
}

/// The Radius of Spatial NR (p. 3447).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NrRadius {
    /// Small.
    Small,
    /// Medium, at first.
    #[default]
    Medium,
    /// Large.
    Large,
}

// ---------------------------------------------------------------------------------------------
// Magic Mask
// ---------------------------------------------------------------------------------------------

/// The Magic Mask of a corrector (pp. 3201–3208, with the Person parts of its first version,
/// pp. 3215–3217): objects picked by clicks on the viewer and tracked by a model through the
/// frames, whose matte multiplies the key of the node.
///
/// The mask of a corrector has 1 to [`MOST_OBJECTS`] objects ([`MagicMask::check`]). One with
/// none is what a new node of Fusion's Magic Mask has, until its first stroke (see
/// [`crate::fusion::FusionMagicMask`]): it is the mask that [`Default`] gives.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MagicMask {
    /// Its objects: the matte of the node is their union.
    pub objects: Vec<MaskObject>,
    /// Faster or Better (p. 3203).
    #[serde(default)]
    pub quality: MaskQuality,
    /// Smart Refine (p. 3204), from -1, which contracts the matte, to 1, which expands it; 0
    /// refines nothing. It is of Better alone.
    #[serde(
        default,
        skip_serializing_if = "is_zero",
        deserialize_with = "or_default"
    )]
    pub refine: f64,
    /// Whether the matte is inverted (p. 3205).
    #[serde(
        default,
        skip_serializing_if = "is_false",
        deserialize_with = "or_default"
    )]
    pub invert: bool,
    /// Matte Finesse (pp. 3206–3208).
    #[serde(
        default,
        skip_serializing_if = "MaskFinesse::is_default",
        deserialize_with = "or_default"
    )]
    pub finesse: MaskFinesse,
    /// The parts of the people that the objects are, which the matte keeps, as the Person mode
    /// of the first version keeps its Features (pp. 3215–3217): each once. None keeps the whole
    /// objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<PersonPart>>,
    /// A number raised by Regenerate (Fusion's Disk Cache) and by Clear All, so that what the
    /// tracking made before is made again: it is in the key of its tracks.
    #[serde(
        default,
        skip_serializing_if = "is_zero_u32",
        deserialize_with = "or_default"
    )]
    pub generation: u32,
}

impl MagicMask {
    pub(crate) fn has_frames(&self) -> bool {
        self.objects
            .iter()
            .any(|o| !o.clicks.is_empty() || !o.strokes.is_empty())
    }

    pub(crate) fn map_frames(&mut self, to: &impl Fn(i64) -> i64) {
        for object in &mut self.objects {
            for click in &mut object.clicks {
                click.frame = to(click.frame).max(0);
            }
            for stroke in &mut object.strokes {
                stroke.frame = to(stroke.frame).max(0);
            }
        }
    }

    /// Check it as the mask of a corrector: 1 to [`MOST_OBJECTS`] objects, each with an id of 1 to
    /// [`LONGEST_OBJECT_ID`] characters that no other has, 1 to [`MOST_CLICKS`] clicks at source
    /// frames, and strokes of 1 to [`MOST_STROKE_POINTS`] points at source frames, each place
    /// within [`SHARES`] and each stroke as wide as at most the height of the picture; at most
    /// [`MOST_CLICK_FRAMES`] frames with clicks, of all its objects; Smart Refine from -1 to 1,
    /// and none of Faster; each part of a person once; and Matte Finesse within its bounds.
    ///
    /// # Errors
    /// It is not so (`out_of_range`, `magic_mask`).
    pub fn check(&self) -> Result<(), OpError> {
        checked(!self.objects.is_empty(), "magic_mask")?;
        self.check_settings()
    }

    /// Check all of it as [`MagicMask::check`] does but that it has an object: as the mask of a
    /// node of Fusion's Magic Mask, which has none until its first stroke.
    pub(crate) fn check_settings(&self) -> Result<(), OpError> {
        const WHAT: &str = "magic_mask";
        checked(self.objects.len() <= MOST_OBJECTS, WHAT)?;
        let mut ids = BTreeSet::new();
        let mut frames = BTreeSet::new();
        for object in &self.objects {
            let length = object.id.chars().count();
            checked(
                (1..=LONGEST_OBJECT_ID).contains(&length) && ids.insert(object.id.as_str()),
                WHAT,
            )?;
            checked((1..=MOST_CLICKS).contains(&object.clicks.len()), WHAT)?;
            for click in &object.clicks {
                checked(
                    is_source_frame(click.frame) && in_shares([click.x, click.y]),
                    WHAT,
                )?;
                frames.insert(click.frame);
            }
            for stroke in &object.strokes {
                let points = (1..=MOST_STROKE_POINTS).contains(&stroke.points.len())
                    && stroke.points.iter().all(|&point| in_shares(point));
                checked(
                    is_source_frame(stroke.frame) && within(stroke.size, 0.0, 1.0) && points,
                    WHAT,
                )?;
            }
        }
        checked(frames.len() <= MOST_CLICK_FRAMES, WHAT)?;
        // Smart Refine is of Better alone (p. 3204).
        let refine = within(self.refine, -1.0, 1.0)
            && (self.refine == 0.0 || self.quality == MaskQuality::Better);
        checked(refine, WHAT)?;
        if let Some(parts) = &self.parts {
            let once: HashSet<PersonPart> = parts.iter().copied().collect();
            checked(once.len() == parts.len(), WHAT)?;
        }
        self.finesse.check()
    }
}

/// An object of a Magic Mask: what its clicks pick, tracked through the frames, and the paint
/// that fixes its matte at a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskObject {
    /// What it is known by in its mask: 1 to [`LONGEST_OBJECT_ID`] characters, given by the page
    /// (`o1`, `o2`, …).
    pub id: String,
    /// Its clicks: 1 to [`MOST_CLICKS`], at 1 to [`MOST_CLICKS`] source frames.
    pub clicks: Vec<MaskClick>,
    /// Its strokes of paint: each fixes the matte of one frame only (p. 3205).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "or_default"
    )]
    pub strokes: Vec<MaskStroke>,
}

/// A click of an object of a Magic Mask, on the viewer (p. 3203).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskClick {
    /// The source frame that it was made on.
    pub frame: i64,
    /// Where, across, in shares of the upright picture.
    pub x: f64,
    /// Where, down, in shares of the upright picture.
    pub y: f64,
    /// Whether it adds to the object (blue), else takes from it (red).
    pub add: bool,
}

/// A stroke of the paint of an object of a Magic Mask (p. 3205): it adds to or takes from the
/// matte of its frame alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskStroke {
    /// The source frame whose matte it fixes.
    pub frame: i64,
    /// Whether it adds to the matte, else takes from it.
    pub add: bool,
    /// How wide the brush is, in shares of the height of the picture, from 0 to 1.
    pub size: f64,
    /// Its points, in shares of the upright picture: 1 to [`MOST_STROKE_POINTS`].
    pub points: Vec<[f64; 2]>,
}

/// The Quality of a Magic Mask (p. 3203): a faster model, or a better one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskQuality {
    /// Faster, at first.
    #[default]
    Faster,
    /// Better: the only one with Smart Refine.
    Better,
}

/// Matte Finesse of a Magic Mask (pp. 3206–3208), each control from 0 to 100 but Iterations,
/// from 0 to 10, and In/Out Ratio, from -100 to 100.
///
/// A new one changes nothing: White Clip at 100, which clips no white, and every other control
/// at 0, with no shape ([`Default`], written by hand); it is not written where it is so
/// ([`MaskFinesse::is_default`]), and a control that is left out is read as that one has it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaskFinesse {
    /// Shrink, Grow, Opening or Closing, or none.
    pub shape: FinesseShape,
    /// The radius of the shape, in pixels of a picture 1080 high.
    pub radius: f64,
    /// Smoothing, along the frames.
    pub smoothing: f64,
    /// Blur.
    pub blur: f64,
    /// Clean Black.
    pub clean_black: f64,
    /// Clean White.
    pub clean_white: f64,
    /// Iterations of the cleans, from 0 to 10.
    pub iterations: u32,
    /// Denoise.
    pub denoise: f64,
    /// In/Out Ratio, from -100 to 100.
    pub in_out_ratio: f64,
    /// Black Clip.
    pub black_clip: f64,
    /// White Clip: 100 clips no white.
    pub white_clip: f64,
    /// Post Filter.
    pub post_filter: f64,
    /// Consistency, along the frames by the motion between them.
    pub consistency: f64,
}

impl Default for MaskFinesse {
    /// Matte Finesse that changes nothing: White Clip at 100, every other control at 0, and no
    /// shape.
    fn default() -> Self {
        Self {
            shape: FinesseShape::None,
            radius: 0.0,
            smoothing: 0.0,
            blur: 0.0,
            clean_black: 0.0,
            clean_white: 0.0,
            iterations: 0,
            denoise: 0.0,
            in_out_ratio: 0.0,
            black_clip: 0.0,
            white_clip: 100.0,
            post_filter: 0.0,
            consistency: 0.0,
        }
    }
}

impl MaskFinesse {
    /// Whether it is as a new one is ([`Default`]): then it is not written.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn check(&self) -> Result<(), OpError> {
        let hundreds = [
            self.radius,
            self.smoothing,
            self.blur,
            self.clean_black,
            self.clean_white,
            self.denoise,
            self.black_clip,
            self.white_clip,
            self.post_filter,
            self.consistency,
        ]
        .into_iter()
        .all(|control| within(control, 0.0, 100.0));
        checked(
            hundreds && self.iterations <= 10 && within(self.in_out_ratio, -100.0, 100.0),
            "magic_mask",
        )
    }
}

/// The shape operation of Matte Finesse (p. 3206): none, or a shrink, a grow, an opening (a shrink
/// and then a grow) or a closing (a grow and then a shrink) by its radius.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinesseShape {
    /// None, at first.
    #[default]
    None,
    /// Shrink.
    Shrink,
    /// Grow.
    Grow,
    /// Opening.
    Opening,
    /// Closing.
    Closing,
}

/// A part of a person that a Magic Mask keeps, as the Features of the Person mode of its first
/// version (pp. 3215–3217).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs, reason = "each is named as DaVinci names it")]
pub enum PersonPart {
    Face,
    Hair,
    Torso,
    ClothingTop,
    ClothingBottom,
    Arms,
    Shoes,
    Legs,
    Hat,
}

// ---------------------------------------------------------------------------------------------
// The effect of a node
// ---------------------------------------------------------------------------------------------

/// The one effect of a node (p. 3421), done first in the node: what it makes of the alpha
/// multiplies the key of the node. It is written as an object that names it in `kind`, beside its
/// settings (`{"kind": "depth_map", "quality": "better", …}`), and its settings left out are read
/// as those of a new one.
///
/// To put an effect of another kind on a node, a patch of the node's settings takes the one it
/// has away (`{"effect": null}`) before it gives the new one whole: a patch merges an object into
/// the one that is there, which would mix the settings of the two kinds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeEffect {
    /// Depth Map (pp. 3531–3534).
    DepthMap(DepthMap),
    /// Relight (pp. 3542–3549).
    Relight(Box<Relight>),
    /// Object Removal (pp. 3567–3569).
    ObjectRemoval(ObjectRemoval),
    /// Face Refinement (pp. 3535–3542).
    FaceRefinement(Box<FaceRefinement>),
}

impl NodeEffect {
    /// The name of its kind, as it is written.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::DepthMap(_) => "depth_map",
            Self::Relight(_) => "relight",
            Self::ObjectRemoval(_) => "object_removal",
            Self::FaceRefinement(_) => "face_refinement",
        }
    }

    /// Check its settings, each within its bounds.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, the name of its kind: `depth_map`,
    /// `relight`, `object_removal` or `face_refinement`).
    pub fn check(&self) -> Result<(), OpError> {
        match self {
            Self::DepthMap(depth) => depth.check(),
            Self::Relight(relight) => relight.check(),
            Self::ObjectRemoval(removal) => removal.check(),
            Self::FaceRefinement(face) => face.check(),
        }
    }
}

/// The Quality of a Depth Map or of a Relight: a faster model, or a better one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// Faster.
    Faster,
    /// Better, at first.
    #[default]
    Better,
}

/// Depth Map (pp. 3531–3534): how far each pixel is from the camera, as a model sees it, made the
/// alpha of the node, near white and far black.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DepthMap {
    /// Faster or Better. Better at first.
    pub quality: Quality,
    /// Depth Map Preview: the node shows the map. On at first.
    pub preview: bool,
    /// Invert: far white and near black.
    pub invert: bool,
    /// Far Limit of Adjust Map Levels, from 0 to 1: 0 at first.
    pub far: f64,
    /// Near Limit, from 0 to 1, above Far Limit: 1 at first.
    pub near: f64,
    /// Gamma, from 0.1 to 10: 1 at first.
    pub gamma: f64,
    /// Isolate Specific Depth, or none.
    pub isolate: Option<DepthIsolate>,
    /// Post Filter of Map Finesse, from 0 to 100: 0 at first.
    pub post_filter: f64,
    /// Contract/Expand of Map Finesse, from -100 to 100: 0 at first.
    pub contract: f64,
    /// Blur of Map Finesse, from 0 to 100: 0 at first.
    pub blur: f64,
    /// Blanking Regions: Handle Automatically at first.
    pub blanking: Blanking,
    /// Manual Cropping: how much is cut away at the left, the right, the top and the bottom, in
    /// shares of the picture, each from 0 to 0.5. None at first.
    pub crop: [f64; 4],
}

impl Default for DepthMap {
    /// The map shown, from far at 0 to near at 1, no depth isolated, no finesse, and the frame's
    /// blanking handled automatically.
    fn default() -> Self {
        Self {
            quality: Quality::Better,
            preview: true,
            invert: false,
            far: 0.0,
            near: 1.0,
            gamma: 1.0,
            isolate: None,
            post_filter: 0.0,
            contract: 0.0,
            blur: 0.0,
            blanking: Blanking::Automatic,
            crop: [0.0; 4],
        }
    }
}

impl DepthMap {
    /// Check its settings: the levels, the depth isolated, Map Finesse and the crop within their
    /// bounds, and Near Limit above Far Limit.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, `depth_map`).
    pub fn check(&self) -> Result<(), OpError> {
        let isolate = self.isolate.as_ref().is_none_or(|isolate| {
            [isolate.target, isolate.tolerance, isolate.softness]
                .into_iter()
                .all(|value| within(value, 0.0, 1.0))
        });
        let levels = within(self.far, 0.0, 1.0)
            && within(self.near, 0.0, 1.0)
            && self.near > self.far
            && within(self.gamma, 0.1, 10.0);
        let finesse = within(self.post_filter, 0.0, 100.0)
            && within(self.contract, -100.0, 100.0)
            && within(self.blur, 0.0, 100.0);
        let crop = self.crop.iter().all(|&share| within(share, 0.0, 0.5));
        checked(levels && isolate && finesse && crop, "depth_map")
    }
}

/// Isolate Specific Depth of a Depth Map (p. 3533): a band of depths about `target`, each from 0
/// to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DepthIsolate {
    /// Target Depth.
    pub target: f64,
    /// Tolerance: how wide the band is.
    pub tolerance: f64,
    /// Softness: how softly it falls off at its edges.
    pub softness: f64,
}

impl Default for DepthIsolate {
    /// The band about the middle depth, a fifth of the depths wide, softened a little (ours: the
    /// manual gives none).
    fn default() -> Self {
        Self {
            target: 0.5,
            tolerance: 0.2,
            softness: 0.1,
        }
    }
}

/// Blanking Regions of a Depth Map or of a Relight (p. 3546): what the model is given of a frame
/// whose edges are bars of black.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blanking {
    /// Process Entire Frame.
    Entire,
    /// Handle Automatically, at first.
    #[default]
    Automatic,
    /// Auto + Extra Crop.
    AutomaticCrop,
    /// Manual Cropping.
    Manual,
}

/// Relight (pp. 3542–3549): a light put into the scene, lit on the surfaces that a model finds in
/// the picture, made the alpha of the node, so that the node's corrections are done through it
/// (p. 3544).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent lighting, map output, preview and tracking switches in saved nodes"
)]
pub struct Relight {
    /// Fusion nodes follow the Color page's lighting convention. Older Fusion nodes
    /// without this flag retain their original light direction and response.
    #[serde(default, skip_serializing_if = "is_false")]
    pub color_lighting: bool,
    /// Faster (the surfaces made of the depth) or Better. Better at first.
    pub quality: Quality,
    /// Surface Map: Use Internal, at first, or of the depth alone.
    pub surface: SurfaceSource,
    /// Output Surface Map: the node shows the map of the surfaces, and lights nothing.
    pub output_surface_map: bool,
    /// Directional, at first, Point Source or Spotlight.
    pub light: LightKind,
    /// Relighting Map Preview: the node shows the light. On at first, as the manual has it
    /// ("when first placing Relight on a node and turning off the lighting preview", p. 3544).
    pub preview: bool,
    /// Brightness of Diffuse Reflection, from 0 to 2: 1 at first.
    pub diffuse_brightness: f64,
    /// Softness of Diffuse Reflection, from 0 to 1: 0.5 at first.
    pub diffuse_softness: f64,
    /// Distance Falloff, from 0 to 1: 0.5 at first.
    pub falloff: f64,
    /// Brightness of the light, from 0 to 4: 1 at first.
    pub brightness: f64,
    /// Reach, from 0 to 1: 0.5 at first.
    pub reach: f64,
    /// Contrast, from 0 to 2: 1 at first.
    pub contrast: f64,
    /// Glossiness, from 0 to 1: 0 at first.
    pub glossiness: f64,
    /// Specularity, from 0 to 1: 0.5 at first.
    pub specularity: f64,
    /// Shadow Softness, from 0 to 1: 0 at first.
    pub shadow_softness: f64,
    /// Beam Angle of a spotlight, from 1 to 170 degrees: 45 at first.
    pub beam_angle: f64,
    /// Edge Softness of a spotlight, from 0 to 1: 0.5 at first.
    pub edge_softness: f64,
    /// Azimuth of a directional light, from -180 to 180 degrees: 0 at first.
    pub azimuth: f64,
    /// Elevation of a directional light, from -90 to 90 degrees: 45 at first.
    pub elevation: f64,
    /// Light Source XYZ of a point source and a spotlight: across and down in shares of the
    /// picture, and how far before it in shares of its width. In the middle, half a width before
    /// it, at first.
    pub position: [f64; 3],
    /// Spot Target XY of a spotlight, in shares of the picture: its middle at first.
    pub target: [f64; 2],
    /// Source Follows FX Tracker and Spot Follows FX Tracker: the place and the target follow the
    /// tracking of the node's first window.
    pub follows_tracker: bool,
}

impl Default for Relight {
    /// A directional light from above the picture, its map shown, every amount in the middle of
    /// its range or at what changes nothing (ours: the manual gives no values).
    fn default() -> Self {
        Self {
            quality: Quality::Better,
            surface: SurfaceSource::Internal,
            output_surface_map: false,
            light: LightKind::Directional,
            preview: true,
            color_lighting: false,
            diffuse_brightness: 1.0,
            diffuse_softness: 0.5,
            falloff: 0.5,
            brightness: 1.0,
            reach: 0.5,
            contrast: 1.0,
            glossiness: 0.0,
            specularity: 0.5,
            shadow_softness: 0.0,
            beam_angle: 45.0,
            edge_softness: 0.5,
            azimuth: 0.0,
            elevation: 45.0,
            position: [0.5, 0.5, 0.5],
            target: [0.5, 0.5],
            follows_tracker: false,
        }
    }
}

impl Relight {
    /// Check its settings, each within its bounds; the place and the target of the light are
    /// finite numbers.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, `relight`).
    pub fn check(&self) -> Result<(), OpError> {
        let shares = [
            self.diffuse_softness,
            self.falloff,
            self.reach,
            self.glossiness,
            self.specularity,
            self.shadow_softness,
            self.edge_softness,
        ]
        .into_iter()
        .all(|value| within(value, 0.0, 1.0));
        let amounts = within(self.diffuse_brightness, 0.0, 2.0)
            && within(self.brightness, 0.0, 4.0)
            && within(self.contrast, 0.0, 2.0);
        let angles = within(self.beam_angle, 1.0, 170.0)
            && within(self.azimuth, -180.0, 180.0)
            && within(self.elevation, -90.0, 90.0);
        let places = self
            .position
            .iter()
            .chain(&self.target)
            .all(|value| value.is_finite());
        checked(shares && amounts && angles && places, "relight")
    }
}

/// The Surface Map of a Relight (p. 3544): made by a model (Use Internal; of the depth with
/// Faster), or of the depth alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceSource {
    /// Use Internal, at first.
    #[default]
    Internal,
    /// Of the depth, always.
    Depth,
}

/// The kind of the light of a Relight (p. 3544).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightKind {
    /// Directional: from a direction, infinitely far. At first.
    #[default]
    Directional,
    /// Point Source: from a point.
    Point,
    /// Spotlight: from a point, in a cone.
    Spot,
}

/// Object Removal (pp. 3567–3569): what the key of the node covers taken out of the picture and
/// filled from the frames about it, after its Scene Analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ObjectRemoval {
    /// Assume No Motion: the camera is still, and the plate is built of the frames' pixels.
    pub assume_no_motion: bool,
    /// Scene Mode: Background at first, Boundary or Object.
    pub scene: SceneMode,
    /// How far the hole is grown, in pixels of a picture 1080 high, from 0 to 64: 4 at first.
    pub grow: f64,
    /// Search Range: how many frames each way the fill is looked for in, from 1 to 120: 10 at
    /// first.
    pub search: u32,
    /// Blend Mode: Linear at first, or Adaptive.
    pub blend: RemovalBlend,
    /// Clean Plate: Gray, Internal at first, or External (the frame `plate_frame` of the clip).
    pub clean_plate: CleanPlate,
    /// The source frame of an External clean plate, or none.
    pub plate_frame: Option<i64>,
    /// Show Mask: the node shows the hole.
    pub show_mask: bool,
    /// A number raised by Scene Analysis, so that its fill is made again: it is in the key of its
    /// series.
    pub generation: u32,
}

impl Default for ObjectRemoval {
    /// As the palette is at first: the Background mode, the hole grown by 4 pixels, 10 frames
    /// each way searched, blended on a straight line with the internal clean plate.
    fn default() -> Self {
        Self {
            assume_no_motion: false,
            scene: SceneMode::Background,
            grow: 4.0,
            search: 10,
            blend: RemovalBlend::Linear,
            clean_plate: CleanPlate::Internal,
            plate_frame: None,
            show_mask: false,
            generation: 0,
        }
    }
}

impl ObjectRemoval {
    /// Check its settings: the growth and the Search Range within their bounds, and the frame of
    /// the clean plate a source frame.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, `object_removal`).
    pub fn check(&self) -> Result<(), OpError> {
        let fine = within(self.grow, 0.0, 64.0)
            && (1..=120).contains(&self.search)
            && self.plate_frame.is_none_or(is_source_frame);
        checked(fine, "object_removal")
    }
}

/// The Scene Mode of an Object Removal (p. 3568).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneMode {
    /// Background, at first.
    #[default]
    Background,
    /// Boundary.
    Boundary,
    /// Object.
    Object,
}

/// The Blend Mode of an Object Removal (p. 3568).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemovalBlend {
    /// Linear, at first.
    #[default]
    Linear,
    /// Adaptive: the fill matched to the mean colour about it.
    Adaptive,
}

/// The Clean Plate of an Object Removal (p. 3569).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanPlate {
    /// Gray.
    Gray,
    /// Internal, at first.
    #[default]
    Internal,
    /// External: a frame of the clip.
    External,
}

/// Face Refinement (pp. 3535–3542): a face found and tracked by a model, and its regions graded
/// apart. Each group is of amounts from 0 to 1 but where it says otherwise, and 0 does nothing;
/// a group's numbers are in the order of the palette's controls that its field says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FaceRefinement {
    /// The face chosen, or none until one is.
    pub face: Option<FacePick>,
    /// Interpolate (Keyframed): the corrections by hand are keys, between which the landmarks go.
    pub interpolate: bool,
    /// The landmarks moved by hand, at most [`MOST_CORRECTIONS`], each landmark once at a frame.
    pub corrections: Vec<FaceKey>,
    /// Effect Strength: 1 at first.
    pub strength: f64,
    /// Skin Isolation.
    pub skin: SkinIsolation,
    /// Skin Texture: amount, scale, smoothing, detail size and detail.
    pub texture: [f64; 5],
    /// Color Grading: lift, gamma, gain and saturation, each from -1 to 1.
    pub color: [f64; 4],
    /// Side Lighting: amount, angle (from -1 to 1) and softness.
    pub side_lighting: [f64; 3],
    /// Eye Shadow: two amounts, in the order of the controls of its palette.
    pub eye_shadow: [f64; 2],
    /// Eye: sharpening, brightening, eye light and eyebag removal.
    pub eyes: [f64; 4],
    /// Lips: hue shift, saturation and gamma.
    pub lips: [f64; 3],
    /// Teeth: blue gain (whitening) and gamma.
    pub teeth: [f64; 2],
    /// Blush: hue and saturation.
    pub blush: [f64; 2],
    /// Forehead: hue and saturation.
    pub forehead: [f64; 2],
    /// Cheeks: hue and saturation.
    pub cheeks: [f64; 2],
    /// Chin: hue and saturation.
    pub chin: [f64; 2],
    /// Show overlay: the node draws the outlines of the regions of the face.
    pub show_overlay: bool,
    /// A number raised by tracking the face anew, so that its track is made again: it is in the
    /// key of its series.
    pub generation: u32,
}

impl Default for FaceRefinement {
    /// No face chosen yet, at full strength, with the internal skin model and every group at 0.
    fn default() -> Self {
        Self {
            face: None,
            interpolate: false,
            corrections: Vec::new(),
            strength: 1.0,
            skin: SkinIsolation::default(),
            texture: [0.0; 5],
            color: [0.0; 4],
            side_lighting: [0.0; 3],
            eye_shadow: [0.0; 2],
            eyes: [0.0; 4],
            lips: [0.0; 3],
            teeth: [0.0; 2],
            blush: [0.0; 2],
            forehead: [0.0; 2],
            cheeks: [0.0; 2],
            chin: [0.0; 2],
            show_overlay: false,
            generation: 0,
        }
    }
}

impl FaceRefinement {
    /// Check its settings: the face chosen and the corrections at source frames and within
    /// [`SHARES`], each landmark one of [`LANDMARKS`] and once at a frame, at most
    /// [`MOST_CORRECTIONS`]; and each group and Skin Isolation within their bounds.
    ///
    /// # Errors
    /// A setting is out of its range (`out_of_range`, `face_refinement`).
    pub fn check(&self) -> Result<(), OpError> {
        const WHAT: &str = "face_refinement";
        if let Some(face) = &self.face {
            checked(is_source_frame(face.frame) && in_shares(face.point), WHAT)?;
        }
        checked(self.corrections.len() <= MOST_CORRECTIONS, WHAT)?;
        let mut moved = BTreeSet::new();
        for key in &self.corrections {
            let fits = is_source_frame(key.frame) && key.landmark < LANDMARKS && in_shares(key.at);
            checked(fits && moved.insert((key.frame, key.landmark)), WHAT)?;
        }
        let shares = |values: &[f64]| values.iter().all(|&value| within(value, 0.0, 1.0));
        // The angle of the side lighting is from -1 to 1, its amount and softness shares.
        let [amount, angle, softness] = self.side_lighting;
        let side = [amount, softness];
        let groups: [&[f64]; 10] = [
            &self.texture,
            &side,
            &self.eye_shadow,
            &self.eyes,
            &self.lips,
            &self.teeth,
            &self.blush,
            &self.forehead,
            &self.cheeks,
            &self.chin,
        ];
        let fine = within(self.strength, 0.0, 1.0)
            && groups.into_iter().all(shares)
            && within(angle, -1.0, 1.0)
            && self.color.iter().all(|&value| within(value, -1.0, 1.0));
        checked(fine, WHAT)?;
        self.skin.check()
    }
}

/// The face that a Face Refinement works on: the one under a point at a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacePick {
    /// The source frame that it was chosen at.
    pub frame: i64,
    /// A point of it, in shares of the upright picture.
    pub point: [f64; 2],
}

/// A landmark of a face moved by hand (Interpolate, p. 3536).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceKey {
    /// The source frame.
    pub frame: i64,
    /// The landmark, below [`LANDMARKS`].
    pub landmark: u16,
    /// Where it is put, in shares of the upright picture.
    pub at: [f64; 2],
}

/// Skin Isolation of a Face Refinement (p. 3537): what of the face is skin, which the groups
/// work on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the checkboxes of Skin Isolation"
)]
pub struct SkinIsolation {
    /// Skin Mask Source: the internal skin model at first, the node's input alpha, or none.
    pub source: SkinSource,
    /// Shadow Range, low and high, each from 0 to 1: all of it at first.
    pub shadow: [f64; 2],
    /// Tint Range, as Shadow Range.
    pub tint: [f64; 2],
    /// Temp Range, as Shadow Range.
    pub temperature: [f64; 2],
    /// Limit to Face Region: on at first.
    pub limit_to_face: bool,
    /// Region Size, from 0 to 1: 0.5 at first.
    pub region_size: f64,
    /// Region Softness, from 0 to 1: 0.5 at first.
    pub region_softness: f64,
    /// Flat Skin Areas Only.
    pub flat_only: bool,
    /// Exclude Mouth.
    pub exclude_mouth: bool,
    /// Denoise mask, from 0 to 1.
    pub denoise: f64,
    /// Refine mask, from 0 to 1.
    pub refine: f64,
    /// Show mask: the node shows the skin mask.
    pub show_mask: bool,
}

impl Default for SkinIsolation {
    /// The internal skin model over the whole of each range, limited to the region of the face
    /// (ours: the manual gives no values).
    fn default() -> Self {
        Self {
            source: SkinSource::Internal,
            shadow: [0.0, 1.0],
            tint: [0.0, 1.0],
            temperature: [0.0, 1.0],
            limit_to_face: true,
            region_size: 0.5,
            region_softness: 0.5,
            flat_only: false,
            exclude_mouth: false,
            denoise: 0.0,
            refine: 0.0,
            show_mask: false,
        }
    }
}

impl SkinIsolation {
    fn check(&self) -> Result<(), OpError> {
        let range =
            |[low, high]: [f64; 2]| within(low, 0.0, 1.0) && within(high, 0.0, 1.0) && low <= high;
        let shares = [
            self.region_size,
            self.region_softness,
            self.denoise,
            self.refine,
        ]
        .into_iter()
        .all(|value| within(value, 0.0, 1.0));
        checked(
            range(self.shadow) && range(self.tint) && range(self.temperature) && shares,
            "face_refinement",
        )
    }
}

/// The Skin Mask Source of Skin Isolation (p. 3537).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinSource {
    /// The internal skin model, at first.
    #[default]
    Internal,
    /// The alpha of the node's input.
    InputAlpha,
    /// None: no mask.
    None,
}

// ---------------------------------------------------------------------------------------------
// Where a grade uses them
// ---------------------------------------------------------------------------------------------

/// Check what a corrector has of the Neural Engine: its Motion Effects, its Magic Mask and its
/// effect, each by its name. Where it may have them is checked by the operations ([`check_none`]).
pub(crate) fn check_corrector(corrector: &Corrector) -> Result<(), OpError> {
    corrector
        .motion
        .as_ref()
        .map_or(Ok(()), MotionEffects::check)?;
    corrector
        .magic_mask
        .as_ref()
        .map_or(Ok(()), MagicMask::check)?;
    corrector.effect.as_ref().map_or(Ok(()), NodeEffect::check)
}

/// The node that the grade's source goes into first: the corrector whose input of the picture is
/// linked from [`SOURCE`], the first such in the list of nodes. None where the source goes into
/// no corrector.
#[must_use]
pub fn source_node(grade: &Grade) -> Option<&Node> {
    grade.nodes.iter().find(|node| {
        node.as_corrector().is_some()
            && grade
                .link_into(&node.id, Port::Rgb, 0)
                .is_some_and(|link| link.from == SOURCE)
    })
}

/// `UltraNR` in force for a clip: the Spatial NR of the Motion Effects of the source node of its
/// grade ([`source_node`]), where that node is enabled and the grade colours the picture
/// ([`Grade::is_complete`]: a grade that does not passes its picture through as it is). It is
/// what the key of the render cache hashes into the digest of the clip's source.
#[must_use]
pub fn source_nr(clip: &Clip) -> Option<&SpatialNr> {
    let grade = &clip.grade;
    if !grade.is_complete() {
        return None;
    }
    let node = source_node(grade).filter(|node| node.enabled)?;
    node.as_corrector()?.motion.as_ref()?.spatial.as_ref()
}

/// A node of a grade that holds a Magic Mask or an effect ([`ai_nodes`]): its id, its Magic Mask
/// and its effect.
pub type AiNode<'a> = (&'a str, Option<&'a MagicMask>, Option<&'a NodeEffect>);

/// Every node of a grade that holds a Magic Mask or an effect, in the order of its nodes, by id,
/// with what it holds: the nodes that read a plane that a model makes.
#[must_use]
pub fn ai_nodes(grade: &Grade) -> Vec<AiNode<'_>> {
    grade
        .nodes
        .iter()
        .filter_map(|node| {
            let corrector = node.as_corrector()?;
            let mask = corrector.magic_mask.as_ref();
            let effect = corrector.effect.as_ref();
            (mask.is_some() || effect.is_some()).then_some((node.id.as_str(), mask, effect))
        })
        .collect()
}

/// Refuse a grade any of whose correctors holds `motion`, `magic_mask` or `effect`, as `what`:
/// `clip_only` for the grade of a timeline or of a group, and `photo` for the grade of a photo or
/// of one of its adjustment layers, which the operations that know which grade they check give.
///
/// # Errors
/// A corrector of it holds one (`out_of_range`, `what`).
pub fn check_none(grade: &Grade, what: &'static str) -> Result<(), OpError> {
    let holds = grade
        .nodes
        .iter()
        .filter_map(Node::as_corrector)
        .any(|corrector| {
            corrector.motion.is_some()
                || corrector.magic_mask.is_some()
                || corrector.effect.is_some()
        });
    checked(!holds, what)
}
