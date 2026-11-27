//! The analysis of the picture of a photo (beauty plan BE1, spec §13.2): its faces, each with the
//! 478 points of its mesh, its pose and its width; its people, each with the 33 points of its
//! body and its mask; and its parts (background, hair, skin of the body and of the face, clothes,
//! the rest). It is what the beauty and reshape layers of a version draw from, what the `skin`,
//! `beauty` and `blemishes` jobs start from, and what the Beauty tab and the agent are told of.
//!
//! - [`detect`]: the pictures that it is made from, the background of the current version (camera
//!   raw developed, lenses corrected, no layer) turned upright and made display sRGB at the levels
//!   that each step asks for, and the maps between their pixels and the picture's.
//! - [`faces`]: tiled `BlazeFace`, the two passes of the mesh, presence, the pose, ids by width and
//!   the subjects.
//! - [`people`]: the pose detector and its landmarks, the masks of the people.
//! - [`parts`]: Selfie Multiclass, refined by the guided filter with the picture's luma.
//! - [`cache`]: analyses stored by the key of their picture, their masks first.
//!
//! Every point and rectangle of an analysis is in pixels of the picture as it is stored, and every
//! mask is an `r8` set of the corner samples of the picture's cells of 4 pixels.
//!
//! # Who analyses
//!
//! The engine fills in the analysis of every beauty and reshape layer by itself ([`after`]): at
//! every revision that names a photo, directly or through the media its current version starts
//! from, it queues one job of its own (`analyze`) for the photo and the key of its picture where a
//! layer's analysis is none or of another picture, which puts the analysis into those layers as a
//! change that is no step. The jobs that need an analysis call [`ensure`]; `photo.analysis` tells
//! what is cached and never analyses.

pub mod cache;
pub mod detect;
pub mod faces;
pub mod parts;
pub mod people;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use columbina_infer::models::Run;
use columbina_infer::{Cancel, InferError, Input, Output, Registry, Runtime};
use columbina_model::beauty::Reshape;
use columbina_model::layers::{Hash, LayerContent};
use columbina_model::photo_analysis::{band_of, mesh, Analysis};
use columbina_model::{Look, Op, Project};
use columbina_pixels::{PixelsError, Store};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use self::detect::{Background, Pictures};
use crate::log::log;
use crate::photo::geometry::{Dihedral, Framing};
use crate::photo::jobs::{JobContext, JobFailure, JobOutcome};
use crate::photo::stack::{self, LegsMap, StackParts};
use crate::photo::{draw, Hooks, Prober};
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Kind, Reply};

/// The stage of the progress of an analysis while its faces are found.
pub const FACES: &str = "faces";
/// The stage while its people are found.
pub const PEOPLE: &str = "people";
/// The stage while its parts are found.
pub const PARTS: &str = "parts";

/// A file of a model of the registry (`columbina_infer::registry`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    pub file: &'static str,
}

/// `BlazeFace` of full range (spec §12.6.1).
pub const FACE_DETECTOR: Model = Model {
    id: "blazeface_full",
    file: "blaze_face_full_range.onnx",
};
/// The face mesh (§12.6.2).
pub const FACE_MESH: Model = Model {
    id: "face_mesh",
    file: "face_landmarks_detector.onnx",
};
/// The detector of the pose (§12.6.3).
pub const POSE_DETECTOR: Model = Model {
    id: "pose_full",
    file: "pose_detector.onnx",
};
/// The landmarks of the pose (§12.6.3).
pub const POSE_LANDMARKS: Model = Model {
    id: "pose_full",
    file: "pose_landmarks_detector.onnx",
};
/// Selfie Multiclass (§12.6.4).
pub const PARTS_MODEL: Model = Model {
    id: "selfie_multiclass",
    file: "selfie_multiclass_256x256.onnx",
};
/// Every file of a model that an analysis runs.
pub const MODELS: [Model; 5] = [
    FACE_DETECTOR,
    FACE_MESH,
    POSE_DETECTOR,
    POSE_LANDMARKS,
    PARTS_MODEL,
];

/// How long a job of the engine's own that was queued for a photo and a key keeps another from
/// being queued for them, at most: once it begins it lets go itself.
const CLAIM_KEPT: Duration = Duration::from_mins(15);

