//! The transcripts of media and the speakers of a project (Audio Transcription and Speaker
//! Detection, Reference Manual 20, pp. 852–862).
//!
//! The project names the transcript of media by the digest of an analysis ([`TranscriptRef`], in
//! [`crate::ai::MediaAi`]): its words are the compact JSON of a [`Transcript`] in the project's
//! pixel store, read by [`Transcript::from_bytes`] and written by [`Transcript::to_bytes`], whose
//! bytes are what is hashed. The speakers are the project's ([`Speaker`], in
//! [`crate::ai::ProjectAi`]), named once for every transcript; their voice prints are an analysis
//! too ([`VoicePrints`]). Every time here is in media time: microseconds from the media's origin,
//! the start of its first picture for media with a picture, else its first sample.

use serde::{Deserialize, Serialize};

use crate::ai::{
    analysis_bytes, analysis_of, chars_within, check_id, is_false, is_hex, range, DIGEST_DIGITS,
};
use crate::ops::OpError;
use crate::project::Id;

/// The version of the transcripts that the engine writes and reads.
pub const TRANSCRIPT_VERSION: u32 = 1;

/// The version of the voice prints that the engine writes and reads.
pub const VOICES_VERSION: u32 = 1;

/// The model of the voice prints, and its version.
pub const VOICES_MODEL: &str = "campplus_zh_en/1";

/// The least pause between words that is an item of its own, a silence, shown as "(...)": half
/// a second.
pub const SILENCE_US: i64 = 500_000;

/// The most characters of the language of a transcript.
pub const LONGEST_LANGUAGE: usize = 35;

/// The most characters of what made a transcript.
pub const LONGEST_ENGINE: usize = 200;

/// The most characters of the name of a speaker.
pub const LONGEST_NAME: usize = 100;

/// The kind of a transcript, as its JSON says it.
const KIND: &str = "transcript";

/// The kind of voice prints, as their JSON says it.
const VOICES_KIND: &str = "voices";

/// The transcript of media as the project names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptRef {
    /// The SHA-256, 64 lowercase hexadecimal digits, of the transcript's JSON in the pixel store.
    pub digest: String,
    /// The language as a short BCP 47 tag (`zh`, `en`, `yue`), found or asked; empty where
    /// unknown. At most [`LONGEST_LANGUAGE`] characters.
    pub language: String,
    /// What made it: `qwen3` (Qwen3-ASR with the aligner) or `whisper`, with the models'
    /// versions (`qwen3_asr_06b/1+qwen3_aligner_06b/1`), 1 to [`LONGEST_ENGINE`] characters.
    pub engine: String,
    /// The digest of the identity of the media that it was made of (`Identity::digest`): a
    /// transcript of another file is shown as stale (`media.transcript` says `stale: true`).
    pub of: String,
    /// Whether its words were given speakers.
    #[serde(default, skip_serializing_if = "is_false")]
    pub speakers: bool,
}

impl TranscriptRef {
    /// Check it: its `digest` and `of` are 64 lowercase hexadecimal digits, its language has at
    /// most [`LONGEST_LANGUAGE`] characters, and its engine from 1 to [`LONGEST_ENGINE`].
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `transcript`.
    pub fn check(&self) -> Result<(), OpError> {
        let fits = is_hex(&self.digest, DIGEST_DIGITS)
            && is_hex(&self.of, DIGEST_DIGITS)
            && chars_within(&self.language, 0, LONGEST_LANGUAGE)
            && chars_within(&self.engine, 1, LONGEST_ENGINE);
        if fits {
            Ok(())
        } else {
            Err(range(KIND))
        }
    }
}

/// A speaker of the project (p. 852): shown as "Speaker 1", "Speaker 2" until named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speaker {
    /// 1 to 64 characters, unique among the speakers; chosen by whoever adds it (the job gives
    /// `sp-` and 8 hexadecimal digits of the digest of its voice print). The engine never makes
    /// one.
    pub id: Id,
    /// 0 to [`LONGEST_NAME`] characters; empty for the default name, which the page shows by its
    /// place.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl Speaker {
    /// Check it: an id of 1 to [`crate::ai::LONGEST_ID`] characters that does not start with
    /// `$`, and a name of at most [`LONGEST_NAME`] characters. That no two speakers have one id
    /// is checked of the project's ([`crate::ai::check_project`]).
    ///
    /// # Errors
    /// [`OpError::Dollar`] of an id that starts with `$`, else [`OpError::OutOfRange`] of
    /// `speaker`.
    pub fn check(&self) -> Result<(), OpError> {
        check_id("speaker", &self.id)?;
        if chars_within(&self.name, 0, LONGEST_NAME) {
            Ok(())
        } else {
            Err(range("speaker"))
        }
    }
}

/// The transcript of media, as the pixel store keeps it: its words in the order said, which do
/// not overlap and lie within the media's duration, the silences between them items of their
/// own; and its sentences.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    /// Its version, [`TRANSCRIPT_VERSION`].
    pub version: u32,
    /// `transcript`.
    pub kind: String,
    /// The digest of the identity of the media.
    pub media: String,
    /// The language, as [`TranscriptRef::language`].
    pub language: String,
    /// What made it, as [`TranscriptRef::engine`].
    pub engine: String,
    /// Its words, and the silences between them.
    pub words: Vec<Word>,
    /// Sentences: first word and the word after the last, over `words`, covering them in order.
    pub sentences: Vec<[u32; 2]>,
}

