//! The operations on the layer stack of the current version of a photo, on what is selected of its
//! picture and on its effects (see [`crate::layers`] and [`crate::photo_effects`]).
//!
//! Each names the current version of a photo, as `set_photo_frame` does, and is checked whole
//! before anything is changed: the look as it would be is checked as a look of its photo is, its
//! stack and its frame (on the picture grown by the legs of its reshape layer) among the rest.
//!
//! - `add_layer` puts a layer at `index` in the layers as they are once it is in, or where a layer
//!   of its kind goes ([`crate::layers::placement`]); the first layer of a version makes its stack
//!   of it and the grade layer: `[layer, grade]`, or `[grade, layer]` for an `index` of 1. A layer
//!   added with an empty id is given `y` and a number from `next_id`; neither the grade layer nor
//!   a locked layer, which its inverse could not take away, is added. Its inverse is `remove_layer`
//!   of it, and it is given back as done with the id that it was given and the place it was put at.
//! - `remove_layer` takes a layer away that is neither the grade layer nor locked. Where the grade
//!   layer is left alone and shown, the stack is emptied, so that the look is as it was before it
//!   had layers; where it is hidden, it stays. Its inverse adds the layer back whole where it was,
//!   which makes the stack again where it was emptied.
//! - `set_layer` sets what is given of a layer: of the grade layer only whether it is shown; a
//!   content of its own kind, a beauty or reshape content of no analysis keeping the layer's own
//!   (which the engine puts in), and given back as done with it. A layer that is locked, and stays
//!   so, keeps its mask, opacity, blend and content, but for the analysis of a beauty or reshape
//!   layer: so the engine fills the analyses of locked layers in too, and a layer is unlocked and
//!   set in one change, or set and locked, and the inverse of a change is never refused for the
//!   lock.
//! - `move_layer` moves a layer, the grade layer too, to `index` among the layers without it.
//! - `set_photo_selection` and `set_photo_effects` set what is selected and the effects whole;
//!   effects of no group are kept as none.

use super::grade::check_ids;
use super::photo::{check_look, photo_at};
use super::{missing, place, range, swap, taken, Counter, Op, OpError};
use crate::grade::Composite;
use crate::layers::{find, placement, Layer, LayerContent, Mask, Selection, GRADE_LAYER};
use crate::photo::Look;
use crate::photo_effects::Effects;
use crate::project::Project;

/// The place of the photo `id` in the project, and a copy of its current look to be changed and
/// checked whole before it is put back.
fn current(project: &Project, id: &str) -> Result<(usize, Look), OpError> {
    let at = photo_at(project, id)?;
    let look = project.photos[at]
        .current()
        .ok_or(range("versions"))?
        .clone();
    Ok((at, look))
}

/// Put `look` in place of the current look of the photo at `at`, once it is checked as a look of
/// that photo ([`check_look`]).
fn put(project: &mut Project, at: usize, look: Look) -> Result<(), OpError> {
    check_look(project, &look, &project.photos[at].media)?;
    *project.photos[at].current_mut().ok_or(range("versions"))? = look;
    Ok(())
}

pub(super) fn add_layer(
    project: &mut Project,
    photo: &str,
    mut layer: Layer,
    index: Option<usize>,
) -> Result<Op, OpError> {
    let (at, mut look) = current(project, photo)?;
    if matches!(layer.content, LayerContent::Grade) || layer.id == GRADE_LAYER {
        return Err(range("layer_kind"));
    }
    // A layer is added unlocked: the inverse of adding a locked one, which takes it away, would
    // be refused.
    if layer.locked {
        return Err(range("layer_locked"));
    }
    let mut counter = Counter::of(project);
    if let LayerContent::Adjust { grade } = &mut layer.content {
        grade.sort_links();
        check_ids(&counter, grade)?;
    }
    if layer.id.is_empty() {
        layer.id = counter.make('y', |id| look.layers.iter().any(|held| held.id == id))?;
    } else if look.layers.iter().any(|held| held.id == layer.id) {
        return Err(taken("layer", &layer.id));
    } else {
        counter.check(&layer.id)?;
    }
    // The first layer makes the stack, of it and the grade layer.
    if look.layers.is_empty() {
        look.layers.push(Layer::grade());
    }
    let to = match index {
        Some(_) => place(index, look.layers.len())?,
        None => placement(&look.layers, &layer.content),
    };
    let id = layer.id.clone();
    look.layers.insert(to, layer);
    put(project, at, look)?;
    project.next_id = counter.next;
    Ok(Op::RemoveLayer {
        photo: photo.into(),
        layer: id,
    })
}

