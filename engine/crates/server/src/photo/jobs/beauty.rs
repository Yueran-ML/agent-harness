//! One-click beauty (photo spec §13.6, BE4): the job `beauty` `{style, strength?, deform?,
//! faces?}` analyses the current version of a photo where it is not analysed yet
//! (`crate::photo::analysis::ensure`), then sets in one step:
//!
//! - its beauty layer, made where it has none (at the bottom of its stack), of the items of the
//!   style at the strength (`Beauty::styled`; where it had a layer, `Beauty::restyled`, which keeps
//!   the items set by hand, its faces' own values and its spots), of the analysis, with the spots
//!   that the style's blemishes find on its faces (`clavilux_retouch::blemish::find`), those near
//!   a spot taken away by hand, or near one it heals already, left out;
//! - where `deform` (true unless given) and the style reshapes the face at that strength, its
//!   reshape layer likewise (`Reshape::styled`, of the face alone: the body and the legs 0), of the
//!   analysis, with the band of the legs and the person of `band_of` (the largest person, or the
//!   one that the layer names) where the layer has no band yet, so that a later drag of the legs
//!   needs nothing more.
//!
//! `faces` names the faces that it is done to: the others of the analysis are turned off in both
//! layers (each face's own values kept); where it is left out, the faces are as the layers have
//! them. A layer that is locked fails the job (`layer_locked`), and so does a photo that changed
//! while it ran (`stale`, by the check that the framework runs before it applies the change).
//!
//! Its result is `{layers, faces: [{face, items}]}`: the ids of the layers that it set (a layer
//! that it makes is named `$beauty` or `$reshape` in its change, which the framework of jobs
//! answers as the id that the engine gave it), and for each face of the analysis what it is given:
//! `smoothing`, `brighten`, `eyes`, `teeth` (where its mouth is open) and `blemishes` (where it has
//! spots) of the beauty layer, and `reshape_eyes`, `reshape_face` and `reshape_chin` of the
//! reshape layer (of a subject, or of every face with `all_faces`, wide and turned little enough,
//! as the reshapers gate a face).
//!
//! The blemishes are looked for in the composite below the beauty layer (the background alone
//! where it has none, since one is made at the bottom), face by face, at the finest level of the
//! pyramid where the face is at most [`SEARCH_WIDEST`] pixels wide.

use std::sync::Arc;

use clavilux_model::beauty::{Beauty, Blemishes, FaceBeauty, FaceShape, Reshape, Spot, Style};
use clavilux_model::layers::{Hash, Layer, LayerContent};
use clavilux_model::photo_analysis::{band_of, Analysis, Face};
use clavilux_model::{Look, Project};
use clavilux_retouch::{blemish, oklab};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::stack::beauty::{self as stacked, Placing, Values, LEAST_FACE};
use crate::photo::stack::{self, StackParts};
use crate::rpc::Fault;

/// The widest that a face is when its blemishes are looked for, in pixels of the level read.
pub const SEARCH_WIDEST: f64 = 768.0;

/// The most spots that a beauty layer heals (the model's bound of `spots`).
const MOST_SPOTS: usize = 10_000;

/// The names, for one transaction, of a beauty layer and of a reshape layer that the job makes
/// (`server/src/names.rs`): the result names the layer by it, and is answered with its id.
const BEAUTY_NAMED: &str = "$beauty";
const RESHAPE_NAMED: &str = "$reshape";

/// The narrowest face (picture pixels) that the reshapers deform: below it their gate is 0
/// (`smoothstep(64, 160, F)`, §13.3).
const LEAST_RESHAPED: f64 = 64.0;

/// The most a face may be turned to be reshaped, to be slimmed, and tilted for its chin, in
/// degrees (§13.3, §13.4.2, §13.4.3).
const MOST_YAW: f64 = 45.0;
const MOST_SLIMMED_YAW: f64 = 30.0;
const MOST_CHIN_PITCH: f64 = 20.0;

/// What the job is asked.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The kind of the job, where its fields are given with it.
    #[serde(default, rename = "kind")]
    _kind: Option<String>,
    style: Style,
    /// T, from 0 to 1.
    #[serde(default = "one")]
    strength: f64,
    /// Whether the face is reshaped too.
    #[serde(default = "yes")]
    deform: bool,
    /// The faces that it is done to, by their ids in the analysis; every face where none.
    #[serde(default)]
    faces: Option<Vec<String>>,
}

