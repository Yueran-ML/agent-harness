//! What a person writes of media in the Media Pool: the camera that shot it, its angle, and its
//! scene, shot and take (the Shot & Scene group of the Metadata Editor of `DaVinci Resolve`,
//! Reference Manual 20). Each is a line of text or nothing. A multicam clip names its angles by
//! them and tells the clips of one camera by them; until then they are shown, sorted and found.
//!
//! None is written where it is not set, and the whole is left out of media that has none, so
//! that a project that does not use them is written as it was before they were.

use serde::{Deserialize, Serialize};

use crate::ops::{Op, OpError};
use crate::project::{Id, Media, Project};

/// The most characters of one of the fields.
pub const LONGEST_FIELD: usize = 255;

/// The names of the fields, in the order that they are shown in: the name of each is its key
/// in JSON and the `what` of the error that refuses a value of it.
pub const FIELDS: [&str; 5] = ["camera", "angle", "scene", "shot", "take"];

/// The fields of media that a person writes. A field that is set has from 1 to
/// [`LONGEST_FIELD`] characters.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slate {
    /// The camera that shot it (`Camera #`): `A`, `B`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    /// The angle that it was shot from: `Wide`, `2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<String>,
    /// Its scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// Its shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<String>,
    /// Its take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<String>,
}

impl Slate {
    /// Whether no field is set: such is not written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields().iter().all(|(_, value)| value.is_none())
    }

    /// Each field by its name, in the order of [`FIELDS`].
    #[must_use]
    pub fn fields(&self) -> [(&'static str, Option<&str>); 5] {
        [
            ("camera", self.camera.as_deref()),
            ("angle", self.angle.as_deref()),
            ("scene", self.scene.as_deref()),
            ("shot", self.shot.as_deref()),
            ("take", self.take.as_deref()),
        ]
    }
}

/// What `set_media_slate` sets: each field that is given, to a text or to none.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(crate) struct Change {
    pub camera: Option<Option<String>>,
    pub angle: Option<Option<String>>,
    pub scene: Option<Option<String>>,
    pub shot: Option<Option<String>>,
    pub take: Option<Option<String>>,
}

/// Check the fields of media: each that is set has from 1 to [`LONGEST_FIELD`] characters.
///
/// # Errors
/// [`OpError::OutOfRange`] with the name of the first field that is empty or too long.
pub fn check(media: &Media) -> Result<(), OpError> {
    for (what, value) in media.slate.fields() {
        if value.is_some_and(|text| !(1..=LONGEST_FIELD).contains(&text.chars().count())) {
            return Err(OpError::OutOfRange { what });
        }
    }
    Ok(())
}

/// Put `value` in `field` if it is given, and give back what was there, so that the inverse
/// sets only what the operation set.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
fn swap(field: &mut Option<String>, value: Option<Option<String>>) -> Option<Option<String>> {
    value.map(|value| std::mem::replace(field, value))
}

/// Set the fields of media that are given. The inverse sets the same fields to what they were.
pub(crate) fn set(project: &mut Project, id: &Id, change: Change) -> Result<Op, OpError> {
    let at = project
        .media
        .iter()
        .position(|media| media.id == *id)
        .ok_or_else(|| OpError::Missing {
            what: "media",
            id: id.clone(),
        })?;
    let mut media = project.media[at].clone();
    let fields = &mut media.slate;
    let inverse = Op::SetMediaSlate {
        id: id.clone(),
        camera: swap(&mut fields.camera, change.camera),
        angle: swap(&mut fields.angle, change.angle),
        scene: swap(&mut fields.scene, change.scene),
        shot: swap(&mut fields.shot, change.shot),
        take: swap(&mut fields.take, change.take),
    };
    check(&media)?;
    project.media[at] = media;
    Ok(inverse)
}
