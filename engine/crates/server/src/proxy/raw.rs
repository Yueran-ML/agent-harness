//! Proxies of camera raw: a file that a plugin reads ([`columbina_media::raw`]) cannot be read by
//! `ffmpeg`, so its proxy is made from frames developed through the plugin's source, at the
//! smallest tier that covers the size of the proxy ([`RawFacts::tier_for`]), in words of 16 bits,
//! and written to the standard input of the same `ffmpeg` that makes every other proxy, which
//! scales them to the size of the proxy and encodes them by the same recipes (but the one that
//! decodes on the card, which has nothing to decode), into the same folder, through the same job,
//! permit and notifications.
//!
//! A proxy of camera raw is developed with the settings in force at the level of its media: what
//! the media sets over what the project sets for the source that read it
//! ([`columbina_model::raw::in_force`] with no clip). What a clip of it sets alone is not baked
//! in: the proxy is that of the media. The settings are named in the proxy's file by a key of
//! them, the first 12 hex digits of the SHA-256 of their JSON (`<media>-<digest>-r<key>.mov`); a
//! proxy whose key is not that of the settings now in force is not read ([`current`]), and is
//! made again ([`super::Proxies::project_changed`]); one being made when they change is made
//! again from its start. An export never reads a proxy (`crate::render` reads the originals, at
//! the whole size, with the settings of each clip).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use columbina_media::raw::{
    self, RawClip, RawFacts, RawPixels, RawRequest, RawSettings, RawSource, Route, Tier,
};
use columbina_media::{NativePicture, Rate};
use columbina_model::raw::CameraRaw;
use columbina_model::{Media, Project, Proxy};
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::{
    cause, codec, contain, contained_command, delete, drain, encoders, lock, proxy_size, recipes,
    remember, Failure, Hooks, Inner, Job, Note, Ran, Recipe, Watchdog, CHECKED_FRAMES, GOP_PACKETS,
    TOLD_EVERY,
};
use crate::log::log;

/// What the proxy of media of camera raw is made with: the settings in force at the level of the
/// media, and their key, which names the proxy.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Known {
    pub settings: CameraRaw,
    pub key: String,
}

/// The settings in force of camera raw at the level of media read by `source`: what the media
/// sets over what `project` sets for that source; what the media sets alone, with no project.
#[must_use]
pub fn settings_of(project: Option<&Project>, media: &Media, source: &str) -> CameraRaw {
    project.map_or_else(
        || media.raw.clone().unwrap_or_default(),
        |project| columbina_model::raw::in_force(project, media, None, source),
    )
}

/// The key of settings: the first 12 hex digits of the SHA-256 of their JSON (in the order of
/// their ids), which two settings share only if they are the same.
#[must_use]
pub fn key_of(settings: &CameraRaw) -> String {
    let text = serde_json::to_string(settings).unwrap_or_default();
    let hash = Sha256::digest(text.as_bytes());
    hash[..6].iter().fold(String::new(), |mut key, byte| {
        use std::fmt::Write as _;
        let _ = write!(key, "{byte:02x}");
        key
    })
}

/// What the proxy of each media item of `project` that a source of camera raw read when it was
/// taken in (`read_by`) is to be made with, by the id of the media.
pub(super) fn known(project: &Project) -> HashMap<String, Known> {
    project
        .media
        .iter()
        .filter(|media| media.facts.video.is_some())
        .filter_map(|media| {
            let source = media.read_by.as_deref()?;
            let settings = settings_of(Some(project), media, source);
            let key = key_of(&settings);
            Some((media.id.clone(), Known { settings, key }))
        })
        .collect()
}

/// The name of the file of the proxy of camera raw of media: that of any proxy
/// ([`super::file_name`]), with `-r` and the key of its settings before `.mov`.
#[must_use]
pub fn file_name(media: &str, digest: &str, key: &str) -> String {
    let name = super::file_name(media, digest);
    let stem = name.strip_suffix(".mov").unwrap_or(&name);
    format!("{stem}-r{key}.mov")
}