fn one() -> f64 {
    1.0
}

fn yes() -> bool {
    true
}

impl Asked {
    /// What `params` asks.
    ///
    /// # Errors
    /// It is not what the job takes, or its strength is not from 0 to 1 (`params`).
    fn read(params: &Value) -> Result<Asked, JobFailure> {
        let asked =
            Asked::deserialize(params).map_err(|error| failure("params", error.to_string()))?;
        if !(0.0..=1.0).contains(&asked.strength) {
            return Err(failure(
                "params",
                format!("a strength is from 0 to 1, not {}", asked.strength),
            ));
        }
        Ok(asked)
    }
}

/// One-click beauty on the current version of photo `photo` (§13.6 item 2).
///
/// # Errors
/// The params are not the job's (`params`); the analysis cannot be made (as `ensure` fails); the
/// job was cancelled (`cancelled`); there is no such photo (`missing`); a layer that it would
/// change is locked (`layer_locked`); the composite about a face cannot be drawn (`draw`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked = Asked::read(params)?;
    let (hash, analysis) = crate::photo::analysis::ensure(context, photo)?;
    stopped(context)?;
    let project = snapshot(context);
    let look = look_of(&project, photo)?.clone();
    let mut plan = plan(&look, &analysis, &hash, &asked)?;
    if plan.beauty.content.blemishes != Blemishes::Off {
        let found = {
            let search = Search {
                dark: plan.beauty.content.blemishes == Blemishes::RedAndDark,
                moles: plan.beauty.content.moles,
                faces: &plan.beauty.content.faces,
            };
            find_spots(
                context, &project, photo, &look, &analysis, plan.until, &search,
            )?
        };
        let spots = merged(
            &plan.beauty.content.spots,
            &found,
            &plan.beauty.content.rejected,
        );
        plan.beauty.content.spots = spots;
    }
    let result = plan.result(&analysis);
    let changes = plan.changes(photo, context.name.as_deref())?;
    Ok(JobOutcome {
        changes,
        check: unchanged(photo, look),
        result,
        unrecorded: false,
    })
}

/// A layer as the job sets it: its id where the version has it (none: it is made), what it was,
/// and what it is made.
#[derive(Clone, Debug, PartialEq)]
struct Planned<T> {
    layer: Option<String>,
    before: Option<T>,
    content: T,
}

/// What the job sets.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    beauty: Planned<Beauty>,
    reshape: Option<Planned<Reshape>>,
    /// The place of the beauty layer in the stack, what is below it (0 for one to be made, which
    /// goes at the bottom).
    until: usize,
}

/// The layers that `asked` makes of `look`, of the analysis `hash` (`analysis`), the spots not
/// found yet.
///
/// # Errors
/// A layer that it would change is locked (`layer_locked`).
fn plan(look: &Look, analysis: &Analysis, hash: &Hash, asked: &Asked) -> Result<Plan, JobFailure> {
    if let Some(ids) = &asked.faces {
        if let Some(id) = ids
            .iter()
            .find(|id| !analysis.faces.iter().any(|f| &f.id == *id))
        {
            let known: Vec<_> = analysis.faces.iter().map(|face| &face.id).collect();
            return Err(failure(
                "params",
                format!("unknown face {id}; available: {known:?}"),
            ));
        }
    }
    let found = beauty_layer(look);
    if found.is_some_and(|(_, layer, _)| !layer.visible) {
        return Err(failure("layer_hidden", "show the beauty layer first"));
    }
    if found.is_some_and(|(_, layer, _)| layer.locked) {
        return Err(locked("beauty"));
    }
    let fresh = found.map_or_else(
        || Beauty::styled(asked.style, asked.strength),
        |(_, _, beauty)| beauty.restyled(Some(asked.style), asked.strength),
    );
    let beauty = Planned {
        layer: found.map(|(_, layer, _)| layer.id.clone()),
        before: found.map(|(_, _, beauty)| beauty.clone()),
        content: Beauty {
            analysis: Some(hash.clone()),
            faces: beauty_faces(&fresh.faces, analysis, asked.faces.as_deref()),
            ..fresh
        },
    };
    let reshape = if asked.deform
        && (reshape_layer(look).is_some_and(|(_, _, reshape)| reshape.style.is_some())
            || shapes_the_face(asked.style, asked.strength))
    {
        Some(reshape_planned(look, analysis, hash, asked)?)
    } else {
        None
    };
    Ok(Plan {
        until: found.map_or_else(
            || {
                clavilux_model::layers::placement(
                    &look.layers,
                    &LayerContent::Beauty(Box::new(beauty.content.clone())),
                )
            },
            |(at, _, _)| at,
        ),
        beauty,
        reshape,
    })
}

