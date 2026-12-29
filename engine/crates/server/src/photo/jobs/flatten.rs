//! The job `flatten` (photo spec §11): the layers shown below the grade layer put together with
//! the background into one pixel layer at the bottom of the stack, as Photoshop's Flatten Image.
//!
//! The new layer holds zone L whole (`stack::composite_complete` below the grade layer): the
//! picture that the version starts from and every layer shown below the grade layer, done as the
//! photo draws them, over all of the picture, square by square of 4096 of its pixels (the stack
//! reads as far about each square as its layers read), its tiles stored as each square is done.
//! It is named as whoever asked names it (`name`, in their language), else `Flattened`, and is
//! marked `generated` where a pixel layer put into it was. The layers put into it are taken away,
//! and the hidden ones below the grade layer with them unless `discard_hidden` is false; the
//! grade layer and those above it are kept as they are. A draw leaves out what cannot be read of a
//! layer; here it would be lost with the layer, so the job fails (`missing_pixels`) and changes
//! nothing.
//!
//! A reshape layer whose legs grow the picture (§6.7) is kept: what it does to the eyes, the face,
//! the chin and the body is put into the new layer, but the rows that its legs add are no bitmap
//! of the picture's size, and taking it away would change the photo's size and refuse a crop that
//! reaches into them. So a shown one is kept with its legs alone, and a hidden one as it is. A
//! reshape layer that moves nothing, its legs aside, adds nothing to the new layer: it is not put
//! together, and its analysis is not read.
//!
//! The outcome is one transaction (one step): the reshape layer kept with its legs alone where it
//! changes, the layers taken away, and the new layer added at the bottom, named `$flattened`,
//! which the result names it by (told with the id the engine gave it). A layer that it would
//! take away or change that is locked refuses the job. Before it is applied, its check holds the
//! project to what it read: the same version current, the grade layer where it was, the same
//! layers below it and the same picture below them (its media, camera raw and lens corrections);
//! else the job fails as stale.

use std::sync::Arc;

use clavilux_model::beauty::Reshape;
use clavilux_model::grade::{Composite, LONGEST_LABEL};
use clavilux_model::layers::{self, Affine, Hash, Layer, LayerContent};
use clavilux_model::{Look, Project};
use clavilux_pixels::{Format, Plane, Rect, Store, TileSet};
use serde_json::{json, Value};

use super::merge::{
    cancelled, cleaned, current, failed, failure, picture_of, pixels_failure, share_of, squares,
    whole, Lend, WRITING_SHARE,
};
use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::stack::{self, StackParts};
use crate::rpc::Fault;

/// The name of the layer that a flatten makes where whoever asked gives none.
const FLATTENED: &str = "Flattened";

/// The name that the transaction of a flatten gives the layer it makes: its result names the
/// layer so, and is told with the id that the engine gave it.
const MADE: &str = "$flattened";

/// What a flatten reads of the stack of the current version, and does to it.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    /// The place of the version among the photo's versions.
    version: usize,
    /// The place of the grade layer: the layers below it are put together.
    grade: usize,
    /// The layers taken away, by their ids, from the top down.
    removed: Vec<String>,
    /// The reshape layer kept for the rows that its legs add, by its id, and its content with its
    /// legs alone, where that is not its content already.
    legs: Option<(String, LayerContent)>,
    /// Whether a pixel layer put together was painted into by a generative model.
    generated: bool,
}

impl Plan {
    /// What flattening `look` (version `version`) does, its hidden layers below the grade layer
    /// taken away where `discard_hidden`.
    ///
    /// # Errors
    /// It has no layer shown below its grade layer (`nothing`), or a layer that would be taken
    /// away or changed is locked (`layer_locked`).
    fn of(look: &Look, version: usize, discard_hidden: bool) -> Result<Plan, JobFailure> {
        let nothing = || {
            failed(
                "nothing",
                "there is no layer shown below the grade layer to flatten",
            )
        };
        let grade = layers::grade_index(&look.layers).ok_or_else(nothing)?;
        let below = &look.layers[..grade];
        if !below.iter().any(|layer| layer.visible) {
            return Err(nothing());
        }
        let mut removed = Vec::new();
        let mut legs = None;
        for layer in below.iter().rev() {
            if let Some(reshape) = growing(layer) {
                let alone = LayerContent::Reshape(Box::new(legs_alone(reshape)));
                if layer.visible && alone != layer.content {
                    unlocked(layer)?;
                    legs = Some((layer.id.clone(), alone));
                }
                continue;
            }
            if layer.visible || discard_hidden {
                unlocked(layer)?;
                removed.push(layer.id.clone());
            }
        }
        let generated = below.iter().any(|layer| {
            layer.visible
                && matches!(
                    layer.content,
                    LayerContent::Pixel {
                        generated: true,
                        ..
                    }
                )
        });
        Ok(Plan {
            version,
            grade,
            removed,
            legs,
            generated,
        })
    }
}

