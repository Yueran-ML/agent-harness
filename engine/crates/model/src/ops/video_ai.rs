//! The operations on what a project holds of the AI features of video (see [`crate::ai`]): what
//! media holds, what a clip sets, what the project holds, its speakers, its people and its smart
//! bins, and what a track sets of its captions and of its sound.
//!
//! Each sets what it is given and gives back, as its inverse, the same operation of the values
//! that those had; a field that may be `null` is taken away by it. What is given is checked as
//! the thing would then be, by the checks that a project that is read is held to
//! ([`crate::ai::check_media`], [`crate::ai::check_clip`], [`crate::ai::check_project`]), so that
//! the inverse of an operation is never refused.
//!
//! - `set_media_ai` sets any of the transcript of media, the people seen in it, the class of its
//!   sound, its beats, its Super Scale and the file that Super Scale made of it. The people that
//!   it names are named people of the project, each once. Where the scaled file lies is checked
//!   by the engine, which alone knows where a project keeps what it makes, and which sets it as a
//!   change of its own, as it sets a proxy.
//! - `set_clip_ai` sets the motion estimation of a clip of a track of picture, and the sound by
//!   models of any clip; a clip of sound has no motion estimation (`out_of_range`, `motion`).
//! - `set_project_ai` sets any of the speakers and the people of the project, each list whole,
//!   its voice prints and its face library, its settings of subtitles and transcription, Speaker
//!   Detection, its automatic smart bins, its frame interpolation and the Super Scale of its
//!   output. A person that media names stays among the people, named (`in_use`, by the media).
//! - `set_speaker` names a speaker; `set_person` names a person or sets its role, and a person
//!   that media names keeps a name (`in_use`).
//! - `add_smart_bin` puts a smart bin at `index` among the smart bins, or after them, and gives
//!   one that has an empty id `f` and a number from `next_id`; it is given back as done with that
//!   id and its place. `remove_smart_bin` takes one away, and its inverse adds it back whole where
//!   it was. `set_smart_bin` sets its name, whether every rule must hold or any, or its rules.
//! - `set_track_ai` sets the caption style of a track of subtitles and the Track Category of a
//!   track of sound; either, given for a track of another kind, is refused (`out_of_range`,
//!   `track_ai`).
//!
//! The words of a subtitle (see [`crate::captions::CueWord`]) are set with it by `add_cue` and by
//! `set_cue`. A `set_cue` that gives the start, the length or the text of a subtitle and not its
//! words takes its words away, so that no edit that cuts, shortens or moves subtitles leaves a
//! word outside its subtitle; its inverse gives them back.

use super::{clip_at, missing, place, range, taken, timeline_at, track_at, Counter, Op, OpError};
use crate::ai::{self, ProjectAi};
use crate::audio::sound_ai::{SoundAi, TrackCategory};
use crate::beats::BeatsRef;
use crate::captions::{CaptionStyle, CueWord, SubtitleSettings};
use crate::motion::{FrameInterpolation, Motion};
use crate::people::Person;
use crate::project::{Id, Project, TrackKind};
use crate::smart_bin::{AutoBins, Rule, SmartBin};
use crate::sound_class::SoundClass;
use crate::super_scale::{OutputSuperScale, Scaled, SuperScale};
use crate::transcript::{Speaker, TranscriptRef};

/// What `set_media_ai` sets of what media holds: each field that is given.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(super) struct MediaAiChange {
    pub(super) transcript: Option<Option<TranscriptRef>>,
    pub(super) people: Option<Vec<Id>>,
    pub(super) sound: Option<Option<SoundClass>>,
    pub(super) beats: Option<Option<BeatsRef>>,
    pub(super) super_scale: Option<Option<SuperScale>>,
    pub(super) scaled: Option<Option<Scaled>>,
}

