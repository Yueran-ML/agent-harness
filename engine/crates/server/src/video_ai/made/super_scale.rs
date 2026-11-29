//! Super Scale (video spec §10.4, D4; research §3.11): the picture of media made 2, 3 or 4 times
//! as large by realesr-general-x4v3, as a file of its own that the engine reads in place of the
//! media's, as Resolve's Optimized Media are read.
//!
//! - **What is in force** is the model's (`columbina_model::super_scale::in_force`): the media's
//!   own Super Scale, else the project's Output Scaling. What a scaled file is made by is digested
//!   here ([`settings_digest`]: the Super Scale in force, the model's id and version), and a file
//!   is current ([`current`]) where its record in the media (`ai.scaled`) holds that digest and
//!   the digest of the identity of the media it was made of.
//! - **The job** `super_scale {media}` reads every picture of the original as its file holds it
//!   (`media_io::Frames::native`, `coded`), makes it larger by the model at the strength of noise
//!   reduction of Noise Reduction (`esrgan_general::upscale`), mixes the result with a Lanczos
//!   upscale by Sharpness (`lanczos + (0.25 + 0.75 × sharpness) × (model − lanczos)`), and encodes
//!   it as `ProRes` 422 HQ (10 bits, 4:2:2 of BT.709 of limited range, the media's rate, every
//!   frame, no sound) by the media crate's encoder, into
//!   `<project>/generated/<media id>-ss<factor>-<12 hex>.mov` (a `.part` of it renamed once it is
//!   whole); then records it as the engine's own change (`set_media_ai {scaled}`, no step). A side
//!   that the factor makes odd is made even by its last column or row once more.
//!   The job tells its estimate of the time left from its first 8 pictures. A scaled file has no
//!   checkpoint: a job of the engine's own that gives way starts over when it is asked again.
//! - **Room** ([`room_for`]): [`FREE_BYTES`] are kept free on the volume of `generated/`, as the
//!   caches keep them, beside the least that what is left to be written takes
//!   ([`least_bytes`]): no file is refused that would fit. The job looks before it writes
//!   anything and every [`ROOM_EVERY`] frames as it writes, and fails as `disk_space`, its
//!   `.part` deleted. What that held, and the least that the frames left take, is the least
//!   that the whole file takes: it is not begun again without room for as much ([`FOUND`]),
//!   so that a job that is asked again after each revision does not write it again in vain.
//!   Where the volume does not say what is free, the job goes on.
//! - **Deleting**: a file is deleted only where it is one, no link, directly in the project's own
//!   `generated/` ([`in_generated`]), is named as the job names its files, whatever a project
//!   file says, and no media of the project names it ([`named_in`]). That is the file of the
//!   record before, once the new one is committed ([`committed`]), and a file that the job put in
//!   place and whose record the project was not given ([`dropped`]), each left where an undo or
//!   a redo may name it again ([`let_go`]); and whatever is left then, and each `.part`, as the
//!   project is opened by the next engine, whose history is empty ([`sweep`]), but for a whole
//!   file that `project.json` or `project.journal` still says: the record of it may have been
//!   taken away only as the project was opened, and may name it again ([`written`]).
//! - **Reading** (`play::sources`): where Super Scale is in force, current and its file there,
//!   the readers read the scaled file in place of the media's ([`reading`]); where it is in force
//!   and not made, the media's, said to be a stand-in (`Read::scaled_pending`).
//! - **An export** asks the job of each media that the range shows whose Super Scale is in force
//!   and not made, and waits for it, before its first frame ([`ensure_for_export`]).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    clippy::similar_names,
    reason = "pictures are counted in pixels and made in floats, their codes are made words, and \
              the parts of their chroma are named alike but for what they are of"
)]

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use columbina_cache::{Volume, FREE_BYTES};
use columbina_infer::models::frames::esrgan_general;
use columbina_infer::models::Run;
use columbina_infer::{Cancel, InferError, Input, Runtime};
use columbina_media::{
    Alpha, Codec, ColorTags, NativePicture, PictureFormat, ProResProfile, Quality, VideoOptions,
    VideoSettings, Writer, YuvMatrix,
};
use columbina_model::resolve::{Content, Layer};
use columbina_model::super_scale::{in_force, in_force_all, Scaled, SuperScale};
use columbina_model::{ColorRange, Id, Media, Op, Project, Timeline, TrackKind};
use columbina_pixels::Plane;
use columbina_store::{JOURNAL_FILE, PROJECT_FILE};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use super::ultra_nr::{
    cancelled, failed, inferred, installed, lane_of_model, media_named, original_want, rgb_of,
    shown_span, threads_for, weighed, yielded, Teller, Timing, KB, KG, KR,
};
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::session::{Kind, State};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::{self, Frames};
use crate::video_ai::store::SeriesId;
use crate::video_ai::{scaled_name, Hooks, VideoParts};
use crate::volume::SystemVolume;

/// The model that makes pictures larger, as the registry names it (§8.2).
pub const MODEL: &str = "realesr_general_x4v3";

/// Its version, as the registry gives every entry of this round.
pub const VERSION: &str = "1";

/// The kind of the jobs.
pub const KIND: &str = "super_scale";

/// The codec of a scaled file, as its record says it.
pub const CODEC: &str = "prores";

/// The folder of the project that scaled files are written into.
pub const FOLDER: &str = "generated";

/// How many hexadecimal digits of the digest of its settings name a scaled file.
pub const NAMED_BY: usize = 12;

/// The hexadecimal digits of the digest of what made a scaled file (as `Scaled::settings`).
pub const DIGITS: usize = 32;

/// The longest side of a scaled file, in pixels.
pub const MOST_SIDE: u32 = 16_384;

/// The files of the model, one a strength of noise reduction (0, 0.25, 0.5, 0.75 and 1, §8.4).
const STEPS: usize = 5;

/// How many pictures the estimate of the time left waits for (§10.4).
const ESTIMATED_AFTER: usize = 8;

/// What the temporary name of a scaled file adds to its name ([`part_of`]).
const PART: &str = ".part";

/// Why a job fails for which its volume has no room ([`room_for`]).
const NO_ROOM: &str = "disk_space";

/// How many frames are encoded from one look at the room of the volume to the next.
const ROOM_EVERY: i64 = 64;

/// The most pixels of `ProRes` 422 that share a byte, however plain the picture is: a slice of 8
/// macroblocks, 2048 pixels, has 6 bytes of header, 2 that say its size, and at least a bit for
/// each of its 64 blocks (SMPTE RDD 36), and a smaller slice has more for its pixels.
const PIXELS_A_BYTE: u64 = 128;