/// The reshape layer that `asked` makes of `look`.
///
/// # Errors
/// The reshape layer is locked (`layer_locked`).
fn reshape_planned(
    look: &Look,
    analysis: &Analysis,
    hash: &Hash,
    asked: &Asked,
) -> Result<Planned<Reshape>, JobFailure> {
    let found = reshape_layer(look);
    if found.is_some_and(|(_, layer, _)| !layer.visible) {
        return Err(failure("layer_hidden", "show the reshape layer first"));
    }
    if found.is_some_and(|(_, layer, _)| layer.locked) {
        return Err(locked("reshape"));
    }
    let fresh = found.map_or_else(
        || Reshape::styled(asked.style, asked.strength),
        |(_, _, reshape)| reshape.restyled(Some(asked.style), asked.strength),
    );
    let (band, person) = if fresh.band.is_some() {
        (fresh.band, fresh.person.clone())
    } else {
        band_of(analysis, fresh.person.as_deref())
            .or_else(|| band_of(analysis, None))
            .map_or((None, None), |(band, person)| (Some(band), Some(person)))
    };
    Ok(Planned {
        layer: found.map(|(_, layer, _)| layer.id.clone()),
        before: found.map(|(_, _, reshape)| reshape.clone()),
        content: Reshape {
            analysis: Some(hash.clone()),
            band,
            person,
            faces: shape_faces(&fresh.faces, analysis, asked.faces.as_deref()),
            ..fresh
        },
    })
}

/// Whether `style` at `strength` reshapes the face at all.
fn shapes_the_face(style: Style, strength: f64) -> bool {
    let made = Reshape::styled(style, strength);
    made.eyes > 0.0 || made.face > 0.0
}

impl Plan {
    /// The operations that set its layers, each only where it changes something: the beauty
    /// layer's first, so that a reshape layer made with it goes right above it. A layer made is
    /// named `name` (the beauty layer; the reshape layer is named by its kind).
    ///
    /// # Errors
    /// A layer cannot be written as JSON (`params`).
    fn changes(&self, photo: &str, name: Option<&str>) -> Result<Vec<Value>, JobFailure> {
        let mut changes = Vec::new();
        if self.beauty.before.as_ref() != Some(&self.beauty.content) {
            let content = LayerContent::Beauty(Box::new(self.beauty.content.clone()));
            let layer = self.beauty.layer.as_deref();
            changes.push(change(photo, layer, BEAUTY_NAMED, &content, name)?);
        }
        if let Some(reshape) = &self.reshape {
            if reshape.before.as_ref() != Some(&reshape.content) {
                let content = LayerContent::Reshape(Box::new(reshape.content.clone()));
                let layer = reshape.layer.as_deref();
                changes.push(change(photo, layer, RESHAPE_NAMED, &content, None)?);
            }
        }
        Ok(changes)
    }

    /// What the job tells: the ids of the layers that it set (by their names where it makes
    /// them), and what each face of `analysis` is given.
    fn result(&self, analysis: &Analysis) -> Value {
        let mut layers = vec![self.beauty.layer.as_deref().unwrap_or(BEAUTY_NAMED)];
        if let Some(reshape) = &self.reshape {
            layers.push(reshape.layer.as_deref().unwrap_or(RESHAPE_NAMED));
        }
        let reshape = self.reshape.as_ref().map(|reshape| &reshape.content);
        let faces: Vec<Value> = analysis
            .faces
            .iter()
            .map(|face| {
                json!({
                    "face": face.id,
                    "items": items_of(face, &self.beauty.content, reshape),
                })
            })
            .collect();
        json!({"layers": layers, "faces": faces})
    }
}

