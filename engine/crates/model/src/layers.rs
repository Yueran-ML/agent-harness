//! The layer stack of a version of a photo (photo plan P11), as the Layers panel of Photoshop
//! keeps a document's: from the bottom, just above the background (the picture that the version
//! starts from, its camera raw developed and its lenses corrected), to the top. Each layer is
//! drawn over what is below it by its opacity, its blend (the 27 composite modes of the timeline)
//! and its mask; one that is hidden is not drawn.
//!
//! - **The grade layer** (`grade`, [`LayerContent::Grade`]): the version's own grade (the Photo
//!   tab and the Color page), exactly one in every stack that is not empty. It is never locked,
//!   has no mask, is opaque and Normal, and may be hidden.
//! - **Pixel layers**: pixels painted or pasted, a set of tiles of the project's pixel store named
//!   by its [`Hash`](struct@Hash), placed on the picture by an affine map. Only they lie above
//!   the grade layer.
//! - **Adjustment layers**: a grade done to what is below them, edited as the grade of
//!   [`crate::grade::Target::Layer`]: no keys, no tracked window, and a node of the Photo tab may
//!   be its first.
//! - **Smoothing**, **liquify**, **beauty** and **reshape** layers ([`crate::beauty`]), each done
//!   to what is below it; a version has at most one beauty and one reshape layer.
//!
//! Every bitmap that a stack names (pixel layers, masks, the selection, liquify fields and their
//! freeze masks) is in the space of the picture as it is stored, of its size; the model checks
//! only the form of the hashes that name them, and the engine what they name. A version without
//! layers has none (and is written so): adding the first makes the stack of it and the grade
//! layer, and taking the last away empties it again where the grade layer is shown.
//!
//! A layer added without a place goes where its kind goes ([`placement`]): a pixel layer that the
//! retouching tools paint into (`retouch`) directly below the lowest warp below the grade layer,
//! so that what it repairs is warped with the picture; the other pixel layers, adjustment,
//! smoothing and liquify layers directly below the grade layer; the beauty layer at the bottom,
//! and the reshape layer directly above it.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::grade::{check_label, Composite, Grade};
use crate::ops::{Op, OpError};
use crate::photo::Look;
use crate::project::{Id, Project};

/// The most layers of a version, the grade layer not counted.
pub const MOST_LAYERS: usize = 100;

/// The id of the grade layer of every stack.
pub const GRADE_LAYER: &str = "grade";

/// The side of a tile, in its pixels (crate `clavilux-pixels` writes them so).
pub const TILE: u32 = 256;

/// How many pixels of the picture a cell of a liquify field, of its freeze mask, and of the masks
/// of an analysis is, each way (their samples are on the corners of the cells).
pub const FIELD_CELL: u32 = 4;

/// The most that a coefficient of a layer's transform is, either way.
pub const MOST_TRANSFORM: f64 = 1.0e6;

/// The least that the determinant of a layer's transform is, either way: a map that squashes a
/// layer to less than a millionth of its area places nothing that can be seen.
const LEAST_DETERMINANT: f64 = 1.0e-6;

/// The determinant below which an affine map is taken to have no inverse.
const SINGULAR: f64 = 1.0e-9;

/// The hash of a side file of the project's pixel store: 64 lowercase hexadecimal digits (of
/// SHA-256), naming a set of tiles or an analysis.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Hash(pub String);

impl Hash {
    /// Check that it is 64 lowercase hexadecimal digits.
    ///
    /// # Errors
    /// It is not (`out_of_range`, `hash`).
    pub fn check(&self) -> Result<(), OpError> {
        let digits = self.0.len() == 64
            && self
                .0
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        if digits {
            Ok(())
        } else {
            Err(range("hash"))
        }
    }
}

/// A layer of a stack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// What it is known by: `y` and a number where the engine made it; `grade` for the grade
    /// layer.
    pub id: Id,
    /// The name shown: at most [`crate::grade::LONGEST_LABEL`] characters; empty, and then not
    /// written, for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What it is.
    pub content: LayerContent,
    /// How opaque it is, from 0 to 1; 1 unless set.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    /// How it is laid over what is below it: one of the 27 composite modes; Normal unless set.
    #[serde(default, skip_serializing_if = "is_normal")]
    pub blend: Composite,
    /// Whether it is drawn; true unless set.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visible: bool,
    /// Whether it is locked against changes of its content, mask, opacity and blend; false
    /// unless set.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Its mask, in the space of the picture; none for none (the whole layer shows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
}