/// Why an analysis could not be made: the reason a job fails with (`model`, `cancelled`,
/// `picture`, `pixels`), what happened, and the model that could not run, where one could not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub reason: &'static str,
    pub message: String,
    pub model: Option<&'static str>,
}

impl Failed {
    /// A run of `model` that failed with `error`: `cancelled` where it was cancelled, else
    /// `model`.
    #[must_use]
    pub fn of_model(model: &'static str, error: &InferError) -> Failed {
        if matches!(error, InferError::Cancelled) {
            return Failed::cancelled();
        }
        Failed {
            reason: "model",
            message: format!("{model}: {error}"),
            model: Some(model),
        }
    }

    /// The job was cancelled.
    #[must_use]
    pub fn cancelled() -> Failed {
        Failed {
            reason: "cancelled",
            message: "the analysis was cancelled".to_owned(),
            model: None,
        }
    }

    /// A picture of the photo has no map back to the picture's pixels.
    #[must_use]
    pub fn unmapped() -> Failed {
        Failed {
            reason: "picture",
            message: "a picture of the photo was drawn with no map back to its pixels".to_owned(),
            model: None,
        }
    }

    /// The pixel store could not write what the analysis is.
    #[must_use]
    pub fn of_store(error: &PixelsError) -> Failed {
        Failed {
            reason: "pixels",
            message: format!("the analysis could not be stored: {error}"),
            model: None,
        }
    }

    /// The failure of a job: of a model, with the result `{model}` (spec §11).
    #[must_use]
    pub fn job(self) -> JobFailure {
        JobFailure {
            reason: self.reason,
            message: self.message,
            result: self.model.map(|model| json!({ "model": model })),
        }
    }
}

impl From<Fault> for Failed {
    /// A picture of the photo that could not be read or drawn.
    fn from(fault: Fault) -> Failed {
        Failed {
            reason: "picture",
            message: fault.message,
            model: None,
        }
    }
}

/// What an analysis tells as it goes, and what stops it: the job's progress and its cancel.
pub struct Steps<'a> {
    pub progress: &'a mut dyn FnMut(&str, f64),
    pub cancel: &'a Cancel,
}

impl Steps<'_> {
    /// Tell that the analysis is at `share` of its way (0..1), in `stage`.
    ///
    /// # Errors
    /// The job is cancelled (`cancelled`).
    pub fn at(&mut self, stage: &str, share: f64) -> Result<(), Failed> {
        if self.cancel.is_cancelled() {
            return Err(Failed::cancelled());
        }
        (self.progress)(stage, share.clamp(0.0, 1.0));
        Ok(())
    }
}

/// The runs of the models' files that an analysis is made with (spec §12.6, `Run`): in the
/// engine closures over `Runtime::run` with the job's cancel, in the tests fakes.
pub struct Runs<'a> {
    pub faces: Run<'a>,
    pub mesh: Run<'a>,
    pub pose_detector: Run<'a>,
    pub pose_landmarks: Run<'a>,
    pub parts: Run<'a>,
}

/// The analysis of the picture that `pictures` reads, of key `key`, not yet stored: its faces,
/// its people and its parts, the progress told in the stages `faces`, `people` and `parts`.
///
/// # Errors
/// A picture cannot be drawn (`picture`), a model cannot run (`model`), or the job is cancelled
/// (`cancelled`).
pub fn analyse(
    pictures: &dyn Pictures,
    runs: &Runs<'_>,
    key: &str,
    steps: &mut Steps<'_>,
) -> Result<cache::Made, Failed> {
    let faces = faces::faces(pictures, runs, steps)?;
    steps.at(PEOPLE, 0.5)?;
    let seen = pictures.whole(detect::PEOPLE_LONG)?;
    let people = people::people(&seen, pictures.size(), runs)?;
    steps.at(PARTS, 0.75)?;
    let rects: Vec<[f64; 4]> = people.iter().map(|found| found.person.rect).collect();
    let parts = parts::parts(pictures, &seen, &rects, runs, steps)?;
    steps.at(PARTS, 1.0)?;
    Ok(cache::Made {
        key: key.to_owned(),
        picture: pictures.size(),
        upright: pictures.upright(),
        models: Registry::analysis_versions(),
        faces,
        people,
        parts: Some(parts),
    })
}

