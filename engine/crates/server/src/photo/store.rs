//! The pixel store of the project as the engine holds it (photo spec §5): opened in the folder of
//! the project ([`open`]); the checks of the pixels that the operations of a client's transaction
//! name, before it is applied ([`check_transaction`], §5.5); the key of the analysis of the
//! picture of a version ([`analysis_key`], §13.2.4); and the garbage, collected once a start of
//! the engine, only where it is asked for ([`start_garbage`], §5.6).
//!
//! # The checks
//!
//! The model checks only the form of a hash (64 lowercase hexadecimal digits); what it names is
//! checked here. Each hash that an operation names ([`hashes_of_op`]) goes into the picture of a
//! version: of the current version of the photo that `add_layer`, `set_layer` and
//! `set_photo_selection` name, of the version that `add_version` adds, of each version of a
//! photo that `add_photos` adds. That picture is found as the transaction leaves it when the
//! operation is applied ([`named_by`]: a photo or a version added before it, a version chosen,
//! the still of a version set), and its size is that of its still as it is stored, read once of
//! each file ([`picture_size`]), or what the facts of its media say where the still cannot be
//! read. A set must be there (else `missing_pixels`, as a hash staged in memory, which never
//! reaches the disk, is), of the format and the cell that its place needs (`pixels_format`), and,
//! of a mask, a selection, a field or a freeze mask, of the size of that picture (`pixels_size`);
//! an analysis only needs to be there. Undo, redo and the engine's own changes are not checked:
//! they name only what was there.
//!
//! # The garbage
//!
//! It runs only where the variable `COLUMBINA_PIXELS_GARBAGE` is `1`. Else the files that nothing
//! names any more stay, and `pixels` only grows: a `project.json` that is missing or older (a
//! checkout of git, a copy put back), or a folder that a sync has brought only in part, names too
//! little, and what the garbage deletes for that cannot be had back. Where it runs, it guards
//! against each of these:
//!
//! - It deletes nothing in a session that opened no `project.json` (a new, empty project names
//!   nothing), nor in one whose journal held edits that the project lacks (kept beside it, and
//!   naming what the project does not).
//! - It deletes nothing where a set or an analysis that the project names is not there
//!   ([`required_of`]), or a tile of a set that is kept, or where any file cannot be looked at
//!   for another reason than that it is not there.
//! - It deletes a file only once it has been unnamed for 30 days
//!   ([`columbina_pixels::UNNAMED_FOR`]): the first collection that sees a file unnamed writes
//!   when into `pixels/index/unnamed.json`, and a later one deletes it once 30 days have passed
//!   since by the clock, seen unnamed by collections no more than a week apart
//!   ([`columbina_pixels::SEEN_WITHIN`]); one that is named again in between leaves the record,
//!   on every path, a collection that fails too. So an older
//!   `project.json` that is put back on day 29 deletes nothing that the newer one named.
//!
//! Content addressing makes a file written in an older session come back unchanged, so the
//! garbage keeps all that this session may name: what the project as it was opened and as it is
//! then name, what every step that can be undone or redone names, and every digest that the store
//! wrote, read or staged in this session. A digest is named by a JSON text where it is a string of
//! 64 lowercase hexadecimal digits in it ([`keep_named`]): a digest of media that is no file of
//! the store is kept for nothing, which is harmless. The store follows what is kept to the tiles
//! of its sets and the sets of its analyses, and deletes the rest that is older than the start.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use columbina_infer::Registry;
use columbina_model::layers::{hashes_of_op, Hash, Needs, FIELD_CELL};
use columbina_model::lens::Lens;
use columbina_model::raw::CameraRaw;
use columbina_model::{Change, Look, Media, Op, Photo, Project};
use columbina_pixels::{Collected, Digest, Format, PixelsError, Store, TileSet};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::geometry::Dihedral;
use super::jobs::Jobs;
use super::still::{Library, Stamp, Wanted};
use crate::log::log;
use crate::rpc::{self, Fault};
use crate::session::Engine;

/// The variable that asks for the garbage of the store, where it is `1`. The module says why the
/// garbage is off otherwise.
pub const GARBAGE_VARIABLE: &str = "COLUMBINA_PIXELS_GARBAGE";

/// How long after the project is opened the garbage of its store is collected (photo spec §5.6),
/// where it is asked for.
pub const GARBAGE_AFTER: Duration = Duration::from_mins(1);

/// How long the garbage waits again while a job runs or a stroke is staged.
const GARBAGE_AGAIN: Duration = Duration::from_secs(5);

/// How many stills' sizes are kept, read for the checks; more, and all are let go.
const SIZES_KEPT: usize = 1024;

/// The pixel store of the project in `project`: in its folder (`pixels/`, made at its first
/// write); in memory where `project` is no folder (as in the tests). A `pixels` that cannot be
/// used (a link, a junction or a file) is logged, and neither read nor written: every write then
/// fails with the reason ([`Store::refusing`]), so that nothing is named as if it were kept. What
/// the store tells goes to the log of the engine, which never waits for stderr.
#[must_use]
pub fn open(project: &Path) -> Store {
    if !project.is_dir() {
        return Store::in_memory().with_log(log);
    }
    match Store::open(project) {
        Ok(store) => store.with_log(log),
        Err(error) => {
            log(
                "pixels_refused",
                &json!({
                    "project": project.to_string_lossy(),
                    "message": error.to_string(),
                }),
            );
            Store::refusing(&error).with_log(log)
        }
    }
}