/// What `face` is given of `beauty` and of `reshape`, by the names of the job's result.
#[must_use]
pub(super) fn items_of(
    face: &Face,
    beauty: &Beauty,
    reshape: Option<&Reshape>,
) -> Vec<&'static str> {
    let mut items = Vec::new();
    let values = Values::of(beauty, &face.id);
    if let Some(values) = values.filter(|_| face.width >= LEAST_FACE) {
        if values.smoothing > 0.0 {
            items.push("smoothing");
        }
        if values.brighten > 0.0 {
            items.push("brighten");
        }
        if values.eyes > 0.0 {
            items.push("eyes");
        }
        if values.teeth > 0.0 && stacked::open(face) {
            items.push("teeth");
        }
    }
    let spots = beauty
        .spots
        .iter()
        .any(|spot| stacked::on_face(face, [spot.x, spot.y]));
    if values.is_some() && spots {
        items.push("blemishes");
    }
    if let Some(reshape) = reshape {
        items.extend(reshaped_items(face, reshape));
    }
    items
}

/// What `face` is given of `reshape`: none where it is off, not reshaped (not a subject while
/// only subjects are), too narrow or turned too far.
fn reshaped_items(face: &Face, reshape: &Reshape) -> Vec<&'static str> {
    let own = reshape.faces.iter().find(|own| own.face == face.id);
    let gated = own.is_some_and(|own| own.off)
        || !(face.subject || reshape.all_faces)
        || face.width < LEAST_RESHAPED
        || face.yaw.abs() >= MOST_YAW;
    if gated {
        return Vec::new();
    }
    let mut items = Vec::new();
    if own.and_then(|own| own.eyes).unwrap_or(reshape.eyes) > 0.0 {
        items.push("reshape_eyes");
    }
    let slimmed = own.and_then(|own| own.face_slim).unwrap_or(reshape.face);
    if slimmed > 0.0 && face.yaw.abs() <= MOST_SLIMMED_YAW {
        items.push("reshape_face");
    }
    let chin = own.and_then(|own| own.chin).unwrap_or(reshape.chin);
    if chin.abs() > 0.0 && face.pitch.abs() <= MOST_CHIN_PITCH {
        items.push("reshape_chin");
    }
    items
}

/// The faces' own beauty values of a layer, with the faces of `analysis` that `chosen` leaves out
/// turned off and those it names turned on (their own values kept); as they are where none is
/// chosen.
fn beauty_faces(
    own: &[FaceBeauty],
    analysis: &Analysis,
    chosen: Option<&[String]>,
) -> Vec<FaceBeauty> {
    let Some(chosen) = chosen else {
        return own.to_vec();
    };
    let mut faces = own.to_vec();
    for face in &analysis.faces {
        let on = chosen.contains(&face.id);
        if let Some(own) = faces.iter_mut().find(|own| own.face == face.id) {
            own.off = !on;
        } else if !on {
            faces.push(FaceBeauty {
                face: face.id.clone(),
                off: true,
                smoothing: None,
                brighten: None,
                eyes: None,
                teeth: None,
            });
        }
    }
    faces.retain(|own| {
        own.off
            || own.smoothing.is_some()
            || own.brighten.is_some()
            || own.eyes.is_some()
            || own.teeth.is_some()
    });
    faces
}

/// The faces' own reshaping of a layer, as [`beauty_faces`] makes the beauty's.
fn shape_faces(
    own: &[FaceShape],
    analysis: &Analysis,
    chosen: Option<&[String]>,
) -> Vec<FaceShape> {
    let Some(chosen) = chosen else {
        return own.to_vec();
    };
    let mut faces = own.to_vec();
    for face in &analysis.faces {
        let on = chosen.contains(&face.id);
        if let Some(own) = faces.iter_mut().find(|own| own.face == face.id) {
            own.off = !on;
        } else if !on {
            faces.push(FaceShape {
                face: face.id.clone(),
                off: true,
                eyes: None,
                face_slim: None,
                chin: None,
            });
        }
    }
    faces.retain(|own| {
        own.off || own.eyes.is_some() || own.face_slim.is_some() || own.chin.is_some()
    });
    faces
}

