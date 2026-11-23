//! The settings of the developing of camera raw, as a project keeps them.
//!
//! A file of camera raw is developed as it is read, by a source that says itself what may be
//! set of its developing (its white balance, its exposure, its ISO, its gamut and its gamma):
//! the model knows no setting by its name. [`CameraRaw`] is values by the ids that a source gives
//! its settings; a setting that is not among them is developed as the file, and its sidecar, say.
//!
//! They are kept at three places, and the settings in force of a clip of a timeline are, setting
//! by setting, the first that says one ([`in_force`]):
//!
//! 1. the clip of the timeline ([`crate::project::Clip::raw`]), as `DaVinci Resolve` keeps them
//!    (Reference Manual 20, p. 3053: they follow the grade of a clip);
//! 2. the media that it is cut from ([`crate::project::Media::raw`]), for every clip of it;
//! 3. the project ([`crate::project::Project::raw`]), for every file that a source reads, by
//!    the id of that source.
//!
//! Each is written only where something is set, so that a project that sets nothing of camera
//! raw is written as it was before there were any.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::project::{Clip, Media, Project};

/// The most settings that are kept at one place.
pub const MOST_SETTINGS: usize = 256;

/// The most characters of the id of a setting, or of the id of a source.
pub const LONGEST_ID: usize = 64;

/// The most characters of a choice.
pub const LONGEST_CHOICE: usize = 256;

/// The value of a setting of the developing of camera raw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RawValue {
    /// On or off.
    Toggle(bool),
    /// A number, whole or not; finite.
    Number(f64),
    /// One of the choices of a list, by its value.
    Choice(String),
}

impl RawValue {
    /// Whether it may be kept: a number that is finite, a choice of 1 to [`LONGEST_CHOICE`]
    /// characters.
    #[must_use]
    pub fn valid(&self) -> bool {
        match self {
            Self::Toggle(_) => true,
            Self::Number(number) => number.is_finite(),
            Self::Choice(choice) => (1..=LONGEST_CHOICE).contains(&choice.chars().count()),
        }
    }
}

/// Whether `id` may name a setting or a source: 1 to [`LONGEST_ID`] of `a`–`z`, `0`–`9`, `_` and
/// `-`.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    (1..=LONGEST_ID).contains(&id.len())
        && id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

/// Settings of the developing of camera raw: values by the ids of the settings of a source. One
/// that is not there is not set here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CameraRaw(pub BTreeMap<String, RawValue>);

impl CameraRaw {
    /// Whether nothing is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether they may be kept: no more than [`MOST_SETTINGS`], each by an id that may name a
    /// setting ([`valid_id`]) and of a value that may be kept ([`RawValue::valid`]).
    #[must_use]
    pub fn valid(&self) -> bool {
        self.0.len() <= MOST_SETTINGS
            && self
                .0
                .iter()
                .all(|(id, value)| valid_id(id) && value.valid())
    }

    /// Put the settings of `over` over these: each that it sets takes the place of the one here.
    pub fn lay(&mut self, over: &CameraRaw) {
        for (id, value) in &over.0 {
            self.0.insert(id.clone(), value.clone());
        }
    }
}

/// Where a setting in force was set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RawLevel {
    /// On the clip of the timeline.
    Clip,
    /// On the media.
    Media,
    /// In the project, for the source that reads the file.
    Project,
}

/// The settings in force of the developing of `media` as `clip` shows it, read by the source
/// `source`: setting by setting, what the clip sets, else what the media sets, else what the
/// project sets for that source. With no clip (the media itself, as the source monitor shows
/// it), what the media sets over what the project does. A setting that none sets is not there,
/// and is developed as the file says.
#[must_use]
pub fn in_force(project: &Project, media: &Media, clip: Option<&Clip>, source: &str) -> CameraRaw {
    let mut settings = project.raw.get(source).cloned().unwrap_or_default();
    if let Some(of_media) = &media.raw {
        settings.lay(of_media);
    }
    if let Some(of_clip) = clip.and_then(|clip| clip.raw.as_ref()) {
        settings.lay(of_clip);
    }
    settings
}

/// Where each setting in force was set ([`in_force`]), by its id.
#[must_use]
pub fn levels(
    project: &Project,
    media: &Media,
    clip: Option<&Clip>,
    source: &str,
) -> BTreeMap<String, RawLevel> {
    let mut levels = BTreeMap::new();
    let places = [
        (project.raw.get(source), RawLevel::Project),
        (media.raw.as_ref(), RawLevel::Media),
        (clip.and_then(|clip| clip.raw.as_ref()), RawLevel::Clip),
    ];
    for (settings, level) in places {
        if let Some(settings) = settings {
            for id in settings.0.keys() {
                levels.insert(id.clone(), level);
            }
        }
    }
    levels
}

/// The clip of `id` of a project, on whatever timeline it is.
#[must_use]
pub fn clip_of<'a>(project: &'a Project, id: &str) -> Option<&'a Clip> {
    project
        .timelines
        .iter()
        .flat_map(|timeline| &timeline.tracks)
        .flat_map(|track| &track.clips)
        .find(|clip| clip.id == id)
        .map(|clip| &**clip)
}