/// The settings of `layer` where it is a reshape layer whose legs grow the picture (§6.7).
fn growing(layer: &Layer) -> Option<&Reshape> {
    match &layer.content {
        LayerContent::Reshape(reshape) if reshape.grow() > 0 => Some(reshape.as_ref()),
        _ => None,
    }
}

/// `reshape` with its legs alone: its eyes, face, chin and body, and the faces of their own, put
/// into the flattened layer, it keeps the rows that its legs add (its legs, band and person) and
/// warps nothing more.
fn legs_alone(reshape: &Reshape) -> Reshape {
    Reshape {
        style: None,
        eyes: 0.0,
        face: 0.0,
        chin: 0.0,
        body: 0.0,
        edited: Vec::new(),
        faces: Vec::new(),
        ..reshape.clone()
    }
}

/// `layer`, which a flatten takes away or changes, where it is not locked.
///
/// # Errors
/// It is locked (`layer_locked`).
fn unlocked(layer: &Layer) -> Result<(), JobFailure> {
    if layer.locked {
        Err(failed(
            "layer_locked",
            format!(
                "{} ({}) is locked",
                if layer.name.is_empty() {
                    match &layer.content {
                        LayerContent::Pixel { .. } => "Pixel layer",
                        LayerContent::Adjust { .. } => "Adjustment layer",
                        LayerContent::Smooth(_) => "Skin smoothing",
                        LayerContent::Liquify { .. } => "Liquify",
                        LayerContent::Beauty(_) => "Beauty",
                        LayerContent::Reshape(_) => "Reshape",
                        LayerContent::Grade => "Grade",
                    }
                } else {
                    &layer.name
                },
                layer.id
            ),
        ))
    } else {
        Ok(())
    }
}

/// The name of the layer that a flatten makes: the one asked for, without the blanks at its ends
/// and held to the longest name of a layer; else `Flattened`.
fn name_of(asked: Option<&str>) -> String {
    let name = asked
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(FLATTENED);
    name.chars().take(LONGEST_LABEL).collect()
}

/// The pixel layer that a flatten makes of the set `pixels`, named `name`: by the name of its
/// transaction, at the bottom of the stack.
fn made(name: &str, pixels: Hash, generated: bool) -> Layer {
    Layer {
        id: MADE.to_owned(),
        name: name.to_owned(),
        content: LayerContent::Pixel {
            pixels,
            transform: Affine::IDENTITY,
            retouch: false,
            generated,
        },
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: None,
    }
}

/// Zone L of all of a picture of `picture` pixels (`composite` gives it over a rectangle of the
/// picture), square by square, written into one set of a pixel layer whose tiles are stored in
/// `store`. `told` is told the share done before each square, and says whether the job was
/// cancelled.
///
/// # Errors
/// A square cannot be put together or written, or the job was cancelled.
fn flattened(
    store: &Store,
    picture: (u32, u32),
    composite: &mut dyn FnMut(Rect) -> Result<Plane<[f32; 4]>, Fault>,
    told: &mut dyn FnMut(f64) -> bool,
) -> Result<TileSet, JobFailure> {
    let mut set = TileSet::new(Format::Rgba16f, picture.0, picture.1, 1);
    let each = squares(whole(picture));
    let count = each.len();
    for (done, square) in each.into_iter().enumerate() {
        if told(share_of(done, count)) {
            return Err(cancelled("flatten"));
        }
        let plane = cleaned(composite(square).map_err(|fault| failure(&fault))?);
        set = clavilux_pixels::write_rgba(store, &set, (square.x0, square.y0), &plane, true)
            .map_err(|error| pixels_failure(&error))?;
    }
    Ok(set)
}