impl Layer {
    /// A layer `id` of `content` with nothing else set: no name, opaque, Normal, shown, not
    /// locked and with no mask.
    #[must_use]
    pub fn new(id: impl Into<Id>, content: LayerContent) -> Self {
        Self {
            id: id.into(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: Composite::Normal,
            visible: true,
            locked: false,
            mask: None,
        }
    }

    /// The grade layer, as a stack is made with it: shown.
    #[must_use]
    pub fn grade() -> Self {
        Self::new(GRADE_LAYER, LayerContent::Grade)
    }
}

/// What a layer is, written with its `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[allow(
    clippy::large_enum_variant,
    reason = "a layer is read, checked and let go"
)]
pub enum LayerContent {
    /// The version's grade (`Look.grade`: the Photo tab and the Color page), exactly one in a
    /// stack.
    Grade,
    /// Pixels painted or pasted: a set of `rgba16f` tiles, premultiplied, linear Rec.2020, of any
    /// size, placed on the picture by `transform` (layer pixels to picture pixels; the identity,
    /// not written, for none). `retouch` marks the layer that the retouching tools paint into;
    /// `generated` that a generative model painted into it, which merging and flattening keep.
    Pixel {
        /// The set of its tiles.
        pixels: Hash,
        /// Where its pixels lie on the picture.
        #[serde(default, skip_serializing_if = "Affine::is_identity")]
        transform: Affine,
        /// Whether it is the layer that the retouching tools paint into.
        #[serde(default, skip_serializing_if = "is_false")]
        retouch: bool,
        /// Whether a generative model painted into it.
        #[serde(default, skip_serializing_if = "is_false")]
        generated: bool,
    },
    /// An adjustment: a grade (usually of one node) done to what is below it, edited as the grade
    /// of [`crate::grade::Target::Layer`]. No keys, no tracked window; a node of the Photo tab
    /// may be its first.
    Adjust {
        /// Its grade.
        grade: Grade,
    },
    /// Skin smoothing by frequency separation, done to what is below it where its mask lets it.
    Smooth(Smooth),
    /// A liquify layer: a displacement field (an `rg16f` set of cells of [`FIELD_CELL`] picture
    /// pixels) that warps what is below it; and the mask of what its tools may not move (`r8`,
    /// of the same cells), or none.
    Liquify {
        /// Its field.
        field: Hash,
        /// What its tools may not move.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        freeze: Option<Hash>,
    },
    /// The beauty items ([`crate::beauty::Beauty`]).
    Beauty(Box<crate::beauty::Beauty>),
    /// The automatic reshaping ([`crate::beauty::Reshape`]).
    Reshape(Box<crate::beauty::Reshape>),
}

impl LayerContent {
    /// The name of its kind, as it is written.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Grade => "grade",
            Self::Pixel { .. } => "pixel",
            Self::Adjust { .. } => "adjust",
            Self::Smooth(_) => "smooth",
            Self::Liquify { .. } => "liquify",
            Self::Beauty(_) => "beauty",
            Self::Reshape(_) => "reshape",
        }
    }

    /// Whether it warps what is below it: a liquify or a reshape layer.
    #[must_use]
    pub fn is_warp(&self) -> bool {
        matches!(self, Self::Liquify { .. } | Self::Reshape(_))
    }

    /// The analysis of a beauty or reshape layer, where it has one.
    #[must_use]
    pub fn analysis(&self) -> Option<&Hash> {
        match self {
            Self::Beauty(beauty) => beauty.analysis.as_ref(),
            Self::Reshape(reshape) => reshape.analysis.as_ref(),
            _ => None,
        }
    }

    /// It with the analysis of a beauty or reshape layer set to `analysis`; of any other kind, as
    /// it is.
    #[must_use]
    pub fn with_analysis(&self, analysis: Option<Hash>) -> LayerContent {
        let mut made = self.clone();
        match &mut made {
            Self::Beauty(beauty) => beauty.analysis = analysis,
            Self::Reshape(reshape) => reshape.analysis = analysis,
            _ => {}
        }
        made
    }
}