pub(super) fn remove_layer(project: &mut Project, photo: &str, id: &str) -> Result<Op, OpError> {
    if id == GRADE_LAYER {
        return Err(range("layer_kind"));
    }
    let (at, mut look) = current(project, photo)?;
    let (from, found) = find(&look.layers, id).ok_or_else(|| missing("layer", id))?;
    if found.locked {
        return Err(range("layer_locked"));
    }
    let layer = look.layers.remove(from);
    // The grade layer left alone and shown draws as no layers do: the look is written as it was
    // before it had any.
    let alone = matches!(
        look.layers.as_slice(),
        [only] if matches!(only.content, LayerContent::Grade) && only.visible
    );
    if alone {
        look.layers.clear();
    }
    put(project, at, look)?;
    Ok(Op::AddLayer {
        photo: photo.into(),
        layer,
        index: Some(from),
    })
}

/// What `set_layer` changes of a layer: each field that is given.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(super) struct LayerChange {
    pub(super) name: Option<String>,
    pub(super) opacity: Option<f64>,
    pub(super) blend: Option<Composite>,
    pub(super) visible: Option<bool>,
    pub(super) locked: Option<bool>,
    pub(super) mask: Option<Option<Mask>>,
    pub(super) content: Option<LayerContent>,
}

pub(super) fn set_layer(
    project: &mut Project,
    photo: &str,
    id: &str,
    change: LayerChange,
) -> Result<Op, OpError> {
    let LayerChange {
        name,
        opacity,
        blend,
        visible,
        locked,
        mask,
        mut content,
    } = change;
    let (at, mut look) = current(project, photo)?;
    if id == GRADE_LAYER && look.layers.is_empty() && visible.is_some() {
        look.layers.push(Layer::grade());
    }
    let (place_of, _) = find(&look.layers, id).ok_or_else(|| missing("layer", id))?;
    let old = look.layers[place_of].clone();
    // Of the grade layer, only whether it is shown is set.
    let more_than_shown = name.is_some()
        || opacity.is_some()
        || blend.is_some()
        || locked.is_some()
        || mask.is_some()
        || content.is_some();
    if matches!(old.content, LayerContent::Grade) && more_than_shown {
        return Err(range("layer_kind"));
    }
    if let Some(given) = &mut content {
        if given.kind() != old.content.kind() {
            return Err(range("layer_kind"));
        }
        // A beauty or reshape content of no analysis keeps the layer's own: a client whose copy
        // is behind never takes away what the engine put in.
        if given.analysis().is_none() && old.content.analysis().is_some() {
            *given = given.with_analysis(old.content.analysis().cloned());
        }
        if let LayerContent::Adjust { grade } = given {
            grade.sort_links();
            check_ids(&Counter::of(project), grade)?;
        }
    }
    let stays_locked = old.locked && locked.unwrap_or(old.locked);
    let content_changes = content
        .as_ref()
        .is_some_and(|given| given.with_analysis(old.content.analysis().cloned()) != old.content);
    if stays_locked && (mask.is_some() || opacity.is_some() || blend.is_some() || content_changes) {
        return Err(range("layer_locked"));
    }
    let inverse = Op::SetLayer {
        photo: photo.into(),
        layer: id.into(),
        name: name.as_ref().map(|_| old.name.clone()),
        opacity: opacity.map(|_| old.opacity),
        blend: blend.map(|_| old.blend),
        visible: visible.map(|_| old.visible),
        locked: locked.map(|_| old.locked),
        mask: mask.as_ref().map(|_| old.mask.clone()),
        content: content.as_ref().map(|_| old.content.clone()),
    };
    let layer = &mut look.layers[place_of];
    swap(&mut layer.name, name);
    swap(&mut layer.opacity, opacity);
    swap(&mut layer.blend, blend);
    swap(&mut layer.visible, visible);
    swap(&mut layer.locked, locked);
    swap(&mut layer.mask, mask);
    swap(&mut layer.content, content);
    if id == GRADE_LAYER && layer.visible && look.layers.len() == 1 {
        look.layers.clear();
    }
    put(project, at, look)?;
    Ok(inverse)
}

