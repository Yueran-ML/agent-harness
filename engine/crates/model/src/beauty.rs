//! The settings of the beauty layer and of the reshape layer of a version of a photo (photo plan
//! BE2–BE4): the items that make skin, eyes and teeth look better (smoothing, its texture,
//! brightening the skin, bright eyes, white teeth, blemishes healed), and the shapes that are made
//! slimmer or larger (the eyes, the face, the chin, the body: the waist, the upper arms and the
//! thighs, and the legs, which grow the picture). What they do to the pixels is the engine's; here
//! they are numbers.
//!
//! A slider of 0 to 100 is kept as a share from 0 to 1, and the chin's -100 to 100 from -1 to 1.
//! One click sets a style, Natural or Refined, at a strength: each item is the style's value
//! times the strength, within its cap ([`Beauty::styled`], [`Reshape::styled`]); an item set by
//! hand since is kept in `edited`, and a change of the style or of the strength leaves it as it
//! is ([`Beauty::restyled`]). Each face of the analysis may be turned off, or given values of its
//! own. Copy settings carries the settings without what is of one picture: the analysis, the
//! faces, the spots, the band of the legs and the person ([`BeautyCopy`], [`ReshapeCopy`]).

use serde::{Deserialize, Serialize};

use crate::layers::Hash;
use crate::ops::OpError;
use crate::project::Id;

/// How much longer the legs are made at a legs slider of 1: 12 %.
pub const LEGS_LAMBDA: f64 = 0.12;

/// The most of the smoothing of the skin (Refined's cap, 85).
pub const MOST_SMOOTHING: f64 = 0.85;

/// The least of the texture kept by the smoothing.
pub const LEAST_TEXTURE: f64 = 0.8;

/// The most of brightening the skin (60).
pub const MOST_BRIGHTEN: f64 = 0.6;

/// The most of bright eyes (80).
pub const MOST_EYES: f64 = 0.8;

/// The most of white teeth (80).
pub const MOST_TEETH: f64 = 0.8;

/// The furthest that a place, a radius or a row of the picture is from 0, in its pixels.
pub const FURTHEST: f64 = 1.0e6;

/// The most spots that a beauty layer heals, and the most that it keeps as taken away.
pub const MOST_SPOTS: usize = 10_000;

/// The most faces that a beauty or reshape layer has values of their own for.
pub const MOST_FACES: usize = 1000;

/// A style of one-click beauty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// "自然": a little of each item, the face reshaped slightly.
    Natural,
    /// "精致": more of each.
    Refined,
}

/// An item of the beauty layer, as `edited` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeautyItem {
    /// The smoothing of the skin.
    Smoothing,
    /// The texture that the smoothing keeps.
    Texture,
    /// Brightening the skin.
    Brighten,
    /// Bright eyes.
    Eyes,
    /// White teeth.
    Teeth,
    /// Which blemishes are healed.
    Blemishes,
}

/// An item of the reshape layer, as `edited` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReshapeItem {
    /// The eyes made larger.
    Eyes,
    /// The face made slimmer.
    Face,
    /// The chin made longer or shorter.
    Chin,
    /// The body made slimmer: the waist, the upper arms and the thighs.
    Body,
    /// The legs made longer.
    Legs,
}

/// Which blemishes the beauty layer finds and heals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blemishes {
    /// None.
    Off,
    /// The red ones (Natural's).
    Red,
    /// The red and the small dark ones (Refined's).
    RedAndDark,
}

/// A spot that the beauty layer heals, in pixels of the picture: its middle and its radius.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// How far its middle is from the left of the picture.
    pub x: f64,
    /// How far its middle is from the top of the picture.
    pub y: f64,
    /// Its radius.
    pub radius: f64,
}

/// What one face has of its own of the beauty items, by the id of the face in the analysis: off,
/// or values in place of the layer's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceBeauty {
    /// The face, by its id in the analysis (`f1`, `f2`, …).
    pub face: Id,
    /// Whether it is given none of the items.
    #[serde(default, skip_serializing_if = "is_false")]
    pub off: bool,
    /// Its smoothing, in place of the layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothing: Option<f64>,
    /// Its brightening of the skin, in place of the layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brighten: Option<f64>,
    /// Its bright eyes, in place of the layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyes: Option<f64>,
    /// Its white teeth, in place of the layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teeth: Option<f64>,
}

