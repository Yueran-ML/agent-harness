//! The class of the sound of media (Audio Classification, Reference Manual 20, p. 413): its
//! category, Dialogue, Effect, Music, Silence or none, and the labels of what is heard in it, as
//! a model told them, as its level alone told them, or as a person set them by hand.

use serde::{Deserialize, Serialize};

use crate::ai::{chars_within, once, range};
use crate::ops::OpError;

/// The most labels of a class.
pub const MOST_LABELS: usize = 5;

/// The most characters of a label.
pub const LONGEST_LABEL: usize = 100;

/// The most characters of what told a class.
pub const LONGEST_MODEL: usize = 64;

/// What told a class that a person set by hand (p. 413: "modify or change any metadata … in case
/// the computer had miscategorized it").
pub const MANUAL: &str = "manual";

/// The class of the sound of media.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundClass {
    /// Its category.
    pub category: SoundCategory,
    /// Up to [`MOST_LABELS`] `AudioSet` display names (`Siren`, `Dog`), highest first: the
    /// subcategories of p. 413.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// `yamnet/1`, `level/1` where it was told by the level alone, or [`MANUAL`] where a user set
    /// it by hand.
    pub model: String,
}

/// The category of the sound of media.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundCategory {
    /// Speech.
    Dialogue,
    /// Sound effects.
    Effect,
    /// Music.
    Music,
    /// Nothing heard.
    Silence,
    /// None of these.
    Uncategorized,
}

impl SoundClass {
    /// Check it: at most [`MOST_LABELS`] labels, each of 1 to [`LONGEST_LABEL`] characters and
    /// each once, and what told it of 1 to [`LONGEST_MODEL`] characters.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `sound_class`.
    pub fn check(&self) -> Result<(), OpError> {
        let fits = self.labels.len() <= MOST_LABELS
            && self
                .labels
                .iter()
                .all(|label| chars_within(label, 1, LONGEST_LABEL))
            && once(&self.labels)
            && chars_within(&self.model, 1, LONGEST_MODEL);
        if fits {
            Ok(())
        } else {
            Err(range("sound_class"))
        }
    }
}