/// Whether a text is a key of settings: 12 hex digits in lowercase.
fn is_key(text: &str) -> bool {
    text.len() == 12
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// The stem of the name of a proxy without the key of the settings of camera raw at its end,
/// where it has one: what [`super::proxy_name`] reads as that of any proxy.
pub(super) fn without_key(stem: &str) -> &str {
    stem.rsplit_once('-')
        .filter(|(_, last)| last.strip_prefix('r').is_some_and(is_key))
        .map_or(stem, |(before, _)| before)
}

/// The key of the settings that the proxy at `path` was developed with, where it is one of
/// camera raw (its name ends with `-r` and a key before `.mov`).
#[must_use]
pub fn key_in_name(path: &str) -> Option<&str> {
    let name = Path::new(path).file_name()?.to_str()?;
    let stem = name.strip_suffix(".mov")?;
    let (_, last) = stem.rsplit_once('-')?;
    last.strip_prefix('r').filter(|key| is_key(key))
}

/// Whether the proxy of media, where it has one, may be read for it: a proxy of camera raw only
/// where it was developed with the settings now in force at the level of its media (of `project`,
/// or of the media alone with none); any other proxy always.
#[must_use]
pub fn current(project: Option<&Project>, media: &Media) -> bool {
    let Some(proxy) = super::usable(media) else {
        return true;
    };
    let Some(made) = key_in_name(&proxy.path) else {
        return true;
    };
    media
        .read_by
        .as_deref()
        .is_some_and(|source| key_of(&settings_of(project, media, source)) == made)
}

/// Whether `proxy`, set on media or on another media item of its file, fits the media as `known`
/// says it: one of camera raw developed with the settings in force, or, of media that is no
/// camera raw, one that is not.
pub(super) fn fits(known: &HashMap<String, Known>, media: &str, proxy: &Proxy) -> bool {
    let made = key_in_name(&proxy.path);
    known
        .get(media)
        .map_or(made.is_none(), |known| made == Some(known.key.as_str()))
}

/// What reads the file at `path`: libav, a source of camera raw, or a plugin that cannot be used.
pub(super) fn route(path: &Path) -> Route {
    raw::shared().route(path)
}

/// The developing of the frames of a proxy, and their writing to the input of `ffmpeg`.
pub(super) struct Develop<'a> {
    pub clip: &'a dyn RawClip,
    /// The tier that they are developed at, and the width and the height of a frame of it.
    pub tier: Tier,
    pub size: (u32, u32),
    /// The settings sent to the source, of those in force at the level of the media.
    pub settings: &'a RawSettings,
    /// How many frames, numbered from 0.
    pub frames: i64,
}

/// Why the frames of a proxy were not all written to the input of `ffmpeg`, which tells whether
/// `ffmpeg` may know why: only where a frame could not be written to it may it have ended first.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unfed {
    /// The proxy was stopped, or a frame could not be developed, was not of the size of its tier,
    /// or held fewer bytes than its rows: `ffmpeg` is not why.
    Developing(String),
    /// A frame could not be written to the input of `ffmpeg`.
    Writing(String),
}

impl Develop<'_> {
    /// Develop every frame in order and write its pixels to `into`, rows packed (as
    /// `-f rawvideo` reads them), until the last or until `cancelled`.
    ///
    /// # Errors
    /// The proxy was stopped, or a frame cannot be developed, is not of the size of its tier or
    /// holds fewer bytes than its rows ([`Unfed::Developing`]); or a frame cannot be written
    /// ([`Unfed::Writing`]).
    pub fn feed<W: Write>(&self, into: &mut W, cancelled: &AtomicBool) -> Result<(), Unfed> {
        for frame in 0..self.frames {
            if cancelled.load(Ordering::Acquire) {
                return Err(Unfed::Developing("the proxy was stopped".into()));
            }
            let developed = self
                .clip
                .frame(&RawRequest {
                    frame,
                    tier: self.tier,
                    pixels: RawPixels::Rgba16,
                    settings: self.settings,
                    target: None,
                    cancel: None,
                    best: false,
                })
                .map_err(|error| {
                    Unfed::Developing(format!("the frame {frame} cannot be developed: {error}"))
                })?;
            let picture = &developed.picture;
            if (picture.width, picture.height) != self.size {
                return Err(Unfed::Developing(format!(
                    "the frame {frame} was developed at {}x{}, not {}x{}",
                    picture.width, picture.height, self.size.0, self.size.1
                )));
            }
            packed_rows(picture, into).map_err(|error| {
                let message = format!("the frame {frame} cannot be written: {error}");
                // A picture that holds fewer bytes than its rows is the fault of the frame, as a
                // frame of another size is, and not of ffmpeg. It is the only `InvalidData` here:
                // what the system says where the input of ffmpeg cannot be written to is of
                // other kinds.
                if error.kind() == std::io::ErrorKind::InvalidData {
                    Unfed::Developing(message)
                } else {
                    Unfed::Writing(message)
                }
            })?;
        }
        Ok(())
    }
}