/// The operation that sets a layer's content to `content`: `set_layer` of the layer `layer` of
/// the current version of `photo`, or `add_layer` of a new one given the id `made` (empty, or a
/// name of the transaction: its id made by the engine; its place the one of its kind, §3.11),
/// named `name` where one is given.
///
/// # Errors
/// The content cannot be written as JSON (`params`).
pub(super) fn change(
    photo: &str,
    layer: Option<&str>,
    made: &str,
    content: &LayerContent,
    name: Option<&str>,
) -> Result<Value, JobFailure> {
    let content =
        serde_json::to_value(content).map_err(|error| failure("params", error.to_string()))?;
    Ok(if let Some(id) = layer {
        json!({"op": "set_layer", "photo": photo, "layer": id, "content": content})
    } else {
        let mut layer = json!({"id": made, "content": content});
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            layer["name"] = json!(name);
        }
        json!({"op": "add_layer", "photo": photo, "layer": layer})
    })
}

/// The beauty layer of `look`: its place, the layer, and its settings.
#[must_use]
pub(super) fn beauty_layer(look: &Look) -> Option<(usize, &Layer, &Beauty)> {
    look.layers.iter().enumerate().find_map(|(at, layer)| {
        if let LayerContent::Beauty(beauty) = &layer.content {
            Some((at, layer, &**beauty))
        } else {
            None
        }
    })
}

/// The reshape layer of `look`: its place, the layer, and its settings.
#[must_use]
fn reshape_layer(look: &Look) -> Option<(usize, &Layer, &Reshape)> {
    look.layers.iter().enumerate().find_map(|(at, layer)| {
        if let LayerContent::Reshape(reshape) = &layer.content {
            Some((at, layer, &**reshape))
        } else {
            None
        }
    })
}

/// The current look of photo `photo` of `project`.
///
/// # Errors
/// There is no such photo, or it has no current version (`missing`).
pub(super) fn look_of<'p>(project: &'p Project, photo: &str) -> Result<&'p Look, JobFailure> {
    project
        .photos
        .iter()
        .find(|found| found.id == photo)
        .and_then(|found| found.current())
        .ok_or_else(|| {
            failure(
                "missing",
                format!("there is no photo {photo} with a current version"),
            )
        })
}

/// What a job's change is checked by before it is applied: the current look of `photo` is
/// `look`, as the job read it.
pub(super) fn unchanged(photo: &str, look: Look) -> Box<dyn Fn(&Project) -> bool + Send> {
    let photo = photo.to_owned();
    Box::new(move |project: &Project| look_of(project, &photo).is_ok_and(|now| *now == look))
}

/// The project as it is now.
pub(super) fn snapshot(context: &JobContext<'_>) -> Arc<Project> {
    context.parts.state.blocking_lock().snapshot()
}

/// A failure where the job was cancelled.
///
/// # Errors
/// It was cancelled (`cancelled`).
pub(super) fn stopped(context: &JobContext<'_>) -> Result<(), JobFailure> {
    if context.cancelled() {
        Err(failure("cancelled", "the job was cancelled"))
    } else {
        Ok(())
    }
}

/// A failure of `reason`.
pub(super) fn failure(reason: &'static str, message: impl Into<String>) -> JobFailure {
    JobFailure {
        reason,
        message: message.into(),
        result: None,
    }
}

/// The failure where the `kind` layer that a job would change is locked.
pub(super) fn locked(kind: &str) -> JobFailure {
    failure("layer_locked", format!("the {kind} layer is locked"))
}

/// How blemishes are looked for: the dark ones too or not, moles too or not, and the faces' own
/// values of the beauty layer (a face that is off is not searched).
pub(super) struct Search<'a> {
    pub dark: bool,
    pub moles: bool,
    pub faces: &'a [FaceBeauty],
}

impl Search<'_> {
    /// Whether face `face` is off.
    fn off(&self, face: &str) -> bool {
        self.faces.iter().any(|own| own.face == face && own.off)
    }
}