/// What the key of an analysis is made of, in this order (photo spec §13.2.4).
#[derive(Serialize)]
struct Keyed<'a> {
    /// The digest of the identity of the media that the version starts from.
    media: &'a str,
    raw: Option<&'a CameraRaw>,
    lens: Option<&'a Lens>,
    /// How the media puts the picture upright: quarter turns clockwise, and a mirror.
    upright: [u32; 2],
    /// How the Transform of the lens is turned (the media's, then the frame's turns and flips),
    /// where it is not the identity.
    shown: Option<[u32; 2]>,
    /// The versions of the models of an analysis, by their ids.
    models: BTreeMap<String, String>,
}

/// A dihedral as the key of an analysis writes it: quarter turns clockwise, and 1 for a mirror.
fn written(dihedral: Dihedral) -> [u32; 2] {
    [u32::from(dihedral.quarters % 4), u32::from(dihedral.mirror)]
}

/// The key of the analysis of the picture of the current version of photo `photo` (photo spec
/// §13.2.4): the SHA-256, in hexadecimal, of the compact JSON of what moves the pixels of the
/// picture that it starts from (the media, how its camera raw is developed, its lens corrections,
/// how the media puts it upright, how the Transform of the lens is turned where it has one) and
/// of the versions of the models of an analysis. None where there is no such photo, or it has no
/// current version, or its media is not there.
#[must_use]
pub fn analysis_key(project: &Project, photo: &str) -> Option<String> {
    let found = project.photos.iter().find(|found| found.id == photo)?;
    let look = found.current()?;
    let drawn = look.media.as_deref().unwrap_or(&found.media);
    let media = project.media.iter().find(|media| media.id == drawn)?;
    let upright = super::draw::upright_of(media);
    let frame = &look.frame;
    // The Transform's homography is made in the orientation shown (`photo/lens.rs::correction`):
    // the frame's turns and flips move the picture under the bitmaps only while it is there.
    let shown = look
        .lens
        .as_ref()
        .filter(|lens| !lens.transform.is_identity())
        .map(|_| {
            written(upright.then(Dihedral::of_frame(
                frame.turns,
                frame.flip_horizontal,
                frame.flip_vertical,
            )))
        });
    let keyed = Keyed {
        media: &media.identity.digest,
        raw: look.raw.as_ref(),
        lens: look.lens.as_ref(),
        upright: written(upright),
        shown,
        models: Registry::analysis_versions(),
    };
    let bytes = serde_json::to_vec(&keyed).ok()?;
    Some(format!("{:x}", Sha256::digest(&bytes)))
}

/// The picture that a hash goes into: the still that the version starts from (by its media), and
/// how its camera raw is developed.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub media: String,
    pub raw: Option<CameraRaw>,
}

impl Source {
    /// The picture of `look`, a version of a photo of the still `media`.
    fn of(media: &str, look: &Look) -> Source {
        Source {
            media: look.media.clone().unwrap_or_else(|| media.to_owned()),
            raw: look.raw.clone(),
        }
    }
}

/// A hash that an operation of a client's transaction names: the place of the operation in the
/// transaction, the hash, what its place needs, and the picture that it goes into, where that is
/// known (not of a photo or a version that is not there, which the model refuses itself).
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub index: usize,
    pub hash: Hash,
    pub needs: Needs,
    pub source: Option<Source>,
}

/// What the operations of a transaction leave of a photo as far as they have gone: the media of
/// the photo, the media and the camera raw that each of its versions starts from, and its current
/// version.
#[derive(Clone, Debug)]
struct Walked {
    media: String,
    versions: Vec<(Option<String>, Option<CameraRaw>)>,
    current: usize,
}

impl Walked {
    fn of(photo: &Photo) -> Walked {
        Walked {
            media: photo.media.clone(),
            versions: photo
                .versions
                .iter()
                .map(|look| (look.media.clone(), look.raw.clone()))
                .collect(),
            current: photo.version,
        }
    }

    /// The picture of its current version.
    fn current(&self) -> Option<Source> {
        let (media, raw) = self.versions.get(self.current)?;
        Some(Source {
            media: media.clone().unwrap_or_else(|| self.media.clone()),
            raw: raw.clone(),
        })
    }
}

/// The photos of a project as a transaction goes through its operations: those that the
/// operations so far changed, by their ids (none: taken away), over those of the project.
struct Walk<'p> {
    project: &'p Project,
    changed: HashMap<String, Option<Walked>>,
}

impl Walk<'_> {
    /// Photo `id` as the operations so far leave it.
    fn photo(&self, id: &str) -> Option<Walked> {
        if let Some(walked) = self.changed.get(id) {
            return walked.clone();
        }
        self.project
            .photos
            .iter()
            .find(|photo| photo.id == id)
            .map(|photo| Walked::of(photo))
    }

    /// Photo `id` changed by `change`, where it is there.
    fn change(&mut self, id: &str, change: impl FnOnce(&mut Walked)) {
        if let Some(mut walked) = self.photo(id) {
            change(&mut walked);
            self.changed.insert(id.to_owned(), Some(walked));
        }
    }

    /// What `op` changes of the pictures of photos, taken in.
    fn take(&mut self, op: &Op) {
        match op {
            Op::AddPhotos { photos } => {
                for placed in photos.iter().filter(|placed| !placed.photo.id.is_empty()) {
                    let walked = Walked::of(&placed.photo);
                    self.changed.insert(placed.photo.id.clone(), Some(walked));
                }
            }
            Op::RemovePhotos { photos } => {
                for id in photos {
                    self.changed.insert(id.clone(), None);
                }
            }
            Op::AddVersion { photo, look, index } => self.change(photo, |walked| {
                // A version of no look given is a copy of the current one.
                let version = look.as_ref().map_or_else(
                    || {
                        walked
                            .versions
                            .get(walked.current)
                            .cloned()
                            .unwrap_or((None, None))
                    },
                    |look| (look.media.clone(), look.raw.clone()),
                );
                let at = index
                    .unwrap_or(walked.versions.len())
                    .min(walked.versions.len());
                walked.versions.insert(at, version);
                if at <= walked.current {
                    walked.current += 1;
                }
            }),
            Op::RemoveVersion { photo, index } => self.change(photo, |walked| {
                if *index < walked.versions.len() && *index != walked.current {
                    walked.versions.remove(*index);
                    if *index < walked.current {
                        walked.current -= 1;
                    }
                }
            }),
            Op::SetVersion {
                photo,
                index,
                media: Some(media),
                ..
            } => self.change(photo, |walked| {
                if let Some(version) = walked.versions.get_mut(*index) {
                    version.0.clone_from(media);
                }
            }),
            Op::ChooseVersion { photo, index } => self.change(photo, |walked| {
                walked.current = *index;
            }),
            Op::SetPhotoRaw { photo, raw } => self.change(photo, |walked| {
                let current = walked.current;
                if let Some(version) = walked.versions.get_mut(current) {
                    version.1.clone_from(raw);
                }
            }),
            _ => {}
        }
    }
}