/// An affine map `[a, b, c, d, e, f]`: x' = a·x + c·y + e, y' = b·x + d·y + f.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Affine(pub [f64; 6]);

impl Default for Affine {
    /// The identity.
    fn default() -> Self {
        Affine::IDENTITY
    }
}

#[allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "the six coefficients are named as the formula of the map names them"
)]
impl Affine {
    /// The map that moves nothing.
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// Whether it is the identity, to the bit.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        *self == Affine::IDENTITY
    }

    /// Where it takes `point`.
    #[must_use]
    pub fn apply(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// The map that takes back what it does; none where its determinant is less than 1e-9 either
    /// way.
    #[must_use]
    pub fn inverse(&self) -> Option<Affine> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < SINGULAR {
            return None;
        }
        Some(Affine([
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * f - d * e) / det,
            (b * e - a * f) / det,
        ]))
    }

    /// It, and then `after`: the map that does it first and `after` to where it took a point.
    #[must_use]
    pub fn then(&self, after: &Affine) -> Affine {
        let [a, b, c, d, e, f] = self.0;
        let [p, q, r, s, t, u] = after.0;
        Affine([
            p * a + r * b,
            q * a + s * b,
            p * c + r * d,
            q * c + s * d,
            p * e + r * f + t,
            q * e + s * f + u,
        ])
    }

    /// Check that it is of finite coefficients, each at most [`MOST_TRANSFORM`] either way, and
    /// of a determinant of 1e-6 at least either way.
    ///
    /// # Errors
    /// It is not (`out_of_range`, `layer_transform`).
    pub fn check(&self) -> Result<(), OpError> {
        let [a, b, c, d, _, _] = self.0;
        let within = self
            .0
            .iter()
            .all(|value| value.is_finite() && value.abs() <= MOST_TRANSFORM);
        let det = a * d - b * c;
        if within && det.is_finite() && det.abs() >= LEAST_DETERMINANT {
            Ok(())
        } else {
            Err(range("layer_transform"))
        }
    }
}

/// A mask: an `r8` set of cell 1 of the picture's size, in the pixels of the picture (it does not
/// move with a pixel layer's transform), 255 showing the layer. One that is not `enabled` draws
/// the layer as if it had none. Any layer but the grade layer may have one; of a warp (liquify,
/// reshape) it scales the displacement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    /// The set of its tiles.
    pub pixels: Hash,
    /// Whether it masks the layer; true unless set.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

/// What is selected of the picture of a version: an `r8` set of cell 1 of the picture's size, 255
/// selected, in the pixels of the picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    /// The set of its tiles.
    pub mask: Hash,
}

/// Skin smoothing by frequency separation: `strength` from 0 to 1, how much of the middle
/// frequencies is taken away; `texture` from 0 to 1, how much of the fine texture is kept (1 keeps
/// all of it); `radius` from 0.5 to 500 pixels of the picture, the reach of the low pass (the fine
/// scale is a fifth of it, one pixel at least).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Smooth {
    /// How much of the middle frequencies is taken away.
    pub strength: f64,
    /// How much of the fine texture is kept.
    pub texture: f64,
    /// The reach of the low pass, in pixels of the picture.
    pub radius: f64,
}

impl Smooth {
    /// The least and the most of its radius, in pixels of the picture.
    pub const RADIUS: (f64, f64) = (0.5, 500.0);

    /// Check that each of its settings is a finite number within its bounds.
    ///
    /// # Errors
    /// One is not (`out_of_range`, `smooth`).
    pub fn check(&self) -> Result<(), OpError> {
        let ok = within(self.strength, 0.0, 1.0)
            && within(self.texture, 0.0, 1.0)
            && within(self.radius, Self::RADIUS.0, Self::RADIUS.1);
        if ok {
            Ok(())
        } else {
            Err(range("smooth"))
        }
    }
}