/// Zone L of photo `photo` of `project`, whose current version is `look`, below its layer `until`
/// over `rect` of its picture, put together with a drawer that `lend` lends. A reshape layer that
/// moves nothing is left out, so that its analysis, which it needs nothing of, is not read.
///
/// # Errors
/// Its picture cannot be read or a layer cannot be drawn; or something of a layer cannot be read
/// (`missing_pixels`).
fn zone_l<L: Lend>(
    mut lend: L,
    store: &Store,
    project: &Project,
    photo: &str,
    look: &Look,
    until: usize,
    rect: Rect,
) -> Result<Plane<[f32; 4]>, Fault> {
    let mut put = look.clone();
    for layer in &mut put.layers {
        if let LayerContent::Reshape(reshape) = &layer.content {
            layer.visible &= stack::reshape::moves(reshape);
        }
    }
    lend.lend(|drawer| {
        let mut below = StackParts {
            store,
            drawer,
            project,
            photo,
            look: &put,
        };
        stack::composite_complete(&mut below, until, rect, 0)
    })
}

/// Whether photo `photo` of `project` is as the flatten of `plan` read it from `read`, the look
/// that it was: the same version current, its grade layer where it was, the same layers below it,
/// and the same picture below them (its media, camera raw and lens corrections).
fn holds(project: &Project, photo: &str, plan: &Plan, read: &Look) -> bool {
    let Ok((look, version)) = current(project, photo) else {
        return false;
    };
    version == plan.version
        && layers::grade_index(&look.layers) == Some(plan.grade)
        && look.layers.get(..plan.grade) == read.layers.get(..plan.grade)
        && look.media == read.media
        && look.raw == read.raw
        && look.lens == read.lens
}

/// The outcome of the flatten of `plan` of photo `photo`, read from `read`, that made `layer`:
/// the reshape layer kept with its legs alone where that changes it, the layers put together
/// taken away and `layer` added at the bottom, as one transaction; its check; and the layer made,
/// by the name that the transaction gives it.
///
/// # Errors
/// A layer cannot be written as JSON.
fn outcome(photo: &str, plan: &Plan, read: &Look, layer: &Layer) -> Result<JobOutcome, JobFailure> {
    let written = |value: serde_json::Result<Value>| {
        value.map_err(|error| failed("failed", error.to_string()))
    };
    let mut changes = Vec::with_capacity(plan.removed.len() + 2);
    if let Some((id, content)) = &plan.legs {
        let content = written(serde_json::to_value(content))?;
        changes.push(json!({"op": "set_layer", "photo": photo, "layer": id, "content": content}));
    }
    for id in &plan.removed {
        changes.push(json!({"op": "remove_layer", "photo": photo, "layer": id}));
    }
    let added = written(serde_json::to_value(layer))?;
    changes.push(json!({"op": "add_layer", "photo": photo, "layer": added, "index": 0}));
    let (photo, held, read) = (photo.to_owned(), plan.clone(), read.clone());
    Ok(JobOutcome {
        changes,
        check: Box::new(move |project: &Project| holds(project, &photo, &held, &read)),
        result: json!({ "layer": MADE }),
        unrecorded: false,
    })
}

/// The job `flatten` of photo `photo` (§11): the layers shown below its grade layer put together
/// into one pixel layer at the bottom; `params` may say `discard_hidden` (true unless said).
///
/// # Errors
/// `discard_hidden` is not true or false (`params`); there is nothing to flatten (`nothing`); a
/// layer that it would take away is locked (`layer_locked`); the photo's picture or the layers'
/// pixels cannot be read, drawn or written (`missing`, `draw`, `missing_pixels`, `pixels`,
/// `failed`); or the job was cancelled.
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let discard_hidden = match params.get("discard_hidden") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(discard)) => *discard,
        Some(_) => {
            return Err(failed(
                "params",
                "discard_hidden of the job flatten is true or false",
            ))
        }
    };
    let parts = Arc::clone(&context.parts);
    (context.progress)("reading", 0.0);
    let snapshot = parts.state.blocking_lock().snapshot();
    let project: &Project = &snapshot;
    let (look, version) = current(project, photo)?;
    let plan = Plan::of(look, version, discard_hidden)?;
    let store = parts.pixels.as_ref();
    let picture = picture_of(parts.prober.library(), project, photo)?;
    let set = {
        let lend = parts.prober.as_ref();
        let until = plan.grade;
        let mut composite = |rect: Rect| zone_l(lend, store, project, photo, look, until, rect);
        let cancel = &context.cancel;
        let progress = &mut *context.progress;
        let mut told = |share: f64| {
            progress("reading", share);
            cancel.is_cancelled()
        };
        flattened(store, picture, &mut composite, &mut told)?
    };
    (context.progress)("writing", WRITING_SHARE);
    let digest = store
        .put_set(&set)
        .map_err(|error| pixels_failure(&error))?;
    let layer = made(
        &name_of(context.name.as_deref()),
        Hash(digest.hex()),
        plan.generated,
    );
    outcome(photo, &plan, look, &layer)
}

