//! Proxies: for media that is slow to seek in, a copy of its picture whose every frame is a key
//! frame, so that any frame is decoded alone, at once: scrubbing shows the frame itself and not
//! a key frame before it, and playing backward shows every frame.
//!
//! # Which media
//!
//! Media whose picture has long groups of frames (a key frame, then frames that are decoded
//! from it) and any of: more than 1080 rows, more than 8 bits, HEVC or AV1, or B-frames
//! ([`needs_proxy`]). Media whose every frame is a key frame (`ProRes`, `DNxHR`, MJPEG, H.264 or
//! HEVC of intra frames only) seeks quickly already, and so does H.264 of 8 bits up to 1080p
//! without B-frames. The first [`GOP_PACKETS`] packets of the picture are read to tell
//! ([`clavilux_media::gop`]).
//!
//! # How
//!
//! A proxy is made by the `ffmpeg` of the LGPL build that comes with the engine ([`find_ffmpeg`];
//! never one found on `PATH`, which may be of the GPL), one at a time, at a low priority of the
//! system, from the media taken in by `media.import` and, when the engine starts, from the
//! media of the project that has none (or one made from another file, or whose file is gone).
//! The picture is made at most 1920 pixels on its long edge, its shape kept, in HEVC of intra
//! frames only by NVENC (decoded and scaled on the card where CUDA can, else on the processor),
//! or in `ProRes` 422 Proxy where NVENC is not there or fails. Its frames are those of the media,
//! with their timestamps (`-fps_mode passthrough`, the time base of the media), so that frame `n`
//! of the proxy is frame `n` of the media, numbered at the media's rate; it has no sound, which is
//! read from the media. A proxy is checked before it is used: its first and last frames are
//! numbered as the media's ([`clavilux_media::frame_numbers`]), it has as many frames as the
//! media where the index of the media says how many that is ([`clavilux_media::frame_count`]),
//! and its frames are all key frames. A proxy may have fewer frames than the media has numbers:
//! where a frame of the media comes late (as a phone that drops one makes it), no frame has the
//! number it leaves, in the media as in the proxy, and the frame before it is shown there. It is
//! written to `<project>/cache/proxies/<media>-<12 digits of the digest>.mov`, as a `.part`
//! first, and set on the media by a change of the engine that is no step of the history to undo
//! ([`clavilux_model::History::apply_unrecorded`]). Media whose file is that of other media (the
//! same digest and the same facts) is given that media's proxy ([`twin_of`]).
//!
//! What it is at is told to every client in `media.proxy`: `queued`, `running` (with how far it
//! is, at most once a second), `done` or `failed`. A proxy being made of media that is removed
//! is stopped and its `.part` deleted, and so is one being made when the engine ends; so is one
//! whose `ffmpeg` makes no progress for [`WATCHDOG`]. A proxy that cannot be made of a file by any
//! encoder (but for a full disk or a directory that may not be written, which may pass) is
//! remembered as such in `cache/proxies/failed.json`, by the digest of the file, and
//! not tried again until a client asks for it (`media.make_proxy`). As the engine starts, the files
//! of `cache/proxies` that no media of the project names are deleted.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use clavilux_media::{Gop, Time, VideoFacts};
use clavilux_model::{Media, Project, Proxy};
use serde::Serialize;
use serde_json::json;

use crate::background::Permit;
use crate::log::log;
use crate::transport::clock;

mod raw;
pub use raw::current;

/// How many packets of the picture are read to tell whether media needs a proxy.
pub const GOP_PACKETS: u64 = 64;

/// The longest edge of a proxy, in pixels.
pub const LONG_EDGE: u32 = 1920;

/// How often how far a proxy is is told, at most.
pub const TOLD_EVERY: Duration = Duration::from_secs(1);

/// How long an `ffmpeg` may go without writing a frame before it is taken for stuck, and killed.
pub const WATCHDOG: Duration = Duration::from_secs(60);

/// How many frames at the start and at the end of a proxy are checked to be numbered as those of
/// its media.
const CHECKED_FRAMES: usize = 8;

/// The file of the proxies that could not be made, by the digest of their media.
const FAILED: &str = "failed.json";

/// How long the engine waits, as it ends, for the proxy being made to stop.
const STOPPING: Duration = Duration::from_secs(3);

/// What the engine was told of proxies on its command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    /// Whether proxies are made: not in a headless engine, nor with `--no-proxies`.
    pub make: bool,
    /// The `ffmpeg` to make them with (`--proxy-ffmpeg`, an absolute path), before
    /// `CLAVILUX_PROXY_FFMPEG`.
    pub ffmpeg: Option<PathBuf>,
    /// For the tests (`--proxy-readrate <R>`): the media is read no faster than R times as it
    /// plays (`-readrate`), so that a proxy takes long to make, or makes no progress.
    pub readrate: Option<String>,
    /// For the tests (`--proxy-encoder nvenc|videotoolbox|prores`): only the recipes of this
    /// encoder.
    pub encoder: Option<Encoder>,
    /// How long an `ffmpeg` may go without writing a frame (`--proxy-watchdog <S>`, for the
    /// tests; [`WATCHDOG`] unless given).
    pub watchdog: Duration,
    /// For the tests (`--proxy-unasked`), whose engines have no desktop to tell of the user:
    /// proxies are made whatever the permit of work done unasked says ([`Proxies::gate`]).
    pub unasked: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup {
            make: true,
            ffmpeg: None,
            readrate: None,
            encoder: None,
            watchdog: WATCHDOG,
            unasked: false,
        }
    }
}

/// The encoders that a proxy is made by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoder {
    /// HEVC by NVENC.
    Nvenc,
    /// HEVC by VideoToolbox, on the graphics of a Mac.
    VideoToolbox,
    /// `ProRes` 422 Proxy.
    Prores,
}

impl Encoder {
    /// The encoder that `--proxy-encoder` names: `nvenc`, `videotoolbox` or `prores`.
    ///
    /// # Errors
    /// It names none.
    pub fn parse(text: &str) -> Result<Encoder, String> {
        match text {
            "nvenc" => Ok(Encoder::Nvenc),
            "videotoolbox" => Ok(Encoder::VideoToolbox),
            "prores" => Ok(Encoder::Prores),
            _ => Err(format!(
                "--proxy-encoder takes nvenc, videotoolbox or prores, not {text}"
            )),
        }
    }
}

/// Whether media needs a proxy: its picture has long groups of frames, and more than 1080 rows,
/// more than 8 bits, a codec slow to decode (HEVC, AV1), or B-frames.
pub fn needs_proxy(video: &VideoFacts, gop: &Gop) -> bool {
    !gop.all_intra()
        && (video.height > 1080
            || video.bits > 8
            || matches!(video.codec.as_str(), "hevc" | "av1")
            || gop.b_frames)
}

/// The size of the proxy of a picture of `width` × `height`: at most [`LONG_EDGE`] on its long
/// edge, its shape kept, in even numbers of pixels (as 4:2:0 needs).
pub fn proxy_size(width: u32, height: u32) -> (u32, u32) {
    let long = width.max(height).max(1);
    let even = |pixels: u64| u32::try_from((pixels / 2).max(1) * 2).unwrap_or(u32::MAX);
    if long <= LONG_EDGE {
        return (even(width.into()), even(height.into()));
    }
    // Rounded to the nearest even number.
    let scaled = |pixels: u32| {
        let over = u64::from(pixels) * u64::from(LONG_EDGE);
        let under = u64::from(long);
        even((over + under) / under)
    };
    (scaled(width), scaled(height))
}

/// The name of the file of the proxy of media: its id, with any character that a file name may
/// not hold put as `_`, and the first 12 digits of the digest of its identity.
pub fn file_name(media: &str, digest: &str) -> String {
    let id: String = media
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let digest: String = digest
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(12)
        .collect();
    format!("{id}-{digest}.mov")
}

/// The directory of the proxies of the project in `project_dir`.
pub fn proxy_dir(project_dir: &Path) -> PathBuf {
    project_dir.join("cache").join("proxies")
}

/// Whether a file name is that of a proxy: `<id>-<12 hex digits>.mov`, the id of the media
/// that it was made for (of the letters, digits, `-` and `_` that [`file_name`] keeps), which
/// may be other media of the same file.
pub fn proxy_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".mov") else {
        return false;
    };
    // A proxy of camera raw ends with the key of the settings that it was developed with.
    let stem = raw::without_key(stem);
    let Some((id, digest)) = stem.rsplit_once('-') else {
        return false;
    };
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && digest.len() == 12
        && digest
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Whether `path` is in `dir` itself (`<project>/cache/proxies`), as the system finds them, so
/// that no `..`, link or junction leads out of it: an absolute path without `.` or `..`, whose
/// directory is `dir`, which is `cache/proxies` of the project itself, not a link or a junction
/// to somewhere else.
fn inside(dir: &Path, path: &Path) -> bool {
    use std::path::Component;
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    let canonical = |path: &Path| path.canonicalize().ok();
    let project = dir.parent().and_then(Path::parent).and_then(canonical);
    let (Some(parent), Some(dir), Some(project)) =
        (path.parent().and_then(canonical), canonical(dir), project)
    else {
        return false;
    };
    dir == project.join("cache").join("proxies") && parent == dir
}

/// Whether `path` is one that the engine keeps a proxy at: a file named as a proxy is
/// ([`proxy_name`]) directly in `dir`, the directory of the proxies of the project. A proxy that
/// a client sets, or that a project that is read names, must be so; and nothing else is ever
/// deleted as a proxy.
pub fn owned(dir: &Path, path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(proxy_name)
        && inside(dir, path)
}

/// Delete the file of a proxy, or a `.part` of one, at `path` in `dir`: only a file of the
/// engine's own ([`owned`]), and only a file, not a link. Whether it was deleted.
pub fn delete(dir: &Path, path: &Path) -> bool {
    let named = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            proxy_name(name)
                || name
                    .strip_suffix(".part")
                    .is_some_and(|name| proxy_name(name) || name == FAILED)
        });
    let file = match std::fs::symlink_metadata(path) {
        Ok(found) => found.is_file(),
        // Nothing to delete.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => false,
    };
    if !(named && file && inside(dir, path)) {
        log(
            "proxy_not_deleted",
            &json!({
                "path": path.to_string_lossy(),
                "message": "it is not a file of the proxies of the project",
            }),
        );
        return false;
    }
    std::fs::remove_file(path).is_ok()
}

/// A project as it is read, as JSON, before it is read as a project: every proxy that is not
/// where the engine keeps proxies ([`owned`]) is taken away, and logged. A project written by
/// hand, or by another program, cannot have the engine read, or delete, a file elsewhere; and a
/// proxy that names a path that is not absolute, which the project could not be read with, does
/// not keep the engine from starting.
pub fn owned_only(project: &mut serde_json::Value, dir: &Path) {
    let Some(media) = project
        .get_mut("media")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    for media in media {
        let id = media.get("id").cloned().unwrap_or_default();
        let Some(proxy) = media.get_mut("proxy").filter(|proxy| !proxy.is_null()) else {
            continue;
        };
        let path = proxy.get("path").and_then(serde_json::Value::as_str);
        if path.is_some_and(|path| owned(dir, Path::new(path))) {
            continue;
        }
        let path = path.map(str::to_owned);
        *proxy = serde_json::Value::Null;
        log(
            "proxy_dropped",
            &json!({
                "media": id,
                "path": path,
                "message": "the proxy is not in the directory of the proxies of the project",
            }),
        );
    }
}

/// The proxy of media that may be used: one made from the file of its identity. Whether its file
/// is there and can be read is known only once it is opened.
pub fn usable(media: &Media) -> Option<&Proxy> {
    media
        .proxy
        .as_ref()
        .filter(|proxy| proxy.digest_of_source == media.identity.digest && !source_changed(media))
}

/// An offline original can still be monitored using its proxy. A different
/// original at the same path cannot be silently paired with the old proxy.
pub(crate) fn source_changed(media: &Media) -> bool {
    let path = Path::new(&media.path);
    if media
        .facts
        .video
        .as_ref()
        .is_some_and(|v| v.codec == clavilux_media::cinema_dng::CODEC)
    {
        return false; // Sequence identity covers multiple files.
    }
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if meta.len() != media.identity.size {
        return true;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|t| i64::try_from(t.as_micros()).ok());
    // Touching or copying the original can change the timestamp alone.
    modified != Some(media.identity.modified_us)
        && clavilux_media::identity(path).is_ok_and(|seen| seen.digest != media.identity.digest)
}

/// The `ffmpeg` that proxies are made with: `given` (`--proxy-ffmpeg`, which is absolute), else
/// `CLAVILUX_PROXY_FFMPEG` if it is an absolute path, else the one beside the engine, else, in a
/// build for development only, the one of the LGPL build of FFmpeg that it was built with
/// (`FFMPEG_DIR` as it was built). Never one found on `PATH`: a name that is not an absolute path
/// would be looked for there, and is not taken.
pub fn find_ffmpeg(given: Option<&Path>) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    if let Some(given) = given {
        return Some(given.to_owned());
    }
    if let Some(named) = std::env::var_os("CLAVILUX_PROXY_FFMPEG").filter(|named| !named.is_empty())
    {
        let named = PathBuf::from(named);
        if named.is_absolute() {
            return Some(named);
        }
        log(
            "proxy_ffmpeg",
            &json!({
                "message": format!(
                    "CLAVILUX_PROXY_FFMPEG is not an absolute path, and is not taken: {}",
                    named.display()
                ),
            }),
        );
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|path| path.is_file());
    #[cfg(debug_assertions)]
    let built = option_env!("FFMPEG_DIR")
        .map(|dir| Path::new(dir).join("bin").join(name))
        .filter(|path| path.is_file());
    #[cfg(not(debug_assertions))]
    let built = None;
    beside.or(built)
}