/// What a hash that an operation names must be, by the place that it is in: `Pixel` (an
/// `rgba16f` set of cell 1, of any size), `Mask` (an `r8` set of cell 1 of the picture's size: a
/// mask or a selection), `Field` (an `rg16f` set of cell [`FIELD_CELL`]), `Freeze` (an `r8` set of
/// cell [`FIELD_CELL`]) or `Analysis` (an analysis, [`crate::photo_analysis`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// The tiles of a pixel layer.
    Pixel,
    /// A mask, or a selection.
    Mask,
    /// The field of a liquify layer.
    Field,
    /// The freeze mask of a liquify layer.
    Freeze,
    /// The analysis of a beauty or reshape layer.
    Analysis,
}

/// The place of the grade layer in `layers`; none for an empty stack.
#[must_use]
pub fn grade_index(layers: &[Layer]) -> Option<usize> {
    layers
        .iter()
        .position(|layer| matches!(layer.content, LayerContent::Grade))
}

/// The layer `id` of `layers`, with its place.
#[must_use]
pub fn find<'a>(layers: &'a [Layer], id: &str) -> Option<(usize, &'a Layer)> {
    layers.iter().enumerate().find(|(_, layer)| layer.id == id)
}

/// Every hash that `look` names: of its layers' contents and masks and of its selection (not of
/// the sets and analyses that those name, which the engine follows).
#[must_use]
pub fn hashes(look: &Look) -> Vec<&Hash> {
    let mut found = vec![];
    of_look(look, &mut found);
    found.into_iter().map(|(hash, _)| hash).collect()
}

/// The ids of `look` that [`Project::validate`] counts among the ids of the engine's shape: those
/// of its layers (the grade layer's, `grade`, is of no such shape).
pub fn engine_ids(look: &Look) -> impl Iterator<Item = &Id> {
    look.layers.iter().map(|layer| &layer.id)
}

/// The grades of the adjustment layers of `look`.
pub fn adjust_grades(look: &Look) -> impl Iterator<Item = &Grade> {
    look.layers.iter().filter_map(|layer| match &layer.content {
        LayerContent::Adjust { grade } => Some(grade),
        _ => None,
    })
}

/// The grades of the adjustment layers of `look`, to be changed (to put their links in order).
pub fn adjust_grades_mut(look: &mut Look) -> impl Iterator<Item = &mut Grade> {
    look.layers
        .iter_mut()
        .filter_map(|layer| match &mut layer.content {
            LayerContent::Adjust { grade } => Some(grade),
            _ => None,
        })
}

/// The rows that the grown picture of `look` is taller than its picture, at the bottom of its
/// upright picture: the [`crate::beauty::Reshape::grow`] of its reshape layer whether or not that
/// layer is shown (so that hiding it never refuses a crop), 0 without one.
#[must_use]
pub fn growth(look: &Look) -> u32 {
    look.layers
        .iter()
        .find_map(|layer| match &layer.content {
            LayerContent::Reshape(reshape) => Some(reshape.grow()),
            _ => None,
        })
        .unwrap_or(0)
}

/// Whether `look` has a layer that is not the grade layer, or a selection: what is of the size of
/// the picture of the still that it starts from, which then may not be set to another.
#[must_use]
pub fn tied_to_picture(look: &Look) -> bool {
    look.selection.is_some()
        || look
            .layers
            .iter()
            .any(|layer| !matches!(layer.content, LayerContent::Grade))
}