/// The hashes of `op`, the `index`th of its transaction, each going into `source`.
fn named_in(named: &mut Vec<Named>, index: usize, op: &Op, source: Option<&Source>) {
    named.extend(hashes_of_op(op).into_iter().map(|(hash, needs)| Named {
        index,
        hash: hash.clone(),
        needs,
        source: source.cloned(),
    }));
}

/// Every hash that the operations `ops` (each with its place in its transaction) name, with the
/// picture that it goes into as the operations before it leave `project` (photo spec §5.5).
#[must_use]
pub fn named_by(project: &Project, ops: &[(usize, &Op)]) -> Vec<Named> {
    let mut walk = Walk {
        project,
        changed: HashMap::new(),
    };
    let mut named = Vec::new();
    for &(index, op) in ops {
        match op {
            Op::AddPhotos { photos } => {
                // Each look of each photo goes into a picture of its own.
                for placed in photos {
                    for look in &placed.photo.versions {
                        let source = Source::of(&placed.photo.media, look);
                        let carried = Op::AddVersion {
                            photo: String::new(),
                            look: Some(look.clone()),
                            index: None,
                        };
                        named_in(&mut named, index, &carried, Some(&source));
                    }
                }
            }
            Op::AddVersion {
                photo,
                look: Some(look),
                ..
            } => {
                let source = walk
                    .photo(photo)
                    .map(|walked| Source::of(&walked.media, look));
                named_in(&mut named, index, op, source.as_ref());
            }
            Op::AddLayer { photo, .. }
            | Op::SetLayer { photo, .. }
            | Op::SetPhotoSelection { photo, .. } => {
                let source = walk.photo(photo).as_ref().and_then(Walked::current);
                named_in(&mut named, index, op, source.as_ref());
            }
            _ => {}
        }
        walk.take(op);
    }
    named
}

/// The format and the cell of a set that a place of `needs` takes; none of an analysis.
fn form_of(needs: Needs) -> Option<(Format, u32)> {
    match needs {
        Needs::Pixel => Some((Format::Rgba16f, 1)),
        Needs::Mask => Some((Format::R8, 1)),
        Needs::Field => Some((Format::Rg16f, FIELD_CELL)),
        Needs::Freeze => Some((Format::R8, FIELD_CELL)),
        Needs::Analysis => None,
    }
}

/// A format as a set writes it.
fn format_name(format: Format) -> &'static str {
    match format {
        Format::Rgba16f => "rgba16f",
        Format::R8 => "r8",
        Format::Rg16f => "rg16f",
    }
}

/// How many samples a set of `cell` has over a picture of `picture` pixels: its pixels of cell 1;
/// the corners of its cells of a larger cell (photo spec §5.1).
fn samples_over(picture: (u32, u32), cell: u32) -> (u32, u32) {
    if cell <= 1 {
        picture
    } else {
        (picture.0.div_ceil(cell) + 1, picture.1.div_ceil(cell) + 1)
    }
}

/// The refusal of a hash that is not in the store.
fn missing_pixels(named: &Named) -> Fault {
    Fault::params(format!(
        "operation {} names pixels that are not in the project: {}",
        named.index, named.hash.0
    ))
    .with_data(json!({"reason": "missing_pixels", "index": named.index, "hash": named.hash}))
}

/// The refusal of a set of another format or cell than its place takes.
fn pixels_format(named: &Named, set: &TileSet, (format, cell): (Format, u32)) -> Fault {
    Fault::params(format!(
        "operation {} names a set of {} of cell {} where its place takes {} of cell {}: {}",
        named.index,
        format_name(set.format),
        set.cell,
        format_name(format),
        cell,
        named.hash.0
    ))
    .with_data(json!({
        "reason": "pixels_format",
        "index": named.index,
        "hash": named.hash,
        "format": set.format,
        "cell": set.cell,
    }))
}

/// The refusal of a set that is not of the size of the picture that it goes into.
fn pixels_size(named: &Named, set: &TileSet, wanted: (u32, u32)) -> Fault {
    Fault::params(format!(
        "operation {} names a set of {} × {} where the picture takes {} × {}: {}",
        named.index, set.width, set.height, wanted.0, wanted.1, named.hash.0
    ))
    .with_data(json!({
        "reason": "pixels_size",
        "index": named.index,
        "hash": named.hash,
        "width": set.width,
        "height": set.height,
        "wanted": [wanted.0, wanted.1],
    }))
}