/// The blemishes of the faces of `analysis` that are wide enough and not off, in the composite
/// of the current version `look` of photo `photo` of `project` below its layer `until`, face by
/// face, each on the prober's drawer: picture pixels, the strongest of each face first.
///
/// # Errors
/// The job was cancelled (`cancelled`), or the composite about a face cannot be drawn (`draw`).
pub(super) fn find_spots(
    context: &mut JobContext<'_>,
    project: &Project,
    photo: &str,
    look: &Look,
    analysis: &Analysis,
    until: usize,
    search: &Search<'_>,
) -> Result<Vec<Spot>, JobFailure> {
    let parts = Arc::clone(&context.parts);
    let faces: Vec<&Face> = analysis
        .faces
        .iter()
        .filter(|face| face.width >= LEAST_FACE && !search.off(&face.id))
        .collect();
    let mut found = Vec::new();
    for (done, face) in faces.iter().enumerate() {
        stopped(context)?;
        (context.progress)("reading", share(done, faces.len()));
        let spots = parts
            .prober
            .with(|drawer| {
                let mut stack_parts = StackParts {
                    store: parts.pixels.as_ref(),
                    drawer,
                    project,
                    photo,
                    look,
                };
                spots_of(&mut stack_parts, analysis, face, until, search)
            })
            .map_err(|fault| failure("draw", fault.message))?;
        found.extend(spots);
    }
    Ok(found)
}

/// The blemishes of `face` in the composite below layer `until` of the stack of `parts`.
///
/// # Errors
/// The composite cannot be made.
fn spots_of(
    parts: &mut StackParts<'_>,
    analysis: &Analysis,
    face: &Face,
    until: usize,
    search: &Search<'_>,
) -> Result<Vec<Spot>, Fault> {
    let level = search_level(face.width);
    let picture = (analysis.picture[0], analysis.picture[1]);
    let Some(rect) = stacked::level_box(stacked::face_bounds(face), level, picture) else {
        return Ok(Vec::new());
    };
    let source = stack::composite_until(parts, until, rect, level)?;
    if rect.size() != Some((source.width, source.height)) {
        return Ok(Vec::new());
    }
    let placing = Placing {
        origin: (rect.x0, rect.y0),
        level,
    };
    let lab = oklab::of_premultiplied(&source);
    let skin = stacked::skin_mask(parts.store, analysis, face, &lab, placing);
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a width of a face in pixels"
    )]
    let width = placing.length(face.width) as f32;
    Ok(blemish::find(&lab, &skin, width, search.dark, search.moles)
        .iter()
        .map(|found| spot_of(found, placing))
        .collect())
}

/// A spot found in a plane placed by `placing`, in picture pixels.
fn spot_of(found: &blemish::Found, placing: Placing) -> Spot {
    let [x, y] = placing.picture_of([f64::from(found.x), f64::from(found.y)]);
    Spot {
        x,
        y,
        radius: f64::from(found.radius) / placing.scale(),
    }
}

/// The level that the blemishes of a face of width `width` (picture pixels) are looked for at:
/// the finest where it is at most [`SEARCH_WIDEST`] pixels wide.
fn search_level(width: f64) -> u32 {
    let mut level = 0;
    while level < 16 && width / f64::from(1_u32 << level) > SEARCH_WIDEST {
        level += 1;
    }
    level
}

/// The spots that a layer heals: `existing`, and each of `found` that lies near none of
/// `rejected` (taken away by hand, which a new search does not bring back) nor of those it heals
/// already, in their order, as many as a layer holds.
#[must_use]
pub(super) fn merged(existing: &[Spot], found: &[Spot], rejected: &[Spot]) -> Vec<Spot> {
    let mut spots = existing.to_vec();
    for spot in found {
        if spots.len() >= MOST_SPOTS {
            break;
        }
        let near =
            |other: &Spot| (spot.x - other.x).hypot(spot.y - other.y) < spot.radius + other.radius;
        if rejected.iter().any(near) || spots.iter().any(near) {
            continue;
        }
        spots.push(*spot);
    }
    spots
}

/// `done` of `of`, as a share from 0 to 1.
#[allow(clippy::cast_precision_loss, reason = "a count of faces")]
fn share(done: usize, of: usize) -> f64 {
    if of == 0 {
        1.0
    } else {
        done as f64 / of as f64
    }
}

#[cfg(test)]
mod tests {
    use clavilux_model::grade::Composite;
    use clavilux_model::photo_analysis::Person;

    use super::*;
    use crate::photo::stack::beauty::samples::{analysis, face, KEY};