/// Check a stack: empty; or exactly one grade layer, `grade`, opaque, Normal, with no mask and not
/// locked, and at most [`MOST_LAYERS`] others, none of them named `grade`, each with an id of its
/// own, each as [`check_layer`] has it; only pixel layers above the grade layer; and at most one
/// beauty and one reshape layer.
///
/// # Errors
/// It is not so (`out_of_range`: `layer_kind`, also for another layer named `grade`, `layers`,
/// `layer_above_grade`, `layer_unique`, or as [`check_layer`] refuses a layer; `taken`, `layer`,
/// for an id held twice; `no_id` or `dollar` for an id that no layer may have).
pub fn check_stack(layers: &[Layer]) -> Result<(), OpError> {
    if layers.is_empty() {
        return Ok(());
    }
    let mut grades = layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| matches!(layer.content, LayerContent::Grade));
    let (Some((at, grade)), None) = (grades.next(), grades.next()) else {
        return Err(range("layer_kind"));
    };
    let plain = grade.id == GRADE_LAYER
        && is_one(&grade.opacity)
        && grade.blend == Composite::Normal
        && grade.mask.is_none()
        && !grade.locked;
    if !plain {
        return Err(range("layer_kind"));
    }
    check_label(&grade.name)?;
    if layers.len() - 1 > MOST_LAYERS {
        return Err(range("layers"));
    }
    // The grade layer alone is named so.
    let named_grade = layers
        .iter()
        .enumerate()
        .any(|(place, layer)| place != at && layer.id == GRADE_LAYER);
    if named_grade {
        return Err(range("layer_kind"));
    }
    let mut ids = HashSet::new();
    for layer in layers {
        if layer.id.is_empty() {
            return Err(OpError::NoId);
        }
        if layer.id.starts_with('$') {
            return Err(OpError::Dollar {
                id: layer.id.clone(),
            });
        }
        if !ids.insert(layer.id.as_str()) {
            return Err(OpError::Taken {
                what: "layer",
                id: layer.id.clone(),
            });
        }
    }
    for (place, layer) in layers.iter().enumerate() {
        if place != at {
            check_layer(layer)?;
        }
    }
    let above = &layers[at + 1..];
    if !above
        .iter()
        .all(|layer| matches!(layer.content, LayerContent::Pixel { .. }))
    {
        return Err(range("layer_above_grade"));
    }
    let count = |kind: &str| {
        layers
            .iter()
            .filter(|layer| layer.content.kind() == kind)
            .count()
    };
    if count("beauty") > 1 || count("reshape") > 1 {
        return Err(range("layer_unique"));
    }
    Ok(())
}

/// Check one layer that is not the grade layer, but for its id: its name, of at most
/// [`crate::grade::LONGEST_LABEL`] characters; its opacity, a finite number from 0 to 1; the hash
/// of its mask; and its content: the hash and the transform of a pixel layer, the grade of an
/// adjustment layer (whose node of the Photo tab, where it has one, is its first), the settings of
/// smoothing, the hashes of a liquify layer, and the settings of a beauty or reshape layer.
///
/// # Errors
/// It is not so (`out_of_range`: `label`, `layer_opacity`, `hash`, `layer_transform`, `smooth`,
/// `beauty`, `reshape`, `layer_kind` for the grade layer's content, or as a grade of a photo is
/// refused).
pub fn check_layer(layer: &Layer) -> Result<(), OpError> {
    check_label(&layer.name)?;
    if !within(layer.opacity, 0.0, 1.0) {
        return Err(range("layer_opacity"));
    }
    if let Some(mask) = &layer.mask {
        mask.pixels.check()?;
    }
    match &layer.content {
        LayerContent::Grade => Err(range("layer_kind")),
        LayerContent::Pixel {
            pixels, transform, ..
        } => {
            pixels.check()?;
            transform.check()
        }
        LayerContent::Adjust { grade } => {
            grade.check()?;
            crate::photo::check_grade(grade)
        }
        LayerContent::Smooth(smooth) => smooth.check(),
        LayerContent::Liquify { field, freeze } => {
            field.check()?;
            freeze.as_ref().map_or(Ok(()), Hash::check)
        }
        LayerContent::Beauty(beauty) => beauty.check(),
        LayerContent::Reshape(reshape) => reshape.check(),
    }
}

/// The grade of the adjustment layer `layer` of the current version of photo `photo`: what
/// [`crate::grade::Target::Layer`] names, for the model's own operations and for the engine
/// where it reads grades itself.
///
/// # Errors
/// The photo is not there (`missing`, `photo`), has no current version (`out_of_range`,
/// `versions`), has no such layer there (`missing`, `layer`), or the layer is not an adjustment
/// layer (`out_of_range`, `layer_grade`).
pub fn adjust_grade<'a>(
    project: &'a Project,
    photo: &str,
    layer: &str,
) -> Result<&'a Grade, OpError> {
    let look = project
        .photos
        .iter()
        .find(|p| p.id == photo)
        .ok_or_else(|| missing("photo", photo))?
        .current()
        .ok_or(range("versions"))?;
    let (_, found) = find(&look.layers, layer).ok_or_else(|| missing("layer", layer))?;
    match &found.content {
        LayerContent::Adjust { grade } => Ok(grade),
        _ => Err(range("layer_grade")),
    }
}