/// What `set_project_ai` sets of what the project holds: each field that is given.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(super) struct ProjectAiChange {
    pub(super) speakers: Option<Vec<Speaker>>,
    pub(super) voices: Option<Option<String>>,
    pub(super) people: Option<Vec<Person>>,
    pub(super) faces: Option<Option<String>>,
    pub(super) subtitles: Option<SubtitleSettings>,
    pub(super) speaker_detection: Option<bool>,
    pub(super) auto_bins: Option<AutoBins>,
    pub(super) frame_interpolation: Option<FrameInterpolation>,
    pub(super) output_super_scale: Option<Option<OutputSuperScale>>,
}

pub(super) fn set_media_ai(
    project: &mut Project,
    id: &str,
    change: MediaAiChange,
) -> Result<Op, OpError> {
    let MediaAiChange {
        transcript,
        people,
        sound,
        beats,
        super_scale,
        scaled,
    } = change;
    let at = project
        .media
        .iter()
        .position(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    let media = &project.media[at];
    let mut new = media.ai.clone();
    let inverse = Op::SetMediaAi {
        id: id.into(),
        transcript: transcript.map(|value| std::mem::replace(&mut new.transcript, value)),
        people: people.map(|value| std::mem::replace(&mut new.people, value)),
        sound: sound.map(|value| std::mem::replace(&mut new.sound, value)),
        beats: beats.map(|value| std::mem::replace(&mut new.beats, value)),
        super_scale: super_scale.map(|value| std::mem::replace(&mut new.super_scale, value)),
        scaled: scaled.map(|value| std::mem::replace(&mut new.scaled, value)),
    };
    ai::check_media(&new, media, &project.ai)?;
    project.media[at].ai = new;
    Ok(inverse)
}

#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(super) fn set_clip_ai(
    project: &mut Project,
    timeline_id: &str,
    clip_id: &str,
    motion: Option<Option<Motion>>,
    sound: Option<Option<SoundAi>>,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let (r, at) = clip_at(&project.timelines[t], clip_id)?;
    let track = &project.timelines[t].tracks[r];
    let mut new = track.clips[at].ai.clone();
    let inverse = Op::SetClipAi {
        timeline: timeline_id.into(),
        clip: clip_id.into(),
        motion: motion.map(|value| std::mem::replace(&mut new.motion, value)),
        sound: sound.map(|value| std::mem::replace(&mut new.sound, value)),
    };
    ai::check_clip(&new, track.kind == TrackKind::Video)?;
    project.timelines[t].tracks[r].clips[at].ai = new;
    Ok(inverse)
}

pub(super) fn set_project_ai(
    project: &mut Project,
    change: ProjectAiChange,
) -> Result<Op, OpError> {
    let ProjectAiChange {
        speakers,
        voices,
        people,
        faces,
        subtitles,
        speaker_detection,
        auto_bins,
        frame_interpolation,
        output_super_scale,
    } = change;
    let people_given = people.is_some();
    let mut new = project.ai.clone();
    let inverse = Op::SetProjectAi {
        speakers: speakers.map(|value| std::mem::replace(&mut new.speakers, value)),
        voices: voices.map(|value| std::mem::replace(&mut new.voices, value)),
        people: people.map(|value| std::mem::replace(&mut new.people, value)),
        faces: faces.map(|value| std::mem::replace(&mut new.faces, value)),
        subtitles: subtitles.map(|value| std::mem::replace(&mut new.subtitles, value)),
        speaker_detection: speaker_detection
            .map(|value| std::mem::replace(&mut new.speaker_detection, value)),
        auto_bins: auto_bins.map(|value| std::mem::replace(&mut new.auto_bins, value)),
        frame_interpolation: frame_interpolation
            .map(|value| std::mem::replace(&mut new.frame_interpolation, value)),
        output_super_scale: output_super_scale
            .map(|value| std::mem::replace(&mut new.output_super_scale, value)),
    };
    ai::check_project(&new)?;
    if people_given {
        people_stay(project, &new.people)?;
        named_people_fit(project, &new)?;
    }
    project.ai = new;
    Ok(inverse)
}

