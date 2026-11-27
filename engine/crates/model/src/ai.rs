//! What a project holds of the AI features of video, the Neural Engine features of
//! `DaVinci Resolve` 20: one object of them in each media ([`MediaAi`]), in each clip
//! ([`ClipAi`]) and in the project ([`ProjectAi`]), so that a literal of each gains one line.
//! Each of their fields is written only where it is set, and the whole is left out of a thing
//! that sets none of them, so that a project that uses none of the features is written as it was
//! before them, to the byte.
//!
//! What models make of media is not kept in the project. The transcript of media, the faces of
//! the people seen in it and its beats are analyses of the project's pixel store, which the
//! project names by their digests ([`crate::transcript`], [`crate::people`], [`crate::beats`]);
//! the pictures that models make are derived, and kept outside it.
//!
//! The checks of their bounds are gathered here, in [`check_media`], [`check_clip`] and
//! [`check_project`], which the checks of a project and its operations call. Each refuses with
//! [`OpError::OutOfRange`] and the name of what is out of its bounds, or with the error that the
//! project gives an id ([`OpError::Taken`], [`OpError::Dollar`]) or a thing that is not there
//! ([`OpError::Missing`]).

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::audio::sound_ai::SoundAi;
use crate::beats::BeatsRef;
use crate::captions::SubtitleSettings;
use crate::motion::{FrameInterpolation, Motion};
use crate::ops::OpError;
use crate::people::Person;
use crate::project::{Id, Media};
use crate::smart_bin::{AutoBins, SmartBin};
use crate::sound_class::SoundClass;
use crate::super_scale::{OutputSuperScale, Scaled, SuperScale};
use crate::transcript::{Speaker, TranscriptRef};

/// The most characters of the id that whoever adds a speaker, a person or a smart bin gives it.
pub const LONGEST_ID: usize = 64;

/// The hexadecimal digits of the digest of an analysis, or of the identity of media.
pub const DIGEST_DIGITS: usize = 64;

/// What media holds of the AI features: its transcript, the people seen in it, the class of its
/// sound, its beats, its Super Scale and the file that Super Scale made of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaAi {
    /// Its transcript (Audio Transcription, p. 852): the analysis that holds its words, named by
    /// its digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<TranscriptRef>,
    /// The ids of the people of `Project.ai.people` seen in it, named ones only (p. 416), in the
    /// order of that list, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Id>,
    /// The class of its sound (Audio Classification, p. 413), told by a model or set by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<SoundClass>,
    /// Its beats (the Beat Detector): the analysis that holds their times, named by its digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<BeatsRef>,
    /// Its Super Scale (pp. 428–429), over the Super Scale of the project's Output Scaling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub super_scale: Option<SuperScale>,
    /// The engine's own record of the file that Super Scale made (as `proxy`; no step).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scaled: Option<Scaled>,
}

impl MediaAi {
    /// Whether it holds nothing: such is not written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let Self {
            transcript,
            people,
            sound,
            beats,
            super_scale,
            scaled,
        } = self;
        transcript.is_none()
            && people.is_empty()
            && sound.is_none()
            && beats.is_none()
            && super_scale.is_none()
            && scaled.is_none()
    }
}

/// What a clip sets of the AI features: its motion estimation and its sound by models.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipAi {
    /// Its motion estimation and motion range (Inspector > Retime and Scaling), over the
    /// project's Frame Interpolation; only a clip of a track of picture has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    /// Its sound by models (Voice Isolation, Dialogue Leveler, Dialogue Separator, Music
    /// Remixer), over the sound by models of its track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<SoundAi>,
}

impl ClipAi {
    /// Whether it sets nothing: such is not written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let Self { motion, sound } = self;
        motion.is_none() && sound.is_none()
    }
}