/// Write the rows of a picture of 8 bytes a pixel, without what pads each to its stride.
///
/// # Errors
/// They cannot be written, or the picture holds fewer bytes than its rows (`InvalidData`).
pub(super) fn packed_rows<W: Write>(picture: &NativePicture, into: &mut W) -> std::io::Result<()> {
    let row = picture.width as usize * 8;
    for at in 0..picture.height as usize {
        let start = at * picture.luma_stride;
        let bytes = picture.luma.get(start..start + row).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the picture holds fewer bytes than its rows",
            )
        })?;
        into.write_all(bytes)?;
    }
    Ok(())
}

/// The arguments of `ffmpeg` that make a proxy of `out` pixels by a recipe from frames of `size`
/// in words of 16 bits on its standard input, at `rate`, into `part`; frames as slow as
/// `readrate`, where it is given (for the tests). The picture is put in the matrix and the range
/// of BT.709 for video, and tagged so, as playback reads a proxy back.
pub(super) fn arguments(
    recipe: Recipe,
    size: (u32, u32),
    out: (u32, u32),
    rate: Rate,
    part: &Path,
    readrate: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostats",
        "-progress",
        "pipe:1",
        "-y",
        // The input: frames of camera raw developed by the engine, and nothing else.
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba64le",
    ]
    .iter()
    .map(|&arg| arg.to_owned())
    .collect();
    args.extend([
        "-video_size".to_owned(),
        format!("{}x{}", size.0, size.1),
        "-framerate".into(),
        format!("{}/{}", rate.num, rate.den),
        "-protocol_whitelist".into(),
        "pipe".into(),
        "-i".into(),
        "pipe:0".into(),
        "-map".into(),
        "0:0".into(),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-map_metadata".into(),
        "-1".into(),
        "-fps_mode".into(),
        "passthrough".into(),
        "-enc_time_base:v".into(),
        "demux".into(),
    ]);
    let mut filters = vec![format!(
        "scale={}:{}:flags=bicubic:out_color_matrix=bt709:out_range=tv",
        out.0, out.1
    )];
    if let Some(rate) = readrate {
        filters.push(format!("realtime=speed={rate}:limit=3600"));
    }
    args.extend([
        "-vf".to_owned(),
        filters.join(","),
        "-pix_fmt".into(),
        if recipe == Recipe::Prores {
            "yuv422p10le"
        } else {
            "p010le"
        }
        .into(),
        "-colorspace".into(),
        "bt709".into(),
        "-color_range".into(),
        "tv".into(),
    ]);
    // Camera raw is more than 8 bits: the proxy is of 10.
    args.extend(codec(recipe, true).iter().map(|&arg| arg.to_owned()));
    args.extend(
        ["-protocol_whitelist", "file", "-f", "mov"]
            .iter()
            .map(|&arg| arg.to_owned()),
    );
    args.push(format!("file:{}", part.to_string_lossy()));
    args
}

/// The frames that a proxy of `frames` frames numbered from 0 has at its start and at its end,
/// as [`columbina_media::frame_numbers`] gives them.
#[must_use]
pub(super) fn numbers_of(frames: i64) -> (Vec<i64>, Vec<i64>) {
    let checked = i64::try_from(CHECKED_FRAMES).unwrap_or(i64::MAX);
    (
        (0..frames.min(checked)).collect(),
        ((frames - checked).max(0)..frames).collect(),
    )
}