/// Check what `named` names against `store` (photo spec §5.5): each set there, of the format and
/// the cell that its place takes, and of the size of its picture (`size_of`, asked once of each
/// picture; none: not known, and not checked); each analysis there. A hash that is not of the
/// form of one is left to the model, which refuses it.
///
/// # Errors
/// The first that is not so: `-32602` with the reason `missing_pixels`, `pixels_format` or
/// `pixels_size`, the place of its operation and its hash.
pub fn check_named(
    store: &Store,
    named: &[Named],
    size_of: &dyn Fn(&Source) -> Option<(u32, u32)>,
) -> Result<(), Fault> {
    let mut sizes: Vec<(&Source, Option<(u32, u32)>)> = Vec::new();
    for one in named {
        let Some(digest) = Digest::parse(&one.hash.0) else {
            continue;
        };
        // What is staged is never on the disk: an operation names only what is.
        if digest.is_provisional() {
            return Err(missing_pixels(one));
        }
        let Some(form) = form_of(one.needs) else {
            if store.has(columbina_pixels::Kind::Analysis, &digest) {
                continue;
            }
            return Err(missing_pixels(one));
        };
        let set = store.set(&digest).map_err(|_| missing_pixels(one))?;
        if (set.format, set.cell) != form {
            return Err(pixels_format(one, &set, form));
        }
        if one.needs == Needs::Pixel {
            continue;
        }
        let Some(source) = &one.source else {
            continue;
        };
        let known = sizes.iter().find(|(asked, _)| *asked == source);
        let picture = if let Some((_, size)) = known {
            *size
        } else {
            let size = size_of(source);
            sizes.push((source, size));
            size
        };
        let Some(picture) = picture else {
            continue;
        };
        let wanted = samples_over(picture, form.1);
        if (set.width, set.height) != wanted {
            return Err(pixels_size(one, &set, wanted));
        }
    }
    Ok(())
}

/// The sizes of stills as they are stored, by their files as they are.
type Sizes = Mutex<HashMap<(PathBuf, Stamp), (u32, u32)>>;

/// The sizes of stills as they are stored, by their files as they are, read for the checks.
fn sizes() -> &'static Sizes {
    static SIZES: OnceLock<Sizes> = OnceLock::new();
    SIZES.get_or_init(Mutex::default)
}

/// The size of the picture of `media` as the facts of its media say: as it is stored (the facts
/// of a still give its width and height before its rotation is done).
fn stored_of_facts(media: &Media) -> Option<(u32, u32)> {
    media
        .facts
        .video
        .as_ref()
        .map(|video| (video.width, video.height))
        .filter(|(width, height)| *width > 0 && *height > 0)
}

/// The size, as it is stored, of the picture that `source` names in `project`: that of its still
/// as `library` reads it, kept of each file as it is once read; else, where it cannot be read,
/// what the facts of its media say. None of media that is not there. This blocks while the still
/// is read.
#[must_use]
pub fn picture_size(library: &Library, project: &Project, source: &Source) -> Option<(u32, u32)> {
    let media = project
        .media
        .iter()
        .find(|media| media.id == source.media)?;
    let path = PathBuf::from(&media.path);
    if let Ok(stamp) = Stamp::of(&path) {
        let key = (path, stamp);
        let kept = sizes()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .copied();
        if kept.is_some() {
            return kept;
        }
        if let Ok(picture) = library.picture(&Wanted::any(media, source.raw.as_ref())) {
            let size = picture.still.size();
            let mut kept = sizes().lock().unwrap_or_else(PoisonError::into_inner);
            if kept.len() >= SIZES_KEPT {
                kept.clear();
            }
            kept.insert(key, size);
            return Some(size);
        }
    }
    stored_of_facts(media)
}