/// Refuse `people` in place of the people of `project` where they leave out a person whom media
/// of the project names, or leave such a person unnamed: media names named people only. Refused
/// with `in_use`, by the first media that names the person.
fn people_stay(project: &Project, people: &[Person]) -> Result<(), OpError> {
    for person in &project.ai.people {
        let named = people
            .iter()
            .any(|kept| kept.id == person.id && !kept.name.is_empty());
        if named {
            continue;
        }
        if let Some(by) = ai::person_in_use(project.media.iter().map(|m| &**m), &person.id) {
            return Err(OpError::InUse {
                what: "person",
                id: person.id.clone(),
                by: by.into(),
            });
        }
    }
    Ok(())
}

/// Check the people that each media of `project` names against `new`, what the project would hold
/// of the AI features: of media that names no one, nothing changes.
fn named_people_fit(project: &Project, new: &ProjectAi) -> Result<(), OpError> {
    for media in &project.media {
        if !media.ai.people.is_empty() {
            ai::check_media(&media.ai, media, new)?;
        }
    }
    Ok(())
}

pub(super) fn set_speaker(project: &mut Project, id: &str, name: String) -> Result<Op, OpError> {
    let at = project
        .ai
        .speakers
        .iter()
        .position(|speaker| speaker.id == id)
        .ok_or_else(|| missing("speaker", id))?;
    let mut new = project.ai.clone();
    let old = std::mem::replace(&mut new.speakers[at].name, name);
    ai::check_project(&new)?;
    project.ai = new;
    Ok(Op::SetSpeaker {
        id: id.into(),
        name: old,
    })
}

pub(super) fn set_person(
    project: &mut Project,
    id: &str,
    name: Option<String>,
    role: Option<String>,
) -> Result<Op, OpError> {
    let at = project
        .ai
        .people
        .iter()
        .position(|person| person.id == id)
        .ok_or_else(|| missing("person", id))?;
    let mut new = project.ai.clone();
    let person = &mut new.people[at];
    let inverse = Op::SetPerson {
        id: id.into(),
        name: name.map(|value| std::mem::replace(&mut person.name, value)),
        role: role.map(|value| std::mem::replace(&mut person.role, value)),
    };
    ai::check_project(&new)?;
    people_stay(project, &new.people)?;
    project.ai = new;
    Ok(inverse)
}

/// The place of the smart bin `id` among the smart bins of the project.
fn smart_bin_at(project: &Project, id: &str) -> Result<usize, OpError> {
    project
        .ai
        .smart_bins
        .iter()
        .position(|bin| bin.id == id)
        .ok_or_else(|| missing("smart_bin", id))
}

pub(super) fn add_smart_bin(
    project: &mut Project,
    mut bin: SmartBin,
    index: Option<usize>,
) -> Result<Op, OpError> {
    let at = place(index, project.ai.smart_bins.len())?;
    let held = |id: &str| project.ai.smart_bins.iter().any(|other| other.id == id);
    let mut counter = Counter::of(project);
    if bin.id.is_empty() {
        bin.id = counter.make('f', held)?;
    } else if held(&bin.id) {
        return Err(taken("smart_bin", &bin.id));
    } else {
        counter.check(&bin.id)?;
    }
    let id = bin.id.clone();
    let mut new = project.ai.clone();
    new.smart_bins.insert(at, bin);
    ai::check_project(&new)?;
    project.ai = new;
    project.next_id = counter.next;
    Ok(Op::RemoveSmartBin { id })
}

pub(super) fn remove_smart_bin(project: &mut Project, id: &str) -> Result<Op, OpError> {
    let at = smart_bin_at(project, id)?;
    let bin = project.ai.smart_bins.remove(at);
    Ok(Op::AddSmartBin {
        bin,
        index: Some(at),
    })
}