/// What each scaled file for which there was no room takes at least, in bytes, as its jobs found
/// when they stopped: what the `.part` held, and the least that the frames left take. It is kept
/// while the process runs, by the path of the file and the digest of the identity of its media,
/// and the file is not begun again without room for as much.
static FOUND: Mutex<BTreeMap<(PathBuf, String), u64>> = Mutex::new(BTreeMap::new());

/// The stages that the job tells (`video.job.progress`), which the page has words for.
const READING: &str = "reading_frames";
const RUNNING: &str = "running_model";
const WRITING: &str = "writing";

// ---------------------------------------------------------------------------------------------
// What a scaled file is made by, and whether it is current
// ---------------------------------------------------------------------------------------------

/// The lowercase hexadecimal digits of `bytes`.
fn hex_of(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 15)]));
    }
    text
}

/// The digest of what a scaled file of media is made by: the Super Scale in force and the model's
/// id and version, as 32 lowercase hex (SHA-256 of their canonical JSON, cut): the compact JSON
/// of `{"model", "scale", "version"}`, its keys in order, as `serde_json` writes a map.
#[must_use]
pub fn settings_digest(scale: &SuperScale, model: &str, version: &str) -> String {
    let named = json!({"model": model, "scale": scale, "version": version});
    let hash = Sha256::digest(named.to_string().as_bytes());
    let mut text = hex_of(&hash);
    text.truncate(DIGITS);
    text
}

/// Whether the record of `media` (`ai.scaled`) is that of a file made of it by `scale`: of its
/// digest of settings and of the identity of the media.
fn made_by(scale: &SuperScale, media: &Media) -> bool {
    media.ai.scaled.as_ref().is_some_and(|scaled| {
        scaled.digest_of_source == media.identity.digest
            && scaled.settings == settings_digest(scale, MODEL, VERSION)
    })
}

/// Whether `media.ai.scaled` is the file of the Super Scale in force (its `settings` and
/// `digest_of_source` match).
#[must_use]
pub fn current(project: &Project, media: &Media) -> bool {
    in_force(project, media).is_some_and(|scale| made_by(&scale, media))
}

/// Whether the file of `scale` of `media` is made: its record is current and its file is there.
fn made(scale: &SuperScale, media: &Media) -> bool {
    made_by(scale, media)
        && media
            .ai
            .scaled
            .as_ref()
            .is_some_and(|scaled| Path::new(&scaled.path).is_file())
}

/// What the readers of playback read of the picture of media (§10.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// The media's own file (or its proxy): no Super Scale is in force.
    Original,
    /// The scaled file at this path, in place of the media's.
    Scaled(PathBuf),
    /// The media's own file, as a stand-in: Super Scale is in force and its file is not made.
    Pending,
}

/// What the readers read of `media` of `project`: its scaled file where Super Scale is in force,
/// current and its file there; the media's own as a stand-in where it is in force otherwise; the
/// media's own where none is.
pub(crate) fn reading(project: &Project, media: &Media) -> Reading {
    let Some(scale) = in_force(project, media) else {
        return Reading::Original;
    };
    match media.ai.scaled.as_ref() {
        Some(scaled) if made(&scale, media) => Reading::Scaled(PathBuf::from(&scaled.path)),
        _ => Reading::Pending,
    }
}

// ---------------------------------------------------------------------------------------------
// Where scaled files are, and which are deleted
// ---------------------------------------------------------------------------------------------

/// Whether `id` may name a file: 1 or more ASCII letters, digits, `-` and `_`.
fn fit_for_a_name(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_')
}

/// The name of the scaled file of the media `media` at `factor` of the settings `settings`
/// (`settings_digest`): `<media id>-ss<factor>-<settings[0..12]>.mov`; none of an id that may
/// not name a file, of a factor not 2, 3 or 4, or of settings that are not hexadecimal.
#[must_use]
pub fn file_name(media: &str, factor: u8, settings: &str) -> Option<String> {
    let digits = settings.get(..NAMED_BY)?;
    let hex = digits
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    (fit_for_a_name(media) && (2..=4).contains(&factor) && hex)
        .then(|| format!("{media}-ss{factor}-{digits}.mov"))
}

/// Whether `name` is that of a scaled file of the media `media`, as [`file_name`] names them.
#[must_use]
pub fn named_as_made(name: &str, media: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(media)
        .and_then(|rest| rest.strip_prefix("-ss"))
        .and_then(|rest| rest.strip_suffix(".mov"))
    else {
        return false;
    };
    let Some((factor, digits)) = rest.split_once('-') else {
        return false;
    };
    let factor = factor.parse::<u8>().unwrap_or(0);
    fit_for_a_name(media)
        && digits.len() == NAMED_BY
        && file_name(media, factor, digits).as_deref() == Some(name)
}

/// Whether `path` is a scaled file of the media `media` that the job made in the project at
/// `project`, as the system finds it just now: a file of the project's `generated/`
/// ([`in_generated`]), named as the job names its files ([`named_as_made`]).
#[must_use]
pub fn deletable(project: &Path, media: &str, path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| named_as_made(name, media))
        && in_generated(project, path)
}

/// Whether `path` is a file, not a link, in the `generated/` of the project at `project`, as the
/// system finds it just now: absolute, with no `.` or `..`; and directly in
/// `<project>/generated/`, which is the project's own folder of that name (no link or junction
/// leads out of it).
fn in_generated(project: &Path, path: &Path) -> bool {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        || !std::fs::symlink_metadata(path).is_ok_and(|found| found.is_file())
    {
        return false;
    }
    let canonical = |path: &Path| path.canonicalize().ok();
    let generated = project.join(FOLDER);
    let (Some(parent), Some(folder), Some(project)) = (
        path.parent().and_then(canonical),
        canonical(&generated),
        canonical(project),
    ) else {
        return false;
    };
    folder == project.join(FOLDER) && parent == folder
}

/// Delete the scaled file at `path` of the media `media` of the project at `project`, where it
/// is one that may be deleted ([`deletable`], asked just before); whether it was. One that is not
/// is left, and said in the log.
pub fn delete(project: &Path, media: &str, path: &Path) -> bool {
    if !deletable(project, media, path) {
        crate::log::log(
            "scaled_not_deleted",
            &json!({
                "media": media,
                "path": path.to_string_lossy(),
                "message": "it is not a scaled file of the media in the project's generated folder",
            }),
        );
        return false;
    }
    std::fs::remove_file(path).is_ok()
}