/// Refuse a client's transaction (`inputs`, as `transaction.apply` read them) whose operations
/// name pixels that are not in the project's store, or not of the kind or the size that their
/// places take (photo spec §5.5). The project is read as it is now; the store and the stills are
/// read on a thread of their own. A transaction that names no pixels is not looked at further.
///
/// # Errors
/// As [`check_named`]; or the thread that reads failed (`-32002`).
pub async fn check_transaction(
    engine: &Engine,
    inputs: &[crate::names::Input],
) -> Result<(), Fault> {
    let ops: Vec<(usize, &Op)> = inputs
        .iter()
        .enumerate()
        .filter_map(|(index, input)| match &input.change {
            Change::Op(op) => Some((index, op)),
            Change::Edit(_) => None,
        })
        .collect();
    if ops.iter().all(|(_, op)| hashes_of_op(op).is_empty()) {
        return Ok(());
    }
    let project = crate::session::snapshot(engine).await;
    let named = named_by(&project, &ops);
    let store = Arc::clone(engine.pixels());
    let library = engine.prober().library().clone();
    tokio::task::spawn_blocking(move || {
        check_named(&store, &named, &|source: &Source| {
            picture_size(&library, &project, source)
        })
    })
    .await
    .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// Every digest that the JSON `text` names, put into `into`: each string of 64 lowercase
/// hexadecimal digits in it (photo spec §5.6).
pub fn keep_named(text: &[u8], into: &mut HashSet<Digest>) {
    for at in memchr::memchr_iter(b'"', text) {
        let Some(digits) = text.get(at + 1..at + 65) else {
            break;
        };
        if text.get(at + 65) != Some(&b'"') {
            continue;
        }
        if let Some(digest) = std::str::from_utf8(digits).ok().and_then(Digest::parse) {
            into.insert(digest);
        }
    }
}

/// Every set and analysis of the pixel store that `project` names, put into `into`: the hashes
/// of the layers, masks and selections of every version of every photo (`layers::hashes`), the
/// transcript and the beats of each media, and the voice prints and the face library of the
/// project. Each must be there for the garbage to delete anything.
pub fn required_of(project: &Project, into: &mut HashSet<Digest>) {
    let mut add = |digits: &str| {
        if let Some(digest) = Digest::parse(digits) {
            into.insert(digest);
        }
    };
    for photo in &project.photos {
        for look in &photo.versions {
            for hash in columbina_model::layers::hashes(look) {
                add(hash.0.as_str());
            }
        }
    }
    for media in &project.media {
        if let Some(transcript) = &media.ai.transcript {
            add(transcript.digest.as_str());
        }
        if let Some(beats) = &media.ai.beats {
            add(beats.digest.as_str());
        }
    }
    for digits in [&project.ai.voices, &project.ai.faces]
        .into_iter()
        .flatten()
    {
        add(digits.as_str());
    }
}

/// The garbage of `store`, once (photo spec §5.6): kept are the digests that the project as it
/// was opened (`opened`), the project now (`now`) and `steps` (the JSON of the operations of every
/// step that can be undone or redone, `History::steps`) name, and every digest that the store
/// touched in this session; what they name is followed by the store, and the files of it that
/// are not kept, were last written before `started` and have been unnamed for 30 days by the
/// record of the store, the clock being `at`, are deleted. What either project names
/// ([`required_of`]) must be there.
///
/// # Errors
/// A project cannot be written as JSON, or what [`Store::collect`] fails with (nothing is
/// deleted then: where a set or an analysis that the projects name, or a tile of a kept set, is
/// not there, or a file cannot be looked at, or a kept set or analysis cannot be read).
pub fn collect_garbage(
    store: &Store,
    opened: &Project,
    now: &Project,
    steps: &[u8],
    started: SystemTime,
    at: SystemTime,
) -> Result<Collected, PixelsError> {
    let mut keep = HashSet::new();
    let mut required = HashSet::new();
    for project in [opened, now] {
        let text =
            serde_json::to_vec(project).map_err(|error| PixelsError::Format(error.to_string()))?;
        keep_named(&text, &mut keep);
        required_of(project, &mut required);
    }
    keep_named(steps, &mut keep);
    keep.extend(store.touched());
    store.collect(&keep, &required, started, at)
}

/// The project now, and the JSON of the operations of every step of its history that can be
/// undone or redone, read while the state is locked; none once the engine is gone.
pub type Now = Box<dyn Fn() -> Option<(Arc<Project>, Vec<u8>)> + Send>;

/// What the garbage of a session reads once its time has come (photo spec §5.6).
pub struct Garbage {
    pub store: Weak<Store>,
    pub jobs: Weak<Jobs>,
    /// The project as it was opened.
    pub opened: Arc<Project>,
    /// When the engine started: no file written since is deleted.
    pub started: SystemTime,
    pub now: Now,
    /// Why this session names too little for the garbage to delete anything, where it does: no
    /// `project.json` was there when the project was opened, or its journal held edits that
    /// the project lacks.
    pub skipped: Option<&'static str>,
}

impl Garbage {
    /// Wait [`GARBAGE_AFTER`], then until no job runs and no stroke is staged, holding the jobs
    /// back meanwhile, and collect the garbage once; nothing where the engine is gone first.
    fn run(self) {
        std::thread::sleep(GARBAGE_AFTER);
        loop {
            let (Some(store), Some(jobs)) = (self.store.upgrade(), self.jobs.upgrade()) else {
                return;
            };
            if store.root().is_none() {
                return;
            }
            if !store.staging() && jobs.hold_for_garbage() {
                let collected = (self.now)().map(|(now, steps)| {
                    let at = SystemTime::now();
                    collect_garbage(&store, &self.opened, &now, &steps, self.started, at)
                });
                jobs.release_for_garbage();
                match collected {
                    Some(Ok(collected)) => log(
                        "pixels_garbage",
                        &json!({
                            "files": collected.files,
                            "bytes": collected.bytes,
                            "waiting": collected.waiting,
                        }),
                    ),
                    Some(Err(error)) => log(
                        "pixels_garbage_failed",
                        &json!({"message": error.to_string()}),
                    ),
                    None => {}
                }
                return;
            }
            drop((store, jobs));
            std::thread::sleep(GARBAGE_AGAIN);
        }
    }
}

/// Whether the garbage is asked for, `value` being that of [`GARBAGE_VARIABLE`]: by `1` alone.
fn asked(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// Collect the garbage of a session on a thread of its own, once its time has come; nothing
/// where [`GARBAGE_VARIABLE`] does not ask for it, nor of a store of no folder, nor where the
/// session names too little (`skipped`, which is logged).
pub fn start_garbage(garbage: Garbage) {
    if !asked(std::env::var_os(GARBAGE_VARIABLE).as_deref())
        || garbage
            .store
            .upgrade()
            .is_none_or(|store| store.root().is_none())
    {
        return;
    }
    if let Some(reason) = garbage.skipped {
        log("pixels_garbage_skipped", &json!({"reason": reason}));
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("columbina-pixels-garbage".into())
        .spawn(move || garbage.run());
    if let Err(error) = spawned {
        log(
            "pixels_garbage_failed",
            &json!({"message": format!("its thread cannot be started: {error}")}),
        );
    }
}

#[cfg(test)]
mod tests {
    //! The pixel store of a project held to photo spec §5.5, §5.6 and §13.2.4. No bound here is
    //! a guess: sizes, counts and reasons are exact.

    use std::collections::{BTreeMap, HashSet};
    use std::ffi::OsStr;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use columbina_model::layers::{Hash, Layer, LayerContent, Needs, Selection};
    use columbina_model::lens::{Lens, Transform};
    use columbina_model::raw::{CameraRaw, RawValue};
    use columbina_model::{Composite, Look, Op, Project};
    use columbina_pixels::{Digest, Format, Kind, PixelsError, Store, Tile, TileSet};
    use serde_json::{json, Value};

    use super::{
        analysis_key, asked, check_named, collect_garbage, keep_named, named_by, open, required_of,
        Named, Source,
    };
    use crate::rpc::Fault;

    /// The sample project with a still `m9` of 64 × 48 and a photo `p1` of it.
    fn photographed() -> Project {
        crate::photo::tests::project(Path::new("still.png"), (64, 48), 0, false)
    }

    /// The current version of photo `p1`, to be changed.
    fn look_of(project: &mut Project) -> &mut Look {
        project.photos[0].current_mut().unwrap()
    }

    fn key(project: &Project) -> String {
        analysis_key(project, "p1").unwrap()
    }

    /// The hash of an empty set of `format`, `size` and `cell`, put into `store`.
    fn put(store: &Store, format: Format, size: (u32, u32), cell: u32) -> Hash {
        let set = TileSet::new(format, size.0, size.1, cell);
        Hash(store.put_set(&set).unwrap().hex())
    }

    fn selection_of(hash: &Hash) -> Op {
        Op::SetPhotoSelection {
            photo: "p1".into(),
            selection: Some(Selection { mask: hash.clone() }),
        }
    }

    fn layer_of(content: LayerContent) -> Layer {
        Layer {
            id: String::new(),
            name: String::new(),
            content,
            opacity: 1.0,
            blend: Composite::Normal,
            visible: true,
            locked: false,
            mask: None,
        }
    }

    /// `ops` checked against `store` as one transaction of `project`, every picture of the still
    /// `m9` 64 × 48 and of any other 32 × 24.
    fn checked(store: &Store, project: &Project, ops: &[Op]) -> Result<(), Fault> {
        let indexed: Vec<(usize, &Op)> = ops.iter().enumerate().collect();
        let size_of = |source: &Source| {
            Some(if source.media == "m9" {
                (64, 48)
            } else {
                (32, 24)
            })
        };
        check_named(store, &named_by(project, &indexed), &size_of)
    }

    fn reason(fault: &Fault) -> Value {
        fault
            .data
            .as_ref()
            .map_or(Value::Null, |data| data["reason"].clone())
    }

    #[test]
    fn a_project_in_a_folder_opens_its_store_there_and_one_with_none_keeps_it_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        assert!(store
            .root()
            .is_some_and(|root| root.starts_with(dir.path())));
        let digest = store
            .put_set(&TileSet::new(Format::R8, 3, 2, 1))
            .unwrap()
            .hex();
        let file = dir
            .path()
            .join("pixels")
            .join("sets")
            .join(&digest[..2])
            .join(format!("{digest}.json"));
        assert!(file.is_file(), "{}", file.display());
        assert_eq!(open(&dir.path().join("not a folder")).root(), None);
    }

    /// That the store of the project in `project`, whose `pixels` cannot be used, takes no write,
    /// each failing with what the store could not be opened for, and that an operation that names
    /// what was not written is refused.
    #[track_caller]
    fn takes_no_write(project: &Path) {
        let why = Store::open(project).unwrap_err().to_string();
        let store = open(project);
        assert_eq!(store.root(), None);
        let tile = Tile::filled(Format::R8, 7);
        let set = TileSet::new(Format::R8, 64, 48, 1);
        let of_a_tile = |digest: Digest| set.with([(0, 0, Some(digest))]);
        let staged = store.stage_set(of_a_tile(store.stage_tile(tile.clone())));
        let writes = [
            store.put_tile(&tile),
            store.put_set(&set),
            store.put_set(&of_a_tile(tile.digest())),
            store.put_analysis(b"{}"),
            store.persist_set(&staged),
        ];
        for written in writes {
            let error = written.unwrap_err();
            assert!(matches!(error, PixelsError::Io(_)), "{error:?}");
            assert_eq!(error.to_string(), why);
        }
        let analysis = Digest::of(b"{}");
        let indexed = store.analysis_index().put("key", &analysis);
        assert_eq!(indexed.unwrap_err().to_string(), why);
        assert_eq!(store.analysis_index().get("key"), None);
        // Nothing of it is there; only what is staged, which no operation may name.
        assert!(!store.has(Kind::Tile, &tile.digest()));
        assert!(!store.has(Kind::Set, &set.digest()));
        assert!(!store.has(Kind::Analysis, &analysis));
        assert!(store.has(Kind::Set, &staged));
        for named in [set.digest(), staged] {
            let op = selection_of(&Hash(named.hex()));
            let refused = checked(&store, &photographed(), &[op]).unwrap_err();
            assert_eq!(reason(&refused), "missing_pixels");
        }
    }

    #[test]
    fn a_pixels_that_is_a_file_is_left_as_it_is_and_every_write_fails_with_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        // What git checks a link out as where it makes no links.
        let file = dir.path().join("pixels");
        std::fs::write(&file, "../elsewhere").unwrap();
        takes_no_write(dir.path());
        assert_eq!(std::fs::read(&file).unwrap(), b"../elsewhere");
    }

    #[test]
    fn a_pixels_that_is_a_link_is_neither_read_nor_written_and_every_write_fails_with_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let there = Store::open(outside.path())
            .unwrap()
            .put_set(&TileSet::new(Format::R8, 3, 2, 1))
            .unwrap();
        let elsewhere = outside.path().join("pixels");
        let link = dir.path().join("pixels");
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&elsewhere)
            .output()
            .is_ok_and(|output| output.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&elsewhere, &link).is_ok();
        assert!(made, "the link is made");
        takes_no_write(dir.path());
        assert!(!open(dir.path()).has(Kind::Set, &there));
        // Beyond the link there is what there was, and nothing more.
        let beyond = Store::open(outside.path()).unwrap();
        assert!(beyond.has(Kind::Set, &there));
        assert!(!elsewhere.join("tiles").exists());
        assert!(!elsewhere.join("analyses").exists());
    }

    #[test]
    fn the_key_of_an_analysis_is_that_of_the_picture_and_changes_with_its_lens_and_raw() {
        let project = photographed();
        let plain = key(&project);
        assert_eq!(plain.len(), 64);
        assert_eq!(key(&project.clone()), plain);
        let mut lensed = project.clone();
        look_of(&mut lensed).lens = Some(Lens {
            manual_distortion: 10.0,
            ..Lens::default()
        });
        assert_ne!(key(&lensed), plain);
        let mut developed = project.clone();
        let raw = BTreeMap::from([("exposure".to_owned(), RawValue::Number(1.0))]);
        look_of(&mut developed).raw = Some(CameraRaw(raw));
        assert_ne!(key(&developed), plain);
        assert_eq!(analysis_key(&project, "p9"), None);
    }

    #[test]
    fn the_turns_of_the_frame_change_the_key_only_while_the_lens_transform_is_not_the_identity() {
        let turned = |project: &Project| {
            let mut turned = project.clone();
            look_of(&mut turned).frame.turns = 1;
            turned
        };
        let flipped = |project: &Project| {
            let mut flipped = project.clone();
            look_of(&mut flipped).frame.flip_horizontal = true;
            flipped
        };
        let project = photographed();
        assert_eq!(key(&turned(&project)), key(&project));
        let mut profiled = project.clone();
        look_of(&mut profiled).lens = Some(Lens {
            manual_distortion: 10.0,
            ..Lens::default()
        });
        assert_eq!(key(&turned(&profiled)), key(&profiled));
        let mut transformed = project.clone();
        look_of(&mut transformed).lens = Some(Lens {
            transform: Transform {
                rotate: 4.0,
                ..Transform::default()
            },
            ..Lens::default()
        });
        assert_ne!(key(&turned(&transformed)), key(&transformed));
        assert_ne!(key(&flipped(&transformed)), key(&transformed));
    }

    #[test]
    fn a_mask_of_the_size_of_the_picture_is_taken_and_one_of_another_size_is_refused() {
        let store = Store::in_memory();
        let project = photographed();
        let fits = put(&store, Format::R8, (64, 48), 1);
        assert_eq!(checked(&store, &project, &[selection_of(&fits)]), Ok(()));
        let other = put(&store, Format::R8, (32, 24), 1);
        let refused = checked(&store, &project, &[selection_of(&other)]).unwrap_err();
        assert_eq!(reason(&refused), "pixels_size");
        assert_eq!(refused.data.unwrap()["hash"], json!(other.0));
    }

    #[test]
    fn a_field_of_another_cell_is_refused_and_one_of_the_corners_of_cells_of_four_is_taken() {
        let store = Store::in_memory();
        let project = photographed();
        let liquify = |field: Hash| Op::AddLayer {
            photo: "p1".into(),
            layer: layer_of(LayerContent::Liquify {
                field,
                freeze: None,
            }),
            index: None,
        };
        // 64 × 48 pixels have 17 × 13 corners of cells of 4.
        let of_pixels = put(&store, Format::Rg16f, (17, 13), 1);
        let refused = checked(&store, &project, &[liquify(of_pixels)]).unwrap_err();
        assert_eq!(reason(&refused), "pixels_format");
        let of_cells = put(&store, Format::Rg16f, (17, 13), 4);
        assert_eq!(checked(&store, &project, &[liquify(of_cells)]), Ok(()));
        let a_mask = put(&store, Format::R8, (64, 48), 1);
        let refused = checked(&store, &project, &[liquify(a_mask)]).unwrap_err();
        assert_eq!(reason(&refused), "pixels_format");
    }

    #[test]
    fn a_hash_that_is_not_in_the_store_is_refused_with_the_hash_and_the_place_of_its_operation() {
        let store = Store::in_memory();
        let project = photographed();
        let fits = put(&store, Format::R8, (64, 48), 1);
        let absent = Hash("ab".repeat(32));
        let ops = [selection_of(&fits), selection_of(&absent)];
        let refused = checked(&store, &project, &ops).unwrap_err();
        assert_eq!(reason(&refused), "missing_pixels");
        let data = refused.data.unwrap();
        assert_eq!(data["hash"], json!(absent.0));
        assert_eq!(data["index"], json!(1));
        // What a stroke under way holds in memory never reaches the disk.
        let staged = Hash(format!("{}{}", "0".repeat(16), "1".repeat(48)));
        let refused = checked(&store, &project, &[selection_of(&staged)]).unwrap_err();
        assert_eq!(reason(&refused), "missing_pixels");
    }

    #[test]
    fn a_look_that_add_version_carries_whole_is_checked_for_the_sets_that_it_names() {
        let store = Store::in_memory();
        let project = photographed();
        let absent = Hash("cd".repeat(32));
        let look = Look {
            selection: Some(Selection {
                mask: absent.clone(),
            }),
            ..Look::new("Version 2")
        };
        let op = Op::AddVersion {
            photo: "p1".into(),
            look: Some(look),
            index: None,
        };
        let refused = checked(&store, &project, &[op]).unwrap_err();
        assert_eq!(reason(&refused), "missing_pixels");
        assert_eq!(refused.data.unwrap()["hash"], json!(absent.0));
    }

    #[test]
    fn a_mask_goes_into_the_picture_of_the_version_that_the_transaction_chose_before_it() {
        let store = Store::in_memory();
        let mut project = photographed();
        project.photos[0].versions.push(Look {
            media: Some("m8".into()),
            ..Look::new("Version 2")
        });
        let small = put(&store, Format::R8, (32, 24), 1);
        let chosen = Op::ChooseVersion {
            photo: "p1".into(),
            index: 1,
        };
        assert_eq!(
            checked(&store, &project, &[chosen, selection_of(&small)]),
            Ok(())
        );
        let refused = checked(&store, &project, &[selection_of(&small)]).unwrap_err();
        assert_eq!(reason(&refused), "pixels_size");
    }

    #[test]
    fn an_analysis_is_checked_only_to_be_there() {
        let store = Store::in_memory();
        let there = Hash(store.put_analysis(b"{}").unwrap().hex());
        let named = |hash: &Hash| Named {
            index: 0,
            hash: hash.clone(),
            needs: Needs::Analysis,
            source: None,
        };
        assert_eq!(check_named(&store, &[named(&there)], &|_| None), Ok(()));
        let absent = Hash("ef".repeat(32));
        let refused = check_named(&store, &[named(&absent)], &|_| None).unwrap_err();
        assert_eq!(reason(&refused), "missing_pixels");
    }

    #[test]
    fn every_string_of_sixty_four_lowercase_hexadecimal_digits_is_kept_and_nothing_else() {
        let digest = "ab".repeat(32);
        let text = format!(
            r#"{{"a":"{digest}","b":"{}","c":"{}","d":"{digest}x","e":["{digest}"]}}"#,
            digest.to_uppercase(),
            &digest[1..],
        );
        let mut kept = HashSet::new();
        keep_named(text.as_bytes(), &mut kept);
        assert_eq!(kept, HashSet::from([Digest::parse(&digest).unwrap()]));
    }

    #[test]
    fn the_garbage_is_off_unless_its_variable_is_1() {
        assert!(!asked(None));
        for other in ["", "0", "1 ", "11", "true", "on"] {
            assert!(!asked(Some(OsStr::new(other))), "{other:?}");
        }
        assert!(asked(Some(OsStr::new("1"))));
    }

    #[test]
    fn the_garbage_deletes_only_old_files_that_nothing_keeps() {
        let dir = tempfile::tempdir().unwrap();
        let set = |width| TileSet::new(Format::R8, width, 1, 1);
        // Written in a session before this one.
        let earlier = Store::open(dir.path()).unwrap();
        let opened = earlier.put_set(&set(1)).unwrap();
        let redo = earlier.put_set(&set(2)).unwrap();
        let touched = earlier.put_set(&set(3)).unwrap();
        let unkept = earlier.put_set(&set(4)).unwrap();
        drop(earlier);
        let store = Store::open(dir.path()).unwrap();
        // Read in this session, and named by nothing else.
        store.set(&touched).unwrap();
        let mut project = photographed();
        look_of(&mut project).selection = Some(Selection {
            mask: Hash(opened.hex()),
        });
        // Named only by a step that could be redone.
        let step = Op::SetPhotoSelection {
            photo: "p1".into(),
            selection: Some(Selection {
                mask: Hash(redo.hex()),
            }),
        };
        let steps = serde_json::to_vec(&step).unwrap();
        // Every file of the store is older than a start an hour from now; the unkept set is
        // seen unnamed first then, and deleted by a collection 30 days later.
        let later = SystemTime::now() + Duration::from_hours(1);
        let collected = collect_garbage(&store, &project, &project, &steps, later, later).unwrap();
        assert_eq!((collected.files, collected.waiting), (0, 1));
        // Looked at by its path: `has` would touch it, and keep it.
        assert!(store.path_of(Kind::Set, &unkept).unwrap().is_file());
        // Seen unnamed by a collection every five days, no more than `SEEN_WITHIN` apart.
        let day = Duration::from_hours(24);
        for days in [5, 10, 15, 20, 25] {
            let at = later + day * days;
            let seen = collect_garbage(&store, &project, &project, &steps, later, at).unwrap();
            assert_eq!((seen.files, seen.waiting), (0, 1), "day {days}");
        }
        let month = later + columbina_pixels::UNNAMED_FOR;
        let collected = collect_garbage(&store, &project, &project, &steps, later, month).unwrap();
        assert_eq!((collected.files, collected.waiting), (1, 0));
        for kept in [opened, redo, touched] {
            assert!(store.has(Kind::Set, &kept), "{kept:?}");
        }
        assert!(!store.has(Kind::Set, &unkept));
    }

    #[test]
    fn the_garbage_deletes_nothing_where_a_set_that_the_project_names_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        let earlier = Store::open(dir.path()).unwrap();
        let unkept = earlier.put_set(&TileSet::new(Format::R8, 4, 1, 1)).unwrap();
        drop(earlier);
        let store = Store::open(dir.path()).unwrap();
        // The selection names a set that a sync has not brought yet.
        let absent = TileSet::new(Format::R8, 9, 1, 1).digest();
        let mut project = photographed();
        look_of(&mut project).selection = Some(Selection {
            mask: Hash(absent.hex()),
        });
        let mut required = HashSet::new();
        required_of(&project, &mut required);
        assert_eq!(required, HashSet::from([absent]));
        let later = SystemTime::now() + Duration::from_hours(1);
        let month = later + columbina_pixels::UNNAMED_FOR;
        for at in [later, month] {
            let refused = collect_garbage(&store, &project, &project, b"", later, at);
            assert!(
                matches!(refused, Err(PixelsError::Missing(missing)) if missing == absent),
                "{refused:?}"
            );
        }
        assert!(store.has(Kind::Set, &unkept));
    }

    #[test]
    fn the_garbage_deletes_nothing_written_since_the_engine_started() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let written = store.put_set(&TileSet::new(Format::R8, 5, 1, 1)).unwrap();
        let project = photographed();
        let collected = collect_garbage(
            &store,
            &project,
            &project,
            b"",
            SystemTime::UNIX_EPOCH,
            SystemTime::now() + columbina_pixels::UNNAMED_FOR,
        )
        .unwrap();
        assert_eq!(collected.files, 0);
        assert!(store.has(Kind::Set, &written));
    }
}