/// What is told of a proxy, in `media.proxy`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Note {
    pub media: String,
    /// `queued`, `running`, `done` or `failed`.
    pub state: &'static str,
    /// How far it is, from 0 to 1.
    pub progress: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

impl Note {
    pub(crate) fn new(media: &str, state: &'static str, progress: f64) -> Note {
        Note {
            media: media.to_owned(),
            state,
            progress,
            message: None,
            reason: None,
        }
    }

    fn failed(media: &str, progress: f64, message: String) -> Note {
        Note {
            reason: Some(if message.starts_with("A previous proxy") {
                "failed_before"
            } else if message.contains("no ffmpeg") {
                "no_ffmpeg"
            } else if message.contains("wrote no frame") {
                "stuck"
            } else if message.contains("removed from the project") || message.contains("changed") {
                "source_changed"
            } else if transient(&message) {
                "disk"
            } else if message.contains("encoder") || message.contains("ffmpeg") {
                "encoders"
            } else {
                "source_unreadable"
            }),
            message: Some(message),
            ..Note::new(media, "failed", progress)
        }
    }
}

/// What became of a proxy that was made, once it was to be set on its media.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    /// It is set on the media.
    Set,
    /// The media is gone, or is of another file: the proxy is deleted, unless other media
    /// has it.
    Gone,
}

/// What the maker of proxies calls in the engine: to tell the clients, and to set a proxy that
/// it made on its media. Neither is called while the queue is locked.
pub struct Hooks {
    pub notify: Tell,
    pub made: SetMade,
    pub twin: Twin,
}

/// The proxy of another media item of the same file as media, if one has a proxy that may be
/// used (see [`twin_of`]).
pub type Twin = Box<dyn Fn(&str) -> Option<Proxy> + Send + Sync>;

/// The proxy of other media of `project` that is of the same file as media `id`, to be set on
/// it rather than made again: other media whose digest and facts are those of the media (the
/// digest reads only the size and the first and last 64 KiB of a file, which two recordings
/// written into files laid out ahead may share), with a proxy made from its file whose file is
/// there.
pub fn twin_of(project: &Project, id: &str) -> Option<Proxy> {
    let media = project.media.iter().find(|media| media.id == id)?;
    project
        .media
        .iter()
        .filter(|other| {
            other.id != media.id
                && other.identity.digest == media.identity.digest
                && other.facts == media.facts
        })
        .find_map(|other| usable(other).filter(|proxy| Path::new(&proxy.path).is_file()))
        .cloned()
}

/// How what a proxy is at is told.
pub type Tell = Box<dyn Fn(&Note) + Send + Sync>;

/// How a proxy that was made is set on its media.
pub type SetMade = Box<dyn Fn(&str, &Proxy) -> Made + Send + Sync>;

/// Media to make a proxy of.
#[derive(Clone, Debug)]
struct Job {
    media: String,
    source: PathBuf,
    digest: String,
    video: VideoFacts,
    duration: Time,
    /// Whether it is known to need a proxy; if not, that is found first.
    checked: bool,
    /// A failed proxy must be encoded again, not reused from another media item.
    fresh: bool,
    /// Whether a client asked for it (`media.make_proxy`): it is made at once, whatever the
    /// permit of work done unasked says.
    asked: bool,
}

pub(crate) fn not_applicable(media: &Media) -> Option<&'static str> {
    match &media.facts.video {
        None => Some("no_video"),
        Some(video)
            if clavilux_model::color::DEVELOPED_RAW_CODECS.contains(&video.codec.as_str()) =>
        {
            Some("raw_developed")
        }
        Some(_) => None,
    }
}

impl Job {
    /// The job of media, if it has a picture, and one that the engine does not develop itself
    /// (`ProRes` RAW, `CinemaDNG`, the raw files of cameras): it develops those as they are read,
    /// with the settings of each clip, and makes no proxy of them in this phase (the encoder of a
    /// proxy, a process of `ffmpeg`, would read the mosaic of the one as it is, undeveloped, and
    /// reads neither of the others).
    fn of(media: &Media) -> Option<Job> {
        let video = media.facts.video.as_ref()?;
        if clavilux_model::color::DEVELOPED_RAW_CODECS.contains(&video.codec.as_str()) {
            return None;
        }
        Some(Job {
            media: media.id.clone(),
            source: PathBuf::from(&media.path),
            digest: media.identity.digest.clone(),
            video: video.clone(),
            duration: media.facts.duration,
            checked: false,
            fresh: false,
            asked: false,
        })
    }

    /// How many numbers of frames the media has, as its facts say: the number after its last
    /// frame's, at its rate. As many frames, or fewer where one comes late (see the module's doc).
    fn frames(&self) -> i64 {
        clock::last_frame(self.duration, self.video.rate) + 1
    }
}

/// The job being done.
struct Running {
    media: String,
    fresh: bool,
    /// Whether its proxy is being made. If not, whether it needs one is being found, which is
    /// not stopped for the permit: that is no work to speak of, and nothing would queue it
    /// again.
    checked: bool,
    cancelled: Arc<AtomicBool>,
    /// The `ffmpeg` that makes it, while it runs, to be killed.
    child: Arc<Mutex<Option<Child>>>,
    /// Whether a client asked for it, before it was taken or since: it is not stopped for the
    /// permit, and where it is queued again, it is as one that a client asked for.
    asked: bool,
    /// Whether it was stopped because the permit no longer allowed it: it is queued again, to
    /// be made from its start once the permit allows it, or next where a client asked for it.
    paused: Arc<AtomicBool>,
}

#[derive(Default)]
struct Jobs {
    queue: VecDeque<Job>,
    running: Option<Running>,
    closing: bool,
}

impl Jobs {
    /// The job being done has ended. Gives whether a client asked for it, before it was taken
    /// or since.
    fn ended(&mut self) -> bool {
        self.running.take().is_some_and(|running| running.asked)
    }
}

struct Inner {
    /// `<project>/cache/proxies`.
    dir: PathBuf,
    ffmpeg: Option<PathBuf>,
    setup: Setup,
    jobs: Mutex<Jobs>,
    wake: Condvar,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// What `ffmpeg -encoders` said, once it was asked.
    encoders: Mutex<Option<String>>,
    /// Whether NVENC itself failed: it is not tried again.
    nvenc_failed: AtomicBool,
    /// Whether the encoder of VideoToolbox could make no compression session
    /// ([`videotoolbox_itself_failed`]): it is not tried again.
    videotoolbox_failed: AtomicBool,
    /// Why the proxy of each file (by its digest) could not be made, as `failed.json` keeps it.
    failures: Mutex<BTreeMap<String, String>>,
    /// Whether work done unasked may be done now ([`crate::background`]): proxies that no
    /// client asked for are made only while it allows it. None, as in tests, allows all.
    permit: Mutex<Option<Permit>>,
    /// What the proxy of each media item of camera raw is made with, by its id, as the project
    /// was when it last changed ([`raw::known`]).
    raws: Mutex<std::collections::HashMap<String, raw::Known>>,
    /// The media of camera raw whose proxy is being made, and the key of the settings that it
    /// is developed with.
    encoding: Mutex<Option<(String, String)>>,
}

impl Inner {
    /// Whether a proxy that no client asked for may be started now.
    fn may_start(&self) -> bool {
        lock(&self.permit)
            .as_ref()
            .is_none_or(|permit| permit.allowed(Instant::now()).may_start())
    }

    /// Whether a proxy that no client asked for, being made, is to be stopped now.
    fn must_stop(&self) -> bool {
        lock(&self.permit)
            .as_ref()
            .is_some_and(|permit| permit.allowed(Instant::now()).must_stop())
    }
}

impl Inner {
    /// Why the proxy of a file could not be made before, if it could not.
    fn failure(&self, digest: &str) -> Option<String> {
        lock(&self.failures).get(digest).cloned()
    }

    /// Remember, or forget, that the proxy of a file cannot be made, and write it down.
    fn set_failure(&self, digest: &str, why: Option<&str>) {
        let mut failures = lock(&self.failures);
        let changed = match why {
            Some(why) => {
                failures
                    .insert(digest.to_owned(), why.to_owned())
                    .as_deref()
                    != Some(why)
            }
            None => failures.remove(digest).is_some(),
        };
        if !changed {
            return;
        }
        let path = self.dir.join(FAILED);
        let written = std::fs::create_dir_all(&self.dir).and_then(|()| {
            let part = self.dir.join(format!("{FAILED}.part"));
            let text = serde_json::to_string_pretty(&*failures).unwrap_or_default();
            std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &path))
        });
        if let Err(error) = written {
            log(
                "proxy_failed",
                &json!({ "message": format!("{} cannot be written: {error}", path.display()) }),
            );
        }
    }
}

/// The maker of proxies of an engine. It is cheap to clone. One that makes none does nothing.
#[derive(Clone)]
pub struct Proxies {
    inner: Option<Arc<Inner>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The files that the media of a project name as their proxies. A path is among them where it
/// is the path of one of them, as paths are compared: part by part, so that it is the same
/// path however its parts are divided.
fn named_proxies(project: &Project) -> HashSet<&Path> {
    project
        .media
        .iter()
        .filter_map(|media| media.proxy.as_ref())
        .map(|proxy| Path::new(&proxy.path))
        .collect()
}

/// How many proxies may wait to be made before the ids of the media of a project are put
/// together to find theirs among. Fewer are each looked for among the media, which is then
/// less work than putting the ids together: a project is changed far more often than many
/// proxies wait.
const LOOKED_FOR_APART: usize = 8;

/// What tells whether `project` has media of an id, to be asked of each of `waiting` proxies
/// that wait to be made, and of the one being made.
fn has_media(project: &Project, waiting: usize) -> impl Fn(&str) -> bool + '_ {
    let ids: Option<HashSet<&str>> = (waiting > LOOKED_FOR_APART).then(|| {
        project
            .media
            .iter()
            .map(|media| media.id.as_str())
            .collect()
    });
    move |id: &str| {
        ids.as_ref().map_or_else(
            || project.media.iter().any(|media| media.id == id),
            |ids| ids.contains(id),
        )
    }
}

impl Proxies {
    /// The maker of proxies of the project in `project_dir`; it makes none until it is
    /// [`started`](Proxies::start), and never if `setup` says so.
    pub fn new(setup: &Setup, project_dir: &Path) -> Proxies {
        if !setup.make {
            return Proxies { inner: None };
        }
        let ffmpeg = find_ffmpeg(setup.ffmpeg.as_deref());
        log(
            "proxy_ffmpeg",
            &json!({ "path": ffmpeg.as_ref().map(|path| path.to_string_lossy()) }),
        );
        let dir = proxy_dir(project_dir);
        let failures = std::fs::read_to_string(dir.join(FAILED))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Proxies {
            inner: Some(Arc::new(Inner {
                dir,
                ffmpeg,
                setup: setup.clone(),
                jobs: Mutex::default(),
                wake: Condvar::new(),
                thread: Mutex::new(None),
                encoders: Mutex::new(None),
                nvenc_failed: AtomicBool::new(false),
                videotoolbox_failed: AtomicBool::new(false),
                failures: Mutex::new(failures),
                permit: Mutex::new(None),
                raws: Mutex::default(),
                encoding: Mutex::new(None),
            })),
        }
    }

    /// Make the proxies that no client asked for only while `permit` allows work done unasked:
    /// one waits to be started while it does not, and one being made is stopped, and queued
    /// again, when it says so ([`crate::background::Allowed::must_stop`]). Which media needs one
    /// is found whatever it says. Given before [`Proxies::start`].
    pub fn gate(&self, permit: Permit) {
        if let Some(inner) = &self.inner {
            *lock(&inner.permit) = Some(permit);
        }
    }

    /// Start making proxies: of the media of `project` that has no proxy that can be used (none,
    /// one made from another file, or one whose file is not there), each once it is found to
    /// need one. The `.part` files that an engine that ended left are deleted first, and so are
    /// the proxies that no media of the project names (the history of a project is not kept
    /// from one engine to the next, so that nothing could name them again).
    pub fn start(&self, project: &Project, hooks: Hooks) {
        let Some(inner) = &self.inner else {
            return;
        };
        if let Ok(entries) = std::fs::read_dir(&inner.dir) {
            // The proxies that the media name, put together once for all the files of the
            // folder: a file is found among them at once.
            let named = named_proxies(project);
            for entry in entries.flatten() {
                let path = entry.path();
                let kept = path.file_name().is_some_and(|name| name == FAILED)
                    || !path.is_file()
                    || named.contains(path.as_path());
                if !kept && delete(&inner.dir, &path) {
                    log("proxy_deleted", &json!({ "path": path.to_string_lossy() }));
                }
            }
        }
        {
            let known = raw::known(project);
            let mut jobs = lock(&inner.jobs);
            for media in &project.media {
                // A proxy of camera raw is made again where the settings of its media changed.
                let made = usable(media).is_some_and(|proxy| {
                    Path::new(&proxy.path).is_file() && raw::fits(&known, &media.id, proxy)
                });
                if !made {
                    jobs.queue.extend(Job::of(media));
                }
            }
            drop(jobs);
            *lock(&inner.raws) = known;
        }
        let worker = Arc::clone(inner);
        let started = std::thread::Builder::new()
            .name("clavilux-proxy".into())
            .spawn(move || run(&worker, &hooks));
        let watcher = Arc::clone(inner);
        let watching = std::thread::Builder::new()
            .name("clavilux-proxy-permit".into())
            .spawn(move || watch_permit(&watcher));
        if let Err(error) = watching {
            log(
                "proxy_failed",
                &json!({ "message": format!("the watch of the permit cannot be started: {error}") }),
            );
        }
        match started {
            Ok(thread) => *lock(&inner.thread) = Some(thread),
            Err(error) => log(
                "proxy_failed",
                &json!({ "message": format!("the maker of proxies cannot be started: {error}") }),
            ),
        }
    }