/// Whether the file at `path`, as a project says it, is called `name`: whatever its folder (the
/// project may have been moved, or be opened by another path to it), and whatever the case of
/// its letters, which Windows and macOS do not tell apart. A record is taken only where it says
/// the name of its file (`video_ai::check_transaction`). One that was taken away as the project
/// was opened is not there to be asked: [`written`] gives the name that it said.
pub(crate) fn called(path: &str, name: &str) -> bool {
    path.rsplit(['/', '\\'])
        .next()
        .is_some_and(|last| last.eq_ignore_ascii_case(name))
}

/// Whether `media` names a file called `name` ([`called`]): as the scaled file of its record, or
/// as its own file, where a scaled file was itself taken in as media.
fn names(media: &Media, name: &str) -> bool {
    called(&media.path, name)
        || media
            .ai
            .scaled
            .as_ref()
            .is_some_and(|scaled| called(&scaled.path, name))
}

/// Whether media of `project` names a file called `name` ([`names`]).
fn named_in(project: &Project, name: &str) -> bool {
    project.media.iter().any(|media| names(media, name))
}

/// Whether `op`, of a step that can be undone or redone, has media name a file called `name`
/// ([`names`]): it adds such media (as the undo of its removal does), or sets such a record. No
/// other operation holds the path of a file that media names but its proxy's, which is not one
/// of `generated/`.
fn names_again(op: &Op, name: &str) -> bool {
    match op {
        Op::AddMedia { media, .. } => names(media, name),
        Op::SetMediaAi {
            scaled: Some(Some(scaled)),
            ..
        } => called(&scaled.path, name),
        _ => false,
    }
}

/// Delete the scaled file at `path` of the media `media` of the project at `project`
/// ([`delete`]), where no media of the project as `state` holds it names it, and no undo or redo
/// can have media name it again. One that is named, or may be, is left as it is: [`sweep`] looks
/// at it as the project is opened next. The state is held meanwhile, so that nothing comes to
/// name the file before it is deleted.
fn let_go(project: &Path, state: &State, media: &str, path: &Path) {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    if !named_in(&state.snapshot(), name) && !state.steps().any(|op| names_again(op, name)) {
        delete(project, media, path);
    }
}

/// Delete the file that a job of `params` put in place, the `path` of its `result`, where its
/// record was not given to the project: the project changed while the job ran or refused the
/// record, or the job was cancelled once the file was in place. A file that something names
/// all the same is left ([`let_go`]), as that of a record that is current, which a job that had
/// nothing to make gives as its result. The state is taken meanwhile.
pub(crate) fn dropped(parts: &VideoParts, params: &Value, result: &Value) {
    if let (Some(media), Some(path)) = (
        params.get("media").and_then(Value::as_str),
        result.get("path").and_then(Value::as_str),
    ) {
        let state = parts.state.blocking_lock();
        let_go(&parts.project, &state, media, Path::new(path));
    }
}

/// Each name of a scaled file ([`scaled_name`]) that `project.json` and `project.journal` of the
/// project in the folder `folder` say, as they are on the disk, in small letters; none where one
/// of the two is there and cannot be read, and may say any. They are read once for all the names:
/// they may be hundreds of megabytes, and the engine is waited for meanwhile. What ends an escape
/// of JSON, as of `\u005c`, may stand before a name, and is taken for a part of it: a file is said
/// where one of these ends in its name.
///
/// A record whose path leads to no file of `generated/` as the project is opened is taken away
/// just then, as where the project is opened by another path than when the file was recorded, or
/// where the file could not be looked at for a moment. But it is in these files until the
/// project is written whole, and names its file again once its path leads there.
fn written(folder: &Path) -> Option<BTreeSet<String>> {
    let mut said = BTreeSet::new();
    for file in [PROJECT_FILE, JOURNAL_FILE] {
        let mut bytes = match std::fs::read(folder.join(file)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        bytes.make_ascii_lowercase();
        for end in memchr::memmem::find_iter(&bytes, ".mov") {
            let stem = bytes[..end]
                .rsplit(|byte| !(byte.is_ascii_alphanumeric() || b"-_".contains(byte)))
                .next()
                .unwrap_or_default();
            let name = format!("{}.mov", String::from_utf8_lossy(stem));
            if scaled_name(&name, None) {
                said.insert(name);
            }
        }
    }
    Some(said)
}

/// Whether the file at `path` is one that a job left in the `generated/` of the project in the
/// folder `folder`, and that may be deleted: it is named as the job names its files
/// ([`scaled_name`]), or as the `.part` of one; no media of `project` names it ([`named_in`]);
/// nor do the files of the project, as `said` tells of its name (not asked of a `.part`, which is
/// never recorded); and it is a file of that `generated/` ([`in_generated`], asked just before it
/// is deleted).
fn left_over(
    folder: &Path,
    project: &Project,
    path: &Path,
    said: impl FnOnce(&str) -> bool,
) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            let part = name.strip_suffix(PART);
            scaled_name(part.unwrap_or(name), None)
                && !named_in(project, name)
                && (part.is_some() || !said(name))
        })
        && in_generated(folder, path)
}

/// Delete what the jobs of engines that ended left in the `generated/` of the project in the
/// folder `folder` ([`left_over`]): the `.part` of a job that the end of its engine cut short,
/// and the files that nothing names any more. Called as the project is opened, with `project`
/// as it was opened and its journal replayed, and before any video job can start. No undo or
/// redo can name one of them again, as the history of a project is not kept from one engine to
/// the next; nor can a record that was taken away as the project was opened ([`written`]); and
/// no other engine has the project open, as this one holds its lock. A project of no media tells
/// nothing of them, and none is deleted: so is one opened whose file is missing.
pub(crate) fn sweep(folder: &Path, project: &Project) {
    if project.media.is_empty() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder.join(FOLDER)) else {
        return;
    };
    // Read once, and only where a whole file is left that no media names.
    let files: OnceCell<Option<BTreeSet<String>>> = OnceCell::new();
    let said = |name: &str| {
        let name = name.to_ascii_lowercase();
        files
            .get_or_init(|| written(folder))
            .as_ref()
            .is_none_or(|all| all.iter().any(|each| each.ends_with(name.as_str())))
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if left_over(folder, project, &path, said) && std::fs::remove_file(&path).is_ok() {
            crate::log::log("scaled_deleted", &json!({ "path": path.to_string_lossy() }));
        }
    }
}