pub(super) fn set_smart_bin(
    project: &mut Project,
    id: &str,
    name: Option<String>,
    all: Option<bool>,
    rules: Option<Vec<Rule>>,
) -> Result<Op, OpError> {
    let at = smart_bin_at(project, id)?;
    let mut new = project.ai.clone();
    let bin = &mut new.smart_bins[at];
    let inverse = Op::SetSmartBin {
        id: id.into(),
        name: name.map(|value| std::mem::replace(&mut bin.name, value)),
        all: all.map(|value| std::mem::replace(&mut bin.all, value)),
        rules: rules.map(|value| std::mem::replace(&mut bin.rules, value)),
    };
    ai::check_project(&new)?;
    project.ai = new;
    Ok(inverse)
}

#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(super) fn set_track_ai(
    project: &mut Project,
    timeline_id: &str,
    track_id: &str,
    caption_style: Option<Option<CaptionStyle>>,
    category: Option<Option<TrackCategory>>,
) -> Result<Op, OpError> {
    let t = timeline_at(project, timeline_id)?;
    let r = track_at(&project.timelines[t], track_id)?;
    let kind = project.timelines[t].tracks[r].kind;
    // A caption style is of a track of subtitles alone, and a Track Category of one of sound: given
    // for another, even as none, it is refused, so that no inverse names one there.
    let other_kind = (caption_style.is_some() && kind != TrackKind::Subtitle)
        || (category.is_some() && kind != TrackKind::Audio);
    if other_kind {
        return Err(range("track_ai"));
    }
    if let Some(Some(style)) = &caption_style {
        style.check()?;
    }
    let track = &mut project.timelines[t].tracks[r];
    Ok(Op::SetTrackAi {
        timeline: timeline_id.into(),
        track: track_id.into(),
        caption_style: caption_style
            .map(|value| std::mem::replace(&mut track.caption_style, value)),
        category: category.map(|value| std::mem::replace(&mut track.category, value)),
    })
}

/// The `add_smart_bin` that adds back what `inverse`, a `remove_smart_bin`, takes away, as the
/// smart bin is in the project: with its id, at its place.
pub(super) fn added(project: &Project, inverse: &Op) -> Option<Op> {
    let Op::RemoveSmartBin { id } = inverse else {
        return None;
    };
    let at = smart_bin_at(project, id).ok()?;
    Some(Op::AddSmartBin {
        bin: project.ai.smart_bins[at].clone(),
        index: Some(at),
    })
}

/// The words that a `set_cue` gives a subtitle that has `old`, and those that its inverse gives
/// it back. `touches` says whether the operation gives the start, the length or the text of the
/// subtitle: then the words are those given, or none where none are given; else the words given,
/// or `old`.
///
/// The inverse gives the same fields as the operation, and so takes the words away where it
/// gives the start, the length or the text and no words: it gives `old` back where they are some,
/// and otherwise none. One that gives neither gives `old` back where words were given.
pub(super) fn cue_words(
    old: &[CueWord],
    words: Option<Vec<CueWord>>,
    touches: bool,
) -> (Vec<CueWord>, Option<Vec<CueWord>>) {
    let back = if touches {
        (!old.is_empty()).then(|| old.to_vec())
    } else {
        words.as_ref().map(|_| old.to_vec())
    };
    let new = match words {
        Some(words) => words,
        None if touches => Vec::new(),
        None => old.to_vec(),
    };
    (new, back)
}

/// A `set_cue` as it was done: one that gives the start, the length or the text of a subtitle
/// with no words takes them away as one that gives none does, and is given back so, without them:
/// the operation that its inverse is taken back by.
pub(super) fn cue_done(op: Op) -> Op {
    match op {
        Op::SetCue {
            timeline,
            id,
            start,
            length,
            text,
            words: Some(words),
        } if words.is_empty() && (start.is_some() || length.is_some() || text.is_some()) => {
            Op::SetCue {
                timeline,
                id,
                start,
                length,
                text,
                words: None,
            }
        }
        op => op,
    }
}
