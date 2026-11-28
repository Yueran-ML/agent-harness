//! The job `skin` (photo plan P16, P21; spec §11, §13.2): AI skin smoothing. The analysis of the
//! current version of a photo is taken (`photo::analysis::ensure`: the one kept of its picture, or
//! one made now), then a smoothing layer (§6.4.3, frequency separation) is added where a layer of
//! its kind goes (§3.11: directly below the grade layer), in one step. Its mask is the skin that
//! the analysis found: the skin of the faces and of the bodies (its parts, sets of corner samples
//! of cells of four pixels, upsampled to the picture and snapped to its edges by the guided filter
//! with the luma of the background that was analysed), without the eyes, the brows and the lips of
//! its faces, each polygon grown by 0.02 F and feathered by 0.01 F (F the face's width), as the
//! beauty layer takes the features out of its skin (§13.5).
//!
//! The layer smooths by the job's `strength` (0.35 unless asked), keeps all of the fine texture,
//! and low-passes at 0.015 F of the widest face (0.4 % of the picture's short side where there is
//! no face). The job's result is `{layer}`: the id that the engine gives the layer, which the
//! change names by the name [`NAMED`] of its transaction and the queue of jobs tells as that id.

use std::sync::Arc;

use columbina_model::grade::Composite;
use columbina_model::layers::{Hash, Layer, LayerContent, Mask, Smooth};
use columbina_model::photo_analysis::{mesh, Analysis, Face, Parts};
use columbina_model::Project;
use columbina_pixels::{raster, read_r8, Digest, Plane, Rect, Store};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::ai::masks::{self, Edge, ModelMask};
use crate::photo::ai::{self, Source};
use crate::photo::analysis;

/// How strongly the layer smooths unless the job is asked otherwise.
pub const STRENGTH: f64 = 0.35;

/// How much of the fine texture the layer keeps: all of it.
pub const TEXTURE: f64 = 1.0;

/// The radius of the low pass, as a share of the width of the widest face.
pub const RADIUS_OF_FACE: f64 = 0.015;

/// The radius of the low pass where there is no face, as a share of the picture's short side.
pub const RADIUS_OF_SHORT_SIDE: f64 = 0.004;

/// The bounds of the radius of a smoothing layer, in pixels of the picture (§3.2).
const RADIUS: (f64, f64) = (0.5, 500.0);

/// How far the features of a face are grown, and how far they are feathered, as shares of its
/// width (§13.5).
pub const GROWN: f64 = 0.02;
pub const FEATHERED: f64 = 0.01;

/// The name of the layer where the asker gives none.
pub const NAME: &str = "Skin smoothing";

/// The name that the layer is added by in the job's transaction (`server/src/names.rs`): the
/// engine gives it an id, which the result, naming it so too, is told with.
pub const NAMED: &str = "$skin";

/// The stages of the progress of the job after its analysis: the mask made, the layer added.
const MASK: &str = "mask";
const LAYER: &str = "layer";

/// What the job is asked.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The kind of the job, where its params name it: `skin`.
    #[serde(default)]
    kind: Option<String>,
    /// How strongly the layer smooths, 0..=1.
    #[serde(default = "strength")]
    strength: f64,
}

fn strength() -> f64 {
    STRENGTH
}

impl Asked {
    /// What `params` ask: none, as nothing is asked.
    ///
    /// # Errors
    /// They are not what the job takes (`params`).
    fn of(params: &Value) -> Result<Asked, JobFailure> {
        if params.is_null() {
            return Ok(Asked {
                kind: None,
                strength: STRENGTH,
            });
        }
        let asked = Asked::deserialize(params)
            .map_err(|error| ai::params(format!("the params of the job skin: {error}")))?;
        if let Some(kind) = asked.kind.as_deref().filter(|kind| *kind != "skin") {
            return Err(ai::params(format!("the job skin is asked as {kind}")));
        }
        if !(0.0..=1.0).contains(&asked.strength) {
            return Err(ai::params(
                "the strength of the job skin is from 0 to 1".to_owned(),
            ));
        }
        Ok(asked)
    }
}

/// What the layer is made of: the analysis whose skin it smooths, how strongly, and its name.
struct Skin<'a> {
    analysis: &'a Analysis,
    strength: f64,
    name: String,
}