/// Remove the previous scaled file only after the queue has committed its replacement, where
/// nothing names it any more ([`let_go`]).
pub(crate) fn committed(parts: &VideoParts, before: &Project, params: &Value) {
    let Some(id) = params.get("media").and_then(Value::as_str) else {
        return;
    };
    let Some(old) = media_named(before, id).and_then(|media| media.ai.scaled.as_ref()) else {
        return;
    };
    let state = parts.state.blocking_lock();
    let now = state.snapshot();
    let replaced = media_named(&now, id).is_some_and(|media| {
        current(&now, media)
            && media
                .ai
                .scaled
                .as_ref()
                .is_some_and(|scaled| scaled.path != old.path)
    });
    if replaced {
        let_go(&parts.project, &state, id, Path::new(&old.path));
    }
    drop(state);
}

// ---------------------------------------------------------------------------------------------
// Lanczos, the mix by Sharpness, and the frame of 4:2:2
// ---------------------------------------------------------------------------------------------

/// The filter of Lanczos of 3 lobes at `x`.
fn lanczos3(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else if x.abs() >= 3.0 {
        0.0
    } else {
        let at = PI * x;
        3.0 * at.sin() * (at / 3.0).sin() / (at * at)
    }
}

/// The taps that make a side of `from` samples `to` long by [`lanczos3`]: for each sample made,
/// the first sample of the source that it weighs and the weights of those from it on, which add
/// up to 1; the filter made wider by as much as the side is made shorter, and the samples beyond
/// the edges taken as those at the edges.
fn taps(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
    let ratio = f64::from(to.max(1)) / f64::from(from.max(1));
    let stretch = (1.0 / ratio).max(1.0);
    let support = 3.0 * stretch;
    let last = i64::from(from.max(1)) - 1;
    (0..to)
        .map(|at| {
            let centre = (f64::from(at) + 0.5) / ratio - 0.5;
            let left = (centre - support).ceil() as i64;
            let right = ((centre + support).floor() as i64).max(left);
            let (start, end) = (left.clamp(0, last), right.clamp(0, last));
            let mut weights = vec![0.0_f64; (end - start + 1) as usize];
            for place in left..=right {
                weights[(place.clamp(0, last) - start) as usize] +=
                    lanczos3((place as f64 - centre) / stretch);
            }
            let sum: f64 = weights.iter().sum();
            let sum = if sum.abs() < 1e-9 { 1.0 } else { sum };
            let weights = weights.iter().map(|weight| (weight / sum) as f32).collect();
            (start as usize, weights)
        })
        .collect()
}

/// `make(index)` of each index of `0..count`, in order, made in bands over [`threads_for`]
/// threads.
fn in_parallel<T: Send>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = threads_for(count);
    if count == 0 || threads <= 1 {
        return (0..count).map(&make).collect();
    }
    let band = count.div_ceil(threads);
    let make = &make;
    std::thread::scope(|scope| {
        let made: Vec<_> = (0..count)
            .step_by(band)
            .map(|first| {
                scope.spawn(move || {
                    (first..(first + band).min(count))
                        .map(make)
                        .collect::<Vec<T>>()
                })
            })
            .collect();
        made.into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    })
}

/// A picture made larger by Lanczos (`Plane<[f32; 3]>` of R'G'B'), made a band of rows at a time
/// from the top: the rows of the source that a band takes, made as wide as the result first.
struct Lanczos<'a> {
    source: &'a Plane<[f32; 3]>,
    columns: Vec<(usize, Vec<f32>)>,
    rows: Vec<(usize, Vec<f32>)>,
    /// The row of the source that `across` begins with.
    first: usize,
    /// Rows of the source from `first` on, each made as wide as the result.
    across: Vec<Vec<[f32; 3]>>,
}