#[cfg(test)]
mod tests {
    //! The bounds that these tests hold pixels to, guessed before they were first run:
    //!
    //! | bound | what | guessed |
    //! |---|---|---|
    //! | `SAME` | a sample of the flattened layer against zone L as the card drew it, through half floats | 2e-3 |

    use std::collections::BTreeMap;

    use clavilux_model::beauty::{Beauty, ReshapeItem, Style};
    use clavilux_model::layers::{Mask, GRADE_LAYER};
    use clavilux_model::photo_analysis::{Analysis, Parts};
    use clavilux_model::{History, Media, Photo};
    use clavilux_pixels::{read_rgba, write_field, write_rgba, Digest};

    use super::*;
    use crate::photo::jobs::merge::rect_of;
    use crate::photo::stack::beauty::samples;
    use crate::photo::store::analysis_key;

    const SAME: f32 = 2e-3;

    /// The size of the picture of the photo of the tests that read no picture.
    const PICTURE: (u32, u32) = (64, 48);

    /// A layer `id` of `content`, opaque, Normal, shown, with no mask.
    fn layer(id: &str, content: LayerContent) -> Layer {
        Layer {
            id: id.to_owned(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: Composite::Normal,
            visible: true,
            locked: false,
            mask: None,
        }
    }

    /// The grade layer, shown.
    fn grade_layer() -> Layer {
        layer(GRADE_LAYER, LayerContent::Grade)
    }

    /// A pixel layer `id` of the set `pixels`, marked generated where `generated`.
    fn pixel_layer(id: &str, pixels: Hash, generated: bool) -> Layer {
        layer(
            id,
            LayerContent::Pixel {
                pixels,
                transform: Affine::IDENTITY,
                retouch: false,
                generated,
            },
        )
    }

    /// An adjustment layer `id` of no node.
    fn adjust_layer(id: &str) -> Layer {
        layer(
            id,
            LayerContent::Adjust {
                grade: clavilux_model::grade::Grade::default(),
            },
        )
    }

    /// `layer` hidden.
    fn hidden(layer: Layer) -> Layer {
        Layer {
            visible: false,
            ..layer
        }
    }

    /// A hash of the form of one, of `digits` repeated.
    fn hash(digits: &str) -> Hash {
        Hash(digits.repeat(32))
    }

    /// The set of `plane` (cell 1) put in `store`.
    fn stored(store: &Store, plane: &Plane<[f32; 4]>) -> Hash {
        let base = TileSet::new(Format::Rgba16f, plane.width, plane.height, 1);
        let set = write_rgba(store, &base, (0, 0), plane, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// The analysis of the picture of photo `p1` of `project` (40 × 30 pixels, one face) put in
    /// `store`, the masks of its parts not there.
    fn analysis_without_masks(store: &Store, project: &Project) -> Hash {
        let gone = hash("34");
        let analysis = Analysis {
            key: analysis_key(project, "p1").unwrap(),
            parts: Some(Parts {
                background: gone.clone(),
                hair: gone.clone(),
                body_skin: gone.clone(),
                face_skin: gone.clone(),
                clothes: gone.clone(),
                others: gone,
            }),
            ..samples::analysis((40, 30), vec![samples::face("f1", [20.0, 15.0], 60.0)])
        };
        let json = serde_json::to_vec(&analysis).unwrap();
        Hash(store.put_analysis(&json).unwrap().hex())
    }

    /// A project with a still of [`PICTURE`] pixels, its media `m9`, and a photo `p1` of it
    /// whose current version's layers are `stack`.
    fn project_with(stack: Vec<Layer>) -> Project {
        let mut project = Project::sample();
        let mut media = Media::clone(&project.media[0]);
        media.id = "m9".into();
        media.path = "still.png".into();
        media.name = "still.png".into();
        let video = media.facts.video.as_mut().unwrap();
        video.still = true;
        video.width = PICTURE.0;
        video.height = PICTURE.1;
        video.rotation = 0;
        video.mirror = false;
        video.color = None;
        project.media.push(media.into());
        let mut photo = Photo::new("p1", "m9");
        photo.versions[0] = Look {
            layers: stack,
            ..Look::new("v1")
        };
        project.photos.push(photo.into());
        project
    }

    /// `changes` applied to `project` as one transaction, the names that they give made ids, as
    /// the engine applies what a job changes: the history after it, and the ids of the names.
    fn transacted(project: &Project, changes: &[Value]) -> (History, BTreeMap<String, String>) {
        let mut history = History::new(project.clone());
        let mut inputs: Vec<crate::names::Input> = changes
            .iter()
            .map(|change| serde_json::from_value(change.clone()).unwrap())
            .collect();
        let mut names = crate::names::prepare(&mut inputs).unwrap();
        history
            .change_with(
                inputs.into_iter().map(|input| input.change).collect(),
                "desktop",
                &mut names,
            )
            .unwrap();
        (history, names.finish())
    }

    /// The outcome of the flatten of photo `p1` of `project`, of a set named `pixels`.
    fn flatten_of(project: &Project, discard_hidden: bool, pixels: Hash) -> JobOutcome {
        let (look, version) = current(project, "p1").unwrap();
        let plan = Plan::of(look, version, discard_hidden).unwrap();
        let made = made(&name_of(None), pixels, plan.generated);
        outcome("p1", &plan, look, &made).unwrap()
    }

    /// The layers of the current version of photo `p1` of the project of `history`.
    fn stack_of(history: &History) -> Vec<Layer> {
        history.project().photos[0]
            .current()
            .unwrap()
            .layers
            .clone()
    }

    #[test]
    fn a_flatten_makes_one_layer_at_the_bottom_and_keeps_the_layers_above_the_grade_layer() {
        let above = pixel_layer("y4", hash("cd"), false);
        let project = project_with(vec![
            pixel_layer("y1", hash("ab"), true),
            adjust_layer("y2"),
            hidden(pixel_layer("y3", hash("ab"), false)),
            grade_layer(),
            above.clone(),
        ]);
        let outcome = flatten_of(&project, true, hash("ef"));
        assert_eq!(outcome.result, json!({ "layer": MADE }));
        assert!(!outcome.unrecorded);
        let (history, ids) = transacted(&project, &outcome.changes);
        let stack = stack_of(&history);
        assert_eq!(stack.len(), 3, "{stack:?}");
        let flat = &stack[0];
        assert_eq!(flat.id, ids[MADE]);
        assert_eq!(flat.name, FLATTENED);
        assert_eq!(
            flat.content,
            LayerContent::Pixel {
                pixels: hash("ef"),
                transform: Affine::IDENTITY,
                retouch: false,
                generated: true,
            }
        );
        assert_eq!(stack[1], grade_layer());
        assert_eq!(stack[2], above);
    }

    #[test]
    fn the_hidden_layers_are_kept_above_the_flattened_one_where_they_are_not_discarded() {
        let kept = hidden(adjust_layer("y3"));
        let project = project_with(vec![
            pixel_layer("y1", hash("ab"), false),
            kept.clone(),
            pixel_layer("y2", hash("cd"), false),
            grade_layer(),
        ]);
        let outcome = flatten_of(&project, false, hash("ef"));
        let (history, ids) = transacted(&project, &outcome.changes);
        let stack = stack_of(&history);
        let ids_of: Vec<&str> = stack.iter().map(|layer| layer.id.as_str()).collect();
        assert_eq!(ids_of, [ids[MADE].as_str(), "y3", GRADE_LAYER]);
        assert_eq!(stack[1], kept);
        // Nothing generated was put together: the layer made is not marked so.
        assert!(matches!(
            stack[0].content,
            LayerContent::Pixel {
                generated: false,
                ..
            }
        ));
    }

    #[test]
    fn a_flatten_is_refused_where_there_is_nothing_shown_to_flatten_or_a_layer_is_locked() {
        let reason = |stack: Vec<Layer>, discard_hidden: bool| {
            let look = Look {
                layers: stack,
                ..Look::new("v1")
            };
            Plan::of(&look, 0, discard_hidden).unwrap_err().reason
        };
        assert_eq!(reason(vec![], true), "nothing");
        assert_eq!(
            reason(
                vec![hidden(pixel_layer("y1", hash("ab"), false)), grade_layer()],
                true
            ),
            "nothing"
        );
        assert_eq!(
            reason(
                vec![grade_layer(), pixel_layer("y1", hash("ab"), false)],
                true
            ),
            "nothing"
        );
        let locked = |layer: Layer| Layer {
            locked: true,
            ..layer
        };
        assert_eq!(
            reason(
                vec![locked(pixel_layer("y1", hash("ab"), false)), grade_layer()],
                true
            ),
            "layer_locked"
        );
        let hidden_locked = vec![
            pixel_layer("y1", hash("ab"), false),
            hidden(locked(adjust_layer("y2"))),
            grade_layer(),
        ];
        assert_eq!(reason(hidden_locked.clone(), true), "layer_locked");
        // A hidden layer that is kept may be locked.
        let look = Look {
            layers: hidden_locked,
            ..Look::new("v1")
        };
        let plan = Plan::of(&look, 0, false).unwrap();
        assert_eq!(plan.removed, ["y1"]);
    }

    #[test]
    fn a_reshape_layer_whose_legs_grow_the_picture_is_kept_with_its_legs_alone() {
        let reshape = Reshape {
            band: Some([10.0, 40.0]),
            legs: 1.0,
            eyes: 0.5,
            face: 0.3,
            body: 0.4,
            ..Reshape::styled(Style::Natural, 1.0)
        };
        assert!(reshape.grow() > 0);
        let project = project_with(vec![
            layer("y1", LayerContent::Reshape(Box::new(reshape.clone()))),
            pixel_layer("y2", hash("ab"), false),
            grade_layer(),
        ]);
        let before = layers::growth(project.photos[0].current().unwrap());
        let outcome = flatten_of(&project, true, hash("ef"));
        let (history, ids) = transacted(&project, &outcome.changes);
        let stack = stack_of(&history);
        let ids_of: Vec<&str> = stack.iter().map(|layer| layer.id.as_str()).collect();
        assert_eq!(ids_of, [ids[MADE].as_str(), "y1", GRADE_LAYER]);
        let LayerContent::Reshape(kept) = &stack[1].content else {
            panic!("{stack:?}")
        };
        assert_eq!(**kept, legs_alone(&reshape));
        assert_eq!(
            (kept.eyes, kept.face, kept.body),
            (0.0, 0.0, 0.0),
            "{kept:?}"
        );
        assert_eq!((kept.legs, kept.band), (reshape.legs, reshape.band));
        // The picture grows by as many rows as it did.
        let after = layers::growth(history.project().photos[0].current().unwrap());
        assert_eq!(after, before);
    }

    #[test]
    fn a_flatten_is_one_step_and_refuses_stale() {
        let stack = vec![
            pixel_layer("y1", hash("ab"), false),
            adjust_layer("y2"),
            grade_layer(),
        ];
        let project = project_with(stack.clone());
        let outcome = flatten_of(&project, true, hash("ef"));
        assert!((outcome.check)(&project));
        let (mut history, _) = transacted(&project, &outcome.changes);
        assert_eq!(stack_of(&history).len(), 2);
        history.undo("desktop").unwrap().unwrap();
        assert_eq!(stack_of(&history), stack);
        // What it read changed: stale.
        let mut moved = project.clone();
        moved.photos[0].current_mut().unwrap().layers[0].opacity = 0.5;
        assert!(!(outcome.check)(&moved));
        let mut lensed = project.clone();
        lensed.photos[0].current_mut().unwrap().media = Some("m1".into());
        assert!(!(outcome.check)(&lensed));
        let mut chosen = project.clone();
        let photo = &mut chosen.photos[0];
        let again = photo.versions[0].clone();
        photo.versions.push(again);
        photo.version = 1;
        assert!(!(outcome.check)(&chosen));
        // A change of the layers above the grade layer, or of the grade, is not read.
        let mut graded = project.clone();
        graded.photos[0].current_mut().unwrap().name = "v2".into();
        assert!((outcome.check)(&graded));
    }

    #[test]
    fn the_flattened_layer_holds_the_composite_of_each_square_and_stops_when_cancelled() {
        let store = Store::in_memory();
        let picture = (5000, 8);
        // Each square's composite is a colour of its own, by where the square begins.
        let mut asked = Vec::new();
        let mut composite = |rect: Rect| -> Result<Plane<[f32; 4]>, Fault> {
            asked.push(rect);
            let (width, height) = (
                u32::try_from(rect.x1 - rect.x0).unwrap(),
                u32::try_from(rect.y1 - rect.y0).unwrap(),
            );
            let red = if rect.x0 == 0 { 0.25 } else { 0.75 };
            Ok(Plane::new(width, height, [red, 0.5, 0.0, 1.0]))
        };
        let set = flattened(&store, picture, &mut composite, &mut |_| false).unwrap();
        assert_eq!(asked, [rect_of(0, 0, 4096, 8), rect_of(4096, 0, 5000, 8)]);
        assert_eq!((set.width, set.height), picture);
        let read = read_rgba(&store, &set, whole(picture), 0).unwrap();
        assert!((read.at(10, 3)[0] - 0.25).abs() < 1e-6);
        assert!((read.at(4500, 3)[0] - 0.75).abs() < 1e-6);
        let mut nothing =
            |_: Rect| -> Result<Plane<[f32; 4]>, Fault> { Ok(Plane::new(1, 1, [0.0; 4])) };
        let refused = flattened(&store, picture, &mut nothing, &mut |_| true).unwrap_err();
        assert_eq!(refused.reason, "cancelled");
    }

    #[test]
    fn the_layer_made_is_named_as_asked_within_the_longest_name_else_flattened() {
        assert_eq!(name_of(None), FLATTENED);
        assert_eq!(name_of(Some("  ")), FLATTENED);
        assert_eq!(name_of(Some(" 拼合图像 ")), "拼合图像");
        let long = "x".repeat(LONGEST_LABEL + 10);
        assert_eq!(name_of(Some(&long)).chars().count(), LONGEST_LABEL);
    }

    #[test]
    fn the_flattened_layer_draws_zone_l_as_the_layers_below_the_grade_layer_drew_it() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 40, 30, |x, _| {
            [u8::try_from(x * 6).unwrap(), 90, 160]
        });
        let store = Store::in_memory();
        let red = stored(&store, &Plane::new(20, 30, [0.5, 0.0, 0.0, 0.5]));
        let mut project = crate::photo::tests::project(&path, (40, 30), 0, false);
        project.photos[0].current_mut().unwrap().layers =
            vec![pixel_layer("y1", red, false), grade_layer()];
        let look = project.photos[0].current().unwrap();
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let mut composite = |rect: Rect| zone_l(&mut drawer, &store, &project, "p1", look, 1, rect);
        let zone = composite(whole((40, 30))).unwrap();
        let set = flattened(&store, (40, 30), &mut composite, &mut |_| false).unwrap();
        let flat = read_rgba(&store, &set, whole((40, 30)), 0).unwrap();
        let worst = zone
            .data
            .iter()
            .zip(&flat.data)
            .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
            .fold(0.0_f32, f32::max);
        assert!(worst < SAME, "{worst}");
        assert_eq!((set.width, set.height), (40, 30));
    }

    #[test]
    fn a_flatten_fails_as_missing_pixels_where_something_of_a_layer_cannot_be_read() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 40, 30, |_, _| [90, 120, 160]);
        let store = Store::in_memory();
        let red = stored(&store, &Plane::new(40, 30, [0.5, 0.0, 0.0, 0.5]));
        // A set that is there, of a tile that is not.
        let torn =
            TileSet::new(Format::Rgba16f, 40, 30, 1).with([(0, 0, Some(Digest::of(b"no tile")))]);
        let torn = Hash(store.stage_set(torn).hex());
        let masked = Layer {
            mask: Some(Mask {
                pixels: hash("cd"),
                enabled: true,
            }),
            ..pixel_layer("y2", red.clone(), false)
        };
        let warp = LayerContent::Liquify {
            field: hash("ef"),
            freeze: None,
        };
        let mut project = crate::photo::tests::project(&path, (40, 30), 0, false);
        let analysis = analysis_without_masks(&store, &project);
        let beauty = |of: Beauty| layer("y2", LayerContent::Beauty(Box::new(of)));
        let reshape = |of: Reshape| layer("y2", LayerContent::Reshape(Box::new(of)));
        let shaped = |analysis: Hash| Reshape {
            analysis: Some(analysis),
            ..Reshape::styled(Style::Natural, 1.0)
        };
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let mut flat = |layer: Layer| {
            project.photos[0].current_mut().unwrap().layers =
                vec![pixel_layer("y1", red.clone(), false), layer, grade_layer()];
            let look = project.photos[0].current().unwrap();
            let mut composite =
                |rect: Rect| zone_l(&mut drawer, &store, &project, "p1", look, 2, rect);
            flattened(&store, (40, 30), &mut composite, &mut |_| false)
        };
        for unread in [
            pixel_layer("y2", hash("ab"), false),
            pixel_layer("y2", torn, false),
            masked,
            layer("y2", warp),
            reshape(shaped(hash("12"))),
            reshape(shaped(analysis.clone())),
            beauty(Beauty {
                analysis: Some(analysis.clone()),
                ..Beauty::styled(Style::Natural, 1.0)
            }),
        ] {
            let failed = flat(unread.clone()).unwrap_err();
            assert_eq!(failed.reason, "missing_pixels", "{unread:?}");
        }
        // A mask that a draw does without and says nothing of is named, and its layer.
        let said = flat(reshape(shaped(analysis.clone()))).unwrap_err().message;
        assert!(said.contains("layer y2"), "{said}");
        assert!(said.contains(&hash("34").0), "{said}");
        // What is not put together is not read: a hidden layer, the analysis of one that only
        // stretches the legs, and the masks of one that gives no face an item.
        let legs = Reshape {
            band: Some([5.0, 25.0]),
            legs: 1.0,
            edited: vec![ReshapeItem::Legs],
            ..legs_alone(&shaped(hash("12")))
        };
        assert!(legs.grow() > 0);
        for unneeded in [
            hidden(pixel_layer("y2", hash("ab"), false)),
            reshape(legs),
            beauty(samples::plain(Some(analysis))),
        ] {
            flat(unneeded).unwrap();
        }
    }

    #[test]
    fn a_flatten_reads_again_what_was_missing_when_its_drawer_drew_before() {
        let Some(gpu) = clavilux_compose::gpu_for_tests() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        crate::photo::tests::png(&path, 40, 30, |x, _| {
            [u8::try_from(x * 6).unwrap(), 90, 160]
        });
        // A field that shows at each pixel what is 8 pixels to its right, its tile not there yet;
        // and an analysis (of another picture) that is not there yet.
        let (store, elsewhere) = (Store::in_memory(), Store::in_memory());
        let base = TileSet::over_picture(Format::Rg16f, (40, 30), 4);
        let right = Plane::new(base.width, base.height, [8.0_f32, 0.0]);
        let field = write_field(&elsewhere, &base, (0, 0), &right, true).unwrap();
        let tile = elsewhere.tile(&field.tiles[0].2).unwrap();
        let warp = LayerContent::Liquify {
            field: Hash(store.stage_set(field).hex()),
            freeze: None,
        };
        let analysis = serde_json::to_vec(&samples::analysis((40, 30), vec![])).unwrap();
        let reshape = Reshape {
            analysis: Some(Hash(Digest::of(&analysis).hex())),
            ..Reshape::styled(Style::Natural, 1.0)
        };
        let mut project = crate::photo::tests::project(&path, (40, 30), 0, false);
        project.photos[0].current_mut().unwrap().layers = vec![
            layer("y1", warp),
            layer("y2", LayerContent::Reshape(Box::new(reshape))),
            grade_layer(),
        ];
        let look = project.photos[0].current().unwrap();
        let mut drawer = crate::photo::tests::drawer(gpu, dir.path());
        let mut parts = StackParts {
            store: &store,
            drawer: &mut drawer,
            project: &project,
            photo: "p1",
            look,
        };
        let plain = stack::composite_until(&mut parts, 2, whole((40, 30)), 0).unwrap();
        store.put_tile(&tile).unwrap();
        store.put_analysis(&analysis).unwrap();
        let mut composite = |rect: Rect| zone_l(&mut drawer, &store, &project, "p1", look, 2, rect);
        let set = flattened(&store, (40, 30), &mut composite, &mut |_| false).unwrap();
        let flat = read_rgba(&store, &set, whole((40, 30)), 0).unwrap();
        for x in [2, 10, 30] {
            let (got, wanted) = (flat.at(x, 15)[0], plain.at(x + 8, 15)[0]);
            assert!((got - wanted).abs() < SAME, "at {x}: {got}, not {wanted}");
        }
        // The picture that is moved is another at each of them.
        assert!((plain.at(10, 15)[0] - plain.at(18, 15)[0]).abs() > SAME);
    }
}
