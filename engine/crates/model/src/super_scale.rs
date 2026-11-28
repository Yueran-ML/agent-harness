//! Super Scale (Reference Manual 20, pp. 149, 428–429, 447–448): the picture of media made 2, 3
//! or 4 times as large by a model, with more pixels, not only larger ones. Media sets its own
//! ([`SuperScale`], in [`crate::ai::MediaAi`]); the project's Output Scaling gives one to every
//! media that sets none ([`OutputSuperScale`]), Auto choosing the factor by the timelines that
//! the media is cut into. What a model made of media is a file of its own that the engine reads
//! in its place, as it reads a proxy, and records in the media ([`Scaled`]).
//!
//! The model crate has no hash: the digest of what a scaled file is made by, and whether the
//! file of media is that of the Super Scale in force, are the server's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ai::{chars_within, is_false, is_hex, range, within, DIGEST_DIGITS};
use crate::ops::OpError;
use crate::project::{Id, Media, Project};

/// Sharpness or Noise Reduction at Low.
pub const LOW: f64 = 0.0;

/// Sharpness or Noise Reduction at Medium, as a new Super Scale has them.
pub const MEDIUM: f64 = 0.5;

/// Sharpness or Noise Reduction at High.
pub const HIGH: f64 = 1.0;

/// The hexadecimal digits of the digest of what made a scaled file.
pub const SETTINGS_DIGITS: usize = 32;

/// The most characters of the codec of a scaled file.
pub const LONGEST_CODEC: usize = 32;

/// Super Scale of media (pp. 428–429, 447–448).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuperScale {
    /// 2, 3 or 4.
    pub factor: u8,
    /// 2-3-4x Enhanced: Sharpness and Noise Reduction are continuous.
    #[serde(default, skip_serializing_if = "is_false")]
    pub enhanced: bool,
    /// 0..=1; without Enhanced one of 0 (Low), 0.5 (Medium), 1 (High). Medium for a new one.
    pub sharpness: f64,
    /// Noise Reduction: 0..=1, as `sharpness`.
    pub noise: f64,
}

/// The file that Super Scale made of media, as `Proxy` records a proxy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scaled {
    /// Absolute, under `<project>/generated/` (where, the server checks, as it checks a proxy's).
    pub path: String,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// `prores`.
    pub codec: String,
    /// The digest of the identity of the media it was made of.
    pub digest_of_source: String,
    /// 32 lowercase hex: the digest of what made it (`settings_digest`).
    pub settings: String,
}

/// Output Scaling's Super Scale of the project: of every media whose own is none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSuperScale {
    /// The factor, or Auto.
    pub mode: OutputScale,
    /// 2-3-4x Enhanced, as [`SuperScale::enhanced`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub enhanced: bool,
    /// As [`SuperScale::sharpness`].
    pub sharpness: f64,
    /// As [`SuperScale::noise`].
    pub noise: f64,
}

/// The factor of Output Scaling's Super Scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputScale {
    /// Twice as large.
    X2,
    /// Three times as large.
    X3,
    /// Four times as large.
    X4,
    /// The least factor at which the media is as large as the largest timeline it is cut into,
    /// where it is at most half its width and height ([`in_force`]).
    Auto,
}

impl SuperScale {
    /// A new Super Scale of `factor`: not Enhanced, its Sharpness and Noise Reduction at Medium.
    #[must_use]
    pub const fn new(factor: u8) -> SuperScale {
        SuperScale {
            factor,
            enhanced: false,
            sharpness: MEDIUM,
            noise: MEDIUM,
        }
    }

    /// Check it: a factor of 2, 3 or 4, and a Sharpness and a Noise Reduction from 0 to 1, each
    /// [`LOW`], [`MEDIUM`] or [`HIGH`] where it is not Enhanced. Whether the media may have it is
    /// [`scalable`].
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `super_scale`.
    pub fn check(&self) -> Result<(), OpError> {
        if (2..=4).contains(&self.factor) && levels_fit(self.enhanced, self.sharpness, self.noise) {
            Ok(())
        } else {
            Err(range("super_scale"))
        }
    }
}