impl<'a> Lanczos<'a> {
    /// `source` to be made `width` × `height`.
    fn new(source: &'a Plane<[f32; 3]>, width: u32, height: u32) -> Lanczos<'a> {
        Lanczos {
            source,
            columns: taps(source.width, width),
            rows: taps(source.height, height),
            first: 0,
            across: Vec::new(),
        }
    }

    /// Row `y` of the source made as wide as the result.
    fn across_row(&self, y: usize) -> Vec<[f32; 3]> {
        let width = self.source.width as usize;
        let row = &self.source.data[y * width..(y + 1) * width];
        self.columns
            .iter()
            .map(|(start, weights)| weighed(weights, |offset| row[start + offset]))
            .collect()
    }

    /// Make ready the rows of the source that the rows `from..to` of the result take (asked from
    /// the top down): those that no later row takes let go.
    fn ready(&mut self, from: usize, to: usize) {
        if from >= to || to > self.rows.len() {
            return;
        }
        let low = self.rows[from].0;
        let (start, weights) = &self.rows[to - 1];
        let high = start + weights.len();
        let gone = low.saturating_sub(self.first).min(self.across.len());
        self.across = self.across.split_off(gone);
        self.first += gone;
        if self.across.is_empty() {
            self.first = low;
        }
        let next = self.first + self.across.len();
        if high > next {
            let made = in_parallel(high - next, |offset| self.across_row(next + offset));
            self.across.extend(made);
        }
    }

    /// Row `y` of the result into `out` (as wide as the result), its rows of the source ready.
    fn row_into(&self, y: usize, out: &mut [[f32; 3]]) {
        let (start, weights) = &self.rows[y];
        let first = start - self.first;
        for (x, pixel) in out.iter_mut().enumerate() {
            *pixel = weighed(weights, |offset| self.across[first + offset][x]);
        }
    }
}

/// How much of the model's picture is taken over Lanczos's at `sharpness` (§10.4):
/// `0.25 + 0.75 × sharpness`.
fn share_of_model(sharpness: f64) -> f32 {
    (0.25 + 0.75 * sharpness.clamp(0.0, 1.0)) as f32
}

/// A pixel of the model's picture `model` mixed with Lanczos's `smooth` by `share`, held to 0..1.
fn sharpened(model: [f32; 3], smooth: [f32; 3], share: f32) -> [f32; 3] {
    [0, 1, 2].map(|channel| {
        let (sharp, soft) = (model[channel], smooth[channel]);
        (soft + share * (sharp - soft)).clamp(0.0, 1.0)
    })
}

/// Y', Cb and Cr of BT.709 of a pixel of R'G'B' 0..1.
fn ycbcr_of([red, green, blue]: [f32; 3]) -> [f32; 3] {
    let luma = KR * red + KG * green + KB * blue;
    [
        luma,
        (blue - luma) / (2.0 * (1.0 - KB)),
        (red - luma) / (2.0 * (1.0 - KR)),
    ]
}

/// The word of 16 bits of a code of 10 bits of limited range, `low + span × value` rounded and
/// held to 0..=1023, its bits at the top (as `PictureFormat::P216` holds them), little-endian.
fn word_of(value: f32, low: f32, span: f32) -> [u8; 2] {
    let code = (low + span * value).round().clamp(0.0, 1023.0) as u16;
    (code << 6).to_le_bytes()
}

/// A row of the picture of R'G'B' `pixels` written into a row of luma and one of chroma of
/// `PictureFormat::P216` of 10 bits, BT.709 of limited range, `wide` pixels (even): a pixel past
/// the end of `pixels` is its last once more; chroma cosited with the even pixels, of
/// `[1, 2, 1] / 4` of the chroma of the pixel and those beside it.
fn coded_row(pixels: &[[f32; 3]], wide: usize, luma: &mut [u8], chroma: &mut [u8]) {
    let Some(&last) = pixels.last() else {
        return;
    };
    let codes: Vec<[f32; 3]> = (0..wide)
        .map(|x| ycbcr_of(pixels.get(x).copied().unwrap_or(last)))
        .collect();
    for (word, code) in luma.as_chunks_mut::<2>().0.iter_mut().zip(&codes) {
        *word = word_of(code[0], 64.0, 876.0);
    }
    let at = |x: usize| codes[x.min(wide - 1)];
    for (index, sample) in chroma
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .take(wide / 2)
        .enumerate()
    {
        let x = 2 * index;
        let before = at(x.saturating_sub(1));
        let (here, after) = (at(x), at(x + 1));
        let filtered = |part: usize| 0.25 * (before[part] + 2.0 * here[part] + after[part]);
        let [cb_low, cb_high] = word_of(filtered(1), 512.0, 896.0);
        let [cr_low, cr_high] = word_of(filtered(2), 512.0, 896.0);
        *sample = [cb_low, cb_high, cr_low, cr_high];
    }
}

/// A frame of `PictureFormat::P216` of 10 bits, BT.709 of limited range, opaque, of `width` ×
/// `height` (both even), black: what a scaled file is encoded of.
fn frame_422(width: u32, height: u32) -> NativePicture {
    let luma_stride = (2 * width as usize).next_multiple_of(64);
    let chroma_stride = (4 * (width as usize / 2)).next_multiple_of(64);
    let mut luma = vec![0_u8; luma_stride * height as usize];
    let mut chroma = vec![0_u8; chroma_stride * height as usize];
    for word in luma.as_chunks_mut::<2>().0 {
        *word = (64_u16 << 6).to_le_bytes();
    }
    for word in chroma.as_chunks_mut::<2>().0 {
        *word = (512_u16 << 6).to_le_bytes();
    }
    NativePicture {
        frame: 0,
        width,
        height,
        format: PictureFormat::P216,
        bits: 10,
        matrix: YuvMatrix::Bt709,
        range: ColorRange::Limited,
        chroma_location: 1,
        alpha: Alpha::Opaque,
        luma,
        chroma,
        luma_stride,
        chroma_stride,
        ..NativePicture::default()
    }
}

/// The size of a scaled file of a picture of `width` × `height` at `factor`: each side `factor`
/// times as long, made even where it is odd.
fn scaled_size(width: u32, height: u32, factor: u8) -> (u32, u32) {
    let even = |side: u32| {
        let side = side.saturating_mul(u32::from(factor));
        side + side % 2
    };
    (even(width), even(height))
}

/// The rows `first..` of a scaled frame, of the model's `band` (as wide as `factor` times the
/// picture) and of Lanczos where Sharpness takes some of it, written into `frame`: in bands of
/// rows over [`threads_for`] threads.
fn write_band(
    frame: &mut NativePicture,
    first: usize,
    band: &Plane<[f32; 3]>,
    smooth: Option<&Lanczos<'_>>,
    share: f32,
) {
    let rows = (band.height as usize).min((frame.height as usize).saturating_sub(first));
    let width = band.width as usize;
    if rows == 0 || width == 0 {
        return;
    }
    let wide = frame.width as usize;
    let (luma_stride, chroma_stride) = (frame.luma_stride, frame.chroma_stride);
    let luma = &mut frame.luma[first * luma_stride..(first + rows) * luma_stride];
    let chroma = &mut frame.chroma[first * chroma_stride..(first + rows) * chroma_stride];
    let per = rows.div_ceil(threads_for(rows));
    std::thread::scope(|scope| {
        let parts = luma
            .chunks_mut(per * luma_stride)
            .zip(chroma.chunks_mut(per * chroma_stride));
        for (index, (luma, chroma)) in parts.enumerate() {
            scope.spawn(move || {
                let mut soft = vec![[0.0_f32; 3]; width];
                let mut mixed = vec![[0.0_f32; 3]; width];
                let rows = luma
                    .chunks_mut(luma_stride)
                    .zip(chroma.chunks_mut(chroma_stride));
                for (offset, (luma, chroma)) in rows.enumerate() {
                    let row = index * per + offset;
                    let model = &band.data[row * width..(row + 1) * width];
                    if let Some(lanczos) = smooth {
                        lanczos.row_into(first + row, &mut soft);
                        for ((pixel, sharp), gentle) in mixed.iter_mut().zip(model).zip(&soft) {
                            *pixel = sharpened(*sharp, *gentle, share);
                        }
                    } else {
                        for (pixel, sharp) in mixed.iter_mut().zip(model) {
                            *pixel = (*sharp).map(|value| value.clamp(0.0, 1.0));
                        }
                    }
                    coded_row(&mixed, wide, luma, chroma);
                }
            });
        }
    });
}

/// The last row of `frame` made as the row before it: the row that a height made even adds.
fn repeat_last_row(frame: &mut NativePicture) {
    let height = frame.height as usize;
    if height < 2 {
        return;
    }
    for (plane, stride) in [
        (&mut frame.luma, frame.luma_stride),
        (&mut frame.chroma, frame.chroma_stride),
    ] {
        let (before, last) = plane.split_at_mut((height - 1) * stride);
        last[..stride].copy_from_slice(&before[(height - 2) * stride..]);
    }
}

// ---------------------------------------------------------------------------------------------
// The job
// ---------------------------------------------------------------------------------------------

/// The fields of a job `super_scale`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// `super_scale`: whoever routed the job here read it.
    #[serde(rename = "kind", default)]
    _kind: Option<String>,
    media: Id,
}

