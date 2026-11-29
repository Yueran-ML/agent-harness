//! Camera raw in the pool of readers ([`super::sources::Sources`]): a file that a source of
//! camera raw claims ([`columbina_media::raw`]) is opened through that source and never by
//! libav, by the same pool that holds the decoders of every other file.
//!
//! A clip of camera raw is opened once for all who read it (its frames may be asked for from
//! several threads at once, and each is a key frame), and a frame of it is developed as it is
//! read: at a tier, with the settings in force. A developed frame is kept by its [`Key`]: its
//! media, the number of the frame, the tier, the pixels and the settings that it was developed
//! with. So a change of the settings, or of the tier, never gives a frame that was developed
//! otherwise; and what is shown smaller than the clip asks for a tier that is cheaper to
//! develop ([`columbina_media::raw::RawFacts::tier_for`]).
//!
//! The settings in force are those of the model ([`columbina_model::raw::in_force`]): of the
//! clip of the timeline, over those of its media, over those of the project for the source
//! that reads the file. Only those that the source describes for the clip, with values that
//! it takes, are sent to it.
//!
//! A file whose plugin cannot be used is refused by the name of that plugin
//! ([`MediaError::NeedsPlugin`]); one whose plugin fails, by what the plugin failed with
//! ([`MediaError::Plugin`]): after the time that the host of plugins lets a request take, and
//! no later. Neither is ever shown as a picture of nothing. Why the picture of media could not
//! be read is kept ([`unavailable`]) until it is read again, for whoever tells a client what
//! cannot be shown ([`crate::raw_state`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use columbina_media::raw::{
    self, RawClip, RawPixels, RawRequest, RawSettings, RawSource, Registry, Route, SettingSpec,
    SettingValue, Tier,
};
use columbina_media::{MediaError, NativePicture};
use columbina_model::raw::{CameraRaw, RawValue};
use columbina_model::{Identity, Media, Project, Time};

use super::sources::{Provenance, Read};
use crate::transport::Source;

/// The most clips of camera raw that a pool keeps open.
const MOST_OPEN: usize = 12;

/// The most developed frames that a pool keeps.
const MOST_KEPT: usize = 24;

/// The most bytes of developed frames that a pool keeps, beyond the frame that was read last:
/// a frame of 6K in 16 bits is about 170 MiB.
const MOST_KEPT_BYTES: usize = 768 * 1024 * 1024;

/// What a developed frame is kept by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The media.
    pub media: String,
    /// What its file was when it was taken in.
    pub identity: Identity,
    /// The number of the frame, from 0.
    pub frame: i64,
    /// The tier that it was developed at.
    pub tier: Tier,
    /// The pixels that it was developed in.
    pub pixels: RawPixels,
    /// The settings that it was developed with, as the text that two settings share only if
    /// they are the same ([`RawSettings::key`]).
    pub settings: String,
    /// Whether it was developed for a render ([`RawRequest::best`]).
    pub best: bool,
}

/// What is told of a picture that was developed from camera raw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawRead {
    /// The tier that it was developed at.
    pub tier: Tier,
    /// The tiers of its clip, each with the width and the height of a frame of it, the largest
    /// first.
    pub sizes: Arc<Vec<(Tier, u32, u32)>>,
}

impl RawRead {
    /// Whether it is what would be developed for a picture shown at `shown`: of the tier that
    /// such a picture asks for.
    #[must_use]
    pub fn fits(&self, shown: Option<(u32, u32)>) -> bool {
        tier_of(&self.sizes, shown) == self.tier
    }
}

/// The tier that a picture shown at `shown` pixels is developed at: the smallest whose frames
/// are at least that wide and that high; the whole size where it is not said how large it is
/// shown, as for an export, or where no tier is that large.
#[must_use]
pub fn tier_of(sizes: &[(Tier, u32, u32)], shown: Option<(u32, u32)>) -> Tier {
    let Some((width, height)) = shown else {
        return Tier::Full;
    };
    sizes
        .iter()
        .rev()
        .find(|&&(_, wide, high)| wide >= width && high >= height)
        .map_or(Tier::Full, |&(tier, _, _)| tier)
}