/// Run the job `skin` on the current version of `photo`: its analysis taken or made, then one
/// step that adds the smoothing layer of its skin. Its result is `{layer}`.
///
/// # Errors
/// The params are not what it takes (`params`); what the analysis fails with (a model that is not
/// installed, `model`; `cancelled`); the photo changed while it ran (`stale`); the analysis found
/// no skin (`no_skin`); the picture cannot be drawn (`picture`) or the mask written (`pixels`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked = Asked::of(params)?;
    let (_, found) = analysis::ensure(context, photo)?;
    let parts = Arc::clone(&context.parts);
    let cancel = context.cancel.clone();
    let name = context.name.clone().unwrap_or_else(|| NAME.to_owned());
    let progress = &mut *context.progress;
    progress(MASK, 0.8);
    let project = parts.state.blocking_lock().snapshot();
    let read = ai::Read::of(&project, photo)?;
    if read.key.as_deref() != Some(found.key.as_str()) {
        return Err(ai::stale());
    }
    let look = ai::current(&project, photo)?;
    let mut drawn = ai::Drawn {
        parts: &parts,
        project: &project,
        photo,
        look,
        until: None,
    };
    let skin = Skin {
        analysis: &found,
        strength: asked.strength,
        name,
    };
    let layer = made(
        &parts.pixels,
        &skin,
        &mut |rect| drawn.luma(rect),
        &|| cancel.is_cancelled(),
        &mut |share| progress(MASK, 0.8 + 0.15 * share),
    )?;
    progress(LAYER, 0.95);
    Ok(outcome(read, &layer))
}

/// The smoothing layer of the skin of `skin`'s analysis, its mask persisted: a mask of the picture
/// that the analysis is of, the luma of whose rectangles `guide` gives.
///
/// # Errors
/// The analysis found no skin, or none is left once the features are taken out (`no_skin`);
/// `cancelled` said so (`cancelled`); its sets cannot be read or the mask written (`pixels`); what
/// `guide` fails with.
fn made(
    store: &Store,
    skin: &Skin<'_>,
    guide: &mut dyn FnMut(Rect) -> Result<Plane<f32>, JobFailure>,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f64),
) -> Result<Layer, JobFailure> {
    let analysis = skin.analysis;
    let size = (analysis.picture[0], analysis.picture[1]);
    let Some(found) = analysis.parts.as_ref() else {
        return Err(no_skin());
    };
    let corners = skin_of(store, found)?;
    let mut mask = masks::refined(size, &corners, Edge::Soft, guide, cancelled, progress)?;
    for face in &analysis.faces {
        take_features(&mut mask, face);
    }
    if masks::is_empty(&mask) {
        return Err(no_skin());
    }
    let pixels = masks::persisted(store, &mask)?;
    Ok(Layer {
        id: NAMED.to_owned(),
        name: skin.name.clone(),
        content: LayerContent::Smooth(smoothing(analysis, size, skin.strength)),
        opacity: 1.0,
        blend: Composite::Normal,
        visible: true,
        locked: false,
        mask: Some(Mask {
            pixels,
            enabled: true,
        }),
    })
}

/// The outcome of a job that read `read` and made `layer` (named [`NAMED`]): `add_layer` of it
/// where its kind goes, one step, applied while the version and its picture are as read; its
/// result names the layer as the change does, which the queue tells as the id it was given.
fn outcome(read: ai::Read, layer: &Layer) -> JobOutcome {
    let changes = vec![json!({ "op": "add_layer", "photo": read.photo, "layer": layer })];
    JobOutcome {
        changes,
        check: Box::new(move |project: &Project| read.same_picture(project)),
        result: json!({ "layer": layer.id }),
        unrecorded: false,
    }
}

/// The settings of the layer: `strength`, all of the texture, and the radius of 0.015 F of the
/// widest face of `analysis`, or of 0.4 % of the short side of a picture of `size` without one,
/// held to the bounds of a smoothing layer.
fn smoothing(analysis: &Analysis, size: (u32, u32), strength: f64) -> Smooth {
    let widest = analysis
        .faces
        .iter()
        .map(|face| face.width)
        .filter(|width| width.is_finite())
        .fold(0.0_f64, f64::max);
    let radius = if widest > 0.0 {
        RADIUS_OF_FACE * widest
    } else {
        RADIUS_OF_SHORT_SIDE * f64::from(size.0.min(size.1))
    };
    Smooth {
        strength,
        texture: TEXTURE,
        radius: radius.clamp(RADIUS.0, RADIUS.1),
    }
}