    /// A layer `id` of `content`, shown, unlocked, of no mask.
    fn layer(id: &str, content: LayerContent) -> Layer {
        Layer {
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

    /// An analysis of two faces and of a person standing, its hips at row 1000 and its ankles at
    /// row 1800 of a picture of 1000 × 2000.
    fn analysed() -> Analysis {
        let mut made = analysis(
            (1000, 2000),
            vec![
                face("f1", [500.0, 300.0], 200.0),
                face("f2", [800.0, 400.0], 120.0),
            ],
        );
        let mut keypoints = vec![[0.0, 0.0, 0.0, 0.0]; 33];
        for (index, y) in [(23, 1000.0), (24, 1000.0), (27, 1800.0), (28, 1800.0)] {
            keypoints[index] = [500.0, y, 0.9, 0.9];
        }
        made.people = vec![Person {
            id: "b1".into(),
            score: 0.9,
            rect: [300.0, 150.0, 400.0, 1800.0],
            keypoints,
            mask: None,
        }];
        made
    }

    fn asked(params: &Value) -> Asked {
        Asked::read(params).unwrap()
    }

    fn hash() -> Hash {
        Hash(KEY.into())
    }

    #[test]
    fn the_job_reads_its_fields_with_or_without_its_kind() {
        let made = asked(&json!({"kind": "beauty", "style": "refined"}));
        assert_eq!(made.style, Style::Refined);
        assert!((made.strength - 1.0).abs() < 1e-12);
        assert!(made.deform);
        assert_eq!(made.faces, None);
        let made = asked(&json!({"style": "natural", "deform": false, "faces": ["f1"]}));
        assert!(!made.deform);
        assert_eq!(made.faces, Some(vec!["f1".to_owned()]));
        let refused = Asked::read(&json!({"style": "natural", "strength": 2.0})).unwrap_err();
        assert_eq!(refused.reason, "params");
        let refused = Asked::read(&json!({"style": "natural", "size": 2})).unwrap_err();
        assert_eq!(refused.reason, "params");
    }

    #[test]
    fn the_beauty_job_is_one_change_of_both_layers_and_its_reshape_layer_has_a_band() {
        let look = Look::new("v1");
        let analysis = analysed();
        let plan = plan(
            &look,
            &analysis,
            &hash(),
            &asked(&json!({"style": "natural"})),
        )
        .unwrap();
        let changes = plan.changes("p1", Some("Beauty")).unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0]["op"], "add_layer");
        assert_eq!(changes[0]["layer"]["id"], BEAUTY_NAMED);
        assert_eq!(changes[0]["layer"]["name"], "Beauty");
        assert_eq!(changes[0]["layer"]["content"]["kind"], "beauty");
        assert_eq!(changes[0]["layer"]["content"]["analysis"], KEY);
        assert_eq!(changes[1]["op"], "add_layer");
        assert_eq!(changes[1]["layer"]["id"], RESHAPE_NAMED);
        assert_eq!(changes[1]["layer"]["content"]["kind"], "reshape");
        assert_eq!(changes[1]["layer"]["content"]["body"], 0.0);
        assert_eq!(changes[1]["layer"]["content"]["legs"], 0.0);
        // The band from 0.1 of the legs below the hips to the ankles, and its person.
        assert_eq!(
            changes[1]["layer"]["content"]["band"],
            json!([1080.0, 1800.0])
        );
        assert_eq!(changes[1]["layer"]["content"]["person"], "b1");
        let result = plan.result(&analysis);
        assert_eq!(result["layers"], json!([BEAUTY_NAMED, RESHAPE_NAMED]));
        assert_eq!(result["faces"][0]["face"], "f1");
        assert_eq!(result["faces"][1]["face"], "f2");
        let items = result["faces"][0]["items"].as_array().unwrap();
        for item in [
            "smoothing",
            "brighten",
            "eyes",
            "teeth",
            "reshape_eyes",
            "reshape_face",
        ] {
            assert!(items.contains(&json!(item)), "{item} of {items:?}");
        }
    }