/// Check a proxy of camera raw that was made: its frames are numbered from 0 at the rate of the
/// media, it has as many as the clip, and every frame of its start is a key frame. Gives its
/// width, height and codec, and how many frames the media has.
fn checked(
    part: &Path,
    rate: Rate,
    frames: i64,
) -> Result<(u32, u32, String, Option<u64>), String> {
    let facts = columbina_media::probe(part)
        .map_err(|error| format!("the proxy cannot be read: {error}"))?;
    let video = facts.video.ok_or("the proxy has no picture")?;
    let numbers = columbina_media::frame_numbers(part, rate, CHECKED_FRAMES)
        .map_err(|error| format!("the proxy cannot be read: {error}"))?;
    let expected = numbers_of(frames);
    if numbers != expected {
        return Err(format!(
            "the frames of the proxy are not numbered as those of the clip: the first are {:?} \
             and {:?}, the last {:?} and {:?}",
            numbers.0, expected.0, numbers.1, expected.1
        ));
    }
    let counted = u64::try_from(frames).ok();
    let made = columbina_media::frame_count(part)
        .map_err(|error| format!("the proxy cannot be read: {error}"))?;
    if made.is_some() && made != counted {
        return Err(format!(
            "the proxy has {} frames, and the clip {frames}",
            made.unwrap_or_default()
        ));
    }
    let gop = columbina_media::gop(part, GOP_PACKETS)
        .map_err(|error| format!("the proxy cannot be read: {error}"))?;
    if !gop.all_intra() {
        return Err("the frames of the proxy are not all key frames".into());
    }
    Ok((video.width, video.height, video.codec, counted))
}

/// The size of the proxy of a clip, the tier that it is developed at and the width and the
/// height of a frame of that tier.
pub(super) fn sizes(facts: &RawFacts, full: (u32, u32)) -> ((u32, u32), Tier, Option<(u32, u32)>) {
    let (width, height) = facts.size(Tier::Full).unwrap_or(full);
    let out = proxy_size(width, height);
    let tier = facts.tier_for(out.0, out.1);
    (out, tier, facts.size(tier))
}

/// Encode the proxy of a job of camera raw read by `source`, by the first recipe that makes it,
/// check it, and give it where it is to be; or why it failed. A proxy that is cancelled is
/// deleted.
pub(super) fn encode(
    inner: &Inner,
    hooks: &Hooks,
    job: &Job,
    cancelled: &AtomicBool,
    child: &Arc<Mutex<Option<Child>>>,
    source: &Arc<dyn RawSource>,
) -> Result<(Proxy, Recipe, i64, Option<u64>), Failure> {
    let Some(ffmpeg) = &inner.ffmpeg else {
        return Err(Failure::now(
            "there is no ffmpeg to make proxies with: none beside the engine, and \
             COLUMBINA_PROXY_FFMPEG names none",
        ));
    };
    let identity = columbina_media::identity(&job.source)
        .map_err(|error| Failure::now(format!("the file of the media cannot be read: {error}")))?;
    if identity.digest != job.digest {
        return Err(Failure::now(
            "the file of the media is not the one that was taken in",
        ));
    }
    let Some(known) = lock(&inner.raws).get(&job.media).cloned() else {
        return Err(Failure::now(
            "the media was not taken in through a plugin of camera raw",
        ));
    };
    let clip = source
        .open(&job.source)
        .map_err(|error| Failure::now(format!("the camera raw cannot be opened: {error}")))?;
    let facts = clip.facts();
    if !facts.pixels.contains(&RawPixels::Rgba16) {
        return Err(Failure::now(
            "the camera raw is developed in no words of 16 bits, which a proxy is made of",
        ));
    }
    let (out, tier, size) = sizes(facts, (job.video.width, job.video.height));
    let size = size.ok_or_else(|| Failure::now("the camera raw has no size at its tier"))?;
    let settings = crate::play::camera_raw::sent(&known.settings, &facts.settings);
    let develop = Develop {
        clip: clip.as_ref(),
        tier,
        size,
        settings: &settings,
        frames: facts.frames,
    };
    *lock(&inner.encoding) = Some((job.media.clone(), known.key.clone()));
    let made = encode_by_recipes(
        inner, ffmpeg, hooks, job, cancelled, child, &develop, out, &known.key,
    );
    *lock(&inner.encoding) = None;
    made
}