/// The fields of `params`.
///
/// # Errors
/// Fields that the job does not take, or not of their kind (`job_fields`).
fn asked_of(params: &Value) -> Result<Asked, JobFailure> {
    Asked::deserialize(params).map_err(|error| {
        JobFailure::new(
            "job_fields",
            format!(r#"super_scale takes {{"media"}}: {error}"#),
        )
    })
}

/// A failure of the job's own: `failed`, saying `message`.
fn failure(message: impl Into<String>) -> JobFailure {
    JobFailure::new("failed", message)
}

/// The least bytes that `frames` pictures of `width` × `height` take in a scaled file, whatever
/// is in them: one for [`PIXELS_A_BYTE`] pixels. HQ aims at far more (about 0.44 byte a pixel
/// of a large picture), but a plain picture takes far less than that, and what a file takes
/// is known only as it is made: to ask for more than this before would refuse files that fit.
fn least_bytes(frames: i64, width: u32, height: u32) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    u64::try_from(frames).unwrap_or(0).saturating_mul(pixels) / PIXELS_A_BYTE
}

/// That the volume of `folder`, as `volume` tells, has [`FREE_BYTES`] free beside the `more`
/// bytes that are still to be written into it at least, the `over` bytes of what is written over
/// first free too. Where it does not say what is free, it is taken to have them.
///
/// # Errors
/// It has not ([`NO_ROOM`]).
fn room_for(volume: &dyn Volume, folder: &Path, over: u64, more: u64) -> Result<(), JobFailure> {
    let Ok(free) = volume.free_bytes(folder) else {
        return Ok(());
    };
    let free = free.saturating_add(over);
    if free >= FREE_BYTES.saturating_add(more) {
        return Ok(());
    }
    Err(JobFailure::new(
        NO_ROOM,
        format!(
            "{free} bytes are free on the volume of {}, where {FREE_BYTES} are kept free and the \
             scaled file takes at least {more} more",
            folder.display()
        ),
    ))
}

/// What a scaled file is being made of and into: the frames of the media, the Super Scale, the
/// encoder and its frame, the sizes, and where its room is looked at.
struct Making<'a> {
    frames: Frames,
    scale: &'a SuperScale,
    writer: Writer,
    frame: NativePicture,
    /// The size of the pictures of the media as its file holds them.
    picture: (u32, u32),
    /// How many frames are made.
    count: i64,
    /// What tells how much of the volume of `folder`, which the file is written into, is free.
    volume: &'a dyn Volume,
    folder: &'a Path,
    /// The least bytes that the frames left take ([`least_bytes`]), as of the last look at the
    /// room.
    left: u64,
}

/// What the job made: the file, and its size.
struct MadeFile {
    path: PathBuf,
    width: u32,
    height: u32,
}

/// The temporary name of the scaled file at `path`, renamed to it once it is whole.
fn part_of(path: &Path) -> PathBuf {
    let mut part = path.as_os_str().to_owned();
    part.push(PART);
    PathBuf::from(part)
}

/// Make the scaled file of `media` of `project` by `scale` (§10.4) and record it as the
/// engine's own: nothing where the file of the Super Scale in force is made already.
///
/// # Errors
/// Fields that it does not take (`job_fields`); media that is not there (`missing`), or has no
/// Super Scale in force or an id that may not name a file (`params`); the model not installed or
/// failing (`model`); no room for the file on its volume (`disk_space`); the job cancelled
/// (`cancelled`), or, of the engine's own, asked to give way (`yielded`: a scaled file has no
/// checkpoint, and is made again from its start); a picture, a file or a folder that cannot be
/// read or written (`failed`).
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let asked = asked_of(params)?;
    let project = context.parts.state.blocking_lock().snapshot();
    let media = media_named(&project, &asked.media)
        .ok_or_else(|| JobFailure::new("missing", format!("there is no media {}", asked.media)))?;
    let scale = in_force(&project, media).ok_or_else(|| {
        JobFailure::new(
            "params",
            format!("the media {} has no Super Scale in force", media.id),
        )
    })?;
    let settings = settings_digest(&scale, MODEL, VERSION);
    let name = file_name(&media.id, scale.factor, &settings).ok_or_else(|| {
        JobFailure::new(
            "params",
            format!("the id of the media {} may not name a file", media.id),
        )
    })?;
    if made(&scale, media) {
        let path = media.ai.scaled.as_ref().map(|scaled| scaled.path.clone());
        return Ok(JobOutcome {
            changes: Vec::new(),
            check: Box::new(|_: &Project| true),
            result: json!({ "path": path }),
            unrecorded: true,
        });
    }
    installed(&context.parts.ai, MODEL)?;
    let folder = std::path::absolute(context.parts.project.join(FOLDER))
        .map_err(|error| failure(format!("the folder of scaled files: {error}")))?;
    std::fs::create_dir_all(&folder)
        .map_err(|error| failure(format!("{}: {error}", folder.display())))?;
    let path = folder.join(name);
    let made = make_file(context, &project, media, &scale, &path, &SystemVolume)?;
    let scaled = Scaled {
        path: made
            .path
            .to_str()
            .ok_or_else(|| failure("the folder of the project is not UTF-8"))?
            .to_owned(),
        width: made.width,
        height: made.height,
        codec: CODEC.to_owned(),
        digest_of_source: media.identity.digest.clone(),
        settings: settings.clone(),
    };
    let (id, digest) = (media.id.clone(), media.identity.digest.clone());
    Ok(JobOutcome {
        changes: vec![json!({"op": "set_media_ai", "id": media.id, "scaled": scaled})],
        check: Box::new(move |now: &Project| still_wanted(now, &id, &digest, &settings)),
        result: json!({ "path": scaled.path }),
        unrecorded: true,
    })
}

/// Whether the file made of the media `id`, of the identity `digest`, by the settings
/// `settings`, is still the one that `project` asks for.
fn still_wanted(project: &Project, id: &str, digest: &str, settings: &str) -> bool {
    media_named(project, id).is_some_and(|media| {
        media.identity.digest == digest
            && in_force(project, media)
                .is_some_and(|scale| settings_digest(&scale, MODEL, VERSION) == settings)
    })
}

/// The least that `file` (its path, and the digest of the identity of its media) takes, as the
/// jobs of it found that stopped for want of room ([`FOUND`]): 0 where none did.
fn least_found(file: &(PathBuf, String)) -> u64 {
    let found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    found.get(file).copied().unwrap_or(0)
}

/// A job of `file` that stopped for want of room found that it takes at least `bytes`: the
/// most that one found is kept ([`least_found`]).
fn find_least(file: (PathBuf, String), bytes: u64) {
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    let least = found.entry(file).or_default();
    *least = bytes.max(*least);
}

/// Rename the whole file at `part` to `path`, in the place of one that may be there. A job that
/// was cancelled leaves that one as it is: the end of a large film takes long, as its index is put
/// before all its data, and the job may have been cancelled meanwhile.
///
/// # Errors
/// The job of `context` was cancelled (`cancelled`), or the file cannot be renamed (`failed`).
fn put_in_place(context: &VideoJobContext<'_>, part: &Path, path: &Path) -> Result<(), JobFailure> {
    if context.cancelled() {
        return Err(cancelled());
    }
    std::fs::rename(part, path).map_err(|error| {
        failure(format!(
            "{} cannot be put in place: {error}",
            path.display()
        ))
    })
}

