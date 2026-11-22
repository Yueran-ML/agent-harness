//! Multicam clips (Reference Manual 20, pp. 890–899). A multicam clip is a timeline of the
//! project that says it is one: a stack of angles, one on a track each, laid against each other
//! where they were synced (p. 895, "a vertical stack of superimposed angles, one per track"). A
//! clip of another timeline that is cut from it (`Source::Nested`) shows the angle of the track
//! that it names; switching the angle is giving the clip another of its tracks.
//!
//! A timeline says it is one by [`Multicam`]: its angles in the order that they are shown, each
//! a name and the track of its picture and of its sound; how they were synced; and the bin of
//! the media pool that it is kept in, as `DaVinci Resolve` keeps a multicam clip among media
//! (p. 891). It is written only on a timeline that is one, so a project without one is written
//! as it was before there were any.
//!
//! One level only: a clip is cut from a track of a multicam clip and of no other timeline, and
//! the tracks of a multicam clip hold no clip of another timeline. The operations refuse
//! anything else ([`crate::ops::OpError::OneLevel`]).

pub mod make;

use serde::{Deserialize, Serialize};

use crate::project::{present, Id, Timeline};

pub use make::{make, AngleNames, Laid, MakeMulticam};

/// The most characters of the name of an angle.
pub const LONGEST_ANGLE_NAME: usize = 255;

/// The most angles of a multicam clip.
pub const MOST_ANGLES: usize = 64;

/// What makes a timeline a multicam clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Multicam {
    /// Its angles, in the order that they are shown in: at least one, at most
    /// [`MOST_ANGLES`]. No track is the track of two of them.
    pub angles: Vec<Angle>,
    /// How its angles were laid against each other when it was made.
    pub sync: SyncBy,
    /// The bin of the media pool that it is kept in, or none at the root.
    #[serde(deserialize_with = "present")]
    pub bin: Option<Id>,
}

/// An angle of a multicam clip: what one camera saw, or one recorder heard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Angle {
    /// The name that it is shown by, from 1 to [`LONGEST_ANGLE_NAME`] characters.
    pub name: String,
    /// The track of picture of the timeline that it is seen on, if it has picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<Id>,
    /// The track of sound of the timeline that it is heard on, if it has sound. An angle has
    /// a track of picture, or of sound, or both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<Id>,
}

/// How the angles of a multicam clip are laid against each other (the Angle Sync of the
/// dialog, p. 891).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncBy {
    /// Where the timecodes of their first frames say.
    Timecode,
    /// By their marks in: the mark in of each is at one frame.
    In,
    /// By their marks out.
    Out,
    /// By the shape of their sound.
    Sound,
}

impl SyncBy {
    /// How it is written.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Timecode => "timecode",
            Self::In => "in",
            Self::Out => "out",
            Self::Sound => "sound",
        }
    }
}

impl Multicam {
    /// The angle whose picture or sound is on `track`, by its place among them.
    #[must_use]
    pub fn angle_of(&self, track: &str) -> Option<usize> {
        self.angles.iter().position(|angle| {
            angle.video.as_deref() == Some(track) || angle.audio.as_deref() == Some(track)
        })
    }

    /// Whether `track` is the track of an angle.
    #[must_use]
    pub fn names(&self, track: &str) -> bool {
        self.angle_of(track).is_some()
    }
}

/// The multicam clip that `timeline` is, if it is one.
#[must_use]
pub fn of(timeline: &Timeline) -> Option<&Multicam> {
    timeline.multicam.as_ref()
}