/// The settings of the model as they are sent to a source: each that the source describes for
/// the clip (`specs`) with a value that it takes. What the source does not describe, or would
/// not take, is left out, and is developed as the file says.
#[must_use]
pub fn sent(settings: &CameraRaw, specs: &[SettingSpec]) -> RawSettings {
    RawSettings(
        settings
            .0
            .iter()
            .filter_map(|(id, value)| {
                let value = match value {
                    RawValue::Toggle(on) => SettingValue::Toggle(*on),
                    RawValue::Number(number) => SettingValue::Number(*number),
                    RawValue::Choice(choice) => SettingValue::Choice(choice.clone()),
                };
                specs
                    .iter()
                    .find(|spec| spec.id == *id)
                    .filter(|spec| spec.takes(&value))
                    .map(|_| (id.clone(), value))
            })
            .collect(),
    )
}

/// The settings in force of `media` as the clip `clip` of `project` shows it, read by the
/// source `source`; those of the media alone where there is no project.
#[must_use]
pub fn in_force(project: Option<&Project>, media: &Media, clip: &str, source: &str) -> CameraRaw {
    if let Some(project) = project {
        let of_clip = columbina_model::raw::clip_of(project, clip);
        columbina_model::raw::in_force(project, media, of_clip, source)
    } else {
        media.raw.clone().unwrap_or_default()
    }
}

/// Why the picture of media cannot be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    /// The media.
    pub media: String,
    /// `needs_plugin`: the plugin that reads it is not installed, or cannot be used; `plugin`:
    /// the plugin failed (it could not be started, it ended, it did not answer in time).
    pub reason: &'static str,
    /// The id of the plugin.
    pub plugin: String,
    /// What happened, in words.
    pub message: String,
}

impl Unavailable {
    /// What an error says of media that cannot be shown for its plugin; none of any other
    /// error.
    #[must_use]
    pub fn of(media: &str, error: &MediaError) -> Option<Unavailable> {
        match error {
            MediaError::NeedsPlugin { plugin, .. } => Some(Unavailable {
                media: media.to_owned(),
                reason: "needs_plugin",
                plugin: plugin.clone(),
                message: error.to_string(),
            }),
            MediaError::Plugin { plugin, .. } => Some(Unavailable {
                media: media.to_owned(),
                reason: "plugin",
                plugin: plugin.clone(),
                message: error.to_string(),
            }),
            _ => None,
        }
    }
}

/// The refusal of a file whose plugin cannot be used.
pub fn needed(known: raw::KnownRaw, problem: Option<String>) -> MediaError {
    MediaError::NeedsPlugin {
        plugin: known.plugin.to_owned(),
        name: known.plugin_name.to_owned(),
        format: known.format.to_owned(),
        problem,
    }
}

/// Refuse media that is a still where `source`, which reads its file, is that of `CinemaDNG`. A
/// sequence of `CinemaDNG` is never a still, and a DNG taken in as one is read by its codec, as
/// the raw file of a camera ([`columbina_media::raw_still`]): such media is a DNG that an engine
/// which did not read `CinemaDNG` yet took in as a picture of TIFF, and in its place the source
/// would give the first frame of the files that are numbered beside it.
///
/// # Errors
/// It is such media: the refusal of a single DNG ([`columbina_media::cinema_dng::single`]).
pub fn no_still(media: &Media, source: &Arc<dyn RawSource>) -> Result<(), MediaError> {
    let still = media.facts.video.as_ref().is_some_and(|video| video.still);
    if still && source.id() == columbina_media::cinema_dng::ID {
        return Err(columbina_media::cinema_dng::single());
    }
    Ok(())
}

/// A clip of camera raw that is open.
struct Open {
    media: String,
    path: PathBuf,
    identity: Identity,
    /// The source that opened it: another source, as after the plugins were found again, opens
    /// it anew.
    source: Arc<dyn RawSource>,
    clip: Arc<dyn RawClip>,
    used: u64,
}

/// A developed frame that is kept.
struct Kept {
    key: Key,
    picture: Arc<NativePicture>,
    used: u64,
}

#[derive(Default)]
struct State {
    open: Vec<Open>,
    kept: Vec<Kept>,
    clock: u64,
    /// How many frames were developed, and not found kept.
    #[cfg(test)]
    developed: u64,
}

/// Why the picture of each media could not be read when it was last asked for, by any pool of
/// the engine.
fn noted() -> MutexGuard<'static, Vec<Unavailable>> {
    static NOTED: OnceLock<Mutex<Vec<Unavailable>>> = OnceLock::new();
    NOTED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Why the picture of each media could not be read for its plugin when it was last asked for,
