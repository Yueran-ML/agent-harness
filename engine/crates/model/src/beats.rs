//! The beats of media (the Beat Detector): where its beats and its downbeats are, which the Edit
//! page snaps to. The project names them by the digest of an analysis ([`BeatsRef`], in
//! [`crate::ai::MediaAi`]), with their tempo and meter; the times are the compact JSON of a
//! [`Beats`] in the project's pixel store, in media time: microseconds from the media's origin.

use serde::{Deserialize, Serialize};

use crate::ai::{analysis_bytes, analysis_of, chars_within, is_hex, range, within, DIGEST_DIGITS};
use crate::ops::OpError;

/// The version of the beats that the engine writes and reads.
pub const BEATS_VERSION: u32 = 1;

/// The slowest tempo of beats, in beats a minute.
pub const LEAST_BPM: f64 = 20.0;

/// The fastest tempo of beats, in beats a minute.
pub const MOST_BPM: f64 = 300.0;

/// The most characters of what found beats.
pub const LONGEST_MODEL: usize = 64;

/// The kind of beats, as their JSON says it.
const KIND: &str = "beats";

/// The beats of media as the project names them: the analysis holds the times.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeatsRef {
    /// The digest of a [`Beats`] analysis: 64 lowercase hexadecimal digits.
    pub digest: String,
    /// The tempo, in beats a minute: from [`LEAST_BPM`] to [`MOST_BPM`].
    pub bpm: f64,
    /// The beats of a bar: 3 or 4; 0 where it was not told.
    pub meter: u8,
    /// What found them: `beat_this/1` or `dsp/1`.
    pub model: String,
}

impl BeatsRef {
    /// Check it: a digest of 64 lowercase hexadecimal digits, a tempo from [`LEAST_BPM`] to
    /// [`MOST_BPM`], a meter of 0, 3 or 4, and what found them of 1 to [`LONGEST_MODEL`]
    /// characters.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `beats`.
    pub fn check(&self) -> Result<(), OpError> {
        let fits = is_hex(&self.digest, DIGEST_DIGITS)
            && within(self.bpm, LEAST_BPM, MOST_BPM)
            && matches!(self.meter, 0 | 3 | 4)
            && chars_within(&self.model, 1, LONGEST_MODEL);
        if fits {
            Ok(())
        } else {
            Err(range(KIND))
        }
    }
}

/// The beats of media, as the pixel store keeps them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::struct_field_names,
    reason = "`beats_us` is the field as it is written: the times of the beats in microseconds"
)]
pub struct Beats {
    /// Its version, [`BEATS_VERSION`].
    pub version: u32,
    /// `beats`.
    pub kind: String,
    /// The digest of the identity of the media.
    pub media: String,
    /// Where each beat is, in media time, in order.
    pub beats_us: Vec<i64>,
    /// The beats that are downbeats, as indices into `beats_us`.
    pub downbeats: Vec<u32>,
}

impl Beats {
    /// The compact JSON that is stored, keys in the order of the fields: its bytes are what is
    /// hashed.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        analysis_bytes(self)
    }

    /// Beats read from the JSON that is stored.
    ///
    /// # Errors
    /// A message where the bytes are not the JSON of an analysis, are that of another kind, of
    /// another version than [`BEATS_VERSION`], or not that of beats.
    pub fn from_bytes(bytes: &[u8]) -> Result<Beats, String> {
        analysis_of(bytes, KIND, BEATS_VERSION)
    }
}