pub(super) fn move_layer(
    project: &mut Project,
    photo: &str,
    id: &str,
    index: usize,
) -> Result<Op, OpError> {
    let (at, mut look) = current(project, photo)?;
    let (from, _) = find(&look.layers, id).ok_or_else(|| missing("layer", id))?;
    let layer = look.layers.remove(from);
    let to = place(Some(index), look.layers.len())?;
    look.layers.insert(to, layer);
    put(project, at, look)?;
    Ok(Op::MoveLayer {
        photo: photo.into(),
        layer: id.into(),
        index: from,
    })
}

pub(super) fn set_photo_selection(
    project: &mut Project,
    photo: &str,
    selection: Option<Selection>,
) -> Result<Op, OpError> {
    let at = photo_at(project, photo)?;
    if let Some(selection) = &selection {
        selection.mask.check()?;
    }
    let look = project.photos[at].current_mut().ok_or(range("versions"))?;
    let old = std::mem::replace(&mut look.selection, selection);
    Ok(Op::SetPhotoSelection {
        photo: photo.into(),
        selection: old,
    })
}

pub(super) fn set_photo_effects(
    project: &mut Project,
    photo: &str,
    effects: Option<Effects>,
) -> Result<Op, OpError> {
    let at = photo_at(project, photo)?;
    let effects = effects.filter(|effects| !effects.is_empty());
    if let Some(effects) = &effects {
        effects.check()?;
    }
    let look = project.photos[at].current_mut().ok_or(range("versions"))?;
    let old = std::mem::replace(&mut look.effects, effects);
    Ok(Op::SetPhotoEffects {
        photo: photo.into(),
        effects: old,
    })
}

/// The layer `id` of the current version of photo `photo`.
fn layer_of<'a>(project: &'a Project, photo: &str, id: &str) -> Option<&'a Layer> {
    let at = photo_at(project, photo).ok()?;
    let look = project.photos[at].current()?;
    find(&look.layers, id).map(|(_, layer)| layer)
}

/// The `add_layer` that adds back what `inverse`, a `remove_layer`, takes away, as the layer is in
/// the project: with its id, at its place.
pub(super) fn added(project: &Project, inverse: &Op) -> Option<Op> {
    let Op::RemoveLayer { photo, layer } = inverse else {
        return None;
    };
    let at = photo_at(project, photo).ok()?;
    let look = project.photos[at].current()?;
    let (index, found) = find(&look.layers, layer)?;
    Some(Op::AddLayer {
        photo: photo.clone(),
        layer: found.clone(),
        index: Some(index),
    })
}

/// A `set_layer` or a `set_photo_effects` as it was done: the content given as it is in the
/// project after it (with the analysis that it kept, and the links of a grade in order); effects
/// of no group as none.
///
/// # Panics
/// If the layer that was set is not in the project, which would be a bug.
pub(super) fn done(project: &Project, op: Op) -> Op {
    match op {
        Op::SetLayer {
            photo,
            layer,
            name,
            opacity,
            blend,
            visible,
            locked,
            mask,
            content: Some(_),
        } => {
            let content = layer_of(project, &photo, &layer)
                .expect("a layer that was set is in the project")
                .content
                .clone();
            Op::SetLayer {
                photo,
                layer,
                name,
                opacity,
                blend,
                visible,
                locked,
                mask,
                content: Some(content),
            }
        }
        Op::SetPhotoEffects { photo, effects } => Op::SetPhotoEffects {
            photo,
            effects: effects.filter(|effects| !effects.is_empty()),
        },
        op => op,
    }
}