/// The beauty items of a version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beauty {
    /// The analysis of the picture that it is of; none until the engine has analysed the picture,
    /// which it does of its own, in a change that is no step. A client never clears it: a
    /// `set_layer` of its content with none keeps the layer's own. One of another picture draws
    /// nothing until the engine has put a new one in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<Hash>,
    /// The style that set it last, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// The strength of the style, from 0 to 1; 1 unless set.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f64,
    /// The smoothing of the skin, from 0 to [`MOST_SMOOTHING`].
    pub smoothing: f64,
    /// How much of the fine texture of the skin the smoothing keeps, from [`LEAST_TEXTURE`] to 1.
    pub texture: f64,
    /// Brightening the skin, from 0 to [`MOST_BRIGHTEN`].
    pub brighten: f64,
    /// Bright eyes, from 0 to [`MOST_EYES`].
    pub eyes: f64,
    /// White teeth, from 0 to [`MOST_TEETH`].
    pub teeth: f64,
    /// Which blemishes are healed.
    pub blemishes: Blemishes,
    /// Whether moles are healed too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub moles: bool,
    /// The items set by hand since the style was set, each once: a change of the style or of the
    /// strength keeps them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<BeautyItem>,
    /// What faces have of their own, each face once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<FaceBeauty>,
    /// The spots that it heals: found by the search for blemishes, or added by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spots: Vec<Spot>,
    /// The spots found that were taken away by hand, which a new search does not bring back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<Spot>,
}

/// What one face has of its own of the reshaping, by the id of the face in the analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceShape {
    /// The face, by its id in the analysis.
    pub face: Id,
    /// Whether it is not reshaped at all.
    #[serde(default, skip_serializing_if = "is_false")]
    pub off: bool,
    /// How much its eyes are made larger, in place of the layer's; 0 keeps them as they are (as
    /// for one who wears glasses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyes: Option<f64>,
    /// How much it is made slimmer, in place of the layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_slim: Option<f64>,
    /// How much its chin is made longer (shorter below 0), in place of the layer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chin: Option<f64>,
}

/// The automatic reshaping of a version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reshape {
    /// The analysis of the picture that it is of, as of [`Beauty::analysis`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<Hash>,
    /// The style that set it last, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// The strength of the style, from 0 to 1; 1 unless set.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f64,
    /// How much the eyes are made larger, from 0 to 1 (by 15 % at 1).
    pub eyes: f64,
    /// How much the face is made slimmer, from 0 to 1 (by 5 % of its width each side at 1).
    pub face: f64,
    /// How much the chin is made longer, from -1 (shorter) to 1.
    pub chin: f64,
    /// How much the body is made slimmer, from 0 to 1 (the waist, the upper arms and the thighs
    /// by 12 % at 1).
    pub body: f64,
    /// How much the legs are made longer, from 0 to 1 (by 12 % at 1).
    pub legs: f64,
    /// How the background beside the body is kept from bending: 1 or 2; 2, the better, unless set
    /// (written only as 1).
    #[serde(default = "two_u8", skip_serializing_if = "is_two_u8")]
    pub protect: u8,
    /// Whether every face is reshaped, not only the subjects (each at least 0.4 times as wide as
    /// the widest).
    #[serde(default, skip_serializing_if = "is_false")]
    pub all_faces: bool,
    /// The person whose body and legs are reshaped, by its id in the analysis; the largest unless
    /// set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<Id>,
    /// The band of rows of the upright picture that the legs are stretched over, `[y0, y1]`.
    /// Written, with `person`, by whoever sets `legs` or `person`, in the same step; never by the
    /// engine of its own, so that the rows it grows the picture by are the same at every undo and
    /// redo. None: the legs stretch nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<[f64; 2]>,
    /// The items set by hand since the style was set, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<ReshapeItem>,
    /// What faces have of their own, each face once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<FaceShape>,
}

/// What copy settings carries of a beauty layer: its settings, without its analysis, its faces
/// and its spots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeautyCopy {
    /// The style that set it last, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// The strength of the style; 1 unless set.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f64,
    /// The smoothing of the skin.
    pub smoothing: f64,
    /// The texture that the smoothing keeps.
    pub texture: f64,
    /// Brightening the skin.
    pub brighten: f64,
    /// Bright eyes.
    pub eyes: f64,
    /// White teeth.
    pub teeth: f64,
    /// Which blemishes are healed.
    pub blemishes: Blemishes,
    /// Whether moles are healed too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub moles: bool,
    /// The items set by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<BeautyItem>,
}