/// The skin of the faces and of the bodies of `parts`, the larger of the two at each of their
/// corner samples, 0..1.
///
/// # Errors
/// A set cannot be read, or the two are not of one size (`pixels`).
fn skin_of(store: &Store, parts: &Parts) -> Result<ModelMask, JobFailure> {
    let (face, cell) = corners(store, &parts.face_skin)?;
    let (body, _) = corners(store, &parts.body_skin)?;
    if (face.width, face.height) != (body.width, body.height) {
        return Err(JobFailure {
            reason: "pixels",
            message: "the skin of the faces and the skin of the bodies of the analysis are of two \
                      sizes"
                .to_owned(),
            result: None,
        });
    }
    let data = face
        .data
        .iter()
        .zip(&body.data)
        .map(|(face, body)| f32::from((*face).max(*body)) / 255.0)
        .collect();
    let plane = Plane {
        width: face.width,
        height: face.height,
        data,
    };
    Ok(ModelMask::of_corners(plane, cell))
}

/// The samples of the set `hash` (an `r8` set of corner samples), and its cell.
///
/// # Errors
/// It is not a hash of the store, or it cannot be read (`pixels`).
fn corners(store: &Store, hash: &Hash) -> Result<(Plane<u8>, u32), JobFailure> {
    let digest = Digest::parse(&hash.0).ok_or_else(|| JobFailure {
        reason: "pixels",
        message: format!("{} names no set of the pixel store", hash.0),
        result: None,
    })?;
    let set = store
        .set(&digest)
        .map_err(|error| ai::from_pixels(&error))?;
    let whole = Rect {
        x0: 0,
        y0: 0,
        x1: i64::from(set.width),
        y1: i64::from(set.height),
    };
    let plane = read_r8(store, &set, whole, 0).map_err(|error| ai::from_pixels(&error))?;
    Ok((plane, set.cell))
}

/// The indices of an outline written as two lines from one end to the other (its first `first`
/// indices, then the rest): the first line, then the second back, so that they go round.
fn round_of(outline: &[usize], first: usize) -> Vec<usize> {
    outline[..first]
        .iter()
        .chain(outline[first..].iter().rev())
        .copied()
        .collect()
}

/// The polygons of the features of `face`, in picture pixels: each eye (the mesh writes its lower
/// lid from corner to corner, then its upper lid between them), each brow (its lower edge, then its
/// upper edge, both from the temple), and the lips (whose outline goes round already). A polygon
/// that names a point that the face does not have is left out.
fn features(face: &Face) -> Vec<Vec<[f64; 2]>> {
    let outlines = [
        round_of(&mesh::RIGHT_EYE, 9),
        round_of(&mesh::LEFT_EYE, 9),
        round_of(&mesh::RIGHT_BROW, 5),
        round_of(&mesh::LEFT_BROW, 5),
        mesh::OUTER_LIPS.to_vec(),
    ];
    outlines
        .iter()
        .filter_map(|outline| {
            outline
                .iter()
                .map(|at| face.landmarks.get(*at).map(|point| [point[0], point[1]]))
                .collect::<Option<Vec<[f64; 2]>>>()
        })
        .collect()
}

/// `mask` without the features of `face`: their polygons grown by [`GROWN`] and feathered by
/// [`FEATHERED`] of its width, drawn over the box about them, and taken out of the mask there.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the box about a face's features, floored and held within the mask first"
)]
fn take_features(mask: &mut Plane<u8>, face: &Face) {
    let polygons = features(face);
    let width = face.width;
    if polygons.is_empty() || !width.is_finite() || width <= 0.0 {
        return;
    }
    let grow = GROWN * width;
    let feather = FEATHERED * width;
    // The feather is a Gaussian of half of it, which reaches three of those.
    let margin = (grow + 1.5 * feather + 2.0).ceil();
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for point in polygons.iter().flatten() {
        low = [low[0].min(point[0]), low[1].min(point[1])];
        high = [high[0].max(point[0]), high[1].max(point[1])];
    }
    let x0 = (low[0] - margin).floor().max(0.0);
    let y0 = (low[1] - margin).floor().max(0.0);
    let x1 = (high[0] + margin).ceil().min(f64::from(mask.width));
    let y1 = (high[1] + margin).ceil().min(f64::from(mask.height));
    if [x0, y0, x1, y1].iter().any(|value| !value.is_finite()) || x1 <= x0 || y1 <= y0 {
        return;
    }
    let (left, top) = (x0 as u32, y0 as u32);
    let (columns, rows) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let mut drawn = Plane::new(columns, rows, 0_u8);
    for polygon in &polygons {
        let local: Vec<[f64; 2]> = polygon
            .iter()
            .map(|point| [point[0] - x0, point[1] - y0])
            .collect();
        let shape = raster::polygon(columns, rows, &local);
        for (into, value) in drawn.data.iter_mut().zip(&shape.data) {
            *into = (*into).max(*value);
        }
    }
    let taken = raster::feather(&raster::grow(&drawn, grow), feather);
    for y in 0..rows {
        for x in 0..columns {
            let kept = 255 - taken.at(x, y);
            let at = mask.at_mut(left + x, top + y);
            *at = scaled(*at, kept);
        }
    }
}