/// by the monitor or by an export; nothing of media whose picture was then read.
#[must_use]
pub fn unavailable() -> Vec<Unavailable> {
    noted().clone()
}

/// Note whether the picture of media was read, or why not.
fn note(media: &str, result: Result<(), &MediaError>) {
    let mut noted = noted();
    noted.retain(|old| old.media != media);
    if let Some(unavailable) = result.err().and_then(|error| Unavailable::of(media, error)) {
        noted.push(unavailable);
    }
}

/// The clips of camera raw of a pool of readers, and their developed frames.
#[derive(Clone, Default)]
pub struct Raws {
    shared: Arc<Mutex<State>>,
    /// The sources of camera raw that are asked; those of the process where none.
    registry: Option<Arc<Registry>>,
}

/// Whether two sources are the same one.
fn same_source(one: &Arc<dyn RawSource>, other: &Arc<dyn RawSource>) -> bool {
    std::ptr::eq(
        Arc::as_ptr(one).cast::<()>(),
        Arc::as_ptr(other).cast::<()>(),
    )
}

impl Raws {
    /// Clips read by the sources of `registry`, in place of those of the process
    /// ([`raw::shared`]).
    #[cfg(test)]
    #[must_use]
    pub fn of(registry: Arc<Registry>) -> Raws {
        Raws {
            shared: Arc::default(),
            registry: Some(registry),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What reads the file of media: by its name, or by the codec of its picture
    /// ([`Registry::route_of`]: `ProRes` RAW).
    fn route(&self, media: &Media) -> Route {
        if let Some(registry) = &self.registry {
            registry.route_of(media)
        } else {
            raw::shared().route_of(media)
        }
    }

    /// How many frames this pool developed, beside those that it found kept.
    #[cfg(test)]
    #[must_use]
    pub fn developed(&self) -> u64 {
        self.lock().developed
    }

    /// The clip of `media`, open: the one that is kept, or opened now by `source`.
    fn open(
        &self,
        media: &Media,
        source: &Arc<dyn RawSource>,
    ) -> Result<Arc<dyn RawClip>, MediaError> {
        let path = PathBuf::from(&media.path);
        {
            let mut state = self.lock();
            state.clock += 1;
            let clock = state.clock;
            let found = state.open.iter_mut().find(|open| {
                open.media == media.id
                    && open.path == path
                    && open.identity == media.identity
                    && same_source(&open.source, source)
            });
            if let Some(open) = found {
                open.used = clock;
                return Ok(Arc::clone(&open.clip));
            }
        }
        // The file is opened with the pool unlocked: a plugin may take as long as its host
        // lets it, and the others read on meanwhile.
        let clip: Arc<dyn RawClip> = Arc::from(source.open(&path)?);
        let mut state = self.lock();
        state.clock += 1;
        let clock = state.clock;
        // What was open of this media before is of another file, or of another source.
        state.open.retain(|open| open.media != media.id);
        if state.open.len() >= MOST_OPEN {
            let oldest = state
                .open
                .iter()
                .enumerate()
                .min_by_key(|(_, open)| open.used)
                .map(|(at, _)| at);
            if let Some(at) = oldest {
                state.open.remove(at);
            }
        }
        state.open.push(Open {
            media: media.id.clone(),
            path,
            identity: media.identity.clone(),
            source: Arc::clone(source),
            clip: Arc::clone(&clip),
            used: clock,
        });
        Ok(clip)
    }

    /// The frame of a key, if it is kept.
    fn kept(&self, key: &Key) -> Option<Arc<NativePicture>> {
        let mut state = self.lock();
        state.clock += 1;
        let clock = state.clock;
        let kept = state.kept.iter_mut().find(|kept| kept.key == *key)?;
        kept.used = clock;
        Some(Arc::clone(&kept.picture))
    }

    /// Keep a developed frame, and let go of those read longest ago beyond what is kept.
    fn keep(&self, key: Key, picture: &Arc<NativePicture>) {
        let mut state = self.lock();
        state.clock += 1;
        let clock = state.clock;
        #[cfg(test)]
        {
            state.developed += 1;
        }
        state.kept.retain(|kept| kept.key != key);
        state.kept.push(Kept {
            key,
            picture: Arc::clone(picture),
            used: clock,
        });
        loop {
            let bytes: usize = state.kept.iter().map(|kept| kept.picture.bytes()).sum();
            let over = state.kept.len() > MOST_KEPT || bytes > MOST_KEPT_BYTES;
            if !over || state.kept.len() <= 1 {
                break;
            }
            let oldest = state
                .kept
                .iter()
                .enumerate()
                .min_by_key(|(_, kept)| kept.used)
                .map(|(at, _)| at);
            let Some(at) = oldest else {
                break;
            };
            state.kept.remove(at);
        }
    }

    /// The picture of `media` at `tick` of it, as the clip `clip` of `project` shows it,
    /// developed for a picture shown at `shown` pixels (the whole size where none): none where
    /// its file is no camera raw, and is libav's to read.
    ///
    /// # Errors
    /// The plugin that reads the file cannot be used ([`MediaError::NeedsPlugin`]) or failed
    /// ([`MediaError::Plugin`]); the media has no picture, or is a still that is not read
    /// ([`no_still`]); or the frame cannot be developed.
    pub fn picture(
        &self,
        project: Option<&Project>,
        media: &Media,
        clip: &str,
        tick: i64,
        shown: Option<(u32, u32)>,
    ) -> Option<Result<Read, MediaError>> {
        let source = match self.route(media) {
            Route::Libav => return None,
            Route::Needs(known, problem) => {
                let error = needed(known, problem);
                note(&media.id, Err(&error));
                return Some(Err(error));
            }
            Route::Raw(source) => source,
        };
        let result = self.developed_by(&source, project, media, clip, tick, shown);
        note(&media.id, result.as_ref().map(|_| ()));
        Some(result)
    }

    /// Develop the frame, or find it kept.
    fn developed_by(
        &self,
        source: &Arc<dyn RawSource>,
        project: Option<&Project>,
        media: &Media,
        clip: &str,
        tick: i64,
        shown: Option<(u32, u32)>,
    ) -> Result<Read, MediaError> {
        let video = media.facts.video.as_ref().ok_or(MediaError::NoVideo)?;
        no_still(media, source)?;
        let open = self.open(media, source)?;
        let facts = open.facts();
        let frame = if video.still {
            0
        } else {
            columbina_model::span::media_frame(tick, video.rate, media.facts.duration)
        };
        let tier = tier_of(&facts.sizes, shown);
        // What is asked at the whole size without saying how large it is shown is a render,
        // which a source develops at its best (`ProRes` RAW: Menon's demosaic).
        let best = shown.is_none();
        // Words where the clip is developed in them, as a picture encoded for a display or as
        // log is; what colour management asks for (a target, and half floats for linear light)
        // is to be said here when camera raw is given its place in it.
        // `ProRes` RAW is developed in half floats on the card, which is all it is developed in.
        let pixels = if facts.pixels.contains(&RawPixels::Rgba16) {
            RawPixels::Rgba16
        } else {
            *facts.pixels.first().ok_or_else(|| {
                MediaError::Unsupported("the clip is developed in no pixels".into())
            })?
        };
        let settings = sent(
            &in_force(project, media, clip, source.id()),
            &facts.settings,
        );
        let key = Key {
            media: media.id.clone(),
            identity: media.identity.clone(),
            frame,
            tier,
            pixels,
            settings: settings.key(),
            best,
        };
        let picture = if let Some(kept) = self.kept(&key) {
            kept
        } else {
            let developed = open.frame(&RawRequest {
                frame,
                tier,
                pixels,
                settings: &settings,
                target: None,
                cancel: None,
                best,
            })?;
            let picture = Arc::new(developed.picture);
            self.keep(key, &picture);
            picture
        };
        let scale = media.facts.duration.scale;
        Ok(Read {
            exact: true,
            source: Source::Original,
            rotation: video.rotation,
            provenance: Provenance {
                clip: clip.into(),
                media: media.id.clone(),
                identity: media.identity.clone(),
                source: Source::Original,
                proxy_version: 0,
                requested_tick: Time { ticks: tick, scale },
                requested_frame: frame,
                decoded_frame: picture.frame,
                decoded_tick: Time {
                    ticks: video.rate.ticks_of(picture.frame, scale),
                    scale,
                },
            },
            raw: Some(RawRead {
                tier,
                sizes: Arc::new(facts.sizes.clone()),
            }),
            // Camera raw has no Super Scale (video spec §3.6).
            scaled_pending: false,
            picture,
        })
    }
}

#[cfg(test)]
#[path = "camera_raw_tests.rs"]
mod tests;