/// Make the scaled file of `media` by `scale` at `path`: a `.part` of it written frame after
/// frame, renamed to it once whole ([`put_in_place`]); the `.part` deleted where it fails.
/// Nothing is written where its volume, as `volume` tells, has no room for the least that it
/// takes.
///
/// # Errors
/// As [`run`].
fn make_file(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    media: &Media,
    scale: &SuperScale,
    path: &Path,
    volume: &dyn Volume,
) -> Result<MadeFile, JobFailure> {
    let video = media.facts.video.as_ref().ok_or_else(|| {
        JobFailure::new("params", format!("the media {} has no picture", media.id))
    })?;
    let (width, height) = scaled_size(video.width, video.height, scale.factor);
    if width.max(height) > MOST_SIDE || width == 0 || height == 0 {
        return Err(failure(format!(
            "{width} × {height} is no size of a scaled file: at most {MOST_SIDE} a side"
        )));
    }
    (context.progress)(Progress {
        stage: READING,
        share: 0.0,
        done: None,
        eta: None,
    });
    let frames = Frames::open(project, media, original_want(media)).map_err(failed)?;
    let count = frames.frames();
    if count <= 0 {
        return Err(failure(format!(
            "the media {} has no frame to scale",
            media.id
        )));
    }
    let part = part_of(path);
    // What a job that did not end left of it goes first. Where it may not be deleted, or cannot
    // be, it is written over: either way, its room is free for the file.
    if left_over(&context.parts.project, project, &part, |_| true) {
        let _ = std::fs::remove_file(&part);
    }
    let over = std::fs::metadata(&part).map_or(0, |meta| meta.len());
    let folder = path.parent().unwrap_or(path);
    let file = (path.to_path_buf(), media.identity.digest.clone());
    let left = least_bytes(count, width, height);
    room_for(volume, folder, over, left.max(least_found(&file)))?;
    let settings = VideoSettings {
        codec: Codec::ProRes,
        width,
        height,
        rate: video.rate,
        bits: 10,
        quality: Quality::High,
    };
    let options = VideoOptions {
        prores: Some(ProResProfile::Hq),
        ..VideoOptions::default()
    };
    let writer = Writer::create_with(&part, settings, None, &ColorTags::default(), &options)
        .map_err(|error| failure(format!("{}: {error}", part.display())))?;
    let mut making = Making {
        frames,
        scale,
        writer,
        frame: frame_422(width, height),
        picture: (video.width, video.height),
        count,
        volume,
        folder,
        left,
    };
    let frames_made = make_frames(context, &mut making);
    // The encoder is let go here, finished or not, so that the `.part` may be deleted.
    let Making { writer, left, .. } = making;
    let written = frames_made.and_then(|()| {
        (context.progress)(Progress {
            stage: WRITING,
            share: 1.0,
            done: None,
            eta: Some(0.0),
        });
        writer
            .finish()
            .map_err(|error| failure(format!("{}: {error}", part.display())))
    });
    if let Err(error) = written.and_then(|()| put_in_place(context, &part, path)) {
        if error.reason == NO_ROOM {
            let held = std::fs::metadata(&part).map_or(0, |meta| meta.len());
            find_least(file, held.saturating_add(left));
        }
        let _ = std::fs::remove_file(&part);
        return Err(error);
    }
    Ok(MadeFile {
        path: path.to_path_buf(),
        width,
        height,
    })
}

/// Encode every frame of `making`, each made larger by the model and mixed by Sharpness: a
/// frame that cannot be read is the one before it once more.
///
/// # Errors
/// As [`run`]: the first picture cannot be read (`failed`), the model fails (`model`), the job
/// is cancelled or gives way, there is no room for what is left (`disk_space`, looked at every
/// [`ROOM_EVERY`] frames), or a frame cannot be encoded (`failed`).
fn make_frames(
    context: &mut VideoJobContext<'_>,
    making: &mut Making<'_>,
) -> Result<(), JobFailure> {
    let mut timing = Timing::new(usize::try_from(making.count).unwrap_or(0), ESTIMATED_AFTER);
    let mut teller = Teller::default();
    let mut wrote = false;
    for number in 0..making.count {
        if context.cancelled() {
            return Err(cancelled());
        }
        if context.should_yield() {
            return Err(yielded());
        }
        if number % ROOM_EVERY == 0 {
            let (width, height) = (making.frame.width, making.frame.height);
            making.left = least_bytes(making.count - number, width, height);
            room_for(making.volume, making.folder, 0, making.left)?;
        }
        let began = Instant::now();
        match making.frames.native(number) {
            Some(native) => {
                scaled_frame(context, making, &native, (&timing, &mut teller))?;
                wrote = true;
            }
            None if !wrote => {
                return Err(failure(format!(
                    "the first picture of the media cannot be read (frame {number})"
                )));
            }
            // The frame before, once more: the numbers of the file are those of the media.
            None => {}
        }
        making.frame.frame = number;
        making
            .writer
            .video_native(&making.frame)
            .map_err(|error| failure(format!("frame {number} cannot be encoded: {error}")))?;
        timing.done(began.elapsed());
        if teller.due(RUNNING) {
            (context.progress)(Progress {
                stage: RUNNING,
                share: timing.share(0.0),
                done: None,
                eta: timing.eta(),
            });
        }
    }
    Ok(())
}