    /// Make the proxy of media of `project` that was taken in, once it is found to need one.
    pub fn imported(&self, project: &Project, media: &[String]) {
        let Some(inner) = &self.inner else {
            return;
        };
        let known = raw::known(project);
        let needed: Vec<_> = project
            .media
            .iter()
            .filter(|item| media.contains(&item.id))
            .filter(|item| {
                !usable(item).is_some_and(|proxy| {
                    Path::new(&proxy.path).is_file() && raw::fits(&known, &item.id, proxy)
                })
            })
            .filter_map(|item| Job::of(item))
            .collect();
        *lock(&inner.raws) = known;
        lock(&inner.jobs).queue.extend(needed);
        inner.wake.notify_all();
    }

    /// Make the proxy of media again, as when its file could not be opened or
    /// decoded; unless it is being made, or waits to be.
    pub fn again(&self, media: &Media) {
        let Some(inner) = &self.inner else {
            return;
        };
        let mut jobs = lock(&inner.jobs);
        let waiting = jobs.queue.iter().any(|job| job.media == media.id)
            || jobs
                .running
                .as_ref()
                .is_some_and(|running| running.media == media.id);
        if !waiting {
            jobs.queue.extend(Job::of(media));
            inner.wake.notify_all();
        }
    }

    /// A timeline reader found a damaged proxy. Rebuild without deleting a path that other
    /// tracks may still read, and without reusing the same broken file through a twin.
    pub fn repair(&self, media: &Media) {
        let Some(inner) = &self.inner else {
            return;
        };
        let mut jobs = lock(&inner.jobs);
        if let Some(job) = jobs.queue.iter_mut().find(|job| job.media == media.id) {
            job.fresh = true;
            job.checked = true;
        } else if !jobs
            .running
            .as_ref()
            .is_some_and(|running| running.media == media.id && running.fresh)
        {
            if let Some(mut job) = Job::of(media) {
                job.fresh = true;
                job.checked = true;
                jobs.queue.push_back(job);
            }
        }
        inner.wake.notify_all();
    }

    /// Make the proxy of media again, at the asking of a client
    /// (`media.make_proxy`): what is remembered of a proxy of its file that could not be made is
    /// forgotten. Whatever the permit says, one that waits is made before those that no client
    /// asked for, one being made is made to its end, and one that was being stopped is made
    /// again next. Whether proxies are made at all.
    pub fn retry(&self, media: &Media) -> bool {
        let Some(inner) = &self.inner else {
            return false;
        };
        inner.set_failure(&media.identity.digest, None);
        let mut jobs = lock(&inner.jobs);
        if let Some(job) = jobs.queue.iter_mut().find(|job| job.media == media.id) {
            job.asked = true;
        } else if let Some(running) = jobs.running.as_mut().filter(|j| j.media == media.id) {
            running.asked = true;
        } else if let Some(mut job) = Job::of(media) {
            job.asked = true;
            jobs.queue.push_back(job);
        }
        inner.wake.notify_all();
        true
    }

    /// The project changed: the proxies of media that is no longer in it are not made, and the
    /// one being made is stopped. Gives what is to be told of those that waited; that of the one
    /// being made is told once it has stopped. This does not wait: it is called while the state
    /// of the engine is locked.
    pub fn project_changed(&self, project: &Project) -> Vec<Note> {
        let Some(inner) = &self.inner else {
            return Vec::new();
        };
        let mut jobs = lock(&inner.jobs);
        let there = has_media(project, jobs.queue.len());
        let mut notes = Vec::new();
        jobs.queue.retain(|job| {
            let keep = there(&job.media);
            if !keep && job.checked {
                notes.push(Note::failed(&job.media, 0.0, removed()));
            }
            keep
        });
        if let Some(running) = &jobs.running {
            if !there(&running.media) {
                cancel(running);
            }
        }
        raw_changed(inner, project, &mut jobs);
        notes
    }