/// What copy settings carries of a reshape layer: its settings, without its analysis, its faces,
/// its band and its person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReshapeCopy {
    /// The style that set it last, or none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// The strength of the style; 1 unless set.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f64,
    /// How much the eyes are made larger.
    pub eyes: f64,
    /// How much the face is made slimmer.
    pub face: f64,
    /// How much the chin is made longer.
    pub chin: f64,
    /// How much the body is made slimmer.
    pub body: f64,
    /// How much the legs are made longer.
    pub legs: f64,
    /// How the background is kept from bending; 2 unless set.
    #[serde(default = "two_u8", skip_serializing_if = "is_two_u8")]
    pub protect: u8,
    /// Whether every face is reshaped.
    #[serde(default, skip_serializing_if = "is_false")]
    pub all_faces: bool,
    /// The items set by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edited: Vec<ReshapeItem>,
}

/// What a style gives the beauty items at a strength of 1 (the table of one-click beauty).
struct Styled {
    smoothing: f64,
    texture: f64,
    brighten: f64,
    eyes: f64,
    teeth: f64,
    blemishes: Blemishes,
}

impl Style {
    /// What it gives the beauty items at a strength of 1: smoothing 35 and 60, texture 1 and 0.9
    /// (never scaled by the strength), brightening 15 and 30, bright eyes 25 and 45, white teeth
    /// 30 and 50, the red blemishes and the red and dark ones.
    fn beauty(self) -> Styled {
        match self {
            Style::Natural => Styled {
                smoothing: 0.35,
                texture: 1.0,
                brighten: 0.15,
                eyes: 0.25,
                teeth: 0.30,
                blemishes: Blemishes::Red,
            },
            Style::Refined => Styled {
                smoothing: 0.60,
                texture: 0.90,
                brighten: 0.30,
                eyes: 0.45,
                teeth: 0.50,
                blemishes: Blemishes::RedAndDark,
            },
        }
    }

    /// What it gives the eyes and the face of the reshaping at a strength of 1: 20 each, and 40
    /// each; nothing of the chin, the body or the legs.
    fn shapes(self) -> (f64, f64) {
        match self {
            Style::Natural => (0.20, 0.20),
            Style::Refined => (0.40, 0.40),
        }
    }
}

/// A style's `value` at `strength`, within its `cap`.
fn scaled(value: f64, strength: f64, cap: f64) -> f64 {
    (value * strength).min(cap)
}

impl Beauty {
    /// The beauty items of `style` at `strength`, as one click sets them: each the style's value
    /// times the strength, within its cap, and the texture the style's; no item set by hand, no
    /// analysis, no face of its own and no spot.
    #[must_use]
    pub fn styled(style: Style, strength: f64) -> Beauty {
        let made = style.beauty();
        Beauty {
            analysis: None,
            style: Some(style),
            strength,
            smoothing: scaled(made.smoothing, strength, MOST_SMOOTHING),
            texture: made.texture,
            brighten: scaled(made.brighten, strength, MOST_BRIGHTEN),
            eyes: scaled(made.eyes, strength, MOST_EYES),
            teeth: scaled(made.teeth, strength, MOST_TEETH),
            blemishes: made.blemishes,
            moles: false,
            edited: vec![],
            faces: vec![],
            spots: vec![],
            rejected: vec![],
        }
    }

    /// It with its style and strength changed: each item that was not set by hand as `style`
    /// gives it at `strength`, those in `edited` kept; with no style, every item kept.
    #[must_use]
    pub fn restyled(&self, style: Option<Style>, strength: f64) -> Beauty {
        let mut made = Beauty {
            style,
            strength,
            ..self.clone()
        };
        let Some(style) = style else {
            return made;
        };
        let fresh = Beauty::styled(style, strength);
        let free = |item: BeautyItem| !self.edited.contains(&item);
        if free(BeautyItem::Smoothing) {
            made.smoothing = fresh.smoothing;
        }
        if free(BeautyItem::Texture) {
            made.texture = fresh.texture;
        }
        if free(BeautyItem::Brighten) {
            made.brighten = fresh.brighten;
        }
        if free(BeautyItem::Eyes) {
            made.eyes = fresh.eyes;
        }
        if free(BeautyItem::Teeth) {
            made.teeth = fresh.teeth;
        }
        if free(BeautyItem::Blemishes) {
            made.blemishes = fresh.blemishes;
        }
        made
    }

    /// What copy settings carries of it.
    #[must_use]
    pub fn copied(&self) -> BeautyCopy {
        BeautyCopy {
            style: self.style,
            strength: self.strength,
            smoothing: self.smoothing,
            texture: self.texture,
            brighten: self.brighten,
            eyes: self.eyes,
            teeth: self.teeth,
            blemishes: self.blemishes,
            moles: self.moles,
            edited: self.edited.clone(),
        }
    }