/// Make the frame of `making` of `native`, a picture of the media as its file holds it: made
/// larger by the model (the files of the strengths about Noise Reduction run by the runtime of
/// `context`) and mixed with Lanczos by Sharpness, its progress told within the picture.
///
/// # Errors
/// What the run gives (`model`, `cancelled`); a picture of another size than the media's
/// (`failed`).
fn scaled_frame(
    context: &mut VideoJobContext<'_>,
    making: &mut Making<'_>,
    native: &NativePicture,
    (timing, teller): (&Timing, &mut Teller),
) -> Result<(), JobFailure> {
    let picture = rgb_of(&media_io::coded(native));
    if (picture.width, picture.height) != making.picture {
        return Err(failure(format!(
            "a picture of {} × {} is read of media of {} × {}",
            picture.width, picture.height, making.picture.0, making.picture.1
        )));
    }
    let factor = u32::from(making.scale.factor);
    let share = share_of_model(making.scale.sharpness);
    let mut smooth = (share < 1.0)
        .then(|| Lanczos::new(&picture, picture.width * factor, picture.height * factor));
    let ai: &Runtime = &context.parts.ai;
    let cancel = &context.cancel;
    let calls: [_; STEPS] = std::array::from_fn(|step| {
        let file = esrgan_general::dn_file(step);
        move |inputs: Vec<Input>| ai.run(MODEL, file, inputs, cancel)
    });
    let runs: [Run<'_>; STEPS] = std::array::from_fn(|step| &calls[step] as Run<'_>);
    let frame = &mut making.frame;
    let mut each = |first: u32, band: &Plane<[f32; 3]>| -> Result<(), InferError> {
        let first = first as usize;
        if let Some(lanczos) = smooth.as_mut() {
            lanczos.ready(first, first + band.height as usize);
        }
        write_band(frame, first, band, smooth.as_ref(), share);
        Ok(())
    };
    let progress = &mut *context.progress;
    let mut within = |part: f64| {
        if teller.due(RUNNING) {
            progress(Progress {
                stage: RUNNING,
                share: timing.share(part),
                done: None,
                eta: timing.eta(),
            });
        }
    };
    let dn = making.scale.noise.clamp(0.0, 1.0) as f32;
    esrgan_general::upscale(&picture, factor, dn, &runs, &mut each, &mut within)
        .map_err(|error| inferred(MODEL, &error))?;
    if frame.height > picture.height * factor {
        repeat_last_row(frame);
    }
    Ok(())
}

/// The lane of a job: the card where the model runs there, else the processor.
#[must_use]
pub fn lane(parts: &VideoParts, _params: &Value) -> Lane {
    lane_of_model(parts, MODEL)
}

/// The ids of the media that a clip on a track of picture that is on shows, of every timeline:
/// the clips that are on, of media.
fn media_shown(project: &Project) -> BTreeSet<&str> {
    let mut shown = BTreeSet::new();
    for timeline in &project.timelines {
        let tracks = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video && track.enabled);
        for clip in tracks.flat_map(|track| &track.clips) {
            if let Some(media) = clip.media().filter(|_| clip.enabled) {
                shown.insert(media.as_str());
            }
        }
    }
    shown
}

/// The jobs that the project asks for (§7.6): one per media whose Super Scale in force has no
/// current file (or whose file is not there), of the media that a clip shows on a track of
/// picture that is on.
#[must_use]
pub fn wanted(project: &Project) -> Vec<Value> {
    let shown = media_shown(project);
    in_force_all(project)
        .into_iter()
        .filter(|(id, _)| shown.contains(id.as_str()))
        .filter_map(|(id, scale)| {
            let media = media_named(project, &id)?;
            (!made(&scale, media)).then(|| json!({"kind": KIND, "media": id}))
        })
        .collect()
}

/// The series that a job of `params` makes: none, as a scaled file is a file of its own.
///
/// # Errors
/// None.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature that every kind of job has (§7.9)"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

// ---------------------------------------------------------------------------------------------
// The export
// ---------------------------------------------------------------------------------------------

/// The media of the layers `layers` (and of the layers of the timelines that they are cut from,
/// all the way down), put into `into`.
fn media_of_layers<'a>(layers: &'a [Layer], into: &mut BTreeSet<&'a str>) {
    for layer in layers {
        match &layer.content {
            Content::Media { media, .. } => {
                into.insert(media.as_str());
            }
            Content::Nested(nested) => media_of_layers(&nested.layers, into),
            _ => {}
        }
    }
}

/// The ids of the media that the frames `from..to` of `timeline` show (all of it where none is
/// given), as an export draws them: of the clips that are on, on tracks of picture that are on,
/// each with the frames its transitions show of it; of a clip cut from another timeline, the
/// media that its layers show at each of its frames in the range.
fn media_in_range(
    project: &Project,
    timeline: &Timeline,
    range: Option<(i64, i64)>,
) -> BTreeSet<Id> {
    let (from, to) = range.unwrap_or((i64::MIN, i64::MAX));
    let mut shown = BTreeSet::new();
    let tracks = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video && track.enabled);
    for clip in tracks.flat_map(|track| &track.clips) {
        if !clip.enabled {
            continue;
        }
        let (first, end) = shown_span(timeline, clip);
        let (first, end) = (first.max(from), end.min(to));
        if first >= end {
            continue;
        }
        if let Some(media) = clip.media() {
            shown.insert(media.clone());
        } else if clip.nested().is_some() {
            for frame in first..end {
                let layers = crate::render::clip_layers(project, timeline, &clip.id, frame);
                let mut inside = BTreeSet::new();
                media_of_layers(&layers, &mut inside);
                shown.extend(inside.into_iter().map(str::to_owned));
            }
        }
    }
    shown
}

/// The ids of the media that the range of `timeline` shows whose Super Scale is in force and
/// whose file is not made: what an export of it waits for.
pub(crate) fn wanted_for_export(
    project: &Project,
    timeline: &str,
    range: Option<(i64, i64)>,
) -> Vec<Id> {
    let Some(timeline) = project
        .timelines
        .iter()
        .find(|each| each.id == timeline)
        .map(|each| &**each)
    else {
        return Vec::new();
    };
    let in_force = in_force_all(project);
    media_in_range(project, timeline, range)
        .into_iter()
        .filter(|id| {
            in_force.get(id).is_some_and(|scale| {
                media_named(project, id).is_some_and(|media| !made(scale, media))
            })
        })
        .collect()
}

/// Before the first frame of an export of the frames `range` of `timeline` (`from` to `to`, `to`
/// not among them; all of it where none is given): ask the job `super_scale` of each media that
/// the range shows whose Super Scale is in force and not made, as `asker`, and wait for each
/// (`VideoJobs::ask_and_wait`, on the export's thread); `cancel` ends the wait (§10.4).
///
/// # Errors
/// A job that failed, with its reason; the wait cancelled (`cancelled`); the parts of the
/// engine not attached while a file is wanted (`failed`).
pub fn ensure_for_export(
    hooks: &Hooks,
    project: &Project,
    timeline: &str,
    range: Option<(i64, i64)>,
    asker: Kind,
    cancel: &Cancel,
) -> Result<(), JobFailure> {
    let wanted = wanted_for_export(project, timeline, range);
    if wanted.is_empty() {
        return Ok(());
    }
    let Some(parts) = hooks.parts() else {
        return Err(failure(
            "the video parts of the engine are not there, and Super Scale cannot be made",
        ));
    };
    for media in wanted {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        parts
            .jobs
            .ask_and_wait(asker, json!({"kind": KIND, "media": media}), cancel)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "super_scale_tests.rs"]
mod tests;