    /// Stop the proxy being made, delete its `.part`, and make no more: the engine ends. This
    /// waits a few seconds at most.
    pub fn stop(&self) {
        let Some(inner) = &self.inner else {
            return;
        };
        {
            let mut jobs = lock(&inner.jobs);
            jobs.closing = true;
            jobs.queue.clear();
            if let Some(running) = &jobs.running {
                cancel(running);
            }
            inner.wake.notify_all();
        }
        let thread = lock(&inner.thread).take();
        if let Some(thread) = thread {
            let deadline = Instant::now() + STOPPING;
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

/// The project changed: what the proxies of camera raw are made with is taken anew, the proxy
/// of media whose settings in force changed since it was made is made again (fresh: not taken
/// from other media of its file), and one being made with settings no longer in force is made
/// again from its start (as one stopped for the permit is).
fn raw_changed(inner: &Inner, project: &Project, jobs: &mut Jobs) {
    let known = raw::known(project);
    if known.is_empty() && lock(&inner.raws).is_empty() {
        return;
    }
    for media in &project.media {
        let Some(proxy) = usable(media) else {
            continue;
        };
        let waits = jobs.queue.iter().any(|job| job.media == media.id)
            || jobs
                .running
                .as_ref()
                .is_some_and(|running| running.media == media.id);
        if !waits && known.contains_key(&media.id) && !raw::fits(&known, &media.id, proxy) {
            jobs.queue.extend(Job::of(media).map(|job| Job {
                checked: true,
                fresh: true,
                ..job
            }));
        }
    }
    if let (Some(running), Some((media, key))) = (&jobs.running, lock(&inner.encoding).as_ref()) {
        let stale = running.media == *media && known.get(media).is_some_and(|now| now.key != *key);
        if stale && !running.paused.load(Ordering::Acquire) {
            running.paused.store(true, Ordering::Release);
            cancel(running);
        }
    }
    *lock(&inner.raws) = known;
    inner.wake.notify_all();
}

/// The message of a proxy of media that was removed.
fn removed() -> String {
    "the media was removed from the project".into()
}

/// Stop a job: it is not set, and its `ffmpeg` is killed.
fn cancel(running: &Running) {
    running.cancelled.store(true, Ordering::Release);
    if let Some(child) = lock(&running.child).as_mut() {
        let _ = child.kill();
    }
}

/// The thread of the maker: check each job that is not checked, then make the proxies, one at a
/// time, until the engine ends.
fn run(inner: &Inner, hooks: &Hooks) {
    loop {
        let (job, cancelled, child, paused) = {
            let mut jobs = lock(&inner.jobs);
            loop {
                if jobs.closing {
                    return;
                }
                if let Some(at) = next_of(&jobs.queue, inner.may_start()) {
                    let job = jobs.queue.remove(at).expect("it is there");
                    let cancelled = Arc::new(AtomicBool::new(false));
                    let child = Arc::new(Mutex::new(None));
                    let paused = Arc::new(AtomicBool::new(false));
                    jobs.running = Some(Running {
                        media: job.media.clone(),
                        fresh: job.fresh,
                        checked: job.checked,
                        cancelled: Arc::clone(&cancelled),
                        child: Arc::clone(&child),
                        asked: job.asked,
                        paused: Arc::clone(&paused),
                    });
                    break (job, cancelled, child, paused);
                }
                jobs = if jobs.queue.is_empty() {
                    inner
                        .wake
                        .wait(jobs)
                        .unwrap_or_else(PoisonError::into_inner)
                } else {
                    // The proxies wait for the permit, which is looked at again in a moment.
                    inner
                        .wake
                        .wait_timeout(jobs, PERMIT_POLL)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                };
            }
        };
        if job.checked {
            let note = make(inner, hooks, &job, &cancelled, &child);
            let (closing, again) = {
                let mut jobs = lock(&inner.jobs);
                let asked = jobs.ended();
                // Stopped for the permit, and not made after all: made again from its start
                // once the permit allows it, or next where a client asked for it meanwhile.
                let again = paused.load(Ordering::Acquire) && note.state != "done" && !jobs.closing;
                if again {
                    jobs.queue.push_front(Job {
                        asked,
                        ..job.clone()
                    });
                }
                (jobs.closing, again)
            };
            if again {
                log("proxy_paused", &json!({ "media": job.media }));
                (hooks.notify)(&Note::new(&job.media, "queued", 0.0));
            } else if !closing {
                // As the engine ends, its state is no longer to be told.
                (hooks.notify)(&note);
            }
        } else {
            let needed = check(inner, &job);
            let mut jobs = lock(&inner.jobs);
            let asked = jobs.ended();
            if cancelled.load(Ordering::Acquire) || jobs.closing {
                continue;
            }
            if asked && !matches!(needed, Ok(true)) {
                drop(jobs);
                let note = match needed {
                    Err(why) => Note::failed(&job.media, 0.0, why),
                    Ok(_) => Note {
                        message: Some("this video already decodes efficiently".into()),
                        ..Note::new(&job.media, "not_needed", 1.0)
                    },
                };
                (hooks.notify)(&note);
                continue;
            }
            if matches!(needed, Ok(true)) {
                // Read in this hold of the lock: a client that asks forgets it first, and only
                // then looks for its media among the jobs.
                if let Some(why) = inner.failure(&job.digest) {
                    drop(jobs);
                    let message = format!(
                        "A previous proxy attempt failed. Select Make Again to retry. {why}"
                    );
                    log(
                        "proxy_skipped",
                        &json!({ "media": job.media, "message": message }),
                    );
                    (hooks.notify)(&Note::failed(&job.media, 0.0, message));
                    continue;
                }
                // Making it waits for the permit, unless a client asked for it, before the
                // check or during it. It is queued in this hold of the lock, so that a client
                // that asks from now on finds it.
                jobs.queue.push_back(Job {
                    checked: true,
                    asked,
                    ..job.clone()
                });
                drop(jobs);
                log("proxy_queued", &json!({ "media": job.media }));
                (hooks.notify)(&Note::new(&job.media, "queued", 0.0));
            }
        }
    }
}

/// Which job of `queue` is taken next: one to check first (that reads a few packets, and is no
/// work to speak of), then one that a client asked for, then the first, where work done unasked
/// may be started (`may_start`); none, to wait.
fn next_of(queue: &VecDeque<Job>, may_start: bool) -> Option<usize> {
    queue
        .iter()
        .position(|job| !job.checked)
        .or_else(|| queue.iter().position(|job| job.asked))
        .or_else(|| (may_start && !queue.is_empty()).then_some(0))
}

/// How often the permit is looked at again, while proxies wait for it and while one is made.
const PERMIT_POLL: Duration = Duration::from_millis(500);

/// The thread that stops the proxy being made, where no client asked for it, when the permit
/// no longer allows work done unasked; until the engine ends.
fn watch_permit(inner: &Inner) {
    let mut jobs = lock(&inner.jobs);
    loop {
        if jobs.closing {
            return;
        }
        stop_unasked(inner, &jobs);
        jobs = inner
            .wake
            .wait_timeout(jobs, PERMIT_POLL)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// Stop the proxy being made, where no client asked for it, if the permit no longer allows work
/// done unasked. Finding whether media needs one goes on.
fn stop_unasked(inner: &Inner, jobs: &Jobs) {
    if let Some(running) = &jobs.running {
        let unasked = running.checked && !running.asked;
        if unasked && !running.paused.load(Ordering::Acquire) && inner.must_stop() {
            running.paused.store(true, Ordering::Release);
            cancel(running);
        }
    }
}

/// Whether the media of a job needs a proxy, from the first packets of its picture. Camera raw
/// that a plugin reads always does (developing it is the slow part), where it was taken in
/// through that plugin; one whose plugin cannot be used does not, and libav never reads it.
fn check(inner: &Inner, job: &Job) -> Result<bool, String> {
    match raw::route(&job.source) {
        clavilux_media::raw::Route::Raw(_) => {
            return lock(&inner.raws)
                .contains_key(&job.media)
                .then_some(true)
                .ok_or_else(|| "raw settings unavailable".into())
        }
        clavilux_media::raw::Route::Needs(..) => {
            log(
                "proxy_skipped",
                &json!({ "media": job.media, "message": "its plugin of camera raw cannot be used" }),
            );
            return Err("its plugin of camera raw cannot be used".into());
        }
        clavilux_media::raw::Route::Libav => {}
    }
    match clavilux_media::gop(&job.source, GOP_PACKETS) {
        Ok(gop) => Ok(needs_proxy(&job.video, &gop)),
        Err(error) => {
            log(
                "proxy_skipped",
                &json!({ "media": job.media, "message": error.to_string() }),
            );
            Err(error.to_string())
        }
    }
}

/// How a proxy is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Recipe {
    /// Decoded and scaled on the card with CUDA, encoded by NVENC.
    Cuda,
    /// Decoded and scaled on the processor, encoded by NVENC.
    Nvenc,
    /// Decoded by VideoToolbox on the graphics of a Mac (on the processor where it does not
    /// decode the picture), scaled on the processor, encoded by VideoToolbox.
    VideoToolbox,
    /// Decoded and scaled on the processor, encoded in `ProRes` 422 Proxy.
    Prores,
}

impl Recipe {
    fn name(self) -> &'static str {
        match self {
            Recipe::Cuda => "hevc_nvenc (cuda)",
            Recipe::Nvenc => "hevc_nvenc",
            Recipe::VideoToolbox => "hevc_videotoolbox",
            Recipe::Prores => "prores_ks",
        }
    }
}

/// The arguments of `ffmpeg` that make the proxy of a job by a recipe, from `source` (the stream
/// `stream` of it) into `part`; the media read at most `readrate` times as fast as it plays, and,
/// where the frames are made on the processor, written so too.
fn arguments(
    recipe: Recipe,
    job: &Job,
    stream: usize,
    part: &Path,
    readrate: Option<&str>,
) -> Vec<String> {
    let (width, height) = proxy_size(job.video.width, job.video.height);
    let ten = job.video.bits > 8;
    let mut args: Vec<String> = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-nostats",
        "-progress",
        "pipe:1",
        "-y",
        // The input: a file, and nothing that a file names (a playlist), of the demuxers that
        // the engine reads media with, as it is stored.
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        &clavilux_media::DEMUXERS.join(","),
        "-noautorotate",
    ]
    .iter()
    .map(|&arg| arg.to_owned())
    .collect();
    if let Some(rate) = readrate {
        args.extend(["-readrate".into(), rate.to_owned()]);
    }
    if recipe == Recipe::Cuda {
        args.extend(
            ["-hwaccel", "cuda", "-hwaccel_output_format", "cuda"]
                .iter()
                .map(|&arg| arg.to_owned()),
        );
    }
    // The frames of VideoToolbox come back to the processor, where they are scaled: a picture
    // that it does not decode (MPEG-2, HEVC of 4:4:4) is decoded there by ffmpeg itself.
    if recipe == Recipe::VideoToolbox {
        args.extend(["-hwaccel".to_owned(), "videotoolbox".to_owned()]);
    }
    args.push("-i".into());
    args.push(format!("file:{}", job.source.to_string_lossy()));
    // The picture alone, each frame of it with its timestamp, in its time base.
    args.extend([
        "-map".to_owned(),
        format!("0:{stream}"),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-map_metadata".into(),
        "-1".into(),
        "-map_chapters".into(),
        "-1".into(),
        "-fps_mode".into(),
        "passthrough".into(),
        "-enc_time_base:v".into(),
        "demux".into(),
    ]);
    let same = (width, height) == (job.video.width, job.video.height);
    let hevc_format = if ten { "p010le" } else { "nv12" };
    match recipe {
        Recipe::Cuda => {
            args.push("-vf".into());
            args.push(format!("scale_cuda={width}:{height}:format={hevc_format}"));
        }
        Recipe::Nvenc | Recipe::VideoToolbox | Recipe::Prores => {
            let mut filters = Vec::new();
            if !same {
                filters.push(format!("scale={width}:{height}:flags=bicubic"));
            }
            if let Some(rate) = readrate {
                // Frames as slow as the media is read, for the tests: `-readrate` alone lets
                // frames through at some rate however slow it is asked to be.
                filters.push(format!("realtime=speed={rate}:limit=3600"));
            }
            if !filters.is_empty() {
                args.push("-vf".into());
                args.push(filters.join(","));
            }
            args.push("-pix_fmt".into());
            args.push(
                if recipe == Recipe::Prores {
                    "yuv422p10le"
                } else {
                    hevc_format
                }
                .into(),
            );
        }
    }
    args.extend(codec(recipe, ten).iter().map(|&arg| arg.to_owned()));
    args.extend(
        ["-protocol_whitelist", "file", "-f", "mov"]
            .iter()
            .map(|&arg| arg.to_owned()),
    );
    args.push(format!("file:{}", part.to_string_lossy()));
    args
}

/// The arguments of `ffmpeg` that choose the encoder of a recipe, for a picture of more than 8
/// bits (`ten`) or not.
fn codec(recipe: Recipe, ten: bool) -> &'static [&'static str] {
    match recipe {
        // `-g 0` is intra frames only (NVENC refuses `-g 1`).
        Recipe::Cuda | Recipe::Nvenc if ten => &[
            "-c:v",
            "hevc_nvenc",
            "-profile:v",
            "main10",
            "-g",
            "0",
            "-bf",
            "0",
            "-rc",
            "vbr",
            "-cq",
            "22",
        ],
        Recipe::Cuda | Recipe::Nvenc => &[
            "-c:v",
            "hevc_nvenc",
            "-profile:v",
            "main",
            "-g",
            "0",
            "-bf",
            "0",
            "-rc",
            "vbr",
            "-cq",
            "22",
        ],
        // `-g 1` is intra frames only; a constant quality of 0 to 100 (`-q:v`).
        Recipe::VideoToolbox if ten => &[
            "-c:v",
            "hevc_videotoolbox",
            "-profile:v",
            "main10",
            "-g",
            "1",
            "-bf",
            "0",
            "-q:v",
            "65",
        ],
        Recipe::VideoToolbox => &[
            "-c:v",
            "hevc_videotoolbox",
            "-profile:v",
            "main",
            "-g",
            "1",
            "-bf",
            "0",
            "-q:v",
            "65",
        ],
        Recipe::Prores => &["-c:v", "prores_ks", "-profile:v", "0"],
    }
}

/// The recipes to try, in order, with what `ffmpeg -encoders` says, but NVENC where it failed
/// itself before (`nvenc_failed`) and VideoToolbox where its encoder could make no session
/// before (`videotoolbox_failed`); only those of `only`, where it is given. A card of NVIDIA
/// first, else VideoToolbox (the `ffmpeg` of macOS has it, and no other has), then `ProRes` on
/// the processor.
fn recipes(
    encoders: &str,
    nvenc_failed: bool,
    videotoolbox_failed: bool,
    only: Option<Encoder>,
) -> Vec<Recipe> {
    let mut recipes = Vec::new();
    let nvenc = only.is_none_or(|only| only == Encoder::Nvenc);
    let videotoolbox = only.is_none_or(|only| only == Encoder::VideoToolbox);
    let prores = only.is_none_or(|only| only == Encoder::Prores);
    if nvenc && encoders.contains(" hevc_nvenc ") && !nvenc_failed {
        if cfg!(any(windows, target_os = "linux")) {
            recipes.push(Recipe::Cuda);
        }
        recipes.push(Recipe::Nvenc);
    }
    if videotoolbox && encoders.contains(" hevc_videotoolbox ") && !videotoolbox_failed {
        recipes.push(Recipe::VideoToolbox);
    }
    if prores && encoders.contains(" prores_ks ") {
        recipes.push(Recipe::Prores);
    }
    recipes
}

/// A command of `ffmpeg` that shows no window, at a low priority of the system.
fn command(ffmpeg: &Path) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut, reason = "set only on Windows"))]
    let mut command = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW`.
        const NO_WINDOW: u32 = 0x0800_0000;
        /// `BELOW_NORMAL_PRIORITY_CLASS`.
        const BELOW_NORMAL: u32 = 0x0000_4000;
        command.creation_flags(NO_WINDOW | BELOW_NORMAL);
    }
    command
}

/// A command of `ffmpeg` as [`command`] makes it, for a process that is to end with the engine
/// ([`contain`]): prepared for that before it is started ([`prepare_to_end_with_engine`]).
fn contained_command(ffmpeg: &Path) -> Command {
    let mut command = command(ffmpeg);
    prepare_to_end_with_engine(&mut command);
    command
}

/// What `ffmpeg -encoders` says, asked once.
fn encoders(inner: &Inner, ffmpeg: &Path) -> String {
    let mut known = lock(&inner.encoders);
    if let Some(encoders) = known.as_ref() {
        return encoders.clone();
    }
    let said = command(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    *known = Some(said.clone());
    said
}

/// Make the proxy of a job that is known to need one (or set the proxy of other media of the
/// same file on it), set it on its media, and give what is to be told of it.
fn make(
    inner: &Inner,
    hooks: &Hooks,
    job: &Job,
    cancelled: &AtomicBool,
    child: &Arc<Mutex<Option<Child>>>,
) -> Note {
    let twin = if job.fresh {
        None
    } else {
        // Of camera raw, only a proxy developed with the settings of this media.
        (hooks.twin)(&job.media).filter(|proxy| raw::fits(&lock(&inner.raws), &job.media, proxy))
    };
    if let Some(proxy) = &twin {
        return match (hooks.made)(&job.media, proxy) {
            Made::Set => {
                log(
                    "proxy_made",
                    &json!({ "media": job.media, "path": proxy.path, "encoder": null }),
                );
                Note::new(&job.media, "done", 1.0)
            }
            Made::Gone => failed(job, 0.0, removed()),
        };
    }
    let started = Instant::now();
    log(
        "proxy_started",
        &json!({ "media": job.media, "source": job.source.to_string_lossy() }),
    );
    (hooks.notify)(&Note::new(&job.media, "running", 0.0));
    match encode(inner, hooks, job, cancelled, child) {
        Ok((proxy, recipe, frames, counted)) => match (hooks.made)(&job.media, &proxy) {
            Made::Set => {
                log(
                    "proxy_made",
                    &json!({
                        "media": job.media,
                        "path": proxy.path,
                        "encoder": recipe.name(),
                        "width": proxy.width,
                        "height": proxy.height,
                        "frames": frames,
                        "frames_of_media": counted,
                        "numbers_of_media": job.frames(),
                        "seconds": started.elapsed().as_secs_f64(),
                    }),
                );
                Note::new(&job.media, "done", 1.0)
            }
            Made::Gone => failed(job, 1.0, removed()),
        },
        Err(failure) => {
            if failure.remember {
                inner.set_failure(&job.digest, Some(&failure.message));
            }
            failed(job, failure.progress, failure.message)
        }
    }
}

/// Whether a failure of `ffmpeg` is of the computer rather than of the file, and may pass: a
/// disk that is full, or a directory that may not be written. Such a failure is not remembered
/// in `failed.json`.
fn transient(message: &str) -> bool {
    let message = message.to_lowercase();
    [
        "no space left",
        "not enough space",
        "disk full",
        "disk quota",
        "permission denied",
        "access is denied",
        "read-only file system",
        "error opening output",
        "could not open file",
    ]
    .iter()
    .any(|said| message.contains(said))
}

/// What is told of a job that failed, once it is logged.
fn failed(job: &Job, progress: f64, message: String) -> Note {
    log(
        "proxy_failed",
        &json!({ "media": job.media, "message": message }),
    );
    Note::failed(&job.media, progress, message)
}

/// Why a proxy was not made.
struct Failure {
    /// How far it came.
    progress: f64,
    message: String,
    /// Whether the file itself is why: every encoder failed, or made a proxy that is not
    /// right. It is not tried again until a client asks for it.
    remember: bool,
}

impl Failure {
    /// The failure of a job that was stopped: its media was removed, or the engine ends.
    fn stopped(inner: &Inner, progress: f64) -> Failure {
        let message = if lock(&inner.jobs).closing {
            "the engine ended".into()
        } else {
            removed()
        };
        Failure {
            progress,
            message,
            remember: false,
        }
    }

    fn now(message: impl Into<String>) -> Failure {
        Failure {
            progress: 0.0,
            message: message.into(),
            remember: false,
        }
    }
}

/// The index of the stream of the picture of the media of a job, once its file is found to be
/// the one that was taken in.
fn picture_of(job: &Job) -> Result<usize, String> {
    let identity = clavilux_media::identity(&job.source)
        .map_err(|error| format!("the file of the media cannot be read: {error}"))?;
    if identity.digest != job.digest {
        return Err("the file of the media is not the one that was taken in".into());
    }
    let gop = clavilux_media::gop(&job.source, 1)
        .map_err(|error| format!("the media cannot be read: {error}"))?;
    Ok(gop.stream)
}

/// What came of one run of `ffmpeg`.
enum Ran {
    /// It ended well, having written this many frames.
    Wrote(i64),
    /// It failed, saying this.
    Failed(String),
    /// It wrote no frame for the time of the watchdog, and was killed.
    Stuck,
}

/// Where the proxy of a job is to be, as a path and as text, and its `.part`; the directory is
/// made.
fn destination(inner: &Inner, job: &Job) -> Result<(PathBuf, String, PathBuf), String> {
    std::fs::create_dir_all(&inner.dir)
        .map_err(|error| format!("{} cannot be made: {error}", inner.dir.display()))?;
    let path = inner.dir.join(file_name(&job.media, &job.digest));
    let text = path
        .to_str()
        .map(str::to_owned)
        .ok_or("the directory of the project is not UTF-8")?;
    let part = PathBuf::from(format!("{text}.part"));
    Ok((path, text, part))
}

/// Encode the proxy of a job by the first recipe that makes it, check it, and give it where it
/// is to be; or why it failed. A proxy that is cancelled is deleted.
fn encode(
    inner: &Inner,
    hooks: &Hooks,
    job: &Job,
    cancelled: &AtomicBool,
    child: &Arc<Mutex<Option<Child>>>,
) -> Result<(Proxy, Recipe, i64, Option<u64>), Failure> {
    if let clavilux_media::raw::Route::Raw(source) = raw::route(&job.source) {
        return raw::encode(inner, hooks, job, cancelled, child, &source);
    }
    let Some(ffmpeg) = &inner.ffmpeg else {
        return Err(Failure::now(
            "there is no ffmpeg to make proxies with: none beside the engine, and \
             CLAVILUX_PROXY_FFMPEG names none",
        ));
    };
    let stream = picture_of(job).map_err(Failure::now)?;
    let (path, text, part) = destination(inner, job).map_err(Failure::now)?;
    let encoders = encoders(inner, ffmpeg);
    let recipes = recipes(
        &encoders,
        inner.nvenc_failed.load(Ordering::Acquire),
        inner.videotoolbox_failed.load(Ordering::Acquire),
        inner.setup.encoder,
    );
    if recipes.is_empty() {
        return Err(Failure::now(format!(
            "{} has none of hevc_nvenc, hevc_videotoolbox and prores_ks to make proxies with",
            ffmpeg.display()
        )));
    }
    let mut stalled = false;
    let mut why = Vec::new();
    let mut progress = 0.0;
    for recipe in recipes {
        let _ = delete(&inner.dir, &part);
        let args = arguments(recipe, job, stream, &part, inner.setup.readrate.as_deref());
        let ran = run_ffmpeg(
            inner,
            ffmpeg,
            &args,
            recipe,
            job,
            hooks,
            cancelled,
            child,
            &mut progress,
        );
        if cancelled.load(Ordering::Acquire) {
            let _ = delete(&inner.dir, &part);
            return Err(Failure::stopped(inner, progress));
        }
        let message = match ran {
            Ran::Wrote(frames) => match checked_proxy(&part, job) {
                Ok((width, height, codec, counted)) => {
                    std::fs::rename(&part, &path).map_err(|error| {
                        let _ = delete(&inner.dir, &part);
                        Failure {
                            progress,
                            message: format!("the proxy cannot be put in place: {error}"),
                            remember: false,
                        }
                    })?;
                    let proxy = Proxy {
                        path: text,
                        width,
                        height,
                        codec,
                        digest_of_source: job.digest.clone(),
                    };
                    return Ok((proxy, recipe, frames, counted));
                }
                Err(message) => message,
            },
            Ran::Failed(message) => {
                remember(inner, recipe, &message);
                message
            }
            Ran::Stuck => {
                stalled = true;
                format!(
                    "ffmpeg wrote no frame for {} s, and was stopped",
                    inner.setup.watchdog.as_secs()
                )
            }
        };
        log(
            "proxy_recipe_failed",
            &json!({ "media": job.media, "encoder": recipe.name(), "message": message }),
        );
        why.push(format!("{}: {message}", recipe.name()));
        let _ = delete(&inner.dir, &part);
    }
    Err(Failure {
        progress,
        remember: !stalled && !why.iter().any(|why| transient(why)) && picture_of(job).is_ok(),
        message: format!("the proxy cannot be made: {}", why.join("; ")),
    })
}

/// Remember what a run of `ffmpeg` by `recipe` that failed, saying `message`, tells of the encoder
/// of the recipe itself, so that it is not tried again: NVENC where it failed itself (no card, no
/// session), which its message names, and the encoder of VideoToolbox where it could make no
/// session (no encoder of HEVC on the graphics, [`videotoolbox_itself_failed`]). A proxy that is
/// not right, or a failure of decoding, is the file's, and nothing is remembered of it.
fn remember(inner: &Inner, recipe: Recipe, message: &str) {
    let lower = message.to_ascii_lowercase();
    if matches!(recipe, Recipe::Nvenc | Recipe::Cuda)
        && [
            "cuda_error_no_device",
            "no nvenc capable devices",
            "driver does not support the required nvenc api",
            "minimum required nvidia driver",
        ]
        .iter()
        .any(|why| lower.contains(*why))
    {
        inner.nvenc_failed.store(true, Ordering::Release);
    }
    if recipe == Recipe::VideoToolbox && videotoolbox_itself_failed(message) {
        inner.videotoolbox_failed.store(true, Ordering::Release);
    }
}

/// Read what a child says on stderr on a thread of its own, so that it never waits to write it,
/// keeping the last of it, to say why it failed.
fn drain(stderr: Option<std::process::ChildStderr>) -> Option<JoinHandle<String>> {
    std::thread::Builder::new()
        .name("clavilux-proxy-stderr".into())
        .spawn(move || {
            let mut said = String::new();
            if let Some(mut stderr) = stderr {
                let mut buffer = [0_u8; 4096];
                while let Ok(read @ 1..) = stderr.read(&mut buffer) {
                    said.push_str(&String::from_utf8_lossy(&buffer[..read]));
                    if said.len() > 8192 {
                        let cut = said.len() - 4096;
                        let cut = (cut..said.len())
                            .find(|&at| said.is_char_boundary(at))
                            .unwrap_or(0);
                        said.drain(..cut);
                    }
                }
            }
            said
        })
        .ok()
}

/// What kills an `ffmpeg` that wrote no frame for its time.
struct Watchdog {
    moved: Arc<Mutex<Instant>>,
    done: Arc<AtomicBool>,
    stuck: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    /// Watch the `ffmpeg` in `slot`, which may write no frame for `most`.
    fn start(slot: &Arc<Mutex<Option<Child>>>, most: Duration) -> Watchdog {
        let moved = Arc::new(Mutex::new(Instant::now()));
        let done = Arc::new(AtomicBool::new(false));
        let stuck = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("clavilux-proxy-watchdog".into())
            .spawn({
                let (moved, done, stuck) =
                    (Arc::clone(&moved), Arc::clone(&done), Arc::clone(&stuck));
                let slot = Arc::clone(slot);
                move || {
                    let mut last = Instant::now();
                    let mut idle = Duration::ZERO;
                    while !done.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(100));
                        let now = Instant::now();
                        let frame = *lock(&moved);
                        idle = if frame >= last {
                            Duration::ZERO
                        } else {
                            idle.saturating_add(
                                now.duration_since(last).min(Duration::from_secs(1)),
                            )
                        };
                        last = now;
                        if idle > most {
                            stuck.store(true, Ordering::Release);
                            if let Some(child) = lock(&slot).as_mut() {
                                let _ = child.kill();
                            }
                            return;
                        }
                    }
                }
            })
            .ok();
        Watchdog {
            moved,
            done,
            stuck,
            thread,
        }
    }

    /// A frame was written.
    fn moved(&self) {
        *lock(&self.moved) = Instant::now();
    }

    /// Stop watching; whether it killed the `ffmpeg`.
    fn stop(self) -> bool {
        self.done.store(true, Ordering::Release);
        if let Some(thread) = self.thread {
            let _ = thread.join();
        }
        self.stuck.load(Ordering::Acquire)
    }
}

/// Run `ffmpeg`, telling how far it is at most once a [`TOLD_EVERY`], until it ends, is killed,
/// or writes no frame for the time of the watchdog (then it is killed).
#[allow(
    clippy::too_many_arguments,
    reason = "one run, and all it needs to tell of it"
)]
fn run_ffmpeg(
    inner: &Inner,
    ffmpeg: &Path,
    args: &[String],
    recipe: Recipe,
    job: &Job,
    hooks: &Hooks,
    cancelled: &AtomicBool,
    slot: &Arc<Mutex<Option<Child>>>,
    progress: &mut f64,
) -> Ran {
    let spawned = contained_command(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut spawned = match spawned {
        Ok(spawned) => spawned,
        Err(error) => {
            return Ran::Failed(format!("{} cannot be started: {error}", ffmpeg.display()))
        }
    };
    contain(&spawned);
    log(
        "proxy_encoding",
        &json!({ "media": job.media, "encoder": recipe.name(), "pid": spawned.id() }),
    );
    let stdout = spawned.stdout.take();
    let stderr = spawned.stderr.take();
    {
        let mut slot = lock(slot);
        if cancelled.load(Ordering::Acquire) {
            let _ = spawned.kill();
        }
        *slot = Some(spawned);
    }
    let errors = drain(stderr);
    let watchdog = Watchdog::start(slot, inner.setup.watchdog);
    let total = job.frames().max(1);
    let mut frames = 0_i64;
    let mut told = Instant::now();
    if let Some(stdout) = stdout {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else {
                break;
            };
            if let Some(count) = line.strip_prefix("frame=") {
                let count = count.trim().parse().unwrap_or(frames);
                if count != frames {
                    watchdog.moved();
                }
                frames = count;
                #[allow(clippy::cast_precision_loss, reason = "a fraction, for the clients")]
                let fraction = (frames as f64 / total as f64).clamp(0.0, 1.0);
                *progress = fraction;
            }
            if line.starts_with("progress=") && told.elapsed() >= TOLD_EVERY {
                told = Instant::now();
                (hooks.notify)(&Note::new(&job.media, "running", *progress));
            }
        }
    }
    let status = lock(slot).take().map(|mut child| child.wait());
    let stuck = watchdog.stop();
    let said = errors
        .and_then(|thread| thread.join().ok())
        .unwrap_or_default();
    if stuck {
        return Ran::Stuck;
    }
    match status {
        Some(Ok(status)) if status.success() => Ran::Wrote(frames),
        Some(Ok(status)) => Ran::Failed(format!("ffmpeg ended with {status}: {}", cause(&said))),
        Some(Err(error)) => Ran::Failed(format!("ffmpeg cannot be waited for: {error}")),
        None => Ran::Failed("ffmpeg was lost".into()),
    }
}

/// The line of what `ffmpeg` said on stderr that says why it failed: the last, unless the
/// encoder itself said why, and the last line then says only that nothing was written. NVENC
/// says so where there is no card or no driver of NVIDIA (its lines begin `[hevc_nvenc @`), and
/// that line names NVENC, so that it is not tried again; the encoder of VideoToolbox says so
/// where it could make no compression session ([`no_session`]).
fn cause(said: &str) -> &str {
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    lines
        .clone()
        .find(|line| line.starts_with("[hevc_nvenc @") || no_session(line).is_some())
        .or_else(|| lines.next_back())
        .unwrap_or("it said nothing")
}

/// What the encoder of VideoToolbox says, in a line of its own (`[hevc_videotoolbox @`), where it
/// could make no compression session, whatever kept it from one: a Mac whose graphics have no
/// encoder of HEVC (a virtual machine), or a service of the system that cannot be reached. FFmpeg
/// says it nowhere else, and never of a picture that cannot be decoded.
const NO_SESSION: &str = "cannot create compression session";

/// The status that VideoToolbox gives where its encoder is busy for now
/// (`kVTVideoEncoderNotAvailableNowErr`): a Mac whose encoder says so has one.
const VIDEOTOOLBOX_BUSY: &str = "-12915";

/// The status that the encoder of VideoToolbox could make no compression session with, as
/// `-12908`, where `line` is the line of what `ffmpeg` said in which it says so ([`NO_SESSION`]);
/// None for any other line. The status is empty where the line gives none.
fn no_session(line: &str) -> Option<String> {
    if !line.starts_with("[hevc_videotoolbox @") {
        return None;
    }
    let line = line.to_lowercase();
    let (_, status) = line.split_once(NO_SESSION)?;
    Some(
        status
            .trim_start_matches([':', ' '])
            .chars()
            .take_while(|c| *c == '-' || c.is_ascii_digit())
            .collect(),
    )
}

/// Whether the encoder of VideoToolbox itself failed, in a run that failed with `message` (which
/// holds the line of [`cause`]): it could make no compression session, as on a Mac whose
/// graphics have no encoder of HEVC, and it did not say that it was busy for now
/// ([`VIDEOTOOLBOX_BUSY`]). A picture that cannot be decoded, on the graphics or by the
/// processor, is said by the decoder in other lines, and is never taken for it.
fn videotoolbox_itself_failed(message: &str) -> bool {
    message
        .find("[hevc_videotoolbox @")
        .and_then(|at| no_session(&message[at..]))
        .is_some_and(|status| status != VIDEOTOOLBOX_BUSY)
}

/// Check a proxy that was made: its first and last frames are numbered as those of the media,
/// at the rate of the media, it has as many frames as the media where the index of the media
/// says how many that is, and every frame of its start is a key frame. Gives its width, height
/// and codec, and how many frames the media has, where that is known.
fn checked_proxy(part: &Path, job: &Job) -> Result<(u32, u32, String, Option<u64>), String> {
    let facts = clavilux_media::probe(part)
        .map_err(|error| format!("the proxy cannot be read: {error}"))?;
    let video = facts.video.ok_or("the proxy has no picture")?;
    let rate = job.video.rate;
    let media = clavilux_media::frame_numbers(&job.source, rate, CHECKED_FRAMES)
        .map_err(|error| format!("the media cannot be read: {error}"))?;
    let proxy = clavilux_media::frame_numbers(part, rate, CHECKED_FRAMES)
        .map_err(|error| format!("the proxy cannot be read: {error}"))?;
    if media != proxy {
        return Err(format!(
            "the frames of the proxy are not numbered as those of the media: the first are \
             {:?} and {:?}, the last {:?} and {:?}",
            proxy.0, media.0, proxy.1, media.1
        ));
    }
    let counted = clavilux_media::frame_count(&job.source)
        .map_err(|error| format!("the media cannot be read: {error}"))?;
    if let Some(counted) = counted {
        let made = clavilux_media::frame_count(part)
            .map_err(|error| format!("the proxy cannot be read: {error}"))?;
        if made != Some(counted) {
            return Err(format!(
                "the proxy has {} frames, and the media {counted}",
                made.map_or_else(
                    || "an unknown number of".to_owned(),
                    |made| made.to_string()
                )
            ));
        }
    }
    let gop = clavilux_media::gop(part, GOP_PACKETS)
        .map_err(|error| format!("the proxy cannot be read: {error}"))?;
    if !gop.all_intra() {
        return Err("the frames of the proxy are not all key frames".into());
    }
    Ok((video.width, video.height, video.codec, counted))
}

/// Have `ffmpeg` end with the engine, so that it does not go on if the engine is killed
/// ([`end_with_engine`]), and run it at a low priority on Unix. Where nothing ends it with the
/// engine, it ends when it is done, and the next engine deletes what it left.
fn contain(child: &Child) {
    end_with_engine(child);
    #[cfg(unix)]
    {
        // A low priority (nice 10).
        let pid = rustix::process::Pid::from_child(child);
        let _ = rustix::process::setpriority_process(Some(pid), 10);
    }
}

/// Prepare the command of a process that is to end with the engine ([`end_with_engine`]) before
/// it is started: on macOS, where the reaper of the engine runs (`crate::reaper::ready`), it is
/// made the first of a process group of its own, which the reaper kills whole, so that what the
/// process starts in turn ends with it. Where the reaper does not run, the process is left in
/// the process group of the engine, so that what ends that group, as Ctrl+C in a terminal, ends
/// it too. Elsewhere nothing is done: on Windows the job of [`end_with_engine`] holds what the
/// process starts as well.
pub fn prepare_to_end_with_engine(command: &mut Command) {
    #[cfg(target_os = "macos")]
    if crate::reaper::ready() {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = command;
}

/// Have a process that the engine started end with the engine, however the engine ends: the
/// `ffmpeg` of a proxy, and the processes of plugins (`crate::plugins`). On Windows it is put in
/// a job of the system that ends with the engine; on macOS the reaper of the engine watches it,
/// and kills it with the process group that it was started as the first of where the reaper ran
/// as it was started ([`prepare_to_end_with_engine`], `crate::reaper`). Elsewhere nothing is
/// done.
pub fn end_with_engine(child: &Child) {
    #[cfg(target_os = "macos")]
    crate::reaper::watch(child);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = child;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use std::sync::OnceLock;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        /// The job, as the number of its handle: it is never closed, and is closed by the
        /// system as the engine ends, which kills what is in it.
        static JOB: OnceLock<Option<usize>> = OnceLock::new();
        let job = JOB.get_or_init(|| {
            // SAFETY: a job with no name and the default security; the limit is written from a
            // structure of its own size.
            #[allow(unsafe_code)]
            unsafe {
                let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    u32::try_from(std::mem::size_of_val(&limits)).ok()?,
                )
                .ok()?;
                Some(job.0 as usize)
            }
        });
        if let Some(job) = *job {
            // SAFETY: the job's handle is open for as long as the engine runs, and the child's
            // for as long as it is held.
            #[allow(unsafe_code)]
            let assigned = unsafe {
                AssignProcessToJobObject(
                    HANDLE(job as *mut std::ffi::c_void),
                    HANDLE(child.as_raw_handle()),
                )
            };
            if let Err(error) = assigned {
                log("proxy_job_object", &json!({ "message": error.to_string() }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clavilux_media::Rate;

    fn video(width: u32, height: u32, bits: u8, codec: &str) -> VideoFacts {
        VideoFacts {
            still: false,
            width,
            height,
            rate: Rate { num: 25, den: 1 },
            codec: codec.into(),
            bits,
            rotation: 0,
            mirror: false,
            color: None,
        }
    }

    /// Where the reaper of the engine does not run, an `ffmpeg` that is to end with the engine is
    /// left in the process group of the engine, so that what ends that group, as Ctrl+C in a
    /// terminal, ends it too: it is the first of a group of its own only where the reaper runs
    /// to kill that group. A test of the engine is no reaper, so none runs here.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_ffmpeg_is_left_in_the_group_of_the_engine_where_no_reaper_runs() {
        use rustix::process::{getpgid, Pid};

        assert!(!crate::reaper::ready(), "a test of the engine is no reaper");
        let mut child = contained_command(Path::new("/bin/sleep"))
            .arg("30")
            .spawn()
            .unwrap();
        let group = getpgid(Some(Pid::from_child(&child)));
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(group.unwrap(), getpgid(None).unwrap());
    }

    #[test]
    fn no_proxy_of_prores_raw_is_made_whatever_its_picture() {
        let project = Project::sample();
        let mut media = (*project.media[0]).clone();
        assert!(Job::of(&media).is_some(), "the sample has a picture");
        media.facts.video = Some(video(8192, 4320, 16, "prores_raw"));
        assert!(Job::of(&media).is_none());
        media.facts.video = Some(video(8192, 4320, 12, "prores"));
        assert!(Job::of(&media).is_some());
    }

    fn gop(intra: bool, b_frames: bool) -> Gop {
        Gop {
            stream: 0,
            packets: 64,
            keys: if intra { 64 } else { 2 },
            b_frames,
        }
    }

    #[test]
    fn media_that_is_slow_to_seek_needs_a_proxy() {
        // (width, height, bits, codec, every frame a key frame, B-frames, needs one)
        let table = [
            // 4K HEVC Main 10 of a camera: long groups, B-frames.
            (3840, 2160, 10, "hevc", false, true, true),
            // Each of the four alone, with long groups.
            (3840, 2160, 8, "h264", false, false, true),
            (1920, 1080, 10, "h264", false, false, true),
            (1280, 720, 8, "hevc", false, false, true),
            (1920, 1080, 8, "av1", false, false, true),
            (1920, 1080, 8, "h264", false, true, true),
            (1920, 1080, 8, "mpeg2video", false, true, true),
            // 1080p H.264 of 8 bits without B-frames: quick enough.
            (1920, 1080, 8, "h264", false, false, false),
            (1280, 720, 8, "h264", false, false, false),
            (1920, 1080, 8, "vp9", false, false, false),
            // Every frame a key frame: never.
            (1920, 1080, 10, "prores", true, false, false),
            (3840, 2160, 10, "prores", true, false, false),
            (3840, 2160, 10, "dnxhd", true, false, false),
            (1920, 1080, 8, "mjpeg", true, false, false),
            (1920, 1080, 8, "h264", true, false, false),
            (3840, 2160, 10, "hevc", true, false, false),
        ];
        for (width, height, bits, codec, intra, b_frames, wanted) in table {
            assert_eq!(
                needs_proxy(&video(width, height, bits, codec), &gop(intra, b_frames)),
                wanted,
                "{width}×{height} {bits} bits {codec}, intra {intra}, B-frames {b_frames}"
            );
        }
        // No packet read is no key frame.
        let none = Gop {
            stream: 0,
            packets: 0,
            keys: 0,
            b_frames: false,
        };
        assert!(needs_proxy(&video(3840, 2160, 10, "hevc"), &none));
    }

    #[test]
    fn a_proxy_is_at_most_1920_on_its_long_edge_in_even_pixels() {
        assert_eq!(proxy_size(3840, 2160), (1920, 1080));
        assert_eq!(proxy_size(7680, 4320), (1920, 1080));
        assert_eq!(proxy_size(4096, 2160), (1920, 1012));
        assert_eq!(proxy_size(2160, 3840), (1080, 1920));
        assert_eq!(proxy_size(1920, 1080), (1920, 1080));
        assert_eq!(proxy_size(640, 360), (640, 360));
        assert_eq!(proxy_size(641, 361), (640, 360));
        assert_eq!(proxy_size(5760, 3240), (1920, 1080));
        assert_eq!(proxy_size(1, 1), (2, 2));
    }

    #[test]
    fn a_proxy_is_named_by_its_media_and_its_digest() {
        let digest = "0123456789abcdef".repeat(4);
        assert_eq!(file_name("m12", &digest), "m12-0123456789ab.mov");
        assert_eq!(file_name("a/b:c", &digest), "a_b_c-0123456789ab.mov");
    }

    #[test]
    fn the_recipes_are_nvenc_or_videotoolbox_then_prores() {
        let both = " V....D hevc_nvenc  NVIDIA\n VFS... prores_ks  Apple\n";
        let cuda: &[Recipe] = if cfg!(any(windows, target_os = "linux")) {
            &[Recipe::Cuda, Recipe::Nvenc, Recipe::Prores]
        } else {
            &[Recipe::Nvenc, Recipe::Prores]
        };
        assert_eq!(recipes(both, false, false, None), cuda);
        assert_eq!(recipes(both, true, false, None), [Recipe::Prores]);
        assert_eq!(
            recipes(both, false, false, Some(Encoder::Prores)),
            [Recipe::Prores]
        );
        assert_eq!(
            recipes(both, false, false, Some(Encoder::Nvenc)),
            cuda[..cuda.len() - 1]
        );
        assert_eq!(
            recipes(" VFS... prores_ks  Apple\n", false, false, None),
            [Recipe::Prores]
        );
        assert_eq!(recipes("", false, false, None), []);
        // The ffmpeg of macOS has VideoToolbox, which comes before ProRes there; that NVENC
        // failed is nothing to it.
        let mac = " V....D hevc_videotoolbox  VideoToolbox\n VFS... prores_ks  Apple\n";
        for nvenc_failed in [false, true] {
            assert_eq!(
                recipes(mac, nvenc_failed, false, None),
                [Recipe::VideoToolbox, Recipe::Prores]
            );
        }
        assert_eq!(
            recipes(mac, false, false, Some(Encoder::VideoToolbox)),
            [Recipe::VideoToolbox]
        );
        assert_eq!(
            recipes(mac, false, false, Some(Encoder::Prores)),
            [Recipe::Prores]
        );
        assert_eq!(recipes(mac, false, false, Some(Encoder::Nvenc)), []);
        assert_eq!(recipes(both, false, false, Some(Encoder::VideoToolbox)), []);
        assert_eq!(Encoder::parse("prores"), Ok(Encoder::Prores));
        assert_eq!(Encoder::parse("videotoolbox"), Ok(Encoder::VideoToolbox));
        assert!(Encoder::parse("x264").is_err());
    }

    #[test]
    fn videotoolbox_whose_encoder_could_make_no_session_is_not_tried_again() {
        let mac = " V....D hevc_videotoolbox  VideoToolbox\n VFS... prores_ks  Apple\n";
        for nvenc_failed in [false, true] {
            assert_eq!(recipes(mac, nvenc_failed, true, None), [Recipe::Prores]);
        }
        assert_eq!(recipes(mac, false, true, Some(Encoder::VideoToolbox)), []);
        // That VideoToolbox failed is nothing to NVENC.
        let both = " V....D hevc_nvenc  NVIDIA\n VFS... prores_ks  Apple\n";
        assert_eq!(
            recipes(both, false, true, None),
            recipes(both, false, false, None)
        );
    }

    #[test]
    fn the_proxy_keeps_every_frame_and_its_timestamp_and_no_sound() {
        let job = Job {
            media: "m1".into(),
            source: PathBuf::from("/media/a b.mp4"),
            digest: "0".repeat(64),
            video: video(3840, 2160, 10, "hevc"),
            duration: Time {
                ticks: 10,
                scale: 1,
            },
            checked: true,
            fresh: false,
            asked: false,
        };
        let args = arguments(Recipe::Cuda, &job, 2, Path::new("/p/m1.mov.part"), None);
        let text = args.join(" ");
        for wanted in [
            "-protocol_whitelist file",
            "-noautorotate",
            "-hwaccel cuda -hwaccel_output_format cuda -i file:/media/a b.mp4",
            "-map 0:2 -an",
            "-fps_mode passthrough -enc_time_base:v demux",
            "-vf scale_cuda=1920:1080:format=p010le",
            "-c:v hevc_nvenc -profile:v main10 -g 0 -bf 0",
            "-f mov file:/p/m1.mov.part",
        ] {
            assert!(text.contains(wanted), "{wanted}: {text}");
        }
        assert!(!text.contains("-readrate"));
        // VideoToolbox decodes, and gives the frames to the processor to be scaled: intra frames
        // of HEVC, in Main 10 of a picture of more than 8 bits, as NVENC makes them.
        let text = arguments(Recipe::VideoToolbox, &job, 2, Path::new("/p.part"), None).join(" ");
        for wanted in [
            "-hwaccel videotoolbox -i file:/media/a b.mp4",
            "-vf scale=1920:1080:flags=bicubic -pix_fmt p010le",
            "-c:v hevc_videotoolbox -profile:v main10 -g 1 -bf 0 -q:v 65",
        ] {
            assert!(text.contains(wanted), "{wanted}: {text}");
        }
        assert!(!text.contains("-hwaccel_output_format"), "{text}");
        let eight = Job {
            video: video(640, 360, 8, "h264"),
            ..job
        };
        let text = arguments(Recipe::Nvenc, &eight, 0, Path::new("/p.part"), Some("1")).join(" ");
        assert!(text.contains("-readrate 1"), "{text}");
        assert!(text.contains("-vf realtime=speed=1:limit=3600"), "{text}");
        let text = arguments(Recipe::Nvenc, &eight, 0, Path::new("/p.part"), None).join(" ");
        assert!(!text.contains("-vf"), "{text}");
        assert!(
            text.contains("-pix_fmt nv12 -c:v hevc_nvenc -profile:v main"),
            "{text}"
        );
        let text = arguments(Recipe::Prores, &eight, 0, Path::new("/p.part"), None).join(" ");
        assert!(
            text.contains("-pix_fmt yuv422p10le -c:v prores_ks -profile:v 0"),
            "{text}"
        );
        let text = arguments(Recipe::VideoToolbox, &eight, 0, Path::new("/p.part"), None).join(" ");
        assert!(!text.contains("-vf"), "{text}");
        assert!(
            text.contains("-pix_fmt nv12 -c:v hevc_videotoolbox -profile:v main -g 1"),
            "{text}"
        );
    }

    fn job(media: &str, checked: bool, asked: bool) -> Job {
        Job {
            media: media.into(),
            source: PathBuf::from("/media/a.mp4"),
            digest: "0".repeat(64),
            video: video(3840, 2160, 10, "hevc"),
            duration: Time {
                ticks: 10,
                scale: 1,
            },
            checked,
            fresh: false,
            asked,
        }
    }

    #[test]
    fn a_proxy_waits_while_work_done_unasked_is_not_allowed_and_one_asked_for_does_not() {
        let waiting: VecDeque<Job> = [job("m1", true, false), job("m2", true, false)].into();
        assert_eq!(next_of(&waiting, false), None);
        assert_eq!(next_of(&waiting, true), Some(0));
        // A check is no work to speak of: it is done whatever the permit says.
        let mut checks = waiting.clone();
        checks.push_back(job("m3", false, false));
        assert_eq!(next_of(&checks, false), Some(2));
        // One that a client asked for is made at once, before those that wait.
        let mut asked = waiting;
        asked.push_back(job("m4", true, true));
        assert_eq!(next_of(&asked, false), Some(2));
        assert_eq!(next_of(&asked, true), Some(2));
        assert_eq!(next_of(&VecDeque::new(), true), None);
    }

    #[test]
    fn the_maker_follows_the_permit_that_it_is_given_and_without_one_makes_freely() {
        let dir = std::env::temp_dir().join(format!("clavilux-permit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let proxies = Proxies::new(&Setup::default(), &dir);
        let inner = proxies.inner.as_ref().unwrap();
        assert!(inner.may_start());
        assert!(!inner.must_stop());
        let permit = Permit::new();
        proxies.gate(permit.clone());
        // Nothing said by a desktop: nothing is started, and what is made is stopped.
        assert!(!inner.may_start());
        assert!(inner.must_stop());
        // The user stopped a while ago, in front of the window.
        permit.told(Instant::now(), true, Duration::from_secs(30));
        assert!(inner.may_start());
        assert!(!inner.must_stop());
        // The user is at work: nothing new is started, and what is made goes on.
        permit.told(Instant::now(), true, Duration::ZERO);
        assert!(!inner.may_start());
        assert!(!inner.must_stop());
        // Paused: what is made is stopped.
        permit.set_paused(true);
        assert!(inner.must_stop());
        permit.set_paused(false);
        // The window left the front: what is made is stopped.
        permit.told(Instant::now(), false, Duration::from_secs(30));
        assert!(!inner.may_start());
        assert!(inner.must_stop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How long what comes in a moment is waited for before a test fails.
    const SOON: Duration = Duration::from_secs(10);

    /// The maker of `proxies`, on a thread of its own until [`Proxies::stop`], and the states
    /// that it tells, each once `told` has been called with it. No media has a proxy to share,
    /// and none that is made is set.
    fn making(
        proxies: &Proxies,
        told: impl Fn(&Note) + Send + Sync + 'static,
    ) -> (JoinHandle<()>, std::sync::mpsc::Receiver<&'static str>) {
        let (sender, states) = std::sync::mpsc::channel();
        let hooks = Hooks {
            notify: Box::new(move |note: &Note| {
                told(note);
                let _ = sender.send(note.state);
            }),
            made: Box::new(|_: &str, _: &Proxy| Made::Gone),
            twin: Box::new(|_: &str| None),
        };
        let inner = Arc::clone(proxies.inner.as_ref().unwrap());
        (std::thread::spawn(move || run(&inner, &hooks)), states)
    }

    /// The next `count` states told, or those that come before none does for [`SOON`].
    fn next_states(
        states: &std::sync::mpsc::Receiver<&'static str>,
        count: usize,
    ) -> Vec<&'static str> {
        std::iter::from_fn(|| states.recv_timeout(SOON).ok())
            .take(count)
            .collect()
    }

    /// A project whose media is camera raw: whether it needs a proxy is looked up in what the
    /// maker knows of its media, which a test holds, so that the check is still under way.
    fn of_camera_raw() -> Project {
        let mut project = Project::sample();
        project.media[0].path = "C:/media/A001.dng".into();
        project.media[0].read_by = Some("cinema-dng".into());
        project
    }

    /// Wait until the maker has taken a job.
    fn until_taken(inner: &Inner) {
        let deadline = Instant::now() + SOON;
        while lock(&inner.jobs).running.is_none() {
            assert!(Instant::now() < deadline, "none is taken");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn what_needs_a_proxy_is_found_whatever_the_permit_says_and_waits_unless_asked_for_meanwhile() {
        let dir = std::env::temp_dir().join(format!("clavilux-found-{}", std::process::id()));
        let project = of_camera_raw();
        let media = &project.media[0];
        for asked in [false, true] {
            let proxies = Proxies::new(&Setup::default(), &dir);
            let inner = proxies.inner.as_ref().unwrap();
            // Nothing said by a desktop: nothing is started, and what is made is stopped.
            proxies.gate(Permit::new());
            *lock(&inner.raws) = raw::known(&project);
            lock(&inner.jobs).queue.extend(Job::of(media));
            let held = lock(&inner.raws);
            let (maker, states) = making(&proxies, |_: &Note| {});
            until_taken(inner);
            stop_unasked(inner, &lock(&inner.jobs));
            if asked {
                assert!(proxies.retry(media));
            }
            drop(held);
            if asked {
                // Made at once, which fails: its file is not there.
                assert_eq!(next_states(&states, 3), ["queued", "running", "failed"]);
            } else {
                assert_eq!(next_states(&states, 1), ["queued"]);
                let jobs = lock(&inner.jobs);
                let waiting: Vec<(bool, bool)> = jobs
                    .queue
                    .iter()
                    .map(|job| (job.checked, job.asked))
                    .collect();
                assert_eq!(waiting, [(true, false)]);
                assert!(jobs.running.is_none());
            }
            proxies.stop();
            maker.join().unwrap();
        }
    }

    #[test]
    fn a_failure_that_a_client_forgets_as_the_check_ends_does_not_keep_the_proxy_from_the_queue() {
        let dir = std::env::temp_dir().join(format!("clavilux-forgot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = of_camera_raw();
        let media = &project.media[0];
        let proxies = Proxies::new(&Setup::default(), &dir);
        let inner = proxies.inner.as_ref().unwrap();
        // Nothing said by a desktop: what is found to need a proxy waits.
        proxies.gate(Permit::new());
        inner.set_failure(&media.identity.digest, Some("no encoder made it"));
        *lock(&inner.raws) = raw::known(&project);
        lock(&inner.jobs).queue.extend(Job::of(media));
        let held = lock(&inner.raws);
        let (maker, states) = making(&proxies, |_: &Note| {});
        until_taken(inner);
        // The check ends while the test has the jobs, for which the maker waits. Before it has
        // them, a client that asks forgets the failure, and finds its media being looked at.
        let jobs = lock(&inner.jobs);
        drop(held);
        std::thread::sleep(Duration::from_millis(100));
        inner.set_failure(&media.identity.digest, None);
        assert!(jobs.running.is_some());
        drop(jobs);
        assert_eq!(next_states(&states, 1), ["queued"]);
        proxies.stop();
        maker.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_proxy_asked_for_as_it_is_made_goes_on_and_one_that_is_stopping_is_made_again_at_once() {
        let dir = std::env::temp_dir().join(format!("clavilux-asked-{}", std::process::id()));
        let media = (*Project::sample().media[0]).clone();
        for stopping in [false, true] {
            let proxies = Proxies::new(&Setup::default(), &dir);
            let inner = proxies.inner.as_ref().unwrap();
            // The user stopped a while ago, in front of the window: one is started unasked.
            let permit = Permit::new();
            permit.told(Instant::now(), true, Duration::from_secs(30));
            proxies.gate(permit.clone());
            let checked = Job::of(&media).map(|job| Job {
                checked: true,
                ..job
            });
            lock(&inner.jobs).queue.extend(checked);
            let (maker, states) = making(&proxies, {
                let (proxies, media) = (proxies.clone(), media.clone());
                let first = AtomicBool::new(true);
                move |note: &Note| {
                    if note.state != "running" || !first.swap(false, Ordering::AcqRel) {
                        return;
                    }
                    // As it is first made, the window leaves the front, and a client asks for
                    // it: before that is seen, or once it is being stopped for that.
                    let inner = proxies.inner.as_ref().unwrap();
                    if !stopping {
                        assert!(proxies.retry(&media));
                    }
                    permit.told(Instant::now(), false, Duration::from_secs(30));
                    stop_unasked(inner, &lock(&inner.jobs));
                    if stopping {
                        assert!(proxies.retry(&media));
                    }
                }
            });
            // Making it fails, since its file is not there: that is its end.
            let expected: &[&str] = if stopping {
                &["running", "queued", "running", "failed"]
            } else {
                &["running", "failed"]
            };
            assert_eq!(next_states(&states, expected.len()), expected);
            proxies.stop();
            maker.join().unwrap();
        }
    }

    #[test]
    fn a_failure_is_remembered_by_the_digest_of_the_file_and_forgotten_when_asked() {
        let dir = std::env::temp_dir().join(format!("clavilux-proxy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let setup = Setup::default();
        let proxies = Proxies::new(&setup, &dir);
        let inner = proxies.inner.as_ref().unwrap();
        assert_eq!(inner.failure("abc"), None);
        inner.set_failure("abc", Some("no encoder made it"));
        let again = Proxies::new(&setup, &dir);
        let inner = again.inner.as_ref().unwrap();
        assert_eq!(inner.failure("abc").as_deref(), Some("no encoder made it"));
        inner.set_failure("abc", None);
        assert_eq!(
            Proxies::new(&setup, &dir).inner.unwrap().failure("abc"),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_file_of_the_proxies_of_the_project_is_one_of_its_proxies_or_deleted() {
        let root = std::env::temp_dir().join(format!("clavilux-owned-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("project");
        let dir = proxy_dir(&project);
        std::fs::create_dir_all(&dir).unwrap();
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let name = "m1-0123456789ab.mov";
        let write = |path: &Path| std::fs::write(path, b"x").unwrap();
        // Its own: named so, in the directory.
        let own = dir.join(name);
        write(&own);
        assert!(owned(&dir, &own));
        assert!(delete(&dir, &own));
        assert!(!own.exists());
        let part = dir.join(format!("{name}.part"));
        write(&part);
        assert!(!owned(&dir, &part), "a .part is not a proxy");
        assert!(delete(&dir, &part), "but it is deleted");
        // A file of the same name elsewhere, through `..`, or of another name: never.
        let elsewhere = outside.join(name);
        write(&elsewhere);
        let through = dir
            .join("..")
            .join("..")
            .join("..")
            .join("outside")
            .join(name);
        for path in [&elsewhere, &through] {
            assert!(!owned(&dir, path), "{}", path.display());
            assert!(!delete(&dir, path), "{}", path.display());
        }
        assert!(elsewhere.exists());
        for name in [
            "notes.txt",
            "m1-0123456789AB.mov",
            "m1-0123456789a.mov",
            "-0123456789ab.mov",
            "m1.mov",
            "m 1-0123456789ab.mov",
        ] {
            let path = dir.join(name);
            write(&path);
            assert!(!owned(&dir, &path), "{name}");
            assert!(!delete(&dir, &path), "{name}");
            assert!(path.exists(), "{name}");
        }
        assert!(!owned(&dir, Path::new(name)), "a relative path");
        // The directory of the proxies a link or a junction to somewhere else: never.
        let linked = root.join("linked");
        std::fs::create_dir_all(linked.join("cache")).unwrap();
        let link = proxy_dir(&linked);
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()
            .is_ok_and(|output| output.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&outside, &link).is_ok();
        assert!(made, "the link is made");
        let through_link = link.join(name);
        assert!(through_link.exists());
        assert!(!owned(&link, &through_link));
        assert!(!delete(&link, &through_link));
        assert!(elsewhere.exists());
        // A project read with a proxy elsewhere, or at a path that is not absolute, has it
        // taken away before it is read.
        let mut read = Project::sample();
        let proxy = |path: &str| Proxy {
            path: path.to_owned(),
            width: 1,
            height: 1,
            codec: "hevc".into(),
            digest_of_source: "0".repeat(64),
        };
        read.media[0].proxy = Some(proxy(elsewhere.to_str().unwrap()));
        let mut value = serde_json::to_value(&read).unwrap();
        value["media"][0]["proxy"]["path"] = json!("cache/proxies/relative.mov");
        let mut two = value["media"][0].clone();
        two["id"] = json!("m2");
        two["proxy"]["path"] = json!(elsewhere.to_str().unwrap());
        value["media"].as_array_mut().unwrap().push(two);
        owned_only(&mut value, &dir);
        assert_eq!(value["media"][0]["proxy"], serde_json::Value::Null);
        assert_eq!(value["media"][1]["proxy"], serde_json::Value::Null);
        // One of its own is kept.
        let mut kept = serde_json::to_value(&read).unwrap();
        kept["media"][0]["proxy"]["path"] = json!(dir.join(name).to_str().unwrap());
        let before = kept.clone();
        owned_only(&mut kept, &dir);
        assert_eq!(kept, before);
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_proxy_is_shared_only_by_media_of_the_same_digest_and_facts() {
        let dir = std::env::temp_dir().join(format!("clavilux-twin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("m1-000000000000.mov");
        std::fs::write(&file, b"a proxy").unwrap();
        let mut project = Project::sample();
        project.media[0].proxy = Some(Proxy {
            path: file.to_str().unwrap().to_owned(),
            width: 1920,
            height: 1080,
            codec: "hevc".into(),
            digest_of_source: project.media[0].identity.digest.clone(),
        });
        let mut twin = project.media[0].clone();
        twin.id = "m2".into();
        twin.proxy = None;
        project.media.push(twin);
        assert_eq!(twin_of(&project, "m2"), project.media[0].proxy);
        // The same digest, and another picture: a file laid out ahead, recorded otherwise.
        for change in [
            |media: &mut Media| media.facts.duration.ticks += 1,
            |media: &mut Media| media.facts.video.as_mut().unwrap().width = 1280,
            |media: &mut Media| media.facts.video.as_mut().unwrap().bits = 10,
            |media: &mut Media| media.facts.video.as_mut().unwrap().codec = "hevc".into(),
            |media: &mut Media| media.facts.video.as_mut().unwrap().rate.num = 50,
        ] {
            let mut other = project.clone();
            change(&mut other.media[1]);
            assert_eq!(twin_of(&other, "m2"), None);
        }
        let mut other = project.clone();
        other.media[1].identity.digest = "f".repeat(64);
        assert_eq!(twin_of(&other, "m2"), None);
        // Nor one whose file is gone.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(twin_of(&project, "m2"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the `ffmpeg` of FFmpeg 8.1 says where there is no card of NVIDIA: its last line does
    /// not name NVENC.
    pub(super) const NO_CARD: [&str; 5] = [
        "[hevc_nvenc @ 01] dl_fn->cuda_dl->cuInit(0) failed -> CUDA_ERROR_NO_DEVICE: no \
         CUDA-capable device is detected",
        "[vost#0:0/hevc_nvenc @ 02] [enc:hevc_nvenc @ 03] Error while opening encoder - maybe \
         incorrect parameters such as bit_rate, rate, width or height.",
        "[vf#0:0 @ 04] Error sending frames to consumers: Unknown error occurred",
        "[vost#0:0/hevc_nvenc @ 02] [enc:hevc_nvenc @ 03] Could not open encoder before EOF",
        "[out#0/mov @ 05] Nothing was written into output file, because at least one of its \
         streams received no packets.",
    ];

    #[test]
    fn nvenc_that_cannot_start_is_named_as_why_ffmpeg_failed() {
        let said = format!("{}\n", NO_CARD.join("\n"));
        assert!(
            cause(&said).starts_with("[hevc_nvenc @ 01] dl_fn->cuda_dl->cuInit(0) failed"),
            "{}",
            cause(&said)
        );
        // Otherwise the last line, which says why.
        let said = "[in#0 @ 0] Error opening input: Invalid data found\nError opening x.mp4.\n\n";
        assert_eq!(cause(said), "Error opening x.mp4.");
        assert_eq!(cause(" \n"), "it said nothing");
    }

    /// What the `ffmpeg` of FFmpeg 9.0.3 said on a Mac with an Apple M3 as it made the proxy of a
    /// file of H.264 by the recipe of VideoToolbox, kept by a sandbox from the service of the
    /// system that runs the encoder (as a Mac whose graphics have no encoder of HEVC keeps it):
    /// the encoder could make no compression session, and the last line says only that nothing
    /// was written.
    pub(super) const NO_ENCODER: [&str; 10] = [
        "[hevc_videotoolbox @ 0x7874c78a80] Cannot create compression session: -12903",
        "[hevc_videotoolbox @ 0x7874c78a80] Try -allow_sw 1. The hardware encoder may be busy, or \
         not supported.",
        "[vost#0:0/hevc_videotoolbox @ 0x7875044300] [enc:hevc_videotoolbox @ 0x7874c20460] Error \
         while opening encoder - maybe incorrect parameters such as bit_rate, rate, width or \
         height.",
        "[vf#0:0 @ 0x7874d4c000] Error sending frames to consumers: Generic error in an external \
         library",
        "[vf#0:0 @ 0x7874d4c000] Task finished with error code: -542398533 (Generic error in an \
         external library)",
        "[vf#0:0 @ 0x7874d4c000] Terminating thread with return code -542398533 (Generic error in \
         an external library)",
        "[vost#0:0/hevc_videotoolbox @ 0x7875044300] [enc:hevc_videotoolbox @ 0x7874c20460] Could \
         not open encoder before EOF",
        "[vost#0:0/hevc_videotoolbox @ 0x7875044300] Task finished with error code: -22 (Invalid \
         argument)",
        "[vost#0:0/hevc_videotoolbox @ 0x7875044300] Terminating thread with return code -22 \
         (Invalid argument)",
        "[out#0/mov @ 0x7874c50240] Nothing was written into output file, because at least one of \
         its streams received no packets.",
    ];

    /// What it said of a file of H.264 whose frames were damaged, decoded by VideoToolbox on the
    /// graphics: the last 5 lines of 144.
    const DAMAGED: [&str; 5] = [
        "[h264 @ 0x77d6c78700] No frame decoded?",
        "[vist#0:0/h264 @ 0x77d700c300] [dec:h264 @ 0x77d7018280] Decoding error: Generic error in \
         an external library",
        "[vist#0:0/h264 @ 0x77d700c300] [dec:h264 @ 0x77d7018280] Decode error rate 1 exceeds \
         maximum 0.666667",
        "[vist#0:0/h264 @ 0x77d700c300] [dec:h264 @ 0x77d7018280] Task finished with error code: \
         -1145393733 (Error number -1145393733 occurred)",
        "[vist#0:0/h264 @ 0x77d700c300] [dec:h264 @ 0x77d7018280] Terminating thread with return \
         code -1145393733 (Error number -1145393733 occurred)",
    ];

    /// What it said of a file of HEVC of 10 bits whose frames were damaged, where a sandbox kept
    /// it from the decoder of VideoToolbox and the processor decoded it: the first line of 105, in
    /// which the decoder names VideoToolbox, and the last 3.
    const DAMAGED_ON_THE_PROCESSOR: [&str; 4] = [
        "[hevc @ 0x7570c5d180] Failed setup for format videotoolbox_vld: hwaccel initialisation \
         returned error.",
        "[vist#0:0/hevc @ 0x757100c300] [dec:hevc @ 0x7570c34500] Decode error rate 0.675676 \
         exceeds maximum 0.666667",
        "[vist#0:0/hevc @ 0x757100c300] [dec:hevc @ 0x7570c34500] Task finished with error code: \
         -1145393733 (Error number -1145393733 occurred)",
        "[vist#0:0/hevc @ 0x757100c300] [dec:hevc @ 0x7570c34500] Terminating thread with return \
         code -1145393733 (Error number -1145393733 occurred)",
    ];

    /// What it said of a file of H.264 cut short, which cannot be opened (its path put as
    /// `/media/cut.mp4`).
    const CUT: [&str; 4] = [
        "[in#0 @ 0x7964c40000] moov atom not found",
        "[in#0 @ 0x7965018140] Error opening input: Invalid data found when processing input",
        "Error opening input file file:/media/cut.mp4.",
        "Error opening input files: Invalid data found when processing input",
    ];

    #[test]
    fn videotoolbox_that_can_make_no_session_is_told_apart_from_a_picture_that_cannot_be_decoded() {
        // As `run_ffmpeg` says why ffmpeg failed.
        let message = |status: u8, said: &[&str]| {
            format!(
                "ffmpeg ended with exit status: {status}: {}",
                cause(&said.join("\n"))
            )
        };
        let no_encoder = message(187, &NO_ENCODER);
        assert_eq!(
            no_encoder,
            "ffmpeg ended with exit status: 187: [hevc_videotoolbox @ 0x7874c78a80] Cannot create \
             compression session: -12903"
        );
        assert!(videotoolbox_itself_failed(&no_encoder));
        // A picture that cannot be decoded, on the graphics or by the processor, or a file that
        // cannot be opened, is the file's: its last line says why, and VideoToolbox is tried
        // again.
        for (status, said) in [
            (69, &DAMAGED[..]),
            (69, &DAMAGED_ON_THE_PROCESSOR[..]),
            (183, &CUT[..]),
        ] {
            let failed = message(status, said);
            assert!(failed.ends_with(said[said.len() - 1]), "{failed}");
            assert!(!videotoolbox_itself_failed(&failed), "{failed}");
        }
        // An encoder that VideoToolbox cannot find (`kVTCouldNotFindVideoEncoderErr`) is taken
        // for it too; one that is busy for now is not.
        assert!(videotoolbox_itself_failed(
            &no_encoder.replace("-12903", "-12908")
        ));
        assert!(!videotoolbox_itself_failed(
            &no_encoder.replace("-12903", "-12915")
        ));
        // Nor is what else the encoder says (on a run that may fail for another reason), what
        // the decoder says of VideoToolbox, or what NVENC says.
        for line in [
            "[hevc_videotoolbox @ 0x7622c40a80] Error setting profile/level property: -12902. \
             Output will be encoded using a supported profile/level combination.",
            DAMAGED_ON_THE_PROCESSOR[0],
            "[hevc_nvenc @ 01] dl_fn->cuda_dl->cuInit(0) failed -> CUDA_ERROR_NO_DEVICE: no \
             CUDA-capable device is detected",
        ] {
            assert_eq!(no_session(line), None, "{line}");
            let failed = format!("ffmpeg ended with exit status: 1: {line}");
            assert!(!videotoolbox_itself_failed(&failed), "{failed}");
        }
    }

    #[test]
    fn a_run_that_failed_is_remembered_of_its_encoder_only_where_the_encoder_itself_failed() {
        // As `run_ffmpeg` says why ffmpeg failed.
        let message = |status: u8, said: &[&str]| {
            format!(
                "ffmpeg ended with exit status: {status}: {}",
                cause(&said.join("\n"))
            )
        };
        let no_encoder = message(187, &NO_ENCODER);
        // What the ffmpeg of FFmpeg 8.1 says where there is no card of NVIDIA, as
        // `nvenc_that_cannot_start_is_named_as_why_ffmpeg_failed` has it.
        let no_card = message(
            1,
            &[
                "[hevc_nvenc @ 01] dl_fn->cuda_dl->cuInit(0) failed -> CUDA_ERROR_NO_DEVICE: no \
                 CUDA-capable device is detected",
                "[out#0/mov @ 05] Nothing was written into output file, because at least one of \
                 its streams received no packets.",
            ],
        );
        let cut = message(183, &CUT);
        // (the recipe, what its run said, whether NVENC is remembered, and VideoToolbox)
        let table = [
            // The encoder of VideoToolbox could make no session, or found no encoder: it is not
            // tried again.
            (Recipe::VideoToolbox, no_encoder.clone(), false, true),
            (
                Recipe::VideoToolbox,
                no_encoder.replace("-12903", "-12908"),
                false,
                true,
            ),
            // One that is busy for now, a picture that cannot be decoded and a file that cannot
            // be opened are not its own failures.
            (
                Recipe::VideoToolbox,
                no_encoder.replace("-12903", "-12915"),
                false,
                false,
            ),
            (Recipe::VideoToolbox, message(69, &DAMAGED), false, false),
            (
                Recipe::VideoToolbox,
                message(69, &DAMAGED_ON_THE_PROCESSOR),
                false,
                false,
            ),
            (Recipe::VideoToolbox, cut.clone(), false, false),
            (Recipe::VideoToolbox, no_card.clone(), false, false),
            // What the run of another recipe says is nothing to VideoToolbox.
            (Recipe::Prores, no_encoder.clone(), false, false),
            (Recipe::Nvenc, no_encoder, false, false),
            // NVENC, by its own recipe, whose message names it in any letter case.
            (Recipe::Nvenc, no_card.clone(), true, false),
            (
                Recipe::Nvenc,
                "ffmpeg ended with exit code: 1: OpenEncodeSessionEx failed: no NVENC capable \
                 devices found"
                    .to_owned(),
                true,
                false,
            ),
            (Recipe::Nvenc, cut, false, false),
            // Both CUDA and CPU decoding feed the NVENC encoder. Only a
            // permanent device failure should disable it for future jobs.
            (Recipe::Cuda, no_card.clone(), true, false),
            (Recipe::Cuda, message(69, &DAMAGED), false, false),
            (
                Recipe::Nvenc,
                "OpenEncodeSessionEx failed: out of memory".to_owned(),
                false,
                false,
            ),
            (Recipe::Prores, no_card, false, false),
        ];
        for (recipe, message, nvenc, videotoolbox) in table {
            let dir = tempfile::tempdir().unwrap();
            let proxies = Proxies::new(&Setup::default(), dir.path());
            let inner = proxies.inner.as_ref().unwrap();
            remember(inner, recipe, &message);
            assert_eq!(
                (
                    inner.nvenc_failed.load(Ordering::Acquire),
                    inner.videotoolbox_failed.load(Ordering::Acquire)
                ),
                (nvenc, videotoolbox),
                "{recipe:?}: {message}"
            );
        }
    }

    #[test]
    fn a_full_disk_or_a_directory_that_may_not_be_written_is_not_a_failure_of_the_file() {
        for said in [
            "ffmpeg ended with exit code: 1: [out#0/mov] Error writing trailer: No space left on device",
            "ffmpeg ended with exit code: 1: av_interleaved_write_frame(): There is not enough space on the disk.",
            "ffmpeg ended with exit code: 1: [out#0/mov] Error opening output file:/p.part: Permission denied",
            "ffmpeg ended with exit code: 1: Error opening output files: Access is denied.",
            "ffmpeg ended with exit code: 1: Read-only file system",
        ] {
            assert!(transient(said), "{said}");
        }
        for said in [
            "ffmpeg ended with exit code: 1: Nothing was written into output file",
            "the frames of the proxy are not numbered as those of the media",
            "ffmpeg ended with exit code: 1: [hevc_nvenc] OpenEncodeSessionEx failed",
        ] {
            assert!(!transient(said), "{said}");
        }
    }

    #[test]
    fn a_file_is_among_the_proxies_that_the_media_name_where_one_of_them_names_its_path() {
        let proxy = |path: &str| Proxy {
            path: path.into(),
            width: 960,
            height: 540,
            codec: "prores".into(),
            digest_of_source: "0".repeat(64),
        };
        // m1 names a proxy; m2 names one by a path whose parts are divided otherwise; m3
        // names none.
        let mut project = Project::sample();
        project.media[0].proxy = Some(proxy("C:/project/cache/proxies/m1-000000000000.mov"));
        let mut second = project.media[0].clone();
        second.id = "m2".into();
        second.proxy = Some(proxy("C:/project/cache//proxies/./m2-111111111111.mov"));
        let mut third = second.clone();
        third.id = "m3".into();
        third.proxy = None;
        project.media.extend([second, third]);
        let named = named_proxies(&project);
        assert_eq!(named.len(), 2);
        // Whether a file is named, told by looking through the media for it, as it was.
        let looked = |path: &Path| {
            project.media.iter().any(|media| {
                media
                    .proxy
                    .as_ref()
                    .is_some_and(|proxy| Path::new(&proxy.path) == path)
            })
        };
        let files = [
            ("C:/project/cache/proxies/m1-000000000000.mov", true),
            ("C:/project/cache/proxies/./m1-000000000000.mov", true),
            ("C:/project/cache/proxies/m2-111111111111.mov", true),
            ("C:/project/cache/proxies/m3-222222222222.mov", false),
            ("C:/project/cache/proxies/m1-000000000000.mov.part", false),
            ("C:/project/cache/proxies", false),
            ("m1-000000000000.mov", false),
            ("", false),
        ];
        for (file, is_named) in files {
            let path = Path::new(file);
            assert_eq!(named.contains(path), is_named, "{file}");
            assert_eq!(looked(path), is_named, "{file}");
        }
    }

    #[test]
    fn a_project_tells_whether_it_has_media_of_an_id_alike_for_few_proxies_that_wait_and_many() {
        let mut project = Project::sample();
        for k in 0..20 {
            let mut more = project.media[0].clone();
            more.id = format!("p{k}");
            project.media.push(more);
        }
        for waiting in [0, 1, LOOKED_FOR_APART, LOOKED_FOR_APART + 1, 500] {
            let there = has_media(&project, waiting);
            for (id, has) in [
                ("m1", true),
                ("p0", true),
                ("p19", true),
                ("p20", false),
                ("M1", false),
                ("", false),
            ] {
                assert_eq!(there(id), has, "{id}, of {waiting} that wait");
            }
        }
    }
}