    /// A beauty layer of the settings copied, of no analysis, with no face of its own and no spot.
    #[must_use]
    pub fn from_copy(copy: &BeautyCopy) -> Beauty {
        Beauty {
            analysis: None,
            style: copy.style,
            strength: copy.strength,
            smoothing: copy.smoothing,
            texture: copy.texture,
            brighten: copy.brighten,
            eyes: copy.eyes,
            teeth: copy.teeth,
            blemishes: copy.blemishes,
            moles: copy.moles,
            edited: copy.edited.clone(),
            faces: vec![],
            spots: vec![],
            rejected: vec![],
        }
    }

    /// Check it: the hash of its analysis; a strength from 0 to 1 and each item within its
    /// bounds, as finite numbers; each item set by hand once; at most [`MOST_FACES`] faces, each
    /// named and once, their values within the bounds of the layer's; and at most [`MOST_SPOTS`]
    /// spots healed and as many taken away, each of a finite place and a radius above 0, all
    /// within [`FURTHEST`].
    ///
    /// # Errors
    /// The hash is not one (`out_of_range`, `hash`), or the rest is not so (`out_of_range`,
    /// `beauty`).
    pub fn check(&self) -> Result<(), OpError> {
        if let Some(analysis) = &self.analysis {
            analysis.check()?;
        }
        let face_ok = |face: &FaceBeauty| {
            !face.face.is_empty()
                && face
                    .smoothing
                    .is_none_or(|v| within(v, 0.0, MOST_SMOOTHING))
                && face.brighten.is_none_or(|v| within(v, 0.0, MOST_BRIGHTEN))
                && face.eyes.is_none_or(|v| within(v, 0.0, MOST_EYES))
                && face.teeth.is_none_or(|v| within(v, 0.0, MOST_TEETH))
        };
        let face_ids: Vec<&Id> = self.faces.iter().map(|face| &face.face).collect();
        let ok = within(self.strength, 0.0, 1.0)
            && within(self.smoothing, 0.0, MOST_SMOOTHING)
            && within(self.texture, LEAST_TEXTURE, 1.0)
            && within(self.brighten, 0.0, MOST_BRIGHTEN)
            && within(self.eyes, 0.0, MOST_EYES)
            && within(self.teeth, 0.0, MOST_TEETH)
            && once(&self.edited)
            && self.faces.len() <= MOST_FACES
            && once(&face_ids)
            && self.faces.iter().all(face_ok)
            && self.spots.len() <= MOST_SPOTS
            && self.rejected.len() <= MOST_SPOTS
            && self.spots.iter().chain(&self.rejected).all(Spot::fits);
        if ok {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what: "beauty" })
        }
    }
}

impl Spot {
    /// Whether it is of a finite place and a radius above 0, each within [`FURTHEST`].
    #[must_use]
    pub fn fits(&self) -> bool {
        within(self.x, -FURTHEST, FURTHEST)
            && within(self.y, -FURTHEST, FURTHEST)
            && within(self.radius, 0.0, FURTHEST)
            && self.radius > 0.0
    }
}