/// The analysis of the current version of `photo`: the cached one of its key, else analysed now
/// (the progress stages `faces`, `people`, `parts`; `context.cancel` read; a model that is
/// missing fails at once with reason `model` and the result `{model}`). It does not put it into
/// any layer.
///
/// # Errors
/// There is no such photo or picture (`missing`), a picture cannot be drawn (`picture`), a model
/// cannot run (`model`), the job is cancelled (`cancelled`), or the analysis cannot be stored
/// (`pixels`).
pub fn ensure(
    context: &mut JobContext<'_>,
    photo: &str,
) -> Result<(Hash, Arc<Analysis>), JobFailure> {
    let (project, key) = current(context, photo)?;
    analysis_for(context, &project, photo, &key, false)
}

/// The project as the engine has it now and the key of the picture of the current version of
/// `photo` there.
///
/// # Errors
/// There is no such photo, or no picture of it (`missing`).
pub(crate) fn current(
    context: &JobContext<'_>,
    photo: &str,
) -> Result<(Arc<Project>, String), JobFailure> {
    let project = context.parts.state.blocking_lock().snapshot();
    let key = crate::photo::store::analysis_key(&project, photo).ok_or_else(|| JobFailure {
        reason: "missing",
        message: format!("there is no picture of photo {photo} to analyse"),
        result: None,
    })?;
    Ok((project, key))
}

/// The analysis of the picture of key `key` of the current version of `photo` of `project`: the
/// one cached for the key, unless `force`; else analysed now and stored, the index of the store
/// then giving it for the key.
///
/// # Errors
/// As [`ensure`].
pub(crate) fn analysis_for(
    context: &mut JobContext<'_>,
    project: &Arc<Project>,
    photo: &str,
    key: &str,
    force: bool,
) -> Result<(Hash, Arc<Analysis>), JobFailure> {
    let parts = Arc::clone(&context.parts);
    if !force {
        if let Some(found) = cache::found(&parts.pixels, look_of(project, photo), key) {
            return Ok(found);
        }
    }
    ready(&parts.ai).map_err(Failed::job)?;
    let background = Background::new(&parts.prober, &parts.pixels, project, photo)
        .map_err(|fault| Failed::from(fault).job())?;
    let cancel = context.cancel.clone();
    let face_run = run_of(&parts.ai, FACE_DETECTOR, &cancel);
    let mesh_run = run_of(&parts.ai, FACE_MESH, &cancel);
    let detector_run = run_of(&parts.ai, POSE_DETECTOR, &cancel);
    let landmarks_run = run_of(&parts.ai, POSE_LANDMARKS, &cancel);
    let parts_run = run_of(&parts.ai, PARTS_MODEL, &cancel);
    let runs = Runs {
        faces: &face_run,
        mesh: &mesh_run,
        pose_detector: &detector_run,
        pose_landmarks: &landmarks_run,
        parts: &parts_run,
    };
    let made = {
        let mut steps = Steps {
            progress: &mut *context.progress,
            cancel: &context.cancel,
        };
        analyse(&background, &runs, key, &mut steps).map_err(Failed::job)?
    };
    cache::write(&parts.pixels, made).map_err(|error| Failed::of_store(&error).job())
}

/// The run of `model`'s file on the runtime `ai`, cancelled by `cancel`.
fn run_of<'a>(
    ai: &'a Runtime,
    model: Model,
    cancel: &'a Cancel,
) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + 'a {
    move |inputs| ai.run(model.id, model.file, inputs, cancel)
}

/// Whether every model of an analysis can run: the session of each of its files made, so that a
/// model that is missing fails the job at once, before anything is analysed.
fn ready(ai: &Runtime) -> Result<(), Failed> {
    for model in MODELS {
        if let Err(error) = ai.session(model.id, model.file) {
            return Err(Failed::of_model(model.id, &error));
        }
    }
    Ok(())
}

/// The current version of photo `photo` of `project`, where there is one.
fn look_of<'p>(project: &'p Project, photo: &str) -> Option<&'p Look> {
    project
        .photos
        .iter()
        .find(|found| found.id == photo)
        .and_then(|found| found.current())
}