/// `value · by / 255`, rounded.
fn scaled(value: u8, by: u8) -> u8 {
    u8::try_from((u32::from(value) * u32::from(by) + 127) / 255).unwrap_or(u8::MAX)
}

/// The failure of a job that found no skin to smooth.
fn no_skin() -> JobFailure {
    JobFailure {
        reason: "no_skin",
        message: "the analysis of the photo found no skin to smooth".to_owned(),
        result: None,
    }
}

#[cfg(test)]
mod tests {
    //! The bounds below are guesses until the tests run:
    //!
    //! | test | bound | guessed |
    //! |---|---|---|
    //! | `skin_smoothing_is_one_smooth_layer_whose_mask_is_the_skin_without_the_eyes` | the eye's middle 0, skin 4 or more pixels from it 255 | yes |
    //! | `the_skin_of_bodies_counts_as_skin` | 255 to 20 pixels left of the edge of the skin, 0 from 18 pixels right of it (the guided filter's reach of 16 with a flat guide) | yes |

    use std::collections::BTreeMap;

    use columbina_model::layers::{Hash, LayerContent, Mask, Smooth};
    use columbina_model::photo_analysis::{mesh, Analysis, Face, Parts, ANALYSIS_VERSION};
    use columbina_model::{Media, Photo, Project};
    use columbina_pixels::{read_r8, write_r8, Digest, Format, Plane, Rect, Store, TileSet};
    use serde_json::{json, Value};

    use super::{made, outcome, smoothing, Asked, Skin, NAME};
    use crate::photo::ai;
    use crate::photo::jobs::JobFailure;

    const SIZE: (u32, u32) = (64, 64);