/// A word of a transcript, or a silence between words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    /// Where it begins, in media time.
    pub start_us: i64,
    /// Where it ends, in media time: after `start_us`.
    pub end_us: i64,
    /// As shown, punctuation attached; empty for a silence.
    pub text: String,
    /// How sure the model is of it, from 0 to 1: 1 where it is not written.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub confidence: f64,
    /// Written joined to the word before it, with no space (CJK, punctuation).
    #[serde(default, skip_serializing_if = "is_false")]
    pub joined: bool,
    /// A pause between words of at least [`SILENCE_US`], shown as "(...)".
    #[serde(default, skip_serializing_if = "is_false")]
    pub silence: bool,
    /// Struck out (Delete): left out of exports and of text cuts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// The speaker: an id of the project's speakers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<Id>,
}

impl Transcript {
    /// The compact JSON that is stored, keys in the order of the fields: its bytes are what is
    /// hashed.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        analysis_bytes(self)
    }

    /// A transcript read from the JSON that is stored.
    ///
    /// # Errors
    /// A message where the bytes are not the JSON of an analysis, are that of another kind, of
    /// another version than [`TRANSCRIPT_VERSION`], or not that of a transcript.
    pub fn from_bytes(bytes: &[u8]) -> Result<Transcript, String> {
        analysis_of(bytes, KIND, TRANSCRIPT_VERSION)
    }

    /// Changes of a client applied (the video AI spec §12.3); the transcript as it then is.
    /// Refused where a range or a word is out of the words (`OutOfRange { what: "transcript" }`).
    ///
    /// A stub of this signature until the editing of transcripts is written: it refuses every
    /// change.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `transcript`.
    #[allow(
        clippy::unused_self,
        reason = "a stub of its signature, until the editing of transcripts is written"
    )]
    pub fn changed(&self, changes: &[TranscriptChange]) -> Result<Transcript, OpError> {
        let _ = changes;
        Err(range(KIND))
    }

    /// The text as shown: words joined by a space unless `joined`; deleted words left out unless
    /// `deleted`; silences as "(...)" where `silences`.
    ///
    /// A stub of this signature until the editing of transcripts is written: it gives no text.
    #[must_use]
    #[allow(
        clippy::unused_self,
        reason = "a stub of its signature, until the editing of transcripts is written"
    )]
    pub fn text(&self, deleted: bool, silences: bool) -> String {
        let _ = (deleted, silences);
        String::new()
    }
}

/// A change of a transcript that a client asks for (Edit, Delete, Undelete, Assign To and
/// Replace of the Transcription window). Words are counted from 0, silences among them, and a
/// range `from..to` is of the words from `from` to before `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TranscriptChange {
    /// Edit: the text of one word (not a silence), 1 to 200 characters.
    Text {
        /// The word.
        word: u32,
        /// Its new text.
        text: String,
    },
    /// Delete: words `from..to` struck out (silences too).
    Delete {
        /// The first word.
        from: u32,
        /// The word after the last.
        to: u32,
    },
    /// Undelete: words `from..to` struck out no more (silences too).
    Undelete {
        /// The first word.
        from: u32,
        /// The word after the last.
        to: u32,
    },
    /// Assign To: words `from..to` given `speaker` (an id of the project's speakers), or none.
    Speaker {
        /// The first word.
        from: u32,
        /// The word after the last.
        to: u32,
        /// The speaker, or none.
        speaker: Option<Id>,
    },
    /// Replace: every occurrence of `find` in the shown text of the words that are not deleted
    /// (`whole`: as whole words only; case is kept as given), each word hit set to its new text.
    Replace {
        /// What is found.
        find: String,
        /// What it is replaced with.
        with: String,
        /// Whether only whole words are found.
        #[serde(default)]
        whole: bool,
    },
}

/// The voice prints of the speakers of a project, as the pixel store keeps them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoicePrints {
    /// Its version, [`VOICES_VERSION`].
    pub version: u32,
    /// `voices`.
    pub kind: String,
    /// The model that made the prints, and its version: [`VOICES_MODEL`].
    pub model: String,
    /// The print of each speaker that has one.
    pub voices: Vec<Voice>,
}

/// The voice print of a speaker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    /// The speaker: an id of the project's speakers.
    pub speaker: Id,
    /// 192 floats, L2-normalised: the mean of the prints of the windows it was made of.
    pub centroid: Vec<f32>,
    /// The windows it was made of.
    pub count: u32,
}

impl VoicePrints {
    /// The compact JSON that is stored, keys in the order of the fields: its bytes are what is
    /// hashed.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        analysis_bytes(self)
    }

    /// Voice prints read from the JSON that is stored.
    ///
    /// # Errors
    /// A message where the bytes are not the JSON of an analysis, are that of another kind, of
    /// another version than [`VOICES_VERSION`], or not that of voice prints.
    pub fn from_bytes(bytes: &[u8]) -> Result<VoicePrints, String> {
        analysis_of(bytes, VOICES_KIND, VOICES_VERSION)
    }
}

fn one() -> f64 {
    1.0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    clippy::float_cmp,
    reason = "serde's skip_serializing_if passes the field by reference; 1 is written as 1"
)]
fn is_one(value: &f64) -> bool {
    *value == 1.0
}