/// Where the proxy of camera raw of a job is to be, as a path and as text, and its `.part`;
/// the directory is made.
fn destination(inner: &Inner, job: &Job, key: &str) -> Result<(PathBuf, String, PathBuf), String> {
    std::fs::create_dir_all(&inner.dir)
        .map_err(|error| format!("{} cannot be made: {error}", inner.dir.display()))?;
    let path = inner.dir.join(file_name(&job.media, &job.digest, key));
    let text = path
        .to_str()
        .map(str::to_owned)
        .ok_or("the directory of the project is not UTF-8")?;
    let part = PathBuf::from(format!("{text}.part"));
    Ok((path, text, part))
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one proxy, and all that it is made with, by each recipe in turn"
)]
fn encode_by_recipes(
    inner: &Inner,
    ffmpeg: &Path,
    hooks: &Hooks,
    job: &Job,
    cancelled: &AtomicBool,
    child: &Arc<Mutex<Option<Child>>>,
    develop: &Develop<'_>,
    out: (u32, u32),
    key: &str,
) -> Result<(Proxy, Recipe, i64, Option<u64>), Failure> {
    let (path, text, part) = destination(inner, job, key).map_err(Failure::now)?;
    // Nothing is decoded on the card: the frames come developed, to be encoded by NVENC or
    // VideoToolbox (which decodes nothing here), or in ProRes.
    let recipes: Vec<Recipe> = recipes(
        &encoders(inner, ffmpeg),
        inner.nvenc_failed.load(Ordering::Acquire),
        inner.videotoolbox_failed.load(Ordering::Acquire),
        inner.setup.encoder,
    )
    .into_iter()
    .filter(|recipe| *recipe != Recipe::Cuda)
    .collect();
    if recipes.is_empty() {
        return Err(Failure::now(format!(
            "{} has none of hevc_nvenc, hevc_videotoolbox and prores_ks to make proxies with",
            ffmpeg.display()
        )));
    }
    // A proxy made before with these settings and still there (the settings were changed, and
    // changed back before the proxy of the others was made) is taken again once it is checked:
    // it is not made again over a file that may be read.
    if path.is_file() {
        if let Ok((width, height, codec, counted)) = checked(&path, job.video.rate, develop.frames)
        {
            log("proxy_reused", &json!({ "media": job.media, "path": text }));
            let proxy = Proxy {
                path: text,
                width,
                height,
                codec,
                digest_of_source: job.digest.clone(),
            };
            return Ok((proxy, recipes[0], develop.frames, counted));
        }
    }
    let mut why = Vec::new();
    let mut progress = 0.0;
    for recipe in recipes {
        let _ = delete(&inner.dir, &part);
        let args = arguments(
            recipe,
            develop.size,
            out,
            job.video.rate,
            &part,
            inner.setup.readrate.as_deref(),
        );
        let ran = run_fed(
            inner,
            ffmpeg,
            &args,
            recipe,
            job,
            hooks,
            cancelled,
            child,
            &mut progress,
            develop,
        );
        if cancelled.load(Ordering::Acquire) {
            let _ = delete(&inner.dir, &part);
            return Err(Failure::stopped(inner, progress));
        }
        let message = match ran {
            Ran::Wrote(frames) => match checked(&part, job.video.rate, develop.frames) {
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
                let _ = delete(&inner.dir, &part);
                return Err(Failure {
                    progress,
                    message: format!(
                        "ffmpeg wrote no frame for {} s, and was stopped",
                        inner.setup.watchdog.as_secs()
                    ),
                    remember: false,
                });
            }
        };
        log(
            "proxy_recipe_failed",
            &json!({ "media": job.media, "encoder": recipe.name(), "message": message }),
        );
        why.push(format!("{}: {message}", recipe.name()));
        let _ = delete(&inner.dir, &part);
    }
    // A plugin that fails may be mended or put back: what fails of camera raw is not remembered
    // as the file's.
    Err(Failure {
        progress,
        remember: false,
        message: format!("the proxy cannot be made: {}", why.join("; ")),
    })
}