/// Whether a beauty or reshape layer of the current version of `photo` of `project` still needs
/// an analysis of the picture of key `key`: its analysis is none, or is not of that key (one that
/// cannot be read is not).
pub(crate) fn needed(project: &Project, photo: &str, key: &str, store: &Store) -> bool {
    look_of(project, photo).is_some_and(|look| {
        analyses(look).into_iter().any(|analysis| {
            analysis.is_none_or(|hash| cache::key_of(store, hash).as_deref() != Some(key))
        })
    })
}

/// A beauty or reshape layer that an analysis is put into: its id, and its content as it was read
/// and as it is made.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fill {
    pub layer: String,
    pub read: LayerContent,
    pub made: LayerContent,
}

/// The beauty and reshape layers of the current version of `photo` of `project` that the
/// analysis `hash` of the picture of key `key` is put into: those whose analysis is none; with
/// `force`, every one whose analysis is another; without, those whose analysis is not of that key
/// (one that cannot be read is not).
pub(crate) fn filled(
    project: &Project,
    photo: &str,
    key: &str,
    hash: &Hash,
    force: bool,
    store: &Store,
) -> Vec<Fill> {
    let Some(look) = look_of(project, photo) else {
        return Vec::new();
    };
    look.layers
        .iter()
        .filter_map(|layer| {
            let own = match &layer.content {
                LayerContent::Beauty(beauty) => beauty.analysis.as_ref(),
                LayerContent::Reshape(reshape) => reshape.analysis.as_ref(),
                _ => return None,
            };
            let kept = own.is_some_and(|own| {
                own == hash || (!force && cache::key_of(store, own).is_some_and(|of| of == key))
            });
            (!kept).then(|| Fill {
                layer: layer.id.clone(),
                read: layer.content.clone(),
                made: with_analysis(&layer.content, hash),
            })
        })
        .collect()
}

/// `content` of a beauty or reshape layer with its analysis made `hash`; any other as it is.
fn with_analysis(content: &LayerContent, hash: &Hash) -> LayerContent {
    let mut made = content.clone();
    match &mut made {
        LayerContent::Beauty(beauty) => beauty.analysis = Some(hash.clone()),
        LayerContent::Reshape(reshape) => reshape.analysis = Some(hash.clone()),
        _ => {}
    }
    made
}

/// Whether the current version of `photo` of `project` still has a picture of key `key` and
/// every layer of `read` (by its id) the content that it was read with.
fn as_read(project: &Project, photo: &str, key: &str, read: &[(String, LayerContent)]) -> bool {
    let Some(look) = look_of(project, photo) else {
        return false;
    };
    crate::photo::store::analysis_key(project, photo).as_deref() == Some(key)
        && read.iter().all(|(layer, content)| {
            look.layers
                .iter()
                .any(|now| now.id == *layer && now.content == *content)
        })
}

/// The outcome of the `analyze` job once the analysis `hash` of the picture of key `key` of the
/// current version of `photo` is made: the `set_layer {content}` of each layer of [`filled`],
/// as the engine's own change (no step), applied only where the version still has that key and
/// those layers are as they were read; and `result`.
pub(crate) fn outcome(
    project: &Project,
    photo: &str,
    key: &str,
    hash: &Hash,
    force: bool,
    store: &Store,
    result: Value,
) -> JobOutcome {
    let fills = filled(project, photo, key, hash, force, store);
    let changes = fills
        .iter()
        .map(|fill| {
            json!({
                "op": "set_layer",
                "photo": photo,
                "layer": fill.layer,
                "content": fill.made,
            })
        })
        .collect();
    let read: Vec<(String, LayerContent)> = fills
        .into_iter()
        .map(|fill| (fill.layer, fill.read))
        .collect();
    let (photo, key) = (photo.to_owned(), key.to_owned());
    JobOutcome {
        changes,
        check: Box::new(move |project: &Project| as_read(project, &photo, &key, &read)),
        result,
        unrecorded: true,
    }
}

/// The face outlines (`mesh::OVAL`) of an analysis, in pixels of the picture: what the `faces`
/// tool draws. A face whose mesh lacks a point of the oval has none.
#[must_use]
pub fn outlines(analysis: &Analysis) -> Vec<Vec<[f64; 2]>> {
    analysis
        .faces
        .iter()
        .filter_map(|face| {
            let outline: Vec<[f64; 2]> = mesh::OVAL
                .iter()
                .filter_map(|&index| face.landmarks.get(index))
                .map(|point| [point[0], point[1]])
                .collect();
            (outline.len() == mesh::OVAL.len()).then_some(outline)
        })
        .collect()
}