/// What the project holds of the AI features.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAi {
    /// The speakers found or named (Speaker Detection, p. 852), in the order found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speakers: Vec<Speaker>,
    /// The voice prints of the speakers: the digest of a
    /// [`crate::transcript::VoicePrints`] analysis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voices: Option<String>,
    /// The people found (People Management, pp. 415–417), named or not, in the order found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<Person>,
    /// The face library: the digest of a [`crate::people::Faces`] analysis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faces: Option<String>,
    /// Smart bins (p. 115), in the order shown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smart_bins: Vec<SmartBin>,
    /// Project Settings > Subtitles and Transcription (p. 161).
    #[serde(default, skip_serializing_if = "SubtitleSettings::is_default")]
    pub subtitles: SubtitleSettings,
    /// Speaker Detection is on for the project (p. 852): transcripts made from now on assign
    /// speakers.
    #[serde(default, skip_serializing_if = "is_false")]
    pub speaker_detection: bool,
    /// Automatic Smart Bins for People and for sound categories (p. 115, p. 414).
    #[serde(default, skip_serializing_if = "AutoBins::is_default")]
    pub auto_bins: AutoBins,
    /// Master Settings > Frame Interpolation: the motion estimation and motion range of clips
    /// that set none (p. 146).
    #[serde(default, skip_serializing_if = "FrameInterpolation::is_default")]
    pub frame_interpolation: FrameInterpolation,
    /// Image Scaling > Output Scaling's Super Scale (p. 149); none for None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_super_scale: Option<OutputSuperScale>,
}

impl ProjectAi {
    /// Whether it holds nothing: such is not written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let Self {
            speakers,
            voices,
            people,
            faces,
            smart_bins,
            subtitles,
            speaker_detection,
            auto_bins,
            frame_interpolation,
            output_super_scale,
        } = self;
        speakers.is_empty()
            && voices.is_none()
            && people.is_empty()
            && faces.is_none()
            && smart_bins.is_empty()
            && subtitles.is_default()
            && !*speaker_detection
            && auto_bins.is_default()
            && frame_interpolation.is_default()
            && output_super_scale.is_none()
    }
}

/// Check what media holds of the AI features, as `media` would hold `ai` in a project that holds
/// `project` of them. Every bound of the video AI spec §3.2, §3.5 and §3.6: the digests, the
/// language and the engine of its transcript ([`TranscriptRef::check`]); its people, each a
/// person of `project` ([`OpError::Missing`] of a `person` else), named and named once (`people`
/// else); the class of its sound ([`SoundClass::check`]); its beats ([`BeatsRef::check`]); its
/// Super Scale ([`SuperScale::check`]), which media of a still, of sound alone or of camera raw
/// may not have (`super_scale`, as [`crate::super_scale::scalable`] tells by `media.facts`,
/// `media.raw` and `media.read_by`); and the record of the file that Super Scale made of it
/// ([`Scaled::check`]). Of `media` only its facts, `raw` and `read_by` are read: what it holds
/// of the features is `ai`, as an operation would leave it.
///
/// # Errors
/// The first of those bounds that does not hold, as said.
pub fn check_media(ai: &MediaAi, media: &Media, project: &ProjectAi) -> Result<(), OpError> {
    if let Some(transcript) = &ai.transcript {
        transcript.check()?;
    }
    check_people(&ai.people, project)?;
    if let Some(sound) = &ai.sound {
        sound.check()?;
    }
    if let Some(beats) = &ai.beats {
        beats.check()?;
    }
    if let Some(scale) = &ai.super_scale {
        scale.check()?;
        if !crate::super_scale::scalable(media) {
            return Err(range("super_scale"));
        }
    }
    if let Some(scaled) = &ai.scaled {
        scaled.check()?;
    }
    Ok(())
}

/// Check what a clip sets of the AI features: its motion estimation, which only a clip of a
/// track of picture (`of_picture`) may set (`motion` else); and its sound by models, each setting
/// within its bounds (`sound_ai` else), which a clip of picture keeps as it was set, as it keeps
/// its other settings of sound.
///
/// # Errors
/// [`OpError::OutOfRange`] of `motion` or of `sound_ai`.
pub fn check_clip(ai: &ClipAi, of_picture: bool) -> Result<(), OpError> {
    if ai.motion.is_some() && !of_picture {
        return Err(range("motion"));
    }
    if let Some(sound) = &ai.sound {
        check_sound(sound)?;
    }
    Ok(())
}