    #[test]
    fn without_deform_no_reshape_layer_is_made() {
        let look = Look::new("v1");
        let analysis = analysed();
        let params = json!({"style": "refined", "deform": false});
        let plan = plan(&look, &analysis, &hash(), &asked(&params)).unwrap();
        assert_eq!(plan.reshape, None);
        let changes = plan.changes("p1", None).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["layer"]["content"]["kind"], "beauty");
        assert_eq!(plan.result(&analysis)["layers"], json!([BEAUTY_NAMED]));
    }

    #[test]
    fn a_style_change_keeps_the_items_set_by_hand() {
        let own = Beauty {
            smoothing: 0.1,
            edited: vec![clavilux_model::beauty::BeautyItem::Smoothing],
            analysis: Some(hash()),
            ..Beauty::styled(Style::Natural, 1.0)
        };
        let mut look = Look::new("v1");
        look.layers = vec![
            layer("y4", LayerContent::Beauty(Box::new(own))),
            layer("grade", LayerContent::Grade),
        ];
        let analysis = analysed();
        let params = json!({"style": "refined", "deform": false});
        let plan = plan(&look, &analysis, &hash(), &asked(&params)).unwrap();
        let refined = Beauty::styled(Style::Refined, 1.0);
        assert!((plan.beauty.content.smoothing - 0.1).abs() < 1e-12);
        assert!((plan.beauty.content.brighten - refined.brighten).abs() < 1e-12);
        assert_eq!(plan.beauty.content.style, Some(Style::Refined));
        let changes = plan.changes("p1", None).unwrap();
        assert_eq!(changes[0]["op"], "set_layer");
        assert_eq!(changes[0]["layer"], "y4");
        assert_eq!(plan.result(&analysis)["layers"], json!(["y4"]));
    }

    #[test]
    fn the_faces_left_out_are_turned_off_in_both_layers() {
        let look = Look::new("v1");
        let analysis = analysed();
        let params = json!({"style": "natural", "faces": ["f1"]});
        let plan = plan(&look, &analysis, &hash(), &asked(&params)).unwrap();
        assert_eq!(plan.beauty.content.faces.len(), 1);
        assert_eq!(plan.beauty.content.faces[0].face, "f2");
        assert!(plan.beauty.content.faces[0].off);
        let reshape = plan.reshape.as_ref().unwrap();
        assert_eq!(reshape.content.faces.len(), 1);
        assert!(reshape.content.faces[0].off);
        let result = plan.result(&analysis);
        assert_eq!(result["faces"][1]["items"], json!([]));
    }

    #[test]
    fn a_locked_beauty_layer_refuses_the_job() {
        let mut beauty = layer(
            "y4",
            LayerContent::Beauty(Box::new(Beauty::styled(Style::Natural, 1.0))),
        );
        beauty.locked = true;
        let mut look = Look::new("v1");
        look.layers = vec![beauty, layer("grade", LayerContent::Grade)];
        let refused = plan(
            &look,
            &analysed(),
            &hash(),
            &asked(&json!({"style": "natural"})),
        )
        .unwrap_err();
        assert_eq!(refused.reason, "layer_locked");
    }

    #[test]
    fn a_band_set_already_is_kept() {
        let own = Reshape {
            legs: 0.5,
            band: Some([900.0, 1700.0]),
            person: Some("b1".into()),
            edited: vec![clavilux_model::beauty::ReshapeItem::Legs],
            ..Reshape::styled(Style::Natural, 1.0)
        };
        let mut look = Look::new("v1");
        look.layers = vec![
            layer("y5", LayerContent::Reshape(Box::new(own))),
            layer("grade", LayerContent::Grade),
        ];
        let plan = plan(
            &look,
            &analysed(),
            &hash(),
            &asked(&json!({"style": "refined"})),
        )
        .unwrap();
        let reshape = plan.reshape.unwrap();
        assert_eq!(reshape.layer.as_deref(), Some("y5"));
        assert_eq!(reshape.content.band, Some([900.0, 1700.0]));
        assert!((reshape.content.legs - 0.5).abs() < 1e-12);
    }

    #[test]
    fn a_face_is_looked_for_blemishes_at_most_768_pixels_wide() {
        assert_eq!(search_level(500.0), 0);
        assert_eq!(search_level(768.0), 0);
        assert_eq!(search_level(1000.0), 1);
        assert_eq!(search_level(3100.0), 3);
    }
}