/// Whether a visible warp (a liquify or a reshape layer, whose legs too) lies above the layer
/// `layer` of the current version of photo `photo`: what that layer makes of the picture is then
/// moved by a map that is not affine, so its windows do not lie on the picture shown where the
/// upright picture places them. False where there is no such photo, version or layer.
#[must_use]
pub fn warped_above(project: &Project, photo: &str, layer: &str) -> bool {
    let Some(look) = project
        .photos
        .iter()
        .find(|p| p.id == photo)
        .and_then(|p| p.current())
    else {
        return false;
    };
    find(&look.layers, layer).is_some_and(|(at, _)| {
        look.layers[at + 1..]
            .iter()
            .any(|above| above.visible && above.content.is_warp())
    })
}

/// [`adjust_grade`], to be changed: refused where the layer is locked.
///
/// # Errors
/// As [`adjust_grade`]; and the layer is locked (`out_of_range`, `layer_locked`).
pub(crate) fn adjust_grade_mut<'a>(
    project: &'a mut Project,
    photo: &str,
    layer: &str,
) -> Result<&'a mut Grade, OpError> {
    let look = project
        .photos
        .iter_mut()
        .find(|p| p.id == photo)
        .ok_or_else(|| missing("photo", photo))?
        .current_mut()
        .ok_or(range("versions"))?;
    let found = look
        .layers
        .iter_mut()
        .find(|each| each.id == layer)
        .ok_or_else(|| missing("layer", layer))?;
    if !matches!(found.content, LayerContent::Adjust { .. }) {
        return Err(range("layer_grade"));
    }
    if found.locked {
        return Err(range("layer_locked"));
    }
    match &mut found.content {
        LayerContent::Adjust { grade } => Ok(grade),
        _ => Err(range("layer_grade")),
    }
}

/// Every hash that `op` names of what the engine checks before a client's transaction is applied,
/// each with what its place needs: of the layer of `add_layer`, of the content and the mask of
/// `set_layer`, of the selection of `set_photo_selection`, and of each look that an operation
/// carries whole (`add_version`, `add_photos`, which are also the inverses that carry looks).
#[must_use]
pub fn hashes_of_op(op: &Op) -> Vec<(&Hash, Needs)> {
    let mut found = vec![];
    match op {
        Op::AddLayer { layer, .. } => of_layer(layer, &mut found),
        Op::SetLayer { mask, content, .. } => {
            if let Some(content) = content {
                of_content(content, &mut found);
            }
            if let Some(Some(mask)) = mask {
                found.push((&mask.pixels, Needs::Mask));
            }
        }
        Op::SetPhotoSelection {
            selection: Some(selection),
            ..
        } => found.push((&selection.mask, Needs::Mask)),
        Op::AddVersion {
            look: Some(look), ..
        } => of_look(look, &mut found),
        Op::AddPhotos { photos } => {
            for look in photos.iter().flat_map(|placed| &placed.photo.versions) {
                of_look(look, &mut found);
            }
        }
        _ => {}
    }
    found
}

/// The hashes of the layers of `look`, then of its selection.
fn of_look<'a>(look: &'a Look, found: &mut Vec<(&'a Hash, Needs)>) {
    for layer in &look.layers {
        of_layer(layer, found);
    }
    if let Some(selection) = &look.selection {
        found.push((&selection.mask, Needs::Mask));
    }
}

/// The hashes of the content of `layer`, then of its mask.
fn of_layer<'a>(layer: &'a Layer, found: &mut Vec<(&'a Hash, Needs)>) {
    of_content(&layer.content, found);
    if let Some(mask) = &layer.mask {
        found.push((&mask.pixels, Needs::Mask));
    }
}