/// Check what the project holds of its own of the AI features: its speakers, each within the
/// bounds of [`Speaker::check`] and of an id that no other speaker has (`speaker`); the digest
/// of their voice prints (`voices`); its people, each within the bounds of [`Person::check`] and
/// of an id that no other person has (`person`); the digest of its face library (`faces`); its
/// smart bins, each within the bounds of [`SmartBin::check`] and of an id that no other smart bin
/// has (`smart_bin`); its subtitle settings ([`SubtitleSettings::check`]); and the Super Scale of
/// its Output Scaling ([`OutputSuperScale::check`]).
///
/// # Errors
/// [`OpError::Taken`] of a `speaker`, a `person` or a `smart_bin` whose id another has,
/// [`OpError::Dollar`] of an id that starts with `$`, and else [`OpError::OutOfRange`] of the
/// first bound that does not hold, as said.
pub fn check_project(ai: &ProjectAi) -> Result<(), OpError> {
    for speaker in &ai.speakers {
        speaker.check()?;
    }
    unique(
        "speaker",
        ai.speakers.iter().map(|speaker| speaker.id.as_str()),
    )?;
    if let Some(voices) = &ai.voices {
        digest("voices", voices)?;
    }
    for person in &ai.people {
        person.check()?;
    }
    unique("person", ai.people.iter().map(|person| person.id.as_str()))?;
    if let Some(faces) = &ai.faces {
        digest("faces", faces)?;
    }
    for bin in &ai.smart_bins {
        bin.check()?;
    }
    unique("smart_bin", ai.smart_bins.iter().map(|bin| bin.id.as_str()))?;
    ai.subtitles.check()?;
    if let Some(output) = &ai.output_super_scale {
        output.check()?;
    }
    Ok(())
}

/// The id of the first media of `media` whose `ai.people` names `person`: what refuses to take
/// that person away ([`OpError::InUse`] of a `person`, by that media).
#[must_use]
pub fn person_in_use<'a>(
    media: impl IntoIterator<Item = &'a Media>,
    person: &str,
) -> Option<&'a str> {
    media
        .into_iter()
        .find(|each| each.ai.people.iter().any(|id| id.as_str() == person))
        .map(|each| each.id.as_str())
}

/// Check the people that media names: each a person of `project`, named, and named once.
fn check_people(people: &[Id], project: &ProjectAi) -> Result<(), OpError> {
    for (at, id) in people.iter().enumerate() {
        let person = project
            .people
            .iter()
            .find(|person| person.id == *id)
            .ok_or_else(|| OpError::Missing {
                what: "person",
                id: id.clone(),
            })?;
        if person.name.is_empty() || people[..at].contains(id) {
            return Err(range("people"));
        }
    }
    Ok(())
}

/// Check the sound by models of a clip: Voice Isolation's amount from 0 to 100, the Dialogue
/// Leveler's output gain from 0 to 6 dB, and each level of the Dialogue Separator and of each
/// stem of the Music Remixer from -60 dB (off) to 12 dB, each a finite number (the video AI
/// spec §3.10).
fn check_sound(sound: &SoundAi) -> Result<(), OpError> {
    let isolation = sound
        .voice_isolation
        .as_ref()
        .is_none_or(|isolation| within(isolation.amount, 0.0, 100.0));
    let leveler = sound
        .dialogue_leveler
        .as_ref()
        .is_none_or(|leveler| within(leveler.output_gain_db, 0.0, 6.0));
    let separator = sound.dialogue_separator.as_ref().is_none_or(|separator| {
        levels(&[
            separator.voice_db,
            separator.background_db,
            separator.ambience_db,
        ])
    });
    let remixer = sound.music_remixer.as_ref().is_none_or(|remixer| {
        levels(&[
            remixer.vocals.gain_db,
            remixer.drums.gain_db,
            remixer.bass.gain_db,
            remixer.other.gain_db,
        ])
    });
    if isolation && leveler && separator && remixer {
        Ok(())
    } else {
        Err(range("sound_ai"))
    }
}