impl OutputSuperScale {
    /// Check it: a Sharpness and a Noise Reduction as [`SuperScale::check`] has them.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `super_scale`.
    pub fn check(&self) -> Result<(), OpError> {
        if levels_fit(self.enhanced, self.sharpness, self.noise) {
            Ok(())
        } else {
            Err(range("super_scale"))
        }
    }
}

impl Scaled {
    /// Check it: an absolute path (`C:\…`, `C:/…`, `\\server\…` or `/…`, with no NUL), a width
    /// and a height above 0, a codec of 1 to [`LONGEST_CODEC`] characters, the digest of the
    /// identity of its source of 64 lowercase hexadecimal digits and that of what made it of
    /// [`SETTINGS_DIGITS`]. Where the file is, the server checks, as it checks a proxy's.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `scaled`.
    pub fn check(&self) -> Result<(), OpError> {
        let fits = absolute(&self.path)
            && self.width > 0
            && self.height > 0
            && chars_within(&self.codec, 1, LONGEST_CODEC)
            && is_hex(&self.digest_of_source, DIGEST_DIGITS)
            && is_hex(&self.settings, SETTINGS_DIGITS);
        if fits {
            Ok(())
        } else {
            Err(range("scaled"))
        }
    }
}

/// Whether media may have a Super Scale of its own: it has a picture that moves (it is not a
/// still, nor of sound alone), and it is no camera raw (it sets no `raw` of its own, and no
/// source of camera raw read it: `read_by`).
#[must_use]
pub fn scalable(media: &Media) -> bool {
    let moving = media.facts.video.as_ref().is_some_and(|video| !video.still);
    moving && media.raw.is_none() && media.read_by.is_none()
}

/// The Super Scale in force for `media`: its own, else the project's. Auto takes, of the largest
/// timeline (by area) that holds a clip of the media, the least factor of 2, 3, 4 at which the
/// media is as wide and as high as that timeline, where the media is at most half its width and
/// half its height; else none. A still, a title or media of sound alone has none.
///
/// A timeline holds a clip of the media where one of its tracks of picture has a clip cut from
/// it, on or off; of timelines of the same area, the first in the project's order. The media is
/// measured upright (turned by a quarter, its width is its height). Where even 4 does not make
/// it as large as the timeline, 4 is taken: it is the most that Super Scale does. Media of
/// camera raw has none either, as its own is refused ([`scalable`]). The pass over the clips is
/// made only where Auto asks for it.
#[must_use]
pub fn in_force(project: &Project, media: &Media) -> Option<SuperScale> {
    scale_with(project, media, || largest_holding(project, &media.id))
}

/// `in_force` of every media of the project that has one, by media id, in one pass over the
/// clips of every timeline (what the cache's key and the fill read: never `in_force` per clip).
///
/// The pass over the clips is made only where the project's Output Scaling is Auto.
#[must_use]
pub fn in_force_all(project: &Project) -> BTreeMap<Id, SuperScale> {
    let auto = project
        .ai
        .output_super_scale
        .as_ref()
        .is_some_and(|output| output.mode == OutputScale::Auto);
    let largest = if auto {
        largest_of_each(project)
    } else {
        BTreeMap::new()
    };
    project
        .media
        .iter()
        .filter_map(|media| {
            let scale = scale_with(project, media, || largest.get(media.id.as_str()).copied())?;
            Some((media.id.clone(), scale))
        })
        .collect()
}

/// Whether a Sharpness and a Noise Reduction may be those of a Super Scale that is `enhanced`
/// or not: each from 0 to 1, and each [`LOW`], [`MEDIUM`] or [`HIGH`] where it is not.
fn levels_fit(enhanced: bool, sharpness: f64, noise: f64) -> bool {
    let fits = |value: f64| within(value, LOW, HIGH) && (enhanced || is_level(value));
    fits(sharpness) && fits(noise)
}

/// Whether `value` is Low, Medium or High.
#[allow(
    clippy::float_cmp,
    reason = "Low, Medium and High are kept exactly as 0, 0.5 and 1"
)]
fn is_level(value: f64) -> bool {
    value == LOW || value == MEDIUM || value == HIGH
}

/// Whether a path is absolute on Windows or on Unix, whichever this is: `C:\…` or `C:/…`,
/// `\\server\…`, or `/…`; and holds no NUL, which no system takes.
fn absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let rooted = path.starts_with('/') || path.starts_with(r"\\");
    !path.contains('\0') && (drive || rooted)
}