impl Reshape {
    /// The rows that the legs add at the bottom of the upright picture: `LEGS_LAMBDA · legs ·
    /// (band[1] − band[0])`, rounded; 0 without a band. What the picture grows by; the layer's
    /// opacity and mask do not change it (they act on its other items), and nor does whether it
    /// is shown.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a number of rows from 0 to the most of a u32, rounded"
    )]
    pub fn grow(&self) -> u32 {
        let Some([from, to]) = self.band else {
            return 0;
        };
        let rows = (LEGS_LAMBDA * self.legs * (to - from)).round();
        if rows.is_finite() && rows > 0.0 {
            rows.min(f64::from(u32::MAX)) as u32
        } else {
            0
        }
    }

    /// A reshaping of `style` at `strength`, as one click sets it: of the face only, its eyes and
    /// its width each the style's value times the strength, within its cap, and nothing of the
    /// chin, the body or the legs; protected at level 2, of the subjects only, of no analysis,
    /// band or person, with no item set by hand and no face of its own.
    #[must_use]
    pub fn styled(style: Style, strength: f64) -> Reshape {
        let (eyes, face) = style.shapes();
        Reshape {
            analysis: None,
            style: Some(style),
            strength,
            eyes: scaled(eyes, strength, 1.0),
            face: scaled(face, strength, 1.0),
            chin: 0.0,
            body: 0.0,
            legs: 0.0,
            protect: 2,
            all_faces: false,
            person: None,
            band: None,
            edited: vec![],
            faces: vec![],
        }
    }

    /// It with its style and strength changed: each item that was not set by hand as `style`
    /// gives it at `strength`, those in `edited` kept; with no style, every item kept.
    #[must_use]
    pub fn restyled(&self, style: Option<Style>, strength: f64) -> Reshape {
        let mut made = Reshape {
            style,
            strength,
            ..self.clone()
        };
        let Some(style) = style else {
            return made;
        };
        let fresh = Reshape::styled(style, strength);
        let free = |item: ReshapeItem| !self.edited.contains(&item);
        if free(ReshapeItem::Eyes) {
            made.eyes = fresh.eyes;
        }
        if free(ReshapeItem::Face) {
            made.face = fresh.face;
        }
        if free(ReshapeItem::Chin) {
            made.chin = fresh.chin;
        }
        if free(ReshapeItem::Body) {
            made.body = fresh.body;
        }
        if free(ReshapeItem::Legs) {
            made.legs = fresh.legs;
        }
        made
    }

    /// What copy settings carries of it.
    #[must_use]
    pub fn copied(&self) -> ReshapeCopy {
        ReshapeCopy {
            style: self.style,
            strength: self.strength,
            eyes: self.eyes,
            face: self.face,
            chin: self.chin,
            body: self.body,
            legs: self.legs,
            protect: self.protect,
            all_faces: self.all_faces,
            edited: self.edited.clone(),
        }
    }

    /// A reshape layer of the settings copied, of no analysis, band or person, with no face of
    /// its own.
    #[must_use]
    pub fn from_copy(copy: &ReshapeCopy) -> Reshape {
        Reshape {
            analysis: None,
            style: copy.style,
            strength: copy.strength,
            eyes: copy.eyes,
            face: copy.face,
            chin: copy.chin,
            body: copy.body,
            legs: copy.legs,
            protect: copy.protect,
            all_faces: copy.all_faces,
            person: None,
            band: None,
            edited: copy.edited.clone(),
            faces: vec![],
        }
    }

    /// Check it: the hash of its analysis; a strength and each item within its bounds (the chin
    /// from -1 to 1, the others from 0 to 1), as finite numbers; a protection of 1 or 2; a person
    /// named, where one is; a band of rows from 0 to [`FURTHEST`], its first above its last; each
    /// item set by hand once; and at most [`MOST_FACES`] faces, each named and once, their values
    /// within the bounds of the layer's.
    ///
    /// # Errors
    /// The hash is not one (`out_of_range`, `hash`), or the rest is not so (`out_of_range`,
    /// `reshape`).
    pub fn check(&self) -> Result<(), OpError> {
        if let Some(analysis) = &self.analysis {
            analysis.check()?;
        }
        let face_ok = |face: &FaceShape| {
            !face.face.is_empty()
                && face.eyes.is_none_or(|v| within(v, 0.0, 1.0))
                && face.face_slim.is_none_or(|v| within(v, 0.0, 1.0))
                && face.chin.is_none_or(|v| within(v, -1.0, 1.0))
        };
        let band_ok = self.band.is_none_or(|[from, to]| {
            within(from, 0.0, FURTHEST) && within(to, 0.0, FURTHEST) && from < to
        });
        let face_ids: Vec<&Id> = self.faces.iter().map(|face| &face.face).collect();
        let ok = within(self.strength, 0.0, 1.0)
            && within(self.eyes, 0.0, 1.0)
            && within(self.face, 0.0, 1.0)
            && within(self.chin, -1.0, 1.0)
            && within(self.body, 0.0, 1.0)
            && within(self.legs, 0.0, 1.0)
            && (1..=2).contains(&self.protect)
            && self.person.as_ref().is_none_or(|person| !person.is_empty())
            && band_ok
            && once(&self.edited)
            && self.faces.len() <= MOST_FACES
            && once(&face_ids)
            && self.faces.iter().all(face_ok);
        if ok {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what: "reshape" })
        }
    }
}

/// Whether each of `items` is there once.
fn once<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .all(|(at, item)| !items[..at].contains(item))
}

/// Whether `value` is a finite number from `low` to `high`.
fn within(value: f64, low: f64, high: f64) -> bool {
    value.is_finite() && (low..=high).contains(&value)
}

fn one() -> f64 {
    1.0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    clippy::float_cmp,
    reason = "serde's skip_serializing_if passes the field by reference; 1 is written as 1"
)]
fn is_one(value: &f64) -> bool {
    *value == 1.0
}

fn two_u8() -> u8 {
    2
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_two_u8(value: &u8) -> bool {
    *value == 2
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}