    fn plane<T: Copy>(width: u32, height: u32, value: impl Fn(u32, u32) -> T) -> Plane<T> {
        let mut data = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                data.push(value(x, y));
            }
        }
        Plane {
            width,
            height,
            data,
        }
    }

    fn done<T>(result: Result<T, JobFailure>) -> T {
        match result {
            Ok(value) => value,
            Err(failure) => panic!("failed: {} ({})", failure.reason, failure.message),
        }
    }

    /// A set of the corner samples of cells of 4 pixels over the picture, each the value that
    /// `value` gives of the point of the picture that it lies at.
    fn corners(store: &Store, value: impl Fn(u32, u32) -> u8) -> Hash {
        let (columns, rows) = (SIZE.0.div_ceil(4) + 1, SIZE.1.div_ceil(4) + 1);
        let samples = plane(columns, rows, |i, j| value(4 * i, 4 * j));
        let base = TileSet::new(Format::R8, columns, rows, 4);
        let set = write_r8(store, &base, (0, 0), &samples, true).unwrap();
        Hash(store.put_set(&set).unwrap().hex())
    }

    /// The analysis of a picture of [`SIZE`] whose skin of faces and of bodies is as `face_skin`
    /// and `body_skin` say, with `faces`.
    fn analysis(
        store: &Store,
        face_skin: impl Fn(u32, u32) -> u8,
        body_skin: impl Fn(u32, u32) -> u8,
        faces: Vec<Face>,
    ) -> Analysis {
        let nothing = corners(store, |_, _| 0);
        Analysis {
            version: ANALYSIS_VERSION,
            key: "0".repeat(64),
            picture: [SIZE.0, SIZE.1],
            upright: [0, 0],
            models: BTreeMap::new(),
            faces,
            people: vec![],
            parts: Some(Parts {
                background: nothing.clone(),
                hair: nothing.clone(),
                body_skin: corners(store, body_skin),
                face_skin: corners(store, face_skin),
                clothes: nothing.clone(),
                others: nothing,
            }),
        }
    }

    /// A face 48 pixels wide whose right eye lies from (16, 21) to (24, 26), its other points
    /// at (32, 44).
    #[allow(
        clippy::cast_precision_loss,
        reason = "places among a few points of a mesh"
    )]
    fn eyed() -> Face {
        let mut landmarks = vec![[32.0, 44.0, 0.0]; 478];
        for (at, index) in mesh::RIGHT_EYE.iter().enumerate() {
            landmarks[*index] = if at < 9 {
                // The lower lid, from corner to corner.
                let y = if at == 0 || at == 8 { 24.0 } else { 26.0 };
                [16.0 + at as f64, y, 0.0]
            } else {
                // The upper lid, from the first corner's side to the other's.
                [17.0 + (at - 9) as f64, 21.0, 0.0]
            };
        }
        Face {
            id: "f1".into(),
            score: 0.9,
            presence: 0.9,
            rect: [8.0, 8.0, 48.0, 48.0],
            landmarks,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            width: 48.0,
            subject: true,
        }
    }

    /// A guide of the luma of a flat grey.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "a guide answers a Result, as the drawing of the picture does"
    )]
    fn grey(rect: Rect) -> Result<Plane<f32>, JobFailure> {
        let width = u32::try_from(rect.x1 - rect.x0).unwrap();
        let height = u32::try_from(rect.y1 - rect.y0).unwrap();
        Ok(plane(width, height, |_, _| 0.5))
    }

    fn mask_of(store: &Store, mask: Option<&Mask>) -> Plane<u8> {
        let mask = mask.expect("the layer has a mask");
        assert!(mask.enabled);
        let set = store.set(&Digest::parse(&mask.pixels.0).unwrap()).unwrap();
        assert_eq!(set.format, Format::R8);
        assert_eq!((set.width, set.height, set.cell), (SIZE.0, SIZE.1, 1));
        let whole = Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(SIZE.0),
            y1: i64::from(SIZE.1),
        };
        read_r8(store, &set, whole, 0).unwrap()
    }

    #[test]
    fn skin_smoothing_is_one_smooth_layer_whose_mask_is_the_skin_without_the_eyes() {
        let store = Store::in_memory();
        let analysis = analysis(&store, |_, _| 255, |_, _| 0, vec![eyed()]);
        let skin = Skin {
            analysis: &analysis,
            strength: 0.35,
            name: NAME.to_owned(),
        };
        let layer = done(made(&store, &skin, &mut grey, &|| false, &mut |_| {}));
        assert_eq!(layer.id, "$skin");
        assert_eq!(layer.name, "Skin smoothing");
        assert_eq!(
            layer.content,
            LayerContent::Smooth(Smooth {
                strength: 0.35,
                texture: 1.0,
                radius: 0.015 * 48.0,
            })
        );
        let mask = mask_of(&store, layer.mask.as_ref());
        // The middle of the eye is taken out; the skin about it, and the cheeks, are kept.
        assert_eq!(mask.at(20, 23), 0);
        assert_eq!(mask.at(20, 31), 255);
        assert_eq!(mask.at(10, 23), 255);
        assert_eq!(mask.at(45, 50), 255);
    }

    #[test]
    fn the_skin_of_bodies_counts_as_skin() {
        let store = Store::in_memory();
        let analysis = analysis(
            &store,
            |_, _| 0,
            |x, _| if x < 30 { 255 } else { 0 },
            vec![],
        );
        let skin = Skin {
            analysis: &analysis,
            strength: 0.5,
            name: "Peau".to_owned(),
        };
        let layer = done(made(&store, &skin, &mut grey, &|| false, &mut |_| {}));
        assert_eq!(layer.name, "Peau");
        let mask = mask_of(&store, layer.mask.as_ref());
        for y in 0..SIZE.1 {
            for x in 0..=8 {
                assert_eq!(mask.at(x, y), 255, "at ({x}, {y})");
            }
            for x in 50..SIZE.0 {
                assert_eq!(mask.at(x, y), 0, "at ({x}, {y})");
            }
        }
    }

    #[test]
    fn a_picture_with_no_skin_fails_the_job() {
        let store = Store::in_memory();
        let mut bare = analysis(&store, |_, _| 0, |_, _| 0, vec![]);
        let skin = Skin {
            analysis: &bare,
            strength: 0.35,
            name: NAME.to_owned(),
        };
        let Err(failed) = made(&store, &skin, &mut grey, &|| false, &mut |_| {}) else {
            panic!("a layer is made of no skin");
        };
        assert_eq!(failed.reason, "no_skin");
        bare.parts = None;
        let skin = Skin {
            analysis: &bare,
            strength: 0.35,
            name: NAME.to_owned(),
        };
        let Err(failed) = made(&store, &skin, &mut grey, &|| false, &mut |_| {}) else {
            panic!("a layer is made of no parts");
        };
        assert_eq!(failed.reason, "no_skin");
    }

    #[test]
    fn the_radius_follows_the_widest_face_else_the_short_side() {
        let store = Store::in_memory();
        let mut wide = eyed();
        wide.width = 400.0;
        let faces = analysis(&store, |_, _| 255, |_, _| 0, vec![eyed(), wide]);
        assert_eq!(
            smoothing(&faces, (6000, 4000), 0.35),
            Smooth {
                strength: 0.35,
                texture: 1.0,
                radius: 0.015 * 400.0,
            }
        );
        let none = analysis(&store, |_, _| 255, |_, _| 0, vec![]);
        assert_eq!(
            smoothing(&none, (6000, 4000), 0.2),
            Smooth {
                strength: 0.2,
                texture: 1.0,
                radius: 0.004 * 4000.0,
            }
        );
        // Held to the least radius of a smoothing layer.
        let least = smoothing(&none, (64, 64), 0.2).radius;
        assert!((least - 0.5).abs() < 1e-12, "a radius of {least}");
    }

    /// A project of one photo `p1`, of the sample's first media.
    fn project() -> Project {
        let mut project = Project::sample();
        let mut media: Media = Media::clone(&project.media[0]);
        media.id = "m9".into();
        project.media.push(media.into());
        project.photos.push(Photo::new("p1", "m9").into());
        project
    }

    #[test]
    fn the_layer_is_added_where_its_kind_goes_in_one_change_and_told_by_the_name_it_is_given() {
        let store = Store::in_memory();
        let analysis = analysis(&store, |_, _| 255, |_, _| 0, vec![eyed()]);
        let skin = Skin {
            analysis: &analysis,
            strength: 0.35,
            name: NAME.to_owned(),
        };
        let layer = done(made(&store, &skin, &mut grey, &|| false, &mut |_| {}));
        let project = project();
        let read = done(ai::Read::of(&project, "p1"));
        let added = outcome(read, &layer);
        // No index: the layer goes where a smoothing layer goes, directly below the grade layer.
        assert_eq!(
            added.changes,
            vec![json!({ "op": "add_layer", "photo": "p1", "layer": layer })]
        );
        assert_eq!(added.changes[0]["layer"]["id"], json!("$skin"));
        assert_eq!(added.result, json!({ "layer": "$skin" }));
        assert!(!added.unrecorded);
        assert!((added.check)(&project));
        // Ids made meanwhile do not matter; another version shown does.
        let mut changed = project.clone();
        changed.next_id += 5;
        assert!((added.check)(&changed));
        let look = changed.photos[0].versions[0].clone();
        changed.photos[0].versions.push(look);
        changed.photos[0].version = 1;
        assert!(!(added.check)(&changed));
    }

    #[test]
    fn the_job_takes_a_strength_from_0_to_1() {
        let near = |asked: &Asked, strength: f64| (asked.strength - strength).abs() < 1e-12;
        assert!(near(&done(Asked::of(&json!({"kind": "skin"}))), 0.35));
        assert!(near(&done(Asked::of(&Value::Null)), 0.35));
        assert!(near(
            &done(Asked::of(&json!({"kind": "skin", "strength": 0.5}))),
            0.5
        ));
        for refused in [
            json!({"kind": "skin", "strength": 1.5}),
            json!({"kind": "sky"}),
            json!({"kind": "skin", "radius": 3.0}),
        ] {
            let Err(failed) = Asked::of(&refused) else {
                panic!("{refused} is taken");
            };
            assert_eq!(failed.reason, "params", "{refused}");
        }
    }
}