/// The Super Scale in force for `media` ([`in_force`]), the width and the height of the largest
/// timeline that holds a clip of it asked of `largest` only where Auto needs them.
fn scale_with(
    project: &Project,
    media: &Media,
    largest: impl FnOnce() -> Option<(u32, u32)>,
) -> Option<SuperScale> {
    let picture = upright_size(media)?;
    if let Some(own) = &media.ai.super_scale {
        return Some(own.clone());
    }
    let output = project.ai.output_super_scale.as_ref()?;
    let factor = match output.mode {
        OutputScale::X2 => 2,
        OutputScale::X3 => 3,
        OutputScale::X4 => 4,
        OutputScale::Auto => auto_factor(picture, largest()?)?,
    };
    Some(SuperScale {
        factor,
        enhanced: output.enhanced,
        sharpness: output.sharpness,
        noise: output.noise,
    })
}

/// The width and the height of the upright picture of media that Super Scale may make larger
/// ([`scalable`]): none of a still, of sound alone, of camera raw, or of a picture of no pixels.
fn upright_size(media: &Media) -> Option<(u32, u32)> {
    if !scalable(media) {
        return None;
    }
    let video = media.facts.video.as_ref()?;
    if video.width == 0 || video.height == 0 {
        return None;
    }
    Some(if video.rotation.rem_euclid(180) == 90 {
        (video.height, video.width)
    } else {
        (video.width, video.height)
    })
}

/// The factor that Auto takes for an upright picture of `media` (width and height) shown on a
/// timeline of `timeline`: none where the picture is more than half as wide or half as high as
/// the timeline; else the least of 2 and 3 at which it is as wide and as high as the timeline,
/// and 4 where neither is.
fn auto_factor(media: (u32, u32), timeline: (u32, u32)) -> Option<u8> {
    let (width, height) = (u64::from(media.0), u64::from(media.1));
    let (wide, high) = (u64::from(timeline.0), u64::from(timeline.1));
    if 2 * width > wide || 2 * height > high {
        return None;
    }
    let reaches =
        |factor: u8| width * u64::from(factor) >= wide && height * u64::from(factor) >= high;
    Some(
        [2, 3]
            .into_iter()
            .find(|&factor| reaches(factor))
            .unwrap_or(4),
    )
}

/// Whether `track` is one of picture with a clip cut from the media `media`.
fn holds(track: &crate::project::Track, media: &str) -> bool {
    track.kind == crate::project::TrackKind::Video
        && track
            .clips
            .iter()
            .any(|clip| clip.media().is_some_and(|id| id == media))
}

/// The width and the height of the largest timeline (by area) of `project` that holds a clip of
/// the media `media`, the first of the largest in the project's order; none where none does.
fn largest_holding(project: &Project, media: &str) -> Option<(u32, u32)> {
    let mut largest: Option<(u64, (u32, u32))> = None;
    for timeline in &project.timelines {
        if !timeline.tracks.iter().any(|track| holds(track, media)) {
            continue;
        }
        let area = u64::from(timeline.width) * u64::from(timeline.height);
        if largest.is_none_or(|(most, _)| area > most) {
            largest = Some((area, (timeline.width, timeline.height)));
        }
    }
    largest.map(|(_, size)| size)
}

/// For each media that a timeline of `project` holds a clip of, the width and the height of the
/// largest such timeline, as [`largest_holding`] finds it: of one pass over the clips of every
/// timeline.
fn largest_of_each(project: &Project) -> BTreeMap<&str, (u32, u32)> {
    let mut largest: BTreeMap<&str, (u64, (u32, u32))> = BTreeMap::new();
    for timeline in &project.timelines {
        let area = u64::from(timeline.width) * u64::from(timeline.height);
        let size = (timeline.width, timeline.height);
        let tracks = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == crate::project::TrackKind::Video);
        for clip in tracks.flat_map(|track| &track.clips) {
            let Some(media) = clip.media() else {
                continue;
            };
            let entry = largest.entry(media.as_str()).or_insert((area, size));
            // Only a larger timeline takes the place of the first of its area that was met.
            if area > entry.0 {
                *entry = (area, size);
            }
        }
    }
    largest
        .into_iter()
        .map(|(media, (_, size))| (media, size))
        .collect()
}