/// The hashes of a content of a layer.
fn of_content<'a>(content: &'a LayerContent, found: &mut Vec<(&'a Hash, Needs)>) {
    match content {
        LayerContent::Pixel { pixels, .. } => found.push((pixels, Needs::Pixel)),
        LayerContent::Liquify { field, freeze } => {
            found.push((field, Needs::Field));
            if let Some(freeze) = freeze {
                found.push((freeze, Needs::Freeze));
            }
        }
        LayerContent::Beauty(beauty) => {
            if let Some(analysis) = &beauty.analysis {
                found.push((analysis, Needs::Analysis));
            }
        }
        LayerContent::Reshape(reshape) => {
            if let Some(analysis) = &reshape.analysis {
                found.push((analysis, Needs::Analysis));
            }
        }
        LayerContent::Grade | LayerContent::Adjust { .. } | LayerContent::Smooth(_) => {}
    }
}

/// Where a layer of `content` goes in `layers`, a stack that holds the grade layer, where it is
/// added without a place: a pixel layer of the retouching tools directly below the lowest warp
/// (liquify or reshape) below the grade layer, or directly below the grade layer where there is
/// none; the other pixel, adjustment, smoothing and liquify layers directly below the grade
/// layer. Beauty and reshape go above the topmost visible full-opacity normal pixel
/// layer below the grade with no mask, transform or retouch, or at the bottom
/// without one. Reshape also goes above any existing beauty layer.
#[must_use]
pub fn placement(layers: &[Layer], content: &LayerContent) -> usize {
    let grade = grade_index(layers).unwrap_or(layers.len());
    let base = || {
        layers[..grade]
            .iter()
            .rposition(|layer| {
                layer.visible && layer.mask.is_none() && layer.blend == Composite::Normal
                    && layer.opacity >= 1.0
                    && matches!(&layer.content, LayerContent::Pixel { retouch: false, transform, .. }
                        if transform.is_identity())
            })
            .map_or(0, |at| at + 1)
    };
    match content {
        LayerContent::Pixel { retouch: true, .. } => layers[..grade]
            .iter()
            .position(|layer| layer.content.is_warp())
            .unwrap_or(grade),
        LayerContent::Beauty(_) => base(),
        LayerContent::Reshape(_) => layers
            .iter()
            .position(|layer| matches!(layer.content, LayerContent::Beauty(_)))
            .map_or_else(base, |at| base().max(at + 1)),
        LayerContent::Grade
        | LayerContent::Pixel { .. }
        | LayerContent::Adjust { .. }
        | LayerContent::Smooth(_)
        | LayerContent::Liquify { .. } => grade,
    }
}

/// Whether `value` is a finite number from `low` to `high`.
fn within(value: f64, low: f64, high: f64) -> bool {
    value.is_finite() && (low..=high).contains(&value)
}

fn range(what: &'static str) -> OpError {
    OpError::OutOfRange { what }
}

fn missing(what: &'static str, id: &str) -> OpError {
    OpError::Missing {
        what,
        id: id.into(),
    }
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

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_normal(value: &Composite) -> bool {
    *value == Composite::Normal
}

fn yes() -> bool {
    true
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_true(value: &bool) -> bool {
    *value
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_affine_map_applied_after_its_inverse_moves_nothing() {
        let map = Affine([2.0, 0.5, -1.0, 3.0, 10.0, -4.0]);
        let back = map.inverse().unwrap();
        let (x, y) = back.apply(map.apply((7.0, -2.5)));
        assert!((x - 7.0).abs() < 1e-9 && (y + 2.5).abs() < 1e-9, "{x} {y}");
        let both = map.then(&back);
        for (got, want) in both.0.iter().zip(Affine::IDENTITY.0) {
            assert!((got - want).abs() < 1e-12, "{both:?}");
        }
        assert_eq!(Affine([1.0, 2.0, 2.0, 4.0, 0.0, 0.0]).inverse(), None);
    }

    #[test]
    fn a_map_done_then_another_is_the_second_applied_to_what_the_first_gave() {
        let first = Affine([1.0, 0.0, 0.0, 1.0, 5.0, 0.0]);
        let second = Affine([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]);
        let point = (2.0, 3.0);
        assert_eq!(
            first.then(&second).apply(point),
            second.apply(first.apply(point))
        );
    }
}