/// Run `ffmpeg` on frames developed on a thread beside it and written to its input, telling how far
/// it is as [`super::run_ffmpeg`] does. Where the frames stop because the proxy was stopped or a
/// frame could not be developed as it should be ([`Unfed::Developing`]), `ffmpeg` is killed at
/// once. Where they stop because a frame cannot be written ([`Unfed::Writing`]), `ffmpeg` is first
/// given a while to end by itself ([`ENDING`]), and is killed where it has not: one that ended by
/// itself and failed, saying why, is told as [`super::run_ffmpeg`] tells it, for that is why the
/// frame could not be written.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one run, and all it needs to tell of it, beside the frames that it is fed"
)]
fn run_fed(
    inner: &Inner,
    ffmpeg: &Path,
    args: &[String],
    recipe: Recipe,
    job: &Job,
    hooks: &Hooks,
    cancelled: &AtomicBool,
    slot: &Arc<Mutex<Option<Child>>>,
    progress: &mut f64,
    develop: &Develop<'_>,
) -> Ran {
    let spawned = contained_command(ffmpeg)
        .args(args)
        .stdin(Stdio::piped())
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
        &json!({ "media": job.media, "encoder": recipe.name(), "pid": spawned.id(), "camera_raw": true }),
    );
    let stdin = spawned.stdin.take();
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
    let total = develop.frames.max(1);
    let fed = std::thread::scope(|scope| {
        // What the feeder gives where it stopped: why, and whether ffmpeg ended within `ENDING`
        // of a frame that could not be written to it.
        let feeder = scope.spawn(move || {
            let Some(mut stdin) = stdin else {
                return Err((
                    "ffmpeg has no input to write the frames to".to_owned(),
                    false,
                ));
            };
            let fed = develop.feed(&mut stdin, cancelled);
            // Its input ends: ffmpeg writes what it has, and ends.
            drop(stdin);
            // What ffmpeg would make of fewer frames is no proxy.
            match fed {
                Ok(()) => Ok(()),
                // It is given a while to end by itself, as one that ended first (and so could
                // not be written to) has, and is killed where it has not ended by then.
                Err(Unfed::Writing(message)) => Err((message, ended_within(slot, ENDING))),
                // It is killed at once: whatever it says once its input ends is not why.
                Err(Unfed::Developing(message)) => {
                    if let Some(child) = lock(slot).as_mut() {
                        let _ = child.kill();
                    }
                    Err((message, false))
                }
            }
        });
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
        let fed = feeder.join().unwrap_or_else(|_| {
            Err((
                "the frames of the camera raw could not be developed".to_owned(),
                false,
            ))
        });
        fed.map(|()| frames)
    });
    let status = lock(slot).take().map(|mut child| child.wait());
    let stuck = watchdog.stop();
    let said = errors
        .and_then(|thread| thread.join().ok())
        .unwrap_or_default();
    if stuck {
        return Ran::Stuck;
    }
    let failed =
        |status: ExitStatus| Ran::Failed(format!("ffmpeg ended with {status}: {}", cause(&said)));
    let frames = match fed {
        Ok(frames) => frames,
        Err((message, ended)) => {
            // An ffmpeg that a frame could not be written to, and that ended by itself, and
            // failed, saying why, ended before the frame could be written to it: why it failed is
            // why the frame could not be (as where its encoder could not be opened, which is then
            // remembered of the encoder).
            return match status {
                Some(Ok(status)) if ended && !status.success() && !said.trim().is_empty() => {
                    failed(status)
                }
                _ => Ran::Failed(message),
            };
        }
    };
    match status {
        Some(Ok(status)) if status.success() => Ran::Wrote(frames),
        Some(Ok(status)) => failed(status),
        Some(Err(error)) => Ran::Failed(format!("ffmpeg cannot be waited for: {error}")),
        None => Ran::Failed("ffmpeg was lost".into()),
    }
}

/// How long `ffmpeg` is given to end by itself once a frame of a proxy of camera raw cannot be
/// written to it, before it is killed: one that ended first, as where its encoder could not be
/// opened, has ended by then.
const ENDING: Duration = Duration::from_secs(2);

/// Whether the `ffmpeg` in `slot` has ended within `within`, by itself or killed by another (as a
/// proxy that is stopped, or the watchdog, kills it); false where `slot` holds none. One that has
/// not ended by then, or that cannot be asked whether it has, is killed, and has not ended.
fn ended_within(slot: &Mutex<Option<Child>>, within: Duration) -> bool {
    let until = Instant::now() + within;
    loop {
        {
            let mut slot = lock(slot);
            let Some(child) = slot.as_mut() else {
                return false;
            };
            match child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < until => {}
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    return false;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
#[path = "raw_tests.rs"]
mod tests;