/// Whether each of `decibels` is a level of the sound by models: from -60 dB (off) to 12 dB.
fn levels(decibels: &[f64]) -> bool {
    decibels.iter().all(|db| within(*db, -60.0, 12.0))
}

/// Check that no two of `ids` are the same: the second of two is taken.
fn unique<'a>(what: &'static str, ids: impl IntoIterator<Item = &'a str>) -> Result<(), OpError> {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(OpError::Taken {
                what,
                id: id.into(),
            });
        }
    }
    Ok(())
}

/// Check the digest of an analysis that the project names: [`DIGEST_DIGITS`] lowercase
/// hexadecimal digits (`what` else).
fn digest(what: &'static str, digest: &str) -> Result<(), OpError> {
    if is_hex(digest, DIGEST_DIGITS) {
        Ok(())
    } else {
        Err(range(what))
    }
}

/// Check the id that whoever adds a speaker, a person or a smart bin gives it: one that starts
/// with `$` is refused, as the project refuses it of every thing ([`OpError::Dollar`]), and one
/// of no character or of more than [`LONGEST_ID`] is out of the bounds of `what`.
pub(crate) fn check_id(what: &'static str, id: &str) -> Result<(), OpError> {
    if id.starts_with('$') {
        return Err(OpError::Dollar { id: id.into() });
    }
    if chars_within(id, 1, LONGEST_ID) {
        Ok(())
    } else {
        Err(range(what))
    }
}

/// The refusal of a setting out of its bounds.
pub(crate) fn range(what: &'static str) -> OpError {
    OpError::OutOfRange { what }
}

/// Whether `value` is a finite number from `low` to `high`.
pub(crate) fn within(value: f64, low: f64, high: f64) -> bool {
    value.is_finite() && (low..=high).contains(&value)
}

/// Whether `text` has from `low` to `high` characters (not bytes).
pub(crate) fn chars_within(text: &str, low: usize, high: usize) -> bool {
    (low..=high).contains(&text.chars().count())
}

/// Whether `text` is `digits` lowercase hexadecimal digits.
pub(crate) fn is_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether each of `items` is there once.
pub(crate) fn once<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .all(|(at, item)| !items[..at].contains(item))
}

/// The compact JSON of an analysis, keys in the order of its fields, as the pixel store keeps it
/// and hashes it.
pub(crate) fn analysis_bytes<T: Serialize>(analysis: &T) -> Vec<u8> {
    // An analysis is strings, numbers and lists of them, by names: it is always written.
    serde_json::to_vec(analysis).unwrap_or_default()
}

/// What every analysis says of itself before the rest of it is read: its kind and its version.
#[derive(Deserialize)]
struct Head {
    version: u32,
    kind: String,
}

/// An analysis of `kind` read from its JSON: one of another kind, or of another version than
/// `version`, is refused before the rest of it is read, so that the message names its version
/// rather than a field that this engine does not know.
pub(crate) fn analysis_of<T: DeserializeOwned>(
    bytes: &[u8],
    kind: &str,
    version: u32,
) -> Result<T, String> {
    let unreadable = |error: serde_json::Error| format!("the {kind} cannot be read: {error}");
    let head: Head = serde_json::from_slice(bytes).map_err(unreadable)?;
    if head.kind != kind {
        return Err(format!(
            "the analysis is of the kind {:?}, not of the kind {kind:?}",
            head.kind
        ));
    }
    if head.version != version {
        return Err(format!(
            "the {kind} is of version {}, and this engine reads version {version}",
            head.version
        ));
    }
    serde_json::from_slice(bytes).map_err(unreadable)
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
pub(crate) fn is_true(value: &bool) -> bool {
    *value
}

pub(crate) fn yes() -> bool {
    true
}