/// The photos that the operations `done` name: directly, and by the media that they set or add.
#[derive(Default)]
struct Named<'a> {
    photos: BTreeSet<&'a str>,
    media: BTreeSet<&'a str>,
}

impl<'a> Named<'a> {
    /// What `done` names of what may change the analysis that a photo's beauty and reshape
    /// layers need: the photos it adds, whose versions, frame, camera raw, lens or layers it
    /// changes, and the media it sets or adds (whose file, size or orientation is in the key of a
    /// picture).
    fn of(done: &'a [Op]) -> Named<'a> {
        let mut named = Named::default();
        for op in done {
            match op {
                Op::AddPhotos { photos } => {
                    named
                        .photos
                        .extend(photos.iter().map(|place| place.photo.id.as_str()));
                }
                Op::SetPhotoFrame { photo, .. }
                | Op::SetPhotoLens { photo, .. }
                | Op::SetPhotoRaw { photo, .. }
                | Op::AddVersion { photo, .. }
                | Op::RemoveVersion { photo, .. }
                | Op::SetVersion { photo, .. }
                | Op::ChooseVersion { photo, .. }
                | Op::AddLayer { photo, .. }
                | Op::RemoveLayer { photo, .. }
                | Op::SetLayer { photo, .. }
                | Op::MoveLayer { photo, .. } => {
                    named.photos.insert(photo.as_str());
                }
                Op::SetMedia { id, .. } => {
                    named.media.insert(id.as_str());
                }
                Op::AddMedia { media, .. } => {
                    named.media.insert(media.id.as_str());
                }
                _ => {}
            }
        }
        named
    }

    fn is_empty(&self) -> bool {
        self.photos.is_empty() && self.media.is_empty()
    }
}

/// The analysis of each beauty and reshape layer of `look`, none where one has none.
fn analyses(look: &Look) -> Vec<Option<&Hash>> {
    look.layers
        .iter()
        .filter_map(|layer| match &layer.content {
            LayerContent::Beauty(beauty) => Some(beauty.analysis.as_ref()),
            LayerContent::Reshape(reshape) => Some(reshape.analysis.as_ref()),
            _ => None,
        })
        .collect()
}

/// Whether the analysis `analysis` is known to be of the picture of key `key`. One that this
/// engine has not written or read is not known to be, and is looked at by the job.
fn fits(analysis: Option<&Hash>, key: &str) -> bool {
    analysis
        .and_then(cache::known_key)
        .is_some_and(|known| known == key)
}

/// The photos of `project` that an analysis is to be put into after the operations `done`
/// (spec §13.2.5), each with the key of its picture: those that `done` names, directly or by the
/// media that their current version starts from, whose current version has a beauty or a
/// reshape layer whose analysis is none or is not known to be of that key. Pure: it reads no
/// file.
#[must_use]
pub fn wanted(project: &Arc<Project>, done: &[Op]) -> Vec<(String, String)> {
    let named = Named::of(done);
    if named.is_empty() {
        return Vec::new();
    }
    let mut wanted = Vec::new();
    for photo in &project.photos {
        let Some(look) = photo.current() else {
            continue;
        };
        let drawn = look.media.as_deref().unwrap_or(&photo.media);
        if !named.photos.contains(photo.id.as_str()) && !named.media.contains(drawn) {
            continue;
        }
        let analyses = analyses(look);
        if analyses.is_empty() {
            continue;
        }
        let Some(key) = crate::photo::store::analysis_key(project, &photo.id) else {
            continue;
        };
        if analyses.iter().any(|&analysis| !fits(analysis, &key)) {
            wanted.push((photo.id.clone(), key));
        }
    }
    wanted
}

/// Fill in the analyses of the beauty and reshape layers after a revision (spec §13.2.5, §11.1):
/// for each photo and key of [`wanted`], one job `analyze` of the engine's own (asked by none,
/// told to nobody), one per photo and key at a time ([`claim`]). It never blocks and never locks
/// `State`: it only queues jobs, whose queue has a lock of its own.
pub fn after(hooks: &Hooks, project: &Arc<Project>, done: &[Op]) {
    for (photo, key) in wanted(project, done) {
        if claim(&hooks.pixels, &photo, &key) {
            let _ = hooks
                .jobs
                .ask_internal(&photo, json!({ "kind": "analyze", "key": key }));
        }
    }
}

/// A job of the engine's own queued for a photo and the key of its picture, by the store of the
/// engine that queued it.
struct Claim {
    store: Weak<Store>,
    photo: String,
    key: String,
    at: Instant,
}

impl Claim {
    fn is(&self, store: &Arc<Store>, photo: &str, key: &str) -> bool {
        std::ptr::eq(self.store.as_ptr(), Arc::as_ptr(store))
            && self.photo == photo
            && self.key == key
    }
}

static CLAIMS: Mutex<Vec<Claim>> = Mutex::new(Vec::new());

fn claims() -> MutexGuard<'static, Vec<Claim>> {
    CLAIMS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Claim the job of the engine whose store is `store` for photo `photo` and key `key`: false
/// where one is queued already and has not begun (nor been queued more than [`CLAIM_KEPT`]
/// ago, nor of an engine that is gone).
pub(crate) fn claim(store: &Arc<Store>, photo: &str, key: &str) -> bool {
    let mut claims = claims();
    let now = Instant::now();
    claims.retain(|claim| {
        claim.store.strong_count() > 0 && now.duration_since(claim.at) < CLAIM_KEPT
    });
    if claims.iter().any(|claim| claim.is(store, photo, key)) {
        return false;
    }
    claims.push(Claim {
        store: Arc::downgrade(store),
        photo: photo.to_owned(),
        key: key.to_owned(),
        at: now,
    });
    true
}

/// Let go of the claim of [`claim`]: the job begins, and a later revision may queue another.
pub(crate) fn release(store: &Arc<Store>, photo: &str, key: &str) {
    claims().retain(|claim| !claim.is(store, photo, key));
}

/// Whether `method` is this module's: `photo.analysis`.
#[must_use]
pub fn is_method(method: &str) -> bool {
    method == "photo.analysis"
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    photo: String,
}

/// `photo.analysis {photo}`: the cached analysis of the current version of the photo (spec
/// §13.2.6), never one analysed now ([`answer`]).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if !is_method(method) {
        return Err(Fault::new(
            rpc::METHOD_NOT_FOUND,
            format!("there is no method {method}"),
        )
        .into());
    }
    let asked: Asked = rpc::params(method, r#"{"photo": "p1"}"#, params)?;
    let project = session::snapshot(engine).await;
    draw::photo_of(&project, &asked.photo)?;
    let store = Arc::clone(engine.pixels());
    let prober = Arc::clone(engine.prober());
    let result = tokio::task::spawn_blocking(move || told(&store, &prober, &project, &asked.photo))
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// What `photo.analysis` answers of photo `photo` of `project`: its cached analysis read from
/// `store`, and the hints of its reshape layer worked out with `prober`'s drawer. This blocks
/// while the analysis is read and the field of the reshape layer is made.
fn told(
    store: &Store,
    prober: &Prober,
    project: &Arc<Project>,
    photo: &str,
) -> Result<Value, Fault> {
    let analysis = crate::photo::store::analysis_key(project, photo)
        .and_then(|key| cache::found(store, look_of(project, photo), &key))
        .map(|(_, analysis)| analysis);
    let hints = analysis
        .as_ref()
        .and_then(|_| reshape_hints(store, prober, project, photo));
    answer(project, photo, analysis.as_deref(), hints)
}

/// What the reshape layer of the current version of `photo` tells (spec §13.4.4, §13.4.5): the
/// lines that the body's warp bends and the faces of other people inside the band of the legs,
/// from its field (`stack::reshape::field`); both 0 where it moves nothing; none where the
/// version has no reshape layer or its field cannot be made (which is told).
fn reshape_hints(
    store: &Store,
    prober: &Prober,
    project: &Project,
    photo: &str,
) -> Option<(u32, u32)> {
    let (found, _) = draw::photo_of(project, photo).ok()?;
    let look = found.current()?;
    let reshape: &Reshape = look.layers.iter().find_map(|layer| match &layer.content {
        LayerContent::Reshape(reshape) => Some(&**reshape),
        _ => None,
    })?;
    let field = prober.with(|drawer| {
        let parts = StackParts {
            store,
            drawer,
            project,
            photo,
            look,
        };
        stack::reshape::field(&parts, reshape)
    });
    match field {
        Ok(field) => Some(field.map_or((0, 0), |field| (field.bent, field.legs_faces))),
        Err(fault) => {
            log(
                "photo_analysis_reshape",
                &json!({"photo": photo, "message": fault.message}),
            );
            None
        }
    }
}

/// How the points of a picture are put on its photo as it is framed: through the legs map of its
/// version (spec §6.7), then its framing over the grown picture (§2).
struct Shown {
    framing: Framing,
    legs: Option<Arc<LegsMap>>,
}

impl Shown {
    /// Of `look`, whose picture is of `picture` pixels as it is stored and is put upright by
    /// `upright`.
    fn new(look: &Look, picture: (u32, u32), upright: Dihedral) -> Shown {
        let grown = stack::canvas_size(picture, upright, look);
        Shown {
            framing: Framing::new(grown, upright, &look.frame),
            legs: stack::legs(look, picture, upright),
        }
    }

    /// Where a point of the picture is on the photo, in output pixels.
    fn point(&self, point: (f64, f64)) -> (f64, f64) {
        let grown = self
            .legs
            .as_ref()
            .map_or(point, |legs| legs.grown_of_picture(point));
        self.framing
            .output_of_shown(self.framing.shown_of_stored(grown))
    }

    /// A rectangle of the picture (x, y, width, height) as the bounds of its corners on the
    /// photo, in output pixels.
    fn rect(&self, rect: [f64; 4]) -> [f64; 4] {
        let [x, y, width, height] = rect;
        detect::bounds(
            [
                (x, y),
                (x + width, y),
                (x, y + height),
                (x + width, y + height),
            ]
            .map(|corner| self.point(corner)),
        )
    }
}

/// The answer of `photo.analysis` of photo `photo` of `project` whose cached analysis is
/// `analysis` (none where there is none: `analysed` false) and whose reshape layer tells `reshape`
/// (`bent`, `legs_faces`; none where it has none): the faces and the people with their rectangles
/// in output pixels of the photo as it is framed now, each person with its band of the legs
/// (`band_of`: rows of the upright picture) where it has one.
///
/// # Errors
/// There is no such photo or version (`-32602`).
pub fn answer(
    project: &Project,
    photo: &str,
    analysis: Option<&Analysis>,
    reshape: Option<(u32, u32)>,
) -> Result<Value, Fault> {
    let (found, media) = draw::photo_of(project, photo)?;
    let Some(analysis) = analysis else {
        return Ok(json!({"photo": photo, "analysed": false, "faces": [], "people": []}));
    };
    let look = found.current().ok_or_else(|| {
        Fault::params(format!("photo {photo} has no version {}", found.version))
            .with_data(json!({"reason": "version"}))
    })?;
    let shown = Shown::new(
        look,
        (analysis.picture[0], analysis.picture[1]),
        draw::upright_of(media),
    );
    let faces: Vec<Value> = analysis
        .faces
        .iter()
        .map(|face| {
            json!({
                "id": face.id,
                "rect": shown.rect(face.rect),
                "width": face.width,
                "score": face.score,
                "subject": face.subject,
                "yaw": face.yaw,
                "pitch": face.pitch,
                "roll": face.roll,
            })
        })
        .collect();
    let people: Vec<Value> = analysis
        .people
        .iter()
        .map(|person| {
            let mut entry = json!({
                "id": person.id,
                "rect": shown.rect(person.rect),
                "score": person.score,
            });
            if let Some((band, _)) = band_of(analysis, Some(person.id.as_str())) {
                entry["band"] = json!(band);
            }
            entry
        })
        .collect();
    let mut answered = json!({"photo": photo, "analysed": true, "faces": faces, "people": people});
    if let Some((bent, legs_faces)) = reshape {
        answered["reshape"] = json!({"bent": bent, "legs_faces": legs_faces});
    }
    Ok(answered)
}
