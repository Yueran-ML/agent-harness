//! Text-based editing of a timeline, `IntelliScript`, Remove Silence and AI Checkerboard to New
//! Tracks (video spec §12.4, §12.6, §12.7; Reference Manual 20, pp. 856–861 and 3791–3793): the
//! methods `timeline.transcript` and `timeline.text_edit`, and the jobs `intelliscript`,
//! `remove_silence` and `checkerboard`.
//!
//! # Text-based editing
//!
//! `timeline.transcript` gives the words that a timeline plays (`clavilux_ai::speech::textcut`):
//! of each clip of its tracks of sound that are on, or of the tracks named, the words of its
//! media's transcript whose middle the clip shows, at the frames that show them. A clip whose
//! media has no transcript of the file that it is now is pending ("Transcription Pending",
//! p. 858). `timeline.text_edit` takes words out of the timeline: the frames of the words named,
//! a lead kept beside the words that stay and two cuts joined over a short pause, are cut out by
//! `ripple_delete_range`, the last first, of the tracks named, and of the tracks of the clips
//! linked to what is cut there; of every track that is not locked where none are named. One step
//! of the one who asked, applied only where the project is still the one that it was worked out
//! on.
//!
//! # Worked out on the snapshot
//!
//! The jobs make clips whose ids later changes of the same step name (D27): the pieces of a clip
//! that Remove Silence cuts and fades, the timeline and the tracks that `IntelliScript` lays its
//! takes on, the tracks that the checkerboard puts each speaker's parts on. So each works its
//! changes out on a copy of the project as it read it ([`Worked`]), applying them one after
//! another with the model's own operations and edits, as the session applies a transaction: each
//! change is known to be taken, the ids that one makes are those that the next ones name, and a
//! change that would be refused is left out with those that go with it. What is committed is
//! those changes, as the wire writes them, with the check that the project is still the one that
//! they were worked out on, so that the session makes the same ids again; a job that finds it
//! changed fails as `stale`, and nothing of it is applied.
//!
//! # Remove Silence
//!
//! The clips named (a clip of picture standing for the clips of sound linked to it), or the clips
//! of the tracks of sound named (those that are on) within `from..to`, are decided on in groups:
//! the clips of sound of one group of linked clips are cut together, where each of them that has
//! a frame is silent there (`clavilux_ai::speech::silence`). What sounds in a clip is measured
//! by `level`, the RMS of 10 ms blocks of its media's sound at 16 kHz mono, the clip's own gain
//! added, against `threshold_db`; or by `speech`, the segments of Silero over its media's VAD
//! series (made where it is missing), or, where Silero is not installed, the words of its media's
//! transcript. Each silent range, less Pre Head and Post Tail, is cut out of its group: a blade
//! at each of its ends (the clips linked to the one cut, cut with it) and a `remove_clip` of
//! every piece of the group between them, which leaves a gap; with `ripple`, each range is
//! instead taken out of every track that is not locked by `ripple_delete_range`, the last first,
//! a frame being cut where every clip decided on that has it is silent. With `fades`, each piece
//! of sound left fades in over Pre Head where a cut made its start and out over Post Tail where
//! one made its end (`set_clip`). The result is `{removed}`: the frames that the cuts took out.
//!
//! # `IntelliScript`
//!
//! The media named are transcribed where they have no transcript of their file (inline, as the
//! job `transcribe` does; their transcripts committed with the timeline); each sentence of the
//! script is found in each transcript (`clavilux_ai::speech::script`); and a new timeline, of the
//! rate and size of the first media with a moving picture, named `name` (else `IntelliScript`),
//! is laid with the best take of each sentence on V1 and its sound on A1, one after another in
//! the order of the script, and the alternatives of each under it, at the same frame, on tracks
//! V2, A2, V3, A3 … that are off (the first pair of them free there). Each take is laid by an
//! `overwrite` of its media from a lead before its first word to a lead after its last, its
//! picture and its sound linked. The result is `{timeline}`.
//!
//! # Checkerboard
//!
//! The clips of sound named, or the clips of a track of sound within `from..to`, are given the
//! speakers of their media's words, transcribing the media without a transcript of their file
//! and giving speakers to the transcripts that have none (the voices of one media going on to
//! the next, the transcripts, the speakers and the voices committed with the rest). Each speaker
//! heard gets a new track of sound after the last, of the format of the first clip's track, named
//! by the speaker ("Speaker N" by its place where it has no name); on it, a copy of each clip cut
//! to each of that speaker's parts of it (`clavilux_ai::speech::silence::parts`): the piece that
//! the blade would make of the clip there, with all its settings, at the same frame, put by
//! `insert_clip` and linked to nothing. The clips split are turned off (by `set_clip` of
//! `enabled: false`) and are otherwise left as they were. The result is `{tracks}`, the tracks
//! made, in the order of the project's speakers.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use clavilux_ai::speech::script::{self, Said, Take};
use clavilux_ai::speech::silence::{self, Member, Part, Trim};
use clavilux_ai::speech::textcut::{self, Places};
use clavilux_infer::models::speech::silero;
use clavilux_model::shared::shared;
use clavilux_model::transcript::{
    Speaker, Transcript, TranscriptRef, VoicePrints, TRANSCRIPT_VERSION,
};
use clavilux_model::{
    apply, expand, AudioParam, Change, Clip, Id, Media, Project, Rate, Time, Timeline, Track,
    TrackAudio, TrackKind,
};
use clavilux_pixels::Store;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io;
use crate::video_ai::speech::{speakers, transcribe};
use crate::video_ai::store::{analyses, Series, SeriesId, StoreError};
use crate::video_ai::VideoParts;

/// The rate that the level of a clip's sound is measured at, mono.
const LEVEL_RATE: u32 = 16_000;

/// The samples of a block of 10 ms at [`LEVEL_RATE`].
const LEVEL_BLOCK: usize = 160;

/// How much of a clip's sound is read at a time to measure its level: 10 s, a whole number of
/// blocks.
const PIECE_US: i64 = 10_000_000;

/// The bounds of the fields of Remove Silence: the threshold in dBFS, Pre Head and Post Tail,
/// and Minimum to Strip, in milliseconds.
const QUIETEST_DB: f64 = -120.0;
const LONGEST_TRIM_MS: i64 = 10_000;
const LONGEST_MINIMUM_MS: i64 = 600_000;

/// The name of the timeline that `IntelliScript` makes where none is given.
const SCRIPT_NAME: &str = "IntelliScript";

/// The most bytes of a script.
const LONGEST_SCRIPT: usize = 1 << 20;

/// The rate of a timeline that `IntelliScript` makes of media none of which has a moving picture.
const RATE_OF_SOUND: Rate = Rate { num: 24, den: 1 };

/// The stages that the jobs tell.
const TRANSCRIBING: &str = "transcribing";
const SPEAKERS: &str = "speakers";
const LISTENING: &str = "listening";
const MATCHING: &str = "matching";
const CUTTING: &str = "cutting";

/// What `timeline.transcript` takes, as its refusals say it.
const TRANSCRIPT_TAKES: &str = r#"{"timeline": "t1", "tracks"?: ["A1"], "from"?: 0, "to"?: 250}"#;

/// What `timeline.text_edit` takes, as its refusals say it.
const TEXT_EDIT_TAKES: &str = r#"{"timeline": "t1", "words": [{"clip": "c2", "first": 3, "last": 5}], "action": "delete", "tracks"?: ["V1", "A1"], "revision"?: 12}"#;

/// Whether `method` is one of this module's: `timeline.transcript` and `timeline.text_edit`.
pub fn is_method(method: &str) -> bool {
    matches!(method, "timeline.transcript" | "timeline.text_edit")
}

/// The params of `timeline.transcript`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    timeline: Id,
    /// The tracks whose clips' words are given: those of sound that are on where none are.
    #[serde(default)]
    tracks: Option<Vec<Id>>,
    /// The frames whose words are given, `[from, to)`: all where neither is.
    #[serde(default)]
    from: Option<i64>,
    #[serde(default)]
    to: Option<i64>,
}

/// The params of `timeline.text_edit`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Struck {
    timeline: Id,
    /// The words taken out, by clip.
    words: Vec<Named>,
    action: Action,
    /// The tracks that the cuts ripple: every track that is not locked where none are.
    #[serde(default)]
    tracks: Option<Vec<Id>>,
    /// The revision that it was asked at: refused as stale where the project is at another.
    #[serde(default)]
    revision: Option<u64>,
}

/// Words of a clip that `timeline.text_edit` takes out: `first` to `last`, both in, places among
/// the words of the transcript of its media.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    clip: Id,
    first: u32,
    last: u32,
}

/// What `timeline.text_edit` does with the words named: Delete (and Cut, of which the page keeps
/// a copy itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Delete,
}

/// `timeline.transcript` and `timeline.text_edit` (video spec §12.4).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let result = match method {
        "timeline.transcript" => {
            let asked: Listed = rpc::params(method, TRANSCRIPT_TAKES, params)?;
            let parts = engine.video_parts();
            blocking(move || listed(&parts, &asked)).await?
        }
        "timeline.text_edit" => {
            let asked: Struck = rpc::params(method, TEXT_EDIT_TAKES, params)?;
            let parts = engine.video_parts();
            blocking(move || struck(&parts, kind, &asked)).await?
        }
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    Ok(answer(connection, id, &result))
}

/// What `timeline.transcript` answers: `{revision, words, pending}`.
///
/// # Errors
/// `-32602` where there is no such timeline (`missing`) or the range holds no frame (`range`).
fn listed(parts: &VideoParts, asked: &Listed) -> Result<Value, Fault> {
    let (project, revision) = {
        let state = parts.state.blocking_lock();
        (state.snapshot(), state.revision())
    };
    let timeline =
        timeline_in(&project, &asked.timeline).ok_or_else(|| missing_timeline(&asked.timeline))?;
    let range = range_of(asked.from, asked.to)?;
    let load = loader(&parts.pixels);
    let (words, pending) =
        textcut::timeline_words(&project, timeline, asked.tracks.as_deref(), range, &load);
    Ok(json!({"revision": revision, "words": words, "pending": pending}))
}

/// The frames `[from, to)` asked, where one of them is: from frame 0, or to the end.
///
/// # Errors
/// `-32602` `range` where `from` is not before `to`.
fn range_of(from: Option<i64>, to: Option<i64>) -> Result<Option<(i64, i64)>, Fault> {
    if from.is_none() && to.is_none() {
        return Ok(None);
    }
    let (from, to) = (from.unwrap_or(0), to.unwrap_or(i64::MAX));
    if from < to {
        Ok(Some((from, to)))
    } else {
        Err(Fault::params(format!(
            "the frames from {from} to {to} are none: from is before to"
        ))
        .with_data(json!({"reason": "range"})))
    }
}

/// What `timeline.text_edit` answers: `{revision, removed}`, the revision of its step (the one
/// that the project is at where it cuts nothing) and the frames that it took out.
///
/// # Errors
/// `-32001` `stale_revision` where `revision` is given and the project is at another, or `stale`
/// where it changed while the cut was worked out; and as [`text_cut`] and `transaction.apply`.
fn struck(parts: &VideoParts, kind: Kind, asked: &Struck) -> Result<Value, Fault> {
    let Action::Delete = asked.action;
    let project = begun(parts, asked.revision)?;
    let timeline =
        timeline_in(&project, &asked.timeline).ok_or_else(|| missing_timeline(&asked.timeline))?;
    let load = loader(&parts.pixels);
    let cut = text_cut(&project, timeline, &asked.words, &load)?;
    let removed: i64 = cut.iter().map(|(from, to)| to - from).sum();
    let mut state = parts.state.blocking_lock();
    if !same_project(&state.snapshot(), &project) {
        return Err(stale());
    }
    let revision = if cut.is_empty() {
        state.revision()
    } else {
        state.apply_for(
            kind,
            ripple_changes(timeline, &cut, asked.tracks.as_deref()),
        )?
    };
    drop(state);
    Ok(json!({"revision": revision, "removed": removed}))
}

/// The frames that taking the words `named` out of `timeline` cuts (video spec §12.4), worked
/// out on the words that the timeline plays: of its tracks of sound that are on, and of the
/// tracks of the clips named.
///
/// # Errors
/// `-32602`: no word is named (`words`); a clip named is not one of the timeline (`missing`), or
/// its media has no transcript of its file (`no_transcript`); a word named is not one of that
/// transcript (`out_of_range`, `what: "words"`).
fn text_cut(
    project: &Project,
    timeline: &Timeline,
    named: &[Named],
    load: &dyn Fn(&Media) -> Option<Arc<Transcript>>,
) -> Result<Vec<(i64, i64)>, Fault> {
    if named.is_empty() {
        return Err(Fault::params("timeline.text_edit takes one word at least")
            .with_data(json!({"reason": "words"})));
    }
    let mut read: Vec<Id> = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Audio && track.enabled)
        .map(|track| track.id.clone())
        .collect();
    let mut chosen = Vec::with_capacity(named.len());
    for words in named {
        let (track, clip) = clip_in(timeline, &words.clip)
            .ok_or_else(|| missing_clip(&timeline.id, &words.clip))?;
        let transcript = media_of(project, clip)
            .and_then(load)
            .ok_or_else(|| untranscribed(&words.clip))?;
        let last = usize::try_from(words.first.max(words.last)).unwrap_or(usize::MAX);
        if last >= transcript.words.len() {
            return Err(Fault::params(format!(
                "the transcript of the media of clip {} has {} words: word {last} is none of them",
                words.clip,
                transcript.words.len()
            ))
            .with_data(json!({"reason": "out_of_range", "what": "words", "clip": words.clip})));
        }
        if !read.contains(&track.id) {
            read.push(track.id.clone());
        }
        chosen.push((words.clip.clone(), words.first, words.last));
    }
    let (words, _) = textcut::timeline_words(project, timeline, Some(read.as_slice()), None, load);
    Ok(textcut::cut_ranges(&words, &chosen, timeline.rate))
}

/// The edits that cut `cut` (ranges in order and apart) out of `timeline`, the last first: each
/// a `ripple_delete_range` of `tracks` and of the tracks of the clips linked to what lies in it
/// there, or of every track that is not locked where none are named.
fn ripple_changes(timeline: &Timeline, cut: &[(i64, i64)], tracks: Option<&[Id]>) -> Vec<Value> {
    cut.iter()
        .rev()
        .map(|&(from, to)| {
            let mut edit = json!({
                "edit": "ripple_delete_range",
                "timeline": timeline.id,
                "from": from,
                "to": to,
            });
            if let Some(tracks) = tracks {
                edit["tracks"] = json!(with_linked(timeline, tracks, from, to));
            }
            edit
        })
        .collect()
}

/// `tracks`, and after them each track that is not locked and has a clip within `from..to` linked
/// to a clip of `tracks` that is there.
fn with_linked(timeline: &Timeline, tracks: &[Id], from: i64, to: i64) -> Vec<Id> {
    let groups: HashSet<&str> = timeline
        .tracks
        .iter()
        .filter(|track| tracks.contains(&track.id))
        .flat_map(|track| track.clips.iter())
        .filter(|clip| lies_in(clip, (from, to)))
        .filter_map(|clip| clip.link.as_deref())
        .collect();
    let along: Vec<Id> = timeline
        .tracks
        .iter()
        .filter(|track| !track.locked && !tracks.contains(&track.id))
        .filter(|track| {
            track.clips.iter().any(|clip| {
                lies_in(clip, (from, to))
                    && clip
                        .link
                        .as_deref()
                        .is_some_and(|group| groups.contains(group))
            })
        })
        .map(|track| track.id.clone())
        .collect();
    tracks.iter().cloned().chain(along).collect()
}

/// Whether `clip` has a frame within `[from, to)`.
fn lies_in(clip: &Clip, (from, to): (i64, i64)) -> bool {
    clip.start < to && from < clip.end()
}

/// The project as a request begins, where `revision`, if given, is its revision.
///
/// # Errors
/// It is at another (`-32001`, `stale_revision`).
fn begun(parts: &VideoParts, revision: Option<u64>) -> Result<Arc<Project>, Fault> {
    let state = parts.state.blocking_lock();
    let now = state.revision();
    if let Some(expected) = revision.filter(|expected| *expected != now) {
        return Err(crate::session::stale_revision(expected, now));
    }
    Ok(state.snapshot())
}

/// Whether `now` is the project `read`: the same in memory, or else equal (`next_id` among it, so
/// that the ids that changes make on it are the same).
fn same_project(now: &Project, read: &Project) -> bool {
    std::ptr::eq(now, read) || now == read
}

/// The project changed while a request was worked out (`-32001`, `stale`): nothing was applied.
fn stale() -> Fault {
    Fault::new(
        rpc::REFUSED,
        "the project changed while the cut was worked out, so nothing was applied",
    )
    .with_data(json!({"reason": "stale"}))
}

/// The transcript that `media` names, where it was made of the file that the media is now.
fn current(media: &Media) -> Option<&TranscriptRef> {
    media
        .ai
        .transcript
        .as_ref()
        .filter(|reference| reference.of == media.identity.digest)
}

/// The transcript `digest` of the pixel store `pixels`.
///
/// # Errors
/// What the store refused; `-32002` `analysis_version` where it is not a transcript of this
/// version.
fn read_transcript(pixels: &Store, digest: &str) -> Result<Transcript, Fault> {
    analyses::get_of(pixels, digest, "transcript", TRANSCRIPT_VERSION)
}

/// What reads the transcript of media from `pixels`, each once: the one that it names where it
/// was made of the media's file ([`current`]); none where it names none, one of another file, or
/// one that cannot be read.
fn loader(pixels: &Store) -> impl Fn(&Media) -> Option<Arc<Transcript>> + '_ {
    let read: RefCell<HashMap<String, Option<Arc<Transcript>>>> = RefCell::new(HashMap::new());
    move |media: &Media| {
        let reference = current(media)?;
        if let Some(found) = read.borrow().get(&reference.digest) {
            return found.clone();
        }
        let found = read_transcript(pixels, &reference.digest)
            .ok()
            .map(Arc::new);
        read.borrow_mut()
            .insert(reference.digest.clone(), found.clone());
        found
    }
}

/// Run the job `intelliscript {media, script, name?}` (see the module).
///
/// # Errors
/// `job_fields` where the fields are not the job's, it names no media, or the script is longer
/// than 2^20 bytes or says nothing; `no_media` where a media named is not in the project; `no_speech`
/// where none of them has sound; `cancelled`; and what the transcription of a media failed with
/// (`model` among them).
pub fn run_intelliscript(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: Scripting = fields_of(params, "intelliscript")?;
    if asked.script.len() > LONGEST_SCRIPT {
        return Err(fields("a script of IntelliScript is at most 1 MiB"));
    }
    let sentences = script::sentences(&asked.script);
    if sentences.is_empty() {
        return Err(fields("the script of IntelliScript says nothing"));
    }
    let project = snapshot(context);
    let media = takes_of(&project, &asked.media)?;
    let (transcripts, first) = transcripts_of(context, &media)?;
    tell(context, MATCHING, 0.0);
    let said: Vec<Said> = transcripts
        .iter()
        .map(|transcript| Said::of(transcript))
        .collect();
    let takes = script::takes(&sentences, &said);
    let missing: Vec<_> = sentences
        .iter()
        .zip(&takes)
        .filter(|(_, group)| group.is_empty())
        .map(|(sentence, _)| &sentence.text)
        .collect();
    if missing.len() == sentences.len() {
        return Err(JobFailure::new(
            "no_speech",
            "no sentence in the script matched a take",
        ));
    }
    let name = asked
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(SCRIPT_NAME);
    let latest = for_edit(context, &project, &media, None, false)?;
    let laid = script_worked(&latest, &media, &transcripts, first, &takes, name)?;
    Ok(outcome(
        &latest,
        laid.worked.changes,
        json!({"timeline": laid.timeline, "sentences": sentences.len(),
            "laid": sentences.len() - missing.len(), "missing": missing}),
    ))
}

/// The fields of the job `intelliscript`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scripting {
    /// The media whose takes are laid, each once, in the order given.
    media: Vec<Id>,
    /// The script: the plain text of what is said.
    script: String,
    #[serde(default)]
    name: Option<String>,
}

/// The media of `ids` that have sound, each once, in their order.
///
/// # Errors
/// `job_fields` where `ids` is empty; `no_media` where one is not in the project; `no_speech`
/// where none of them has sound.
fn takes_of<'p>(project: &'p Project, ids: &[Id]) -> Result<Vec<&'p Media>, JobFailure> {
    if ids.is_empty() {
        return Err(fields("IntelliScript is asked of no media"));
    }
    let mut found: Vec<&Media> = Vec::with_capacity(ids.len());
    for id in ids {
        let media = media_in(project, id).ok_or_else(|| no_media(id))?;
        if media.facts.audio.is_some() && !found.iter().any(|held| held.id == media.id) {
            found.push(media);
        }
    }
    if found.is_empty() {
        return Err(JobFailure::new(
            "no_speech",
            "none of the media of IntelliScript has sound",
        ));
    }
    Ok(found)
}

/// The transcript of each of `media` (of its file), and the changes that commit those that the
/// job made: `set_media_ai {transcript}` of each media transcribed here.
///
/// # Errors
/// `cancelled`; and what the transcription of a media failed with.
fn transcripts_of(
    context: &mut VideoJobContext<'_>,
    media: &[&Media],
) -> Result<(Vec<Arc<Transcript>>, Vec<Value>), JobFailure> {
    let pixels = Arc::clone(&context.parts.pixels);
    let mut found = Vec::with_capacity(media.len());
    let mut changes = Vec::new();
    for (index, one) in media.iter().enumerate() {
        stop(context)?;
        let held =
            current(one).and_then(|reference| read_transcript(&pixels, &reference.digest).ok());
        if let Some(transcript) = held {
            found.push(Arc::new(transcript));
            continue;
        }
        tell(context, TRANSCRIBING, share(index, media.len()));
        let (transcript, reference, _) = context.portion(
            share(index, media.len()),
            share(index + 1, media.len()),
            |job| transcribe::transcript_of(job, one, None, false),
        )?;
        changes.push(json!({"op": "set_media_ai", "id": one.id, "transcript": reference}));
        found.push(Arc::new(transcript));
    }
    Ok((found, changes))
}

/// What `IntelliScript` worked out: its changes, and the id of the timeline that they make.
struct Assembled {
    worked: Worked,
    timeline: Id,
}

/// The timeline that lays `takes` (of each sentence, its best take first) of `media`, whose
/// transcripts are `transcripts` (in the order of `media`), worked out on `project` after the
/// changes `first` (see the module).
///
/// # Errors
/// `refused` where the project refuses the changes that commit the transcripts or the timeline.
fn script_worked(
    project: &Project,
    media: &[&Media],
    transcripts: &[Arc<Transcript>],
    first: Vec<Value>,
    takes: &[Vec<Take>],
    name: &str,
) -> Result<Assembled, JobFailure> {
    let mut worked = Worked::on(project);
    worked.take(first).map_err(refused)?;
    let timeline = new_timeline(media, name);
    worked
        .take(vec![json!({"op": "add_timeline", "timeline": timeline})])
        .map_err(refused)?;
    let id = worked
        .project
        .timelines
        .last()
        .map(|made| made.id.clone())
        .ok_or_else(|| refused("the timeline of IntelliScript was not added".to_owned()))?;
    let laying = Laying {
        timeline: &id,
        media,
        transcripts,
    };
    let mut at = 0_i64;
    // The frame after what is laid on each pair of tracks of alternatives, V2 and A2 first.
    let mut under: Vec<i64> = Vec::new();
    for sentence in takes {
        // The best take that can be laid goes on V1 and A1, and those after it under it.
        let mut left = sentence.iter();
        let Some(length) = left
            .by_ref()
            .find_map(|take| laying.lay(&mut worked, take, at, 0))
        else {
            continue;
        };
        for other in left {
            let free = under.iter().position(|end| *end <= at);
            let level = if let Some(level) = free {
                level
            } else {
                if alternatives(&mut worked, &id, under.len() + 2).is_err() {
                    continue;
                }
                under.push(0);
                under.len() - 1
            };
            if let Some(laid) = laying.lay(&mut worked, other, at, level + 1) {
                under[level] = at + laid;
            }
        }
        at += length;
    }
    Ok(Assembled {
        worked,
        timeline: id,
    })
}

/// What a take of `IntelliScript` is laid with: the timeline made, the media of the takes and
/// their transcripts, in the same order.
struct Laying<'a> {
    timeline: &'a str,
    media: &'a [&'a Media],
    transcripts: &'a [Arc<Transcript>],
}

impl Laying<'_> {
    /// `take` laid at frame `at` on the tracks of `level` (0: V1 and A1, 1: V2 and A2, …) by an
    /// `overwrite` of its media, its picture and its sound linked; the frames that it lasts. None
    /// where it cannot be laid, and nothing is then changed.
    fn lay(&self, worked: &mut Worked, take: &Take, at: i64, level: usize) -> Option<i64> {
        let media = self.media.get(take.of)?;
        let transcript = self.transcripts.get(take.of)?;
        let (from_us, to_us) = script::span_us(transcript, take, textcut::LEAD_US)?;
        let mut ranges = Vec::new();
        let mut begin = from_us;
        let words = transcript
            .words
            .get(take.first as usize..=take.last as usize)?;
        for word in words.iter().filter(|word| word.deleted) {
            if word.start_us > begin {
                ranges.push((begin, word.start_us));
            }
            begin = begin.max(word.end_us);
        }
        if begin < to_us {
            ranges.push((begin, to_us));
        }
        let mut tried = Worked::on(&worked.project);
        let mut next = at;
        for (start, end) in ranges {
            let source = source_of(media, start, end)?;
            let length = self.place(&mut tried, media, &source, next, level)?;
            next = next.checked_add(length)?;
        }
        if next <= at {
            return None;
        }
        worked.project = tried.project;
        worked.changes.extend(tried.changes);
        Some(next - at)
    }

    fn place(
        &self,
        worked: &mut Worked,
        media: &Media,
        source: &Value,
        at: i64,
        level: usize,
    ) -> Option<i64> {
        let (picture, sound) = (format!("V{}", level + 1), format!("A{}", level + 1));
        let video = media.facts.video.is_some();
        let edit = json!({
            "edit": "overwrite",
            "timeline": self.timeline,
            "source": source,
            "at": at,
            "video_track": video.then_some(picture.as_str()),
            "audio_track": media.facts.audio.is_some().then_some(sound.as_str()),
        });
        worked.take(vec![edit]).ok()?;
        let track = if video { &picture } else { &sound };
        clip_at(&worked.project, self.timeline, track, at).map(|clip| clip.length)
    }
}

/// The material of `media` from `from_us` to `to_us` of its time, in the ticks of its duration:
/// from the tick at or before `from_us` to the one at or after `to_us`, within the media. None
/// where nothing of it is left.
fn source_of(media: &Media, from_us: i64, to_us: i64) -> Option<Value> {
    let duration = media.facts.duration;
    let first = ticks_down(from_us, duration.scale).max(0);
    let last = textcut::ticks_up(to_us, duration.scale).min(duration.ticks);
    if first >= last {
        return None;
    }
    let from = Time {
        ticks: first,
        scale: duration.scale,
    };
    let to = Time {
        ticks: last,
        scale: duration.scale,
    };
    Some(json!({"kind": "media", "media": media.id, "from": from, "to": to}))
}

/// The ticks of `scale` that `us` microseconds are, rounded down.
fn ticks_down(us: i64, scale: u32) -> i64 {
    let ticks = (i128::from(us) * i128::from(scale)).div_euclid(1_000_000);
    i64::try_from(ticks).unwrap_or(if ticks < 0 { i64::MIN } else { i64::MAX })
}

/// The tracks of alternatives `V{number}` and `A{number}`, off, added to `timeline`.
///
/// # Errors
/// What the project refused.
fn alternatives(worked: &mut Worked, timeline: &str, number: usize) -> Result<(), String> {
    let mut picture = Track::new(format!("V{number}"), TrackKind::Video);
    picture.enabled = false;
    let mut sound = Track::new(format!("A{number}"), TrackKind::Audio);
    sound.enabled = false;
    worked.take(vec![
        json!({"op": "add_track", "timeline": timeline, "track": picture}),
        json!({"op": "add_track", "timeline": timeline, "track": sound}),
    ])
}

/// The timeline that `IntelliScript` lays its takes on, named `name`, its id to be given by the
/// engine: of the rate and the size of the first of `media` with a moving picture (turned where
/// the picture is, made even and within the bounds of a timeline), else of 24 frames a second and
/// 1920 by 1080; with the tracks V1 and A1.
fn new_timeline(media: &[&Media], name: &str) -> Timeline {
    let pictured = media
        .iter()
        .find_map(|media| media.facts.video.as_ref().filter(|video| !video.still));
    let rate = pictured.map_or(RATE_OF_SOUND, |video| video.rate);
    let mut timeline = Timeline::new(Id::new(), name, rate);
    if let Some(video) = pictured {
        let (width, height) = if video.rotation.rem_euclid(180) == 0 {
            (video.width, video.height)
        } else {
            (video.height, video.width)
        };
        timeline.width = even(width);
        timeline.height = even(height);
    }
    timeline.tracks = shared([
        Track::new("V1", TrackKind::Video),
        Track::new("A1", TrackKind::Audio),
    ]);
    timeline
}

/// `pixels` made even and within the sizes of a timeline, 16 to 16384.
fn even(pixels: u32) -> u32 {
    (pixels & !1).clamp(16, 16_384)
}

/// Run the job `remove_silence` (see the module).
///
/// # Errors
/// `job_fields` where the fields are not the job's or out of their bounds; `no_timeline`,
/// `no_clip` or `no_track` where what is named is not there; `locked` where a clip or a track
/// named is on a locked track; `no_speech` where a clip named has no sound; `cancelled`; and what
/// the reading of the sound, the VAD series or the transcript failed with (`model` where Silero
/// is not installed and the media has no transcript).
pub fn run_remove_silence(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked = fields_of::<Silence>(params, "remove_silence")?.checked()?;
    let project = snapshot(context);
    let timeline = timeline_of(&project, &asked.timeline)?;
    let groups = grouped(timeline, chosen_clips(timeline, &asked)?);
    let count = groups.iter().map(Vec::len).sum::<usize>();
    let mut heard: Vec<Vec<Sounding>> = Vec::with_capacity(groups.len());
    let mut done = 0;
    for group in &groups {
        let mut members = Vec::with_capacity(group.len());
        for clip in group {
            stop(context)?;
            tell(context, LISTENING, share(done, count));
            let sound = context.portion(share(done, count), share(done + 1, count), |job| {
                sound_of(job, &project, timeline.rate, clip, &asked)
            })?;
            members.push(Sounding {
                clip: clip.id.clone(),
                sound,
            });
            done += 1;
        }
        heard.push(members);
    }
    tell(context, CUTTING, 0.0);
    let media: Vec<_> = groups
        .iter()
        .flatten()
        .filter_map(|clip| media_of(&project, clip))
        .collect();
    let latest = for_edit(context, &project, &media, Some(timeline), false)?;
    let removed = silence_worked(&latest, timeline, &heard, asked.cutting());
    Ok(outcome(
        &latest,
        removed.worked.changes,
        json!({"removed": removed.removed}),
    ))
}

/// The fields of the job `remove_silence`, with their defaults (video spec §7.2).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Silence {
    timeline: Id,
    /// The clips decided on; else the clips of `tracks` within `from..to`.
    #[serde(default)]
    clips: Option<Vec<Id>>,
    /// The tracks of sound whose clips are decided on: those that are on where none are.
    #[serde(default)]
    tracks: Option<Vec<Id>>,
    #[serde(default)]
    from: Option<i64>,
    #[serde(default)]
    to: Option<i64>,
    /// How silence is told from sound.
    by: By,
    #[serde(default = "threshold_db")]
    threshold_db: f64,
    #[serde(default = "trim_ms")]
    pre_head_ms: i64,
    #[serde(default = "trim_ms")]
    post_tail_ms: i64,
    #[serde(default = "minimum_ms")]
    minimum_ms: i64,
    #[serde(default = "yes")]
    fades: bool,
    #[serde(default)]
    ripple: bool,
}

/// How Remove Silence tells silence from sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum By {
    /// By the level of the sound, against the threshold.
    Level,
    /// By speech: the VAD series, or the transcript.
    Speech,
}

/// The threshold of Remove Silence where none is given: −40 dBFS.
fn threshold_db() -> f64 {
    -40.0
}

/// Pre Head and Post Tail where none is given: 100 ms.
fn trim_ms() -> i64 {
    100
}

/// Minimum to Strip where none is given: 500 ms.
fn minimum_ms() -> i64 {
    500
}

/// True, for what is on unless it is turned off.
fn yes() -> bool {
    true
}

impl Silence {
    /// These fields, where they are within their bounds: a threshold from −120 to 0 dBFS, Pre
    /// Head and Post Tail from 0 to 10 s, Minimum to Strip from 0 to 10 minutes, clips named or
    /// tracks but not both, and frames `from` before `to`.
    ///
    /// # Errors
    /// `job_fields` where one is not.
    fn checked(self) -> Result<Silence, JobFailure> {
        let trims = [self.pre_head_ms, self.post_tail_ms];
        let fits = self.threshold_db.is_finite()
            && (QUIETEST_DB..=0.0).contains(&self.threshold_db)
            && trims
                .iter()
                .all(|trim| (0..=LONGEST_TRIM_MS).contains(trim))
            && (0..=LONGEST_MINIMUM_MS).contains(&self.minimum_ms);
        if !fits {
            return Err(fields(
                "remove_silence takes a threshold_db from -120 to 0, a pre_head_ms and a \
                 post_tail_ms from 0 to 10000, and a minimum_ms from 0 to 600000",
            ));
        }
        if self.clips.is_some() && self.tracks.is_some() {
            return Err(fields(
                "remove_silence names its clips, or the tracks whose clips it is of, not both",
            ));
        }
        if self.clips.as_ref().is_some_and(Vec::is_empty) {
            return Err(fields("remove_silence is asked of no clip"));
        }
        let (from, to) = self.window();
        if from >= to {
            return Err(fields(
                "the frames of remove_silence are none: from is before to",
            ));
        }
        Ok(self)
    }

    /// The frames that it cuts within: `[from, to)`, all where neither is given.
    fn window(&self) -> (i64, i64) {
        (self.from.unwrap_or(0), self.to.unwrap_or(i64::MAX))
    }

    /// What it does with the silences that it finds.
    fn cutting(&self) -> Cutting {
        Cutting {
            trim: Trim {
                pre_head_ms: self.pre_head_ms,
                post_tail_ms: self.post_tail_ms,
                minimum_ms: self.minimum_ms,
            },
            window: self.window(),
            fades: self.fades,
            ripple: self.ripple,
        }
    }
}

/// The clips of sound that Remove Silence decides on: those named (a clip of picture standing for
/// the clips of sound linked to it), or the clips that are on of the tracks named (of the tracks
/// of sound that are on and not locked, where none are) within its frames; each once, in order.
///
/// # Errors
/// `no_clip`, `no_track`; `locked` of a clip or a track named that is locked; `no_speech` of a
/// clip of picture named that is linked to no clip of sound; `job_fields` of a track named that
/// is not one of sound.
fn chosen_clips<'t>(timeline: &'t Timeline, asked: &Silence) -> Result<Vec<&'t Clip>, JobFailure> {
    let mut found: Vec<&Clip> = Vec::new();
    if let Some(ids) = &asked.clips {
        for id in ids {
            let (track, clip) = clip_in(timeline, id).ok_or_else(|| no_clip(id))?;
            if track.locked {
                return Err(locked(&track.id));
            }
            if track.kind == TrackKind::Audio {
                push_once(&mut found, clip);
                continue;
            }
            let sound = sound_linked(timeline, clip);
            if sound.is_empty() {
                return Err(no_sound(id));
            }
            for linked in sound {
                push_once(&mut found, linked);
            }
        }
        return Ok(found);
    }
    let (from, to) = asked.window();
    for track in sound_tracks(timeline, asked.tracks.as_deref())? {
        for clip in &track.clips {
            if clip.enabled && clip.start < to && from < clip.end() {
                push_once(&mut found, clip);
            }
        }
    }
    Ok(found)
}

/// `clip` put at the end of `found`, where it is not there yet.
fn push_once<'t>(found: &mut Vec<&'t Clip>, clip: &'t Clip) {
    if !found.iter().any(|held| held.id == clip.id) {
        found.push(clip);
    }
}

/// The tracks named, each a track of sound of `timeline` that is not locked; or, where none are,
/// its tracks of sound that are on and not locked.
///
/// # Errors
/// `no_track`; `job_fields` of a track that is not of sound; `locked`.
fn sound_tracks<'t>(
    timeline: &'t Timeline,
    named: Option<&[Id]>,
) -> Result<Vec<&'t Track>, JobFailure> {
    let Some(named) = named else {
        return Ok(timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Audio && track.enabled && !track.locked)
            .map(|track| &**track)
            .collect());
    };
    named
        .iter()
        .map(|id| {
            let track = timeline
                .tracks
                .iter()
                .find(|track| track.id == *id)
                .ok_or_else(|| no_track(id))?;
            if track.kind != TrackKind::Audio {
                return Err(fields(&format!("the track {id} is not a track of sound")));
            }
            if track.locked {
                return Err(locked(id));
            }
            Ok(&**track)
        })
        .collect()
}

/// The clips of sound that are on, on tracks that are not locked, of the group of linked clips
/// of `clip`; none of a clip in no group.
fn sound_linked<'t>(timeline: &'t Timeline, clip: &Clip) -> Vec<&'t Clip> {
    let Some(group) = &clip.link else {
        return Vec::new();
    };
    timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Audio && !track.locked)
        .flat_map(|track| track.clips.iter())
        .filter(|other| other.enabled && other.link.as_ref() == Some(group))
        .map(|other| &**other)
        .collect()
}

/// `chosen` in the groups that are cut together: each with the clips of sound of its group of
/// linked clips (itself alone, where it is in none), each clip in one group, in the order of the
/// first of each.
fn grouped<'t>(timeline: &'t Timeline, chosen: Vec<&'t Clip>) -> Vec<Vec<&'t Clip>> {
    let mut groups: Vec<Vec<&Clip>> = Vec::new();
    let mut placed: HashSet<&str> = HashSet::new();
    for clip in chosen {
        if placed.contains(clip.id.as_str()) {
            continue;
        }
        let mut members = sound_linked(timeline, clip);
        if !members.iter().any(|member| member.id == clip.id) {
            members.insert(0, clip);
        }
        for member in &members {
            placed.insert(member.id.as_str());
        }
        groups.push(members);
    }
    groups
}

/// The stretches of its media's time in which `clip`, on a timeline of `rate`, sounds, as
/// `asked` tells them (see the module).
///
/// # Errors
/// `no_speech` where it is cut from no media with sound; what reading its sound, its VAD series
/// or its transcript failed with.
fn sound_of(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    rate: Rate,
    clip: &Clip,
    asked: &Silence,
) -> Result<Vec<(i64, i64)>, JobFailure> {
    let media = media_of(project, clip)
        .filter(|media| media.facts.audio.is_some())
        .ok_or_else(|| no_sound(&clip.id))?;
    let places = Places::of(clip, rate).ok_or_else(|| no_sound(&clip.id))?;
    let (lowest, end) = places.span();
    let span = (
        textcut::us_down(lowest, places.scale()).max(0),
        silence::us_up(end, places.scale()),
    );
    match asked.by {
        By::Level => loud_in(context, media, span, asked.threshold_db - fixed_gain(clip)),
        By::Speech => speech_in(context, media, span),
    }
}

/// The gain of `clip` in decibels, where it is one number; 0 where it has keyframes.
fn fixed_gain(clip: &Clip) -> f64 {
    match &clip.gain_db {
        AudioParam::Fixed(db) => *db,
        AudioParam::Keys(_) => 0.0,
    }
}

/// The stretches of `span` of the time of `media` whose blocks of 10 ms sound at `threshold_db`
/// or above, its sound read at 16 kHz mono, 10 s at a time.
///
/// # Errors
/// `cancelled`; what reading the sound failed with.
fn loud_in(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    (from_us, to_us): (i64, i64),
    threshold_db: f64,
) -> Result<Vec<(i64, i64)>, JobFailure> {
    let mut sound = media_io::Sound::speech(media, LEVEL_RATE).map_err(|fault| faulted(&fault))?;
    let mut levels = Vec::new();
    let mut at = from_us;
    while at < to_us {
        stop(context)?;
        let end = at.saturating_add(PIECE_US).min(to_us);
        let samples = sound.read(at, end).map_err(|fault| faulted(&fault))?;
        levels.extend(silence::levels_db(&samples, LEVEL_BLOCK));
        at = end;
    }
    Ok(silence::loud(
        &levels,
        from_us,
        silence::BLOCK_US,
        threshold_db,
    ))
}

/// The stretches of `span` of the time of `media` that are speech: the segments of Silero over
/// its VAD series (`vad_of`, made where it is missing); where Silero is not installed, the words
/// of its transcript, where it has one of its file.
///
/// # Errors
/// What `vad_of` failed with (`model` where Silero is not installed and there is no transcript);
/// what reading the series failed with.
fn speech_in(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    span: (i64, i64),
) -> Result<Vec<(i64, i64)>, JobFailure> {
    match transcribe::vad_of(context, media) {
        Ok(series) => {
            let (first, probabilities) = probabilities_in(&series, span)?;
            Ok(speech_of_probabilities(&probabilities, first))
        }
        Err(failure) if failure.reason == "model" => {
            let pixels = Arc::clone(&context.parts.pixels);
            match current(media).map(|reference| read_transcript(&pixels, &reference.digest)) {
                Some(Ok(transcript)) => Ok(silence::spoken(&transcript)),
                _ => Err(failure),
            }
        }
        Err(failure) => Err(failure),
    }
}

/// The probabilities of speech that `series` holds of the blocks of 32 ms over `span` of media
/// time (0 of one not held), and the block that they begin at.
///
/// # Errors
/// What reading the series failed with.
fn probabilities_in(
    series: &Series,
    (from_us, to_us): (i64, i64),
) -> Result<(i64, Vec<f32>), JobFailure> {
    let block = silence::VAD_BLOCK_US;
    let first = from_us.div_euclid(block).max(0);
    let end = to_us.saturating_add(block - 1).div_euclid(block);
    let mut found = Vec::with_capacity(usize::try_from(end - first).unwrap_or(0));
    for item in first..end {
        let held = series.get(item).map_err(|error| stored(&error))?;
        found.push(
            held.and_then(|bytes| bytes.first().copied())
                .map_or(0.0, |byte| f32::from(byte) / 255.0),
        );
    }
    Ok((first, found))
}

/// The stretches of media time that Silero's segments of `probabilities` say are speech, at its
/// defaults, `probabilities` being those of the blocks of the VAD series from block `first` on.
fn speech_of_probabilities(probabilities: &[f32], first: i64) -> Vec<(i64, i64)> {
    let samples = probabilities.len() * silero::CHUNK;
    let segments = silero::segments(probabilities, &silero::VadOptions::default(), samples);
    let offset = first.saturating_mul(silence::VAD_BLOCK_US);
    silence::speech_of(&segments, silero::RATE)
        .into_iter()
        .map(|(start, end)| (start.saturating_add(offset), end.saturating_add(offset)))
        .collect()
}

/// What Remove Silence does with the silences that it finds: what it keeps of them, the frames
/// that it cuts within, whether the pieces left fade, and whether the cuts ripple.
#[derive(Clone, Copy, Debug)]
struct Cutting {
    trim: Trim,
    window: (i64, i64),
    fades: bool,
    ripple: bool,
}

/// A clip of sound, and the stretches of its media's time that sound.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sounding {
    clip: Id,
    sound: Vec<(i64, i64)>,
}

/// A clip of sound that Remove Silence decides on: its track, the clip as it was, and the frames
/// that are silent in it.
struct Decided<'t> {
    track: &'t str,
    clip: &'t Clip,
    member: Member,
}

/// What Remove Silence worked out: its changes, and the frames that they took out.
struct Silenced {
    worked: Worked,
    removed: i64,
}

/// What Remove Silence changes of `timeline` of `project`, its clips decided on in `groups` with
/// what sounds in each (see the module).
fn silence_worked(
    project: &Project,
    timeline: &Timeline,
    groups: &[Vec<Sounding>],
    cutting: Cutting,
) -> Silenced {
    let decided: Vec<Vec<Decided<'_>>> = groups
        .iter()
        .map(|group| {
            decide(
                timeline,
                group,
                Trim {
                    minimum_ms: 0,
                    pre_head_ms: 0,
                    post_tail_ms: 0,
                },
            )
        })
        .collect();
    if cutting.ripple {
        let all: Vec<Decided<'_>> = decided.into_iter().flatten().collect();
        let ranges = ranges_of(&all, cutting.window, timeline, cutting.trim);
        return rippled_silence(project, timeline, &all, &ranges, cutting);
    }
    gaps_of_silence(project, timeline, &decided, cutting)
}

/// Each clip of `group` that is on `timeline`, and its silent frames.
fn decide<'t>(timeline: &'t Timeline, group: &[Sounding], trim: Trim) -> Vec<Decided<'t>> {
    group
        .iter()
        .filter_map(|heard| {
            let (track, clip) = clip_in(timeline, &heard.clip)?;
            let silent = silence::silent_ranges(clip, timeline.rate, &heard.sound, trim);
            Some(Decided {
                track: &track.id,
                clip,
                member: Member {
                    start: clip.start,
                    end: clip.end(),
                    silent,
                },
            })
        })
        .collect()
}

/// The frames cut of clips cut together, within `window`: where each that has them is silent.
fn ranges_of(
    decided: &[Decided<'_>],
    window: (i64, i64),
    timeline: &Timeline,
    trim: Trim,
) -> Vec<(i64, i64)> {
    let members: Vec<Member> = decided.iter().map(|one| one.member.clone()).collect();
    silence::within(
        &silence::common_trimmed(&members, timeline.rate, trim),
        window.0,
        window.1,
    )
}

/// Remove Silence leaving gaps: each group's ranges cut out of its clips ([`cut_gap`]), then its
/// pieces of sound faded where `cutting` says so.
fn gaps_of_silence(
    project: &Project,
    timeline: &Timeline,
    groups: &[Vec<Decided<'_>>],
    cutting: Cutting,
) -> Silenced {
    let mut worked = Worked::on(project);
    let mut removed = 0;
    let mut made: Vec<Vec<(i64, i64)>> = Vec::with_capacity(groups.len());
    for group in groups {
        let clips: Vec<&Clip> = group.iter().map(|one| one.clip).collect();
        let mut ids = group_ids(timeline, &clips);
        let mut cut = Vec::new();
        for range in ranges_of(group, cutting.window, timeline, cutting.trim) {
            if cut_gap(&mut worked, &timeline.id, &mut ids, range).is_ok() {
                removed += range.1 - range.0;
                cut.push(range);
            }
        }
        made.push(cut);
    }
    if cutting.fades {
        for (group, cut) in groups.iter().zip(&made) {
            for one in group {
                fade_pieces(
                    &mut worked,
                    timeline,
                    one,
                    cut,
                    &|frame: i64| frame,
                    cutting,
                );
            }
        }
    }
    Silenced { worked, removed }
}

/// Remove Silence rippling: `ranges` taken out of every track that is not locked, the last first,
/// then the pieces of sound of `decided` faded where `cutting` says so, found where the ripples
/// moved them.
fn rippled_silence(
    project: &Project,
    timeline: &Timeline,
    decided: &[Decided<'_>],
    ranges: &[(i64, i64)],
    cutting: Cutting,
) -> Silenced {
    let mut worked = Worked::on(project);
    let mut applied: Vec<(i64, i64)> = Vec::new();
    for &(from, to) in ranges.iter().rev() {
        let edit = json!({
            "edit": "ripple_delete_range",
            "timeline": timeline.id,
            "from": from,
            "to": to,
        });
        if worked.take(vec![edit]).is_ok() {
            applied.push((from, to));
        }
    }
    applied.reverse();
    let removed = applied.iter().map(|(from, to)| to - from).sum();
    if cutting.fades {
        let moved = |frame: i64| silence::rippled(frame, &applied);
        for one in decided {
            fade_pieces(&mut worked, timeline, one, &applied, &moved, cutting);
        }
    }
    Silenced { worked, removed }
}

/// The ids of the clips of `members`, and of every clip on a track that is not locked of their
/// groups of linked clips: what a cut of them takes along.
fn group_ids(timeline: &Timeline, members: &[&Clip]) -> HashSet<Id> {
    let groups: HashSet<&str> = members
        .iter()
        .filter_map(|clip| clip.link.as_deref())
        .collect();
    let mut ids: HashSet<Id> = members.iter().map(|clip| clip.id.clone()).collect();
    for track in timeline.tracks.iter().filter(|track| !track.locked) {
        for clip in &track.clips {
            if clip
                .link
                .as_deref()
                .is_some_and(|group| groups.contains(group))
            {
                ids.insert(clip.id.clone());
            }
        }
    }
    ids
}

/// The range `[from, to)` cut out of the clips of a group, `ids` (updated to the pieces that are
/// left): each end bladed where a clip of the group lies across it (the clips linked to that one
/// cut with it), then every clip of the group within the range taken away, which leaves a gap.
/// All of it or none: where a change is refused, the copy is left as it was.
///
/// # Errors
/// Why a change was refused, or that nothing of the group lies in the range.
fn cut_gap(
    worked: &mut Worked,
    timeline: &str,
    ids: &mut HashSet<Id>,
    (from, to): (i64, i64),
) -> Result<(), String> {
    let mut tried = Worked::on(&worked.project);
    let mut group = ids.clone();
    for at in [from, to] {
        // The pieces that the blade at `from` made are of the group when the one at `to` is made.
        let tracks = across(&tried.project, timeline, &group, at);
        if tracks.is_empty() {
            continue;
        }
        let before = clip_ids(&tried.project, timeline);
        tried.take(vec![json!({
            "edit": "blade",
            "timeline": timeline,
            "at": at,
            "tracks": tracks,
            "linked": true,
        })])?;
        group.extend(
            clip_ids(&tried.project, timeline)
                .difference(&before)
                .cloned(),
        );
    }
    let gone = within_ids(&tried.project, timeline, &group, (from, to));
    if gone.is_empty() {
        return Err(format!(
            "no clip of the group lies from frame {from} to {to}"
        ));
    }
    tried.take(
        gone.iter()
            .map(|id| json!({"op": "remove_clip", "timeline": timeline, "id": id}))
            .collect(),
    )?;
    for id in &gone {
        group.remove(id);
    }
    *ids = group;
    worked.project = tried.project;
    worked.changes.extend(tried.changes);
    Ok(())
}

/// Each piece that the cuts `made` (in order and apart) left of the clip of `one`, faded where a
/// cut made one of its ends (see the module): found in the worked project on its track, where
/// `moved` puts the frame that it began at. A piece whose fades would not change, or that is not
/// found, is left as it is.
fn fade_pieces(
    worked: &mut Worked,
    timeline: &Timeline,
    one: &Decided<'_>,
    made: &[(i64, i64)],
    moved: &dyn Fn(i64) -> i64,
    cutting: Cutting,
) {
    let head = silence::frames_up(cutting.trim.pre_head_ms, timeline.rate);
    let tail = silence::frames_up(cutting.trim.post_tail_ms, timeline.rate);
    for piece in silence::pieces(one.clip.start, one.clip.end(), made) {
        if !piece.head && !piece.tail {
            continue;
        }
        let found = clip_at(&worked.project, &timeline.id, one.track, moved(piece.from))
            .map(|clip| (clip.id.clone(), (clip.fade_in, clip.fade_out)));
        let Some((id, kept)) = found else {
            continue;
        };
        let fades = silence::fades(piece, kept, head, tail);
        if fades == kept {
            continue;
        }
        let change = json!({
            "op": "set_clip",
            "timeline": timeline.id,
            "id": id,
            "fade_in": fades.0,
            "fade_out": fades.1,
        });
        // A fade that is refused leaves the piece as the cuts left it.
        let _ = worked.take(vec![change]);
    }
}

/// The tracks of `timeline` that are not locked on which a clip of `ids` lies across frame `at`,
/// in their order: those that a blade of the group there names, so that every clip of the group
/// is cut there, whatever group of linked clips an earlier cut left it in.
fn across(project: &Project, timeline: &str, ids: &HashSet<Id>, at: i64) -> Vec<Id> {
    timeline_in(project, timeline).map_or_else(Vec::new, |timeline| {
        timeline
            .tracks
            .iter()
            .filter(|track| !track.locked)
            .filter(|track| {
                track
                    .clips
                    .iter()
                    .any(|clip| ids.contains(&clip.id) && clip.start < at && at < clip.end())
            })
            .map(|track| track.id.clone())
            .collect()
    })
}

/// The ids of every clip of `timeline`.
fn clip_ids(project: &Project, timeline: &str) -> HashSet<Id> {
    timeline_in(project, timeline).map_or_else(HashSet::new, |timeline| {
        timeline
            .tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .map(|clip| clip.id.clone())
            .collect()
    })
}

/// The ids of the clips of `ids` on tracks of `timeline` that are not locked that lie within
/// `[from, to)`, in the order of the tracks and of their clips.
fn within_ids(
    project: &Project,
    timeline: &str,
    ids: &HashSet<Id>,
    (from, to): (i64, i64),
) -> Vec<Id> {
    timeline_in(project, timeline).map_or_else(Vec::new, |timeline| {
        timeline
            .tracks
            .iter()
            .filter(|track| !track.locked)
            .flat_map(|track| track.clips.iter())
            .filter(|clip| ids.contains(&clip.id) && from <= clip.start && clip.end() <= to)
            .map(|clip| clip.id.clone())
            .collect()
    })
}

/// Run the job `checkerboard {timeline, clips}` or `{timeline, track, from, to}` (see the
/// module).
///
/// # Errors
/// `job_fields` where the fields are not the job's, or name neither clips nor a track and its
/// frames, or both; `no_timeline`, `no_clip`, `no_track`; `locked`; `no_speech` where a clip has
/// no sound, no clip of sound is named, or no speaker is heard in them; `cancelled`; what the
/// transcription or the speakers of a media failed with (`model` among them); `refused` where the
/// project refuses what it changes.
pub fn run_checkerboard(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked: Checker = fields_of(params, "checkerboard")?;
    let project = snapshot(context);
    let timeline = timeline_of(&project, &asked.timeline)?;
    let chosen = split_clips(timeline, &asked)?;
    let media = media_split(&project, &chosen)?;
    let heard = heard_with_speakers(context, &project, &media)?;
    tell(context, CUTTING, 0.0);
    let tracks: Vec<Id> = chosen.iter().map(|one| one.track.id.clone()).collect();
    let said = |media: &Media| heard.transcripts.get(&media.id).cloned();
    let (words, _) =
        textcut::timeline_words(&project, timeline, Some(tracks.as_slice()), None, &said);
    let splits: Vec<Split> = chosen
        .iter()
        .map(|one| {
            let of_clip: Vec<_> = words
                .iter()
                .filter(|word| word.clip == one.clip.id)
                .cloned()
                .collect();
            Split {
                track: one.track.id.clone(),
                clip: one.clip.id.clone(),
                parts: silence::parts(&of_clip, one.frames.0, one.frames.1),
            }
        })
        .collect();
    if splits.iter().all(|split| split.parts.is_empty()) {
        return Err(JobFailure::new(
            "no_speech",
            "no speaker is heard in the clips of the checkerboard",
        ));
    }
    let latest = for_edit(context, &project, &media, Some(timeline), true)?;
    let laid = checkerboard_worked(
        &latest,
        timeline,
        heard.changes,
        &splits,
        &heard.speakers,
        asked.speaker_label.as_deref().unwrap_or("Speaker"),
    )?;
    Ok(outcome(
        &latest,
        laid.worked.changes,
        json!({"tracks": laid.tracks}),
    ))
}

/// The fields of the job `checkerboard`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checker {
    timeline: Id,
    #[serde(default)]
    speaker_label: Option<String>,
    /// The clips of sound split; else the clips of `track` within `from..to`.
    #[serde(default)]
    clips: Option<Vec<Id>>,
    #[serde(default)]
    track: Option<Id>,
    #[serde(default)]
    from: Option<i64>,
    #[serde(default)]
    to: Option<i64>,
}

/// A clip that the checkerboard splits, as the job read it: its track, the clip, and the frames
/// of it that are split.
struct Chosen<'t> {
    track: &'t Track,
    clip: &'t Clip,
    frames: (i64, i64),
}

/// The clips that the checkerboard splits (see the module): those named that are on (a clip of
/// picture standing for the clips of sound linked to it), each whole; or those of `track` that
/// are on and lie in `from..to`, each within those frames.
///
/// # Errors
/// `job_fields`, `no_clip`, `no_track`, `locked`; `no_speech` where no clip of sound is left.
fn split_clips<'t>(timeline: &'t Timeline, asked: &Checker) -> Result<Vec<Chosen<'t>>, JobFailure> {
    let mut found: Vec<Chosen<'t>> = Vec::new();
    let mut add = |track: &'t Track, clip: &'t Clip, frames: (i64, i64)| {
        if clip.enabled && !found.iter().any(|held| held.clip.id == clip.id) {
            found.push(Chosen {
                track,
                clip,
                frames,
            });
        }
    };
    match (&asked.clips, &asked.track, asked.from, asked.to) {
        (Some(ids), None, None, None) if !ids.is_empty() => {
            for id in ids {
                let (track, clip) = clip_in(timeline, id).ok_or_else(|| no_clip(id))?;
                if track.locked {
                    return Err(locked(&track.id));
                }
                if track.kind == TrackKind::Audio {
                    add(track, clip, (clip.start, clip.end()));
                    continue;
                }
                for linked in sound_linked(timeline, clip) {
                    if let Some((track, clip)) = clip_in(timeline, &linked.id) {
                        add(track, clip, (clip.start, clip.end()));
                    }
                }
            }
        }
        (None, Some(id), Some(from), Some(to)) if from < to => {
            let track = sound_tracks(timeline, Some(std::slice::from_ref(id)))?
                .into_iter()
                .next()
                .ok_or_else(|| no_track(id))?;
            for clip in &track.clips {
                let clip: &'t Clip = clip;
                if lies_in(clip, (from, to)) {
                    add(track, clip, (clip.start.max(from), clip.end().min(to)));
                }
            }
        }
        _ => {
            return Err(fields(
                "a checkerboard names its clips, or a track and the frames from and to within \
                 it, from before to",
            ))
        }
    }
    if found.is_empty() {
        return Err(JobFailure::new(
            "no_speech",
            "the checkerboard is asked of no clip of sound that is on",
        ));
    }
    Ok(found)
}

/// The media of the clips split, each once, in their order.
///
/// # Errors
/// `no_speech` of a clip cut from no media with sound.
fn media_split<'p>(
    project: &'p Project,
    chosen: &[Chosen<'_>],
) -> Result<Vec<&'p Media>, JobFailure> {
    let mut found: Vec<&Media> = Vec::new();
    for one in chosen {
        let media = media_of(project, one.clip)
            .filter(|media| media.facts.audio.is_some())
            .ok_or_else(|| no_sound(&one.clip.id))?;
        if !found.iter().any(|held| held.id == media.id) {
            found.push(media);
        }
    }
    Ok(found)
}

/// The transcripts with speakers of the media split, by media id; the changes that commit those
/// that the job made or gave speakers (the project's speakers and voices first, then each media's
/// transcript); and the project's speakers as those changes leave them.
struct Heard {
    transcripts: HashMap<Id, Arc<Transcript>>,
    changes: Vec<Value>,
    speakers: Vec<Speaker>,
}

/// The transcript with speakers of each of `media` (see the module): the one of its file where
/// it has speakers; else that one or, where it has none, one made now, given speakers by
/// `speakers::assign` with the project's speakers and voices as the media before left them.
///
/// # Errors
/// `cancelled`; what the transcription or `assign` failed with; `failed` where the transcripts
/// or the voices cannot be put in the pixel store.
fn heard_with_speakers(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    media: &[&Media],
) -> Result<Heard, JobFailure> {
    let pixels = Arc::clone(&context.parts.pixels);
    let mut heard = Heard {
        transcripts: HashMap::new(),
        changes: Vec::new(),
        speakers: project.ai.speakers.clone(),
    };
    let mut voices: Option<VoicePrints> = None;
    let mut voices_read = false;
    for (index, one) in media.iter().enumerate() {
        stop(context)?;
        let held = current(one).and_then(|reference| {
            read_transcript(&pixels, &reference.digest)
                .ok()
                .map(|transcript| (transcript, reference.clone()))
        });
        if let Some((transcript, reference)) = &held {
            if reference.speakers {
                heard
                    .transcripts
                    .insert(one.id.clone(), Arc::new(transcript.clone()));
                continue;
            }
        }
        let start = share(index, media.len());
        let end = share(index + 1, media.len());
        let middle = f64::midpoint(start, end);
        let (transcript, reference) = if let Some(found) = held {
            found
        } else {
            tell(context, TRANSCRIBING, start);
            let (transcript, reference, _) = context.portion(start, middle, |job| {
                transcribe::transcript_of(job, one, None, false)
            })?;
            (transcript, reference)
        };
        if !voices_read {
            voices = project
                .ai
                .voices
                .as_deref()
                .map(|digest| analyses::get::<VoicePrints>(&pixels, digest))
                .transpose()
                .map_err(|fault| faulted(&fault))?;
            voices_read = true;
        }
        tell(context, SPEAKERS, middle);
        let assigned = context.portion(middle, end, |job| {
            speakers::assign(
                job,
                one,
                &transcript,
                &heard.speakers,
                voices.as_ref(),
                None,
            )
        })?;
        heard.speakers = assigned.speakers;
        voices = Some(assigned.voices);
        let digest =
            analyses::put(&pixels, &assigned.transcript).map_err(|fault| faulted(&fault))?;
        let made = TranscriptRef {
            digest,
            speakers: true,
            ..reference
        };
        heard
            .changes
            .push(json!({"op": "set_media_ai", "id": one.id, "transcript": made}));
        heard
            .transcripts
            .insert(one.id.clone(), Arc::new(assigned.transcript));
    }
    if !heard.changes.is_empty() {
        let voices = voices
            .map(|voices| analyses::put(&pixels, &voices))
            .transpose()
            .map_err(|fault| faulted(&fault))?;
        heard.changes.insert(
            0,
            json!({"op": "set_project_ai", "speakers": heard.speakers, "voices": voices}),
        );
    }
    Ok(heard)
}

/// A clip that the checkerboard splits: its track, the clip, and the parts of it that each
/// speaker says.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Split {
    track: Id,
    clip: Id,
    parts: Vec<Part>,
}

/// What the checkerboard worked out: its changes, and the tracks that it made, one a speaker.
struct Laid {
    worked: Worked,
    tracks: Vec<Id>,
}

/// What the checkerboard changes of `timeline` of `project` after the changes `first` (see the
/// module): a track for each of `speakers` that says a part of `splits`, in their order, and on
/// it a copy of each clip cut to each of its parts; the clips split turned off.
///
/// # Errors
/// `refused` where the project refuses one of them.
fn checkerboard_worked(
    project: &Project,
    timeline: &Timeline,
    first: Vec<Value>,
    splits: &[Split],
    speakers: &[Speaker],
    label: &str,
) -> Result<Laid, JobFailure> {
    let mut worked = Worked::on(project);
    worked.take(first).map_err(refused)?;
    let says = |speaker: &Speaker| {
        splits
            .iter()
            .any(|split| split.parts.iter().any(|part| part.speaker == speaker.id))
    };
    let format = splits
        .first()
        .and_then(|split| track_in(project, &timeline.id, &split.track))
        .map_or_else(TrackAudio::default, |track| track.audio.clone());
    let mut tracks: HashMap<&str, Id> = HashMap::new();
    let mut made = Vec::new();
    for (place, speaker) in speakers.iter().enumerate() {
        if !says(speaker) {
            continue;
        }
        let id = new_track(
            &mut worked,
            &timeline.id,
            &speaker_name(place, speaker, label),
            &format,
        )
        .map_err(refused)?;
        tracks.insert(speaker.id.as_str(), id.clone());
        made.push(id);
    }
    for split in splits {
        if split.parts.is_empty() {
            continue;
        }
        let pieces = pieces_of(project, &timeline.id, split)?;
        for (part, piece) in split.parts.iter().zip(pieces) {
            let Some(track) = tracks.get(part.speaker.as_str()) else {
                continue;
            };
            let copy = Clip {
                id: Id::new(),
                link: None,
                enabled: true,
                ..piece
            };
            worked
                .take(vec![json!({
                    "op": "insert_clip",
                    "timeline": timeline.id,
                    "track": track,
                    "clip": copy,
                })])
                .map_err(refused)?;
        }
        // The turns of silence::parts cover exactly the selected range, including
        // silence before the first and after the last spoken word.
        let (Some(first), Some(last)) = (split.parts.first(), split.parts.last()) else {
            continue;
        };
        let (_, original) = clip_in(timeline, &split.clip).ok_or_else(|| no_clip(&split.clip))?;
        for at in [first.from, last.to] {
            if original.start < at && at < original.end() {
                worked
                    .take(vec![json!({
                        "edit": "blade", "timeline": timeline.id, "at": at,
                        "tracks": [split.track], "linked": false,
                    })])
                    .map_err(refused)?;
            }
        }
        let middle = track_in(&worked.project, &timeline.id, &split.track)
            .and_then(|track| {
                track
                    .clips
                    .iter()
                    .find(|c| c.start == first.from && c.end() == last.to)
            })
            .map(|clip| clip.id.clone())
            .ok_or_else(|| no_clip(&split.clip))?;
        worked
            .take(vec![json!({
                "op": "set_clip",
                "timeline": timeline.id,
                "id": middle,
                "enabled": false,
            })])
            .map_err(refused)?;
    }
    Ok(Laid {
        worked,
        tracks: made,
    })
}

/// The name of the track of `speaker`, at `place` among the project's: its name, else "Speaker"
/// and its place from 1, as the page shows it.
fn speaker_name(place: usize, speaker: &Speaker, label: &str) -> String {
    if speaker.name.is_empty() {
        format!("{label} {}", place + 1)
    } else {
        speaker.name.clone()
    }
}

/// A new track of sound named `name`, of the format, the channels and their order of `like`,
/// added after the last track of `timeline`; its id, the one that the engine gives it, found on
/// a copy first so that the clips put on it may name it.
///
/// # Errors
/// What the project refused.
fn new_track(
    worked: &mut Worked,
    timeline: &str,
    name: &str,
    like: &TrackAudio,
) -> Result<Id, String> {
    let mut track = Track::new(Id::new(), TrackKind::Audio);
    name.clone_into(&mut track.name);
    track.audio = TrackAudio {
        format: like.format,
        channels: like.channels,
        order: like.order,
        ..TrackAudio::default()
    };
    let mut probe = worked.project.clone();
    applied(
        &mut probe,
        &json!({"op": "add_track", "timeline": timeline, "track": track}),
    )?;
    let id = timeline_in(&probe, timeline)
        .and_then(|found| found.tracks.last())
        .map(|added| added.id.clone())
        .ok_or_else(|| format!("the track {name} was not added"))?;
    track.id.clone_from(&id);
    worked.take(vec![
        json!({"op": "add_track", "timeline": timeline, "track": track}),
    ])?;
    Ok(id)
}

/// The pieces of the clip of `split`, one for each of its parts in their order: the clip cut at
/// the ends of its parts on a copy of `project` as the blade cuts it, so that each piece shows
/// what the clip shows there, at its speed or along its speed points, with all its settings.
///
/// # Errors
/// `refused` where a cut is refused or a piece is not found.
fn pieces_of(project: &Project, timeline: &str, split: &Split) -> Result<Vec<Clip>, JobFailure> {
    let clip = timeline_in(project, timeline)
        .and_then(|found| clip_in(found, &split.clip))
        .map(|(_, clip)| clip.clone())
        .ok_or_else(|| no_clip(&split.clip))?;
    let ends: BTreeSet<i64> = split
        .parts
        .iter()
        .flat_map(|part| [part.from, part.to])
        .filter(|&at| clip.start < at && at < clip.end())
        .collect();
    let mut cut = project.clone();
    for at in ends {
        let blade = json!({
            "edit": "blade",
            "timeline": timeline,
            "at": at,
            "tracks": [split.track],
            "linked": false,
        });
        applied(&mut cut, &blade).map_err(refused)?;
    }
    let track = track_in(&cut, timeline, &split.track).ok_or_else(|| no_track(&split.track))?;
    split
        .parts
        .iter()
        .map(|part| {
            track
                .clips
                .iter()
                .find(|piece| piece.start == part.from)
                .map(|piece| (**piece).clone())
                .ok_or_else(|| {
                    refused(format!(
                        "no piece of clip {} begins at frame {}",
                        split.clip, part.from
                    ))
                })
        })
        .collect()
}

/// The lane of a job of this module (video spec §7.2): the checkerboard's is that of the
/// transcription that it may run; `IntelliScript` and Remove Silence run on the processor.
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    match params.get("kind").and_then(Value::as_str) {
        Some("checkerboard" | "intelliscript") => {
            transcribe::lane(parts, &json!({"kind": "transcribe"}))
        }
        _ => Lane::Cpu,
    }
}

/// The series that a job of `params` makes, by media id: none. Remove Silence by speech reads
/// the `vad` series, which the transcription's own module makes and names.
///
/// # Errors
/// None.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature that every module of a kind of job has (video spec §7.9)"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// Changes worked out on a copy of a project (see the module): the copy as they leave it, and
/// the changes as the wire writes them, in their order.
struct Worked {
    project: Project,
    changes: Vec<Value>,
}

impl Worked {
    /// Nothing worked out yet on a copy of `project`.
    fn on(project: &Project) -> Worked {
        Worked {
            project: project.clone(),
            changes: Vec::new(),
        }
    }

    /// `changes` applied to the copy in their order and kept, where every one of them is taken;
    /// else the copy is left as it was, and none of them is kept.
    ///
    /// # Errors
    /// Why the first that was refused was, or why one is not a change.
    fn take(&mut self, changes: Vec<Value>) -> Result<(), String> {
        let mut tried = self.project.clone();
        for change in &changes {
            applied(&mut tried, change)?;
        }
        self.project = tried;
        self.changes.extend(changes);
        Ok(())
    }
}

/// The change that the wire writes as `change` applied to `project`, as the session applies a
/// change of a transaction: an operation as `clavilux_model::apply` does, an edit as
/// `clavilux_model::expand` does.
///
/// # Errors
/// It is no change, or why it was refused; `project` is then left as it was.
fn applied(project: &mut Project, change: &Value) -> Result<(), String> {
    let change: Change =
        serde_json::from_value(change.clone()).map_err(|error| error.to_string())?;
    match change {
        Change::Op(op) => apply(project, op)
            .map(drop)
            .map_err(|error| error.to_string()),
        Change::Edit(edit) => expand(project, edit)
            .map(drop)
            .map_err(|error| error.to_string()),
    }
}

/// What a job commits of what it worked out on `read` (see the module): `changes`, one step,
/// applied only where the project is still `read`.
fn outcome(read: &Arc<Project>, changes: Vec<Value>, result: Value) -> JobOutcome {
    let read = Arc::clone(read);
    JobOutcome {
        changes,
        check: Box::new(move |now: &Project| same_project(now, &read)),
        result,
        unrecorded: false,
    }
}

/// The fields of a job of `kind` in `params`, its `kind` aside.
///
/// # Errors
/// `job_fields` where they are not those of the job.
fn fields_of<T: DeserializeOwned>(params: &Value, kind: &str) -> Result<T, JobFailure> {
    let mut asked = params.as_object().cloned().unwrap_or_default();
    asked.remove("kind");
    serde_json::from_value(Value::Object(asked))
        .map_err(|error| fields(&format!("the fields of the job {kind}: {error}")))
}

/// Allocate edit IDs against the latest snapshot, provided all analysis inputs remain current.
fn for_edit(
    context: &VideoJobContext<'_>,
    read: &Project,
    media: &[&Media],
    timeline: Option<&Timeline>,
    speakers: bool,
) -> Result<Arc<Project>, JobFailure> {
    let now = snapshot(context);
    if !media.iter().all(|source| {
        media_in(&now, &source.id).is_some_and(|current| {
            current.identity == source.identity
                && current.facts == source.facts
                && current.ai.transcript == source.ai.transcript
                && current.audio_config == source.audio_config
        })
    }) || timeline.is_some_and(|t| timeline_of(&now, &t.id).ok() != Some(t))
        || (speakers && (now.ai.speakers != read.ai.speakers || now.ai.voices != read.ai.voices))
    {
        return Err(JobFailure::new(
            "stale",
            "source media, transcript or target timeline changed",
        ));
    }
    Ok(now)
}

/// The project as a job reads it.
fn snapshot(context: &VideoJobContext<'_>) -> Arc<Project> {
    context.parts.state.blocking_lock().snapshot()
}

/// Tell how far a job has come: `share` of its stage `stage`.
fn tell(context: &mut VideoJobContext<'_>, stage: &'static str, share: f64) {
    (context.progress)(Progress {
        stage,
        share,
        done: None,
        eta: None,
    });
}

/// Go on, unless the job was cancelled.
///
/// # Errors
/// `cancelled` where it was.
fn stop(context: &VideoJobContext<'_>) -> Result<(), JobFailure> {
    if context.cancelled() {
        Err(JobFailure::new("cancelled", "the job was cancelled"))
    } else {
        Ok(())
    }
}

/// `part` of `whole`, a share of 0 to 1 (all of nothing).
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of clips and media, far below where an f64 loses one"
)]
fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        part as f64 / whole as f64
    }
}

/// The timeline `id` of `project`.
fn timeline_in<'p>(project: &'p Project, id: &str) -> Option<&'p Timeline> {
    project
        .timelines
        .iter()
        .find(|timeline| timeline.id == id)
        .map(|timeline| &**timeline)
}

/// The timeline `id` of `project`, as a job reads it.
///
/// # Errors
/// `no_timeline` where it is not there.
fn timeline_of<'p>(project: &'p Project, id: &str) -> Result<&'p Timeline, JobFailure> {
    timeline_in(project, id).ok_or_else(|| {
        JobFailure::new(
            "no_timeline",
            format!("there is no timeline {id} in the project"),
        )
    })
}

/// The track `id` of the timeline `timeline` of `project`.
fn track_in<'p>(project: &'p Project, timeline: &str, id: &str) -> Option<&'p Track> {
    timeline_in(project, timeline)?
        .tracks
        .iter()
        .find(|track| track.id == id)
        .map(|track| &**track)
}

/// The clip `id` of `timeline`, and its track.
fn clip_in<'t>(timeline: &'t Timeline, id: &str) -> Option<(&'t Track, &'t Clip)> {
    timeline.tracks.iter().find_map(|track| {
        track
            .clips
            .iter()
            .find(|clip| clip.id == id)
            .map(|clip| (&**track, &**clip))
    })
}

/// The clip of `track` of the timeline `timeline` of `project` that begins at frame `start`.
fn clip_at<'p>(project: &'p Project, timeline: &str, track: &str, start: i64) -> Option<&'p Clip> {
    track_in(project, timeline, track)?
        .clips
        .iter()
        .find(|clip| clip.start == start)
        .map(|clip| &**clip)
}

/// The media `id` of `project`.
fn media_in<'p>(project: &'p Project, id: &str) -> Option<&'p Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// The media that `clip` is cut from.
fn media_of<'p>(project: &'p Project, clip: &Clip) -> Option<&'p Media> {
    media_in(project, clip.media()?)
}

/// Fields of a job that it does not take (`job_fields`).
fn fields(message: &str) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// A clip that is not on the timeline (`no_clip`).
fn no_clip(id: &str) -> JobFailure {
    JobFailure::new("no_clip", format!("there is no clip {id} on the timeline"))
}

/// A track that is not on the timeline (`no_track`).
fn no_track(id: &str) -> JobFailure {
    JobFailure::new(
        "no_track",
        format!("there is no track {id} on the timeline"),
    )
}

/// A media that is not in the project (`no_media`).
fn no_media(id: &str) -> JobFailure {
    JobFailure::new("no_media", format!("there is no media {id} in the project"))
}

/// A track that is locked, which no edit changes (`locked`).
fn locked(track: &str) -> JobFailure {
    JobFailure {
        reason: "locked",
        message: format!("track {track} is locked"),
        result: Some(json!({"track": track})),
    }
}

/// A clip of no sound, which has no silence and no speakers (`no_speech`).
fn no_sound(clip: &str) -> JobFailure {
    JobFailure::new(
        "no_speech",
        format!("the clip {clip} is cut from no media with sound"),
    )
}

/// What the project refused of what a job worked out (`refused`).
fn refused(message: String) -> JobFailure {
    JobFailure::new("refused", message)
}

/// What a read or a write of the engine refused (the sound, the pixel store), as a job fails with
/// it.
fn faulted(fault: &Fault) -> JobFailure {
    JobFailure {
        reason: "failed",
        message: fault.message.clone(),
        result: fault.data.clone(),
    }
}

/// What the cache of AI refused: `disk_space` where it has no room, else `failed`.
fn stored(error: &StoreError) -> JobFailure {
    let reason = if matches!(error, StoreError::Full) {
        "disk_space"
    } else {
        "failed"
    };
    JobFailure::new(reason, error.to_string())
}

/// A timeline that is not in the project (`-32602`, `missing`).
fn missing_timeline(id: &str) -> Fault {
    Fault::params(format!("there is no timeline {id} in the project"))
        .with_data(json!({"reason": "missing", "timeline": id}))
}

/// A clip that is not on the timeline (`-32602`, `missing`).
fn missing_clip(timeline: &str, id: &str) -> Fault {
    Fault::params(format!("there is no clip {id} on the timeline {timeline}"))
        .with_data(json!({"reason": "missing", "clip": id}))
}

/// A clip whose media has no transcript of its file (`-32602`, `no_transcript`).
fn untranscribed(clip: &str) -> Fault {
    Fault::params(format!(
        "the media of clip {clip} has no transcript of its file: it is pending"
    ))
    .with_data(json!({"reason": "no_transcript", "clip": clip}))
}

/// `work` on a blocking thread of the runtime: what reads the pixel store and locks the state.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// Answer the request `id` with `result`.
fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(closed) => Reply::Refused(closed),
    }
}

#[cfg(test)]
mod tests {
    //! Bounds: none here is a guess. The media of the sample project counts 15360 ticks a second
    //! and its timeline 25 frames a second, so frame `k` of a clip from the media's start shows
    //! tick `floor(614.4 k)`; every frame below is counted by hand from that in the comments.

    use clavilux_ai::speech::silence::BLOCK_US;
    use clavilux_model::Shared;

    use super::*;

    /// The sample project, its clips c1 (V1) and c2 (A1) of m1, both from its start for 100
    /// frames, linked in the group g1.
    fn linked() -> Project {
        let mut project = Project::sample();
        for track in &mut project.timelines[0].tracks {
            for clip in &mut track.clips {
                clip.link = Some("g1".to_owned());
            }
        }
        project
    }

    /// A transcript of `words`, each its start and its end in seconds and its text; an empty
    /// text is a silence.
    fn transcript(words: &[(f64, f64, &str)]) -> Transcript {
        let said: Vec<Value> = words
            .iter()
            .map(|&(start, end, text)| {
                let mut word = json!({
                    "start_us": micros(start),
                    "end_us": micros(end),
                    "text": text,
                });
                if text.is_empty() {
                    word["silence"] = json!(true);
                }
                word
            })
            .collect();
        serde_json::from_value(json!({
            "version": TRANSCRIPT_VERSION,
            "kind": "transcript",
            "media": "0".repeat(64),
            "language": "en",
            "engine": "test",
            "words": said,
            "sentences": [[0, words.len()]],
        }))
        .expect("a transcript of the tests")
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "seconds of the tests, whole microseconds"
    )]
    fn micros(seconds: f64) -> i64 {
        (seconds * 1e6).round() as i64
    }

    /// The talk of m1: "One" (frames 5 to 13 of a clip from its start), "two" (15 to 23),
    /// "three" (25 to 35), a silence (35 to 50), "four" (50 to 60) and "five" (63 to 73).
    fn talk() -> Transcript {
        transcript(&[
            (0.2, 0.5, "One"),
            (0.6, 0.9, "two"),
            (1.0, 1.4, "three"),
            (1.4, 2.0, ""),
            (2.0, 2.4, "four"),
            (2.5, 2.9, "five"),
        ])
    }

    /// The first and the end of each clip of `track` of the first timeline of `project`.
    fn spans(project: &Project, track: &str) -> Vec<(i64, i64)> {
        clips_of(project, &project.timelines[0].id, track)
            .iter()
            .map(|clip| (clip.start, clip.end()))
            .collect()
    }

    /// The clips of `track` of `timeline` of `project`.
    fn clips_of<'p>(project: &'p Project, timeline: &str, track: &str) -> Vec<&'p Clip> {
        track_in(project, timeline, track).map_or_else(Vec::new, |track| {
            track.clips.iter().map(|clip| &**clip).collect()
        })
    }

    fn named(clip: &str, first: u32, last: u32) -> Named {
        Named {
            clip: clip.to_owned(),
            first,
            last,
        }
    }

    #[test]
    fn words_cut_out_of_a_timeline_ripple_its_tracks_and_take_the_linked_picture_along() {
        let project = linked();
        let timeline = &project.timelines[0];
        let said = Arc::new(talk());
        let load = move |_: &Media| Some(Arc::clone(&said));
        // "two": from 3 frames after "One" ends (13 + 3 is past where "two" begins, 15) to
        // where it ends, 23, as "three" begins 2 frames after it.
        let cut = text_cut(&project, timeline, &[named("c2", 1, 1)], &load).expect("a cut");
        assert_eq!(cut, [(15, 23)]);
        // The track named, A1, and V1, whose clip is linked to the one cut there.
        let named_tracks = ["A1".to_owned()];
        let changes = ripple_changes(timeline, &cut, Some(named_tracks.as_slice()));
        assert_eq!(
            changes,
            [json!({
                "edit": "ripple_delete_range",
                "timeline": "t1",
                "from": 15,
                "to": 23,
                "tracks": ["A1", "V1"],
            })]
        );
        let mut worked = Worked::on(&project);
        worked.take(changes).expect("the cut is taken");
        assert_eq!(spans(&worked.project, "V1"), [(0, 15), (15, 92)]);
        assert_eq!(spans(&worked.project, "A1"), [(0, 15), (15, 92)]);
    }

    #[test]
    fn words_cut_with_no_track_named_ripple_every_track_and_the_last_cut_goes_first() {
        let project = Project::sample();
        let timeline = &project.timelines[0];
        let said = Arc::new(talk());
        let load = move |_: &Media| Some(Arc::clone(&said));
        // "One" from its start (5), as no word of the clip is before it, to 3 frames before
        // "two" (15 - 3 = 12, before its own end at 13: so 13); "four" from where the silence
        // before it, which stays whole, ends (50) to 3 before "five" (63 - 3 = 60, its end).
        let cut = text_cut(
            &project,
            timeline,
            &[named("c2", 0, 0), named("c2", 4, 4)],
            &load,
        )
        .expect("a cut");
        assert_eq!(cut, [(5, 13), (50, 60)]);
        let changes = ripple_changes(timeline, &cut, None);
        let froms: Vec<i64> = changes
            .iter()
            .filter_map(|change| change["from"].as_i64())
            .collect();
        assert_eq!(froms, [50, 5]);
        assert!(changes.iter().all(|change| change.get("tracks").is_none()));
        let mut worked = Worked::on(&project);
        worked.take(changes).expect("the cuts are taken");
        // 18 frames taken out of each track, the unlinked picture too.
        assert_eq!(spans(&worked.project, "V1"), [(0, 5), (5, 42), (42, 82)]);
        assert_eq!(spans(&worked.project, "A1"), [(0, 5), (5, 42), (42, 82)]);
    }

    #[test]
    fn a_text_cut_refuses_a_clip_with_no_transcript_and_a_word_that_is_not_there() {
        let project = linked();
        let timeline = &project.timelines[0];
        let none = |_: &Media| -> Option<Arc<Transcript>> { None };
        let pending = text_cut(&project, timeline, &[named("c2", 0, 0)], &none)
            .expect_err("a clip with no transcript");
        assert_eq!(
            pending
                .data
                .as_ref()
                .and_then(|data| data["reason"].as_str()),
            Some("no_transcript")
        );
        let said = Arc::new(talk());
        let load = move |_: &Media| Some(Arc::clone(&said));
        let beyond = text_cut(&project, timeline, &[named("c2", 2, 6)], &load)
            .expect_err("a word past the transcript");
        assert_eq!(
            beyond.data.as_ref().and_then(|data| data["what"].as_str()),
            Some("words")
        );
        let missing = text_cut(&project, timeline, &[named("c9", 0, 0)], &load)
            .expect_err("a clip that is not there");
        assert_eq!(
            missing
                .data
                .as_ref()
                .and_then(|data| data["reason"].as_str()),
            Some("missing")
        );
    }

    /// What sounds in m1: from 0.5 s to 1.5 s and from 3 s to 3.6 s.
    fn sounding() -> Vec<(i64, i64)> {
        vec![(500_000, 1_500_000), (3_000_000, 3_600_000)]
    }

    /// The levels of 10 ms blocks of the first 4 s of m1, loud where [`sounding`] says.
    fn levels() -> Vec<f32> {
        (0..400)
            .map(|block| {
                if (50..150).contains(&block) || (300..360).contains(&block) {
                    -12.0
                } else {
                    -60.0
                }
            })
            .collect()
    }

    fn cutting(fades: bool, ripple: bool) -> Cutting {
        Cutting {
            trim: Trim {
                pre_head_ms: 100,
                post_tail_ms: 100,
                minimum_ms: 500,
            },
            window: (0, i64::MAX),
            fades,
            ripple,
        }
    }

    /// The fades of the clips of A1 of the first timeline of `project`.
    fn fades_of(project: &Project) -> Vec<(i64, i64)> {
        clips_of(project, "t1", "A1")
            .iter()
            .map(|clip| (clip.fade_in, clip.fade_out))
            .collect()
    }

    #[test]
    fn silence_found_by_level_is_cut_out_of_the_clip_and_its_picture_leaving_gaps() {
        let project = linked();
        let timeline = &project.timelines[0];
        let sound = silence::loud(&levels(), 0, BLOCK_US, -40.0);
        assert_eq!(sound, sounding());
        let heard = [vec![Sounding {
            clip: "c2".to_owned(),
            sound,
        }]];
        // Silent: frames 0 to 12 (before 0.5 s), 38 to 74 (1.5 s to 3 s) and 90 to 99 (3.6 s
        // on, shorter than 500 ms). 100 ms is 2.5 frames, so 3 are kept beside the sound.
        let removed = silence_worked(&project, timeline, &heard, cutting(false, false));
        assert_eq!(removed.removed, 10 + 31);
        assert_eq!(spans(&removed.worked.project, "A1"), [(10, 41), (72, 100)]);
        assert_eq!(spans(&removed.worked.project, "V1"), [(10, 41), (72, 100)]);
        assert_eq!(fades_of(&removed.worked.project), [(0, 0), (0, 0)]);
        // Each piece shows what it showed: the second from frame 72's tick, 44236.
        let second = clips_of(&removed.worked.project, "t1", "A1")[1];
        assert_eq!(second.source_in().map(|time| time.ticks), Some(44_236));
    }

    #[test]
    fn the_pieces_left_fade_over_pre_head_and_post_tail_where_cuts_made_their_ends() {
        let project = linked();
        let timeline = &project.timelines[0];
        let heard = [vec![Sounding {
            clip: "c2".to_owned(),
            sound: sounding(),
        }]];
        let removed = silence_worked(&project, timeline, &heard, cutting(true, false));
        // The first piece was cut at both ends; the second at its start, its end the clip's.
        assert_eq!(fades_of(&removed.worked.project), [(3, 3), (3, 0)]);
        let picture: Vec<(i64, i64)> = clips_of(&removed.worked.project, "t1", "V1")
            .iter()
            .map(|clip| (clip.fade_in, clip.fade_out))
            .collect();
        assert_eq!(picture, [(0, 0), (0, 0)]);
    }

    #[test]
    fn silence_found_by_speech_is_cut_as_that_found_by_level() {
        let project = linked();
        let timeline = &project.timelines[0];
        let said = transcript(&[(0.5, 1.5, "Hello"), (1.5, 3.0, ""), (3.0, 3.6, "again.")]);
        let heard = [vec![Sounding {
            clip: "c2".to_owned(),
            sound: silence::spoken(&said),
        }]];
        let removed = silence_worked(&project, timeline, &heard, cutting(true, false));
        assert_eq!(spans(&removed.worked.project, "A1"), [(10, 41), (72, 100)]);
        assert_eq!(removed.removed, 41);
    }

    #[test]
    fn speech_of_the_blocks_of_a_later_stretch_lies_as_far_later() {
        let mut probabilities = vec![0.0_f32; 96];
        for probability in probabilities.iter_mut().take(64).skip(20) {
            *probability = 0.9;
        }
        let from_start = speech_of_probabilities(&probabilities, 0);
        let later = speech_of_probabilities(&probabilities, 10);
        assert_ne!(from_start, [] as [(i64, i64); 0]);
        let moved: Vec<(i64, i64)> = from_start
            .iter()
            .map(|&(start, end)| (start + 320_000, end + 320_000))
            .collect();
        assert_eq!(later, moved);
    }

    #[test]
    fn silence_rippled_closes_every_cut_and_fades_the_pieces_where_they_moved() {
        let project = linked();
        let timeline = &project.timelines[0];
        let heard = [vec![Sounding {
            clip: "c2".to_owned(),
            sound: sounding(),
        }]];
        let removed = silence_worked(&project, timeline, &heard, cutting(true, true));
        assert_eq!(removed.removed, 41);
        // 41 to 72 taken out first, then 0 to 10: what was 10 to 41 is now 0 to 31, and what
        // was 72 to 100 is 31 to 59.
        assert_eq!(spans(&removed.worked.project, "A1"), [(0, 31), (31, 59)]);
        assert_eq!(spans(&removed.worked.project, "V1"), [(0, 31), (31, 59)]);
        assert_eq!(fades_of(&removed.worked.project), [(3, 3), (3, 0)]);
        let froms: Vec<i64> = removed
            .worked
            .changes
            .iter()
            .filter(|change| change["edit"] == "ripple_delete_range")
            .filter_map(|change| change["from"].as_i64())
            .collect();
        assert_eq!(froms, [41, 0]);
    }

    /// The fields of a job of `kind` read as `T`, refusing what it does not take.
    fn asked<T: DeserializeOwned>(fields: &Value) -> Result<T, JobFailure> {
        fields_of(fields, "test")
    }

    #[test]
    fn remove_silence_takes_its_defaults_and_refuses_what_is_out_of_its_bounds() {
        let taken: Silence =
            asked(&json!({"kind": "remove_silence", "timeline": "t1", "by": "level"}))
                .expect("the defaults");
        let taken = taken.checked().expect("within the bounds");
        let cutting = taken.cutting();
        assert_eq!(
            (cutting.trim, cutting.fades, cutting.ripple),
            (
                Trim {
                    pre_head_ms: 100,
                    post_tail_ms: 100,
                    minimum_ms: 500
                },
                true,
                false
            )
        );
        assert!((taken.threshold_db + 40.0).abs() < f64::EPSILON);
        let loud: Silence = asked(&json!({"timeline": "t1", "by": "level", "threshold_db": 6}))
            .expect("fields of the job");
        assert_eq!(
            loud.checked().map(|_| ()).map_err(|failure| failure.reason),
            Err("job_fields")
        );
        let unknown = asked::<Silence>(&json!({"timeline": "t1", "by": "level", "speed": 2}));
        assert_eq!(
            unknown.map(|_| ()).map_err(|failure| failure.reason),
            Err("job_fields")
        );
        let both: Silence =
            asked(&json!({"timeline": "t1", "by": "speech", "clips": ["c2"], "tracks": ["A1"]}))
                .expect("fields of the job");
        assert_eq!(
            both.checked().map(|_| ()).map_err(|failure| failure.reason),
            Err("job_fields")
        );
    }

    #[test]
    fn a_clip_of_picture_named_stands_for_its_sound_and_a_locked_track_is_refused() {
        let mut project = linked();
        let silence: Silence = asked(&json!({"timeline": "t1", "by": "level", "clips": ["c1"]}))
            .expect("fields of the job");
        let ids = |clips: Vec<&Clip>| clips.iter().map(|clip| clip.id.clone()).collect::<Vec<_>>();
        let chosen = chosen_clips(&project.timelines[0], &silence).expect("the clips");
        assert_eq!(ids(chosen), ["c2"]);
        let every: Silence = asked(&json!({"timeline": "t1", "by": "level"})).expect("fields");
        let all = chosen_clips(&project.timelines[0], &every).expect("the clips");
        let groups = grouped(&project.timelines[0], all);
        assert_eq!(groups.len(), 1);
        assert_eq!(ids(groups[0].clone()), ["c2"]);
        Shared::make_mut(&mut project.timelines[0]).tracks[1].locked = true;
        let refused = chosen_clips(&project.timelines[0], &silence)
            .map(|_| ())
            .map_err(|failure| failure.reason);
        // The clip of picture is on an open track, but its sound is not: nothing is chosen.
        assert_eq!(refused, Err("no_speech"));
        let named: Silence = asked(&json!({"timeline": "t1", "by": "level", "clips": ["c2"]}))
            .expect("fields of the job");
        let refused = chosen_clips(&project.timelines[0], &named)
            .map(|_| ())
            .map_err(|failure| failure.reason);
        assert_eq!(refused, Err("locked"));
    }

    fn speaker(id: &str, name: &str) -> Speaker {
        Speaker {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }

    fn part(speaker: &str, from: i64, to: i64) -> Part {
        Part {
            speaker: speaker.to_owned(),
            from,
            to,
        }
    }

    #[test]
    fn checkerboard_mutes_only_the_selected_section_and_keeps_the_linked_picture() {
        let project = linked();
        let timeline = &project.timelines[0];
        let split = Split {
            track: "A1".to_owned(),
            clip: "c2".to_owned(),
            parts: vec![part("sp-a", 20, 60)],
        };
        let laid = checkerboard_worked(
            &project,
            timeline,
            Vec::new(),
            &[split],
            &[speaker("sp-a", "Ann")],
            "Speaker",
        )
        .expect("the checkerboard");
        let after = &laid.worked.project;
        let source: Vec<_> = clips_of(after, "t1", "A1")
            .into_iter()
            .map(|clip| (clip.start, clip.end(), clip.enabled))
            .collect();
        assert_eq!(source, [(0, 20, true), (20, 60, false), (60, 100, true)]);
        assert_eq!(clips_of(after, "t1", "V1").len(), 1);
        let copies = clips_of(after, "t1", "A2");
        assert_eq!(copies.len(), 1);
        assert_eq!((copies[0].start, copies[0].end()), (20, 60));
    }

    #[test]
    fn the_checkerboard_copies_each_speakers_parts_to_a_track_of_its_own_and_mutes_the_source() {
        let project = linked();
        let timeline = &project.timelines[0];
        let splits = [Split {
            track: "A1".to_owned(),
            clip: "c2".to_owned(),
            parts: vec![
                part("sp-a", 0, 40),
                part("sp-b", 40, 70),
                part("sp-a", 70, 100),
            ],
        }];
        let speakers = [
            speaker("sp-a", "Ann"),
            speaker("sp-b", ""),
            speaker("sp-c", "Cy"),
        ];
        let laid = checkerboard_worked(
            &project,
            timeline,
            Vec::new(),
            &splits,
            &speakers,
            "Speaker",
        )
        .expect("the checkerboard");
        assert_eq!(laid.tracks, ["A2", "A3"]);
        let after = &laid.worked.project;
        let names: Vec<(String, bool)> = after.timelines[0]
            .tracks
            .iter()
            .map(|track| (track.name.clone(), track.enabled))
            .collect();
        assert_eq!(
            names[2..],
            [("Ann".to_owned(), true), ("Speaker 2".to_owned(), true)]
        );
        // Each copy at the frames of its part, from the tick that the clip shows there: frame
        // 40 shows 24576, frame 70 43008.
        let copies = |track: &str| -> Vec<(i64, i64, Option<i64>, bool)> {
            clips_of(after, "t1", track)
                .iter()
                .map(|clip| {
                    (
                        clip.start,
                        clip.end(),
                        clip.source_in().map(|time| time.ticks),
                        clip.link.is_none() && clip.enabled,
                    )
                })
                .collect()
        };
        assert_eq!(
            copies("A2"),
            [(0, 40, Some(0), true), (70, 100, Some(43_008), true)]
        );
        assert_eq!(copies("A3"), [(40, 70, Some(24_576), true)]);
        // The source is turned off and is otherwise as it was; its picture is left alone.
        let source = clips_of(after, "t1", "A1")[0];
        let before = clips_of(&project, "t1", "A1")[0];
        assert!(!source.enabled);
        assert_eq!(
            Clip {
                enabled: true,
                ..source.clone()
            },
            *before
        );
        assert!(clips_of(after, "t1", "V1")[0].enabled);
    }

    /// The sample project with a second media, m2, a copy of m1.
    fn two_takes() -> Project {
        let mut project = Project::sample();
        let mut second = (*project.media[0]).clone();
        second.id = "m2".to_owned();
        second.path = "C:/media/take2.mp4".to_owned();
        project.media.push(Shared::new(second));
        project
    }

    /// The clips of `track` of the timeline named `name`: each its first frame, how many it lasts,
    /// its media and the tick that it begins at in it.
    fn laid_on(project: &Project, name: &str, track: &str) -> Vec<(i64, i64, String, i64)> {
        let Some(timeline) = project
            .timelines
            .iter()
            .find(|timeline| timeline.name == name)
        else {
            return Vec::new();
        };
        clips_of(project, &timeline.id, track)
            .iter()
            .map(|clip| {
                (
                    clip.start,
                    clip.length,
                    clip.media().cloned().unwrap_or_default(),
                    clip.source_in().map_or(-1, |time| time.ticks),
                )
            })
            .collect()
    }

    #[test]
    fn intelliscript_lays_the_best_takes_in_script_order_and_the_others_under_them_on_tracks_that_are_off(
    ) {
        let project = two_takes();
        let media: Vec<&Media> = project.media.iter().map(|media| &**media).collect();
        let first = transcript(&[
            (0.0, 0.4, "Hello"),
            (0.5, 0.9, "there."),
            (1.0, 1.4, "How"),
            (1.5, 1.9, "are"),
            (2.0, 2.4, "you?"),
        ]);
        let mut second = first.clone();
        second.words[3].text = "were".to_owned();
        let transcripts = [Arc::new(first), Arc::new(second)];
        let sentences = script::sentences("Hello there. How are you?");
        let said: Vec<Said> = transcripts.iter().map(|one| Said::of(one)).collect();
        let takes = script::takes(&sentences, &said);
        let laid = script_worked(
            &project,
            &media,
            &transcripts,
            Vec::new(),
            &takes,
            "Scene 1",
        )
        .expect("a timeline");
        let after = &laid.worked.project;
        let made = after
            .timelines
            .iter()
            .find(|timeline| timeline.id == laid.timeline)
            .expect("the timeline made");
        assert_eq!(made.name, "Scene 1");
        assert_eq!(
            (made.rate, made.width, made.height),
            (Rate { num: 25, den: 1 }, 1920, 1080)
        );
        let tracks: Vec<(&str, bool)> = made
            .tracks
            .iter()
            .map(|track| (track.id.as_str(), track.enabled))
            .collect();
        assert_eq!(
            tracks,
            [("V1", true), ("A1", true), ("V2", false), ("A2", false)]
        );
        // "Hello there." from 0 to 1 s, where "How" begins: 25 frames. "How are you?" from
        // 0.9 s (tick 13824), where "there." ends, to 2.52 s (tick 38708): 24884 ticks, 40
        // frames. Both takes of the first sentence say it word for word, so the first media's
        // is laid; the second's of the second sentence says "were" for "are" (a half).
        let best = [
            (0, 25, "m1".to_owned(), 0),
            (25, 40, "m1".to_owned(), 13_824),
        ];
        let other = [
            (0, 25, "m2".to_owned(), 0),
            (25, 40, "m2".to_owned(), 13_824),
        ];
        assert_eq!(laid_on(after, "Scene 1", "V1"), best);
        assert_eq!(laid_on(after, "Scene 1", "A1"), best);
        assert_eq!(laid_on(after, "Scene 1", "V2"), other);
        assert_eq!(laid_on(after, "Scene 1", "A2"), other);
        // The picture and the sound of each take are linked.
        let seen = clips_of(after, &laid.timeline, "V1");
        let heard = clips_of(after, &laid.timeline, "A1");
        assert!(seen
            .iter()
            .zip(&heard)
            .all(|(video, audio)| video.link.is_some() && video.link == audio.link));
    }

    #[test]
    fn a_job_commits_what_it_worked_out_only_on_the_project_that_it_read() {
        let project = Arc::new(Project::sample());
        let committed = outcome(&project, Vec::new(), Value::Null);
        assert!((committed.check)(project.as_ref()));
        assert!((committed.check)(&Project::sample()));
        let mut moved = Project::sample();
        moved.next_id += 1;
        assert!(!(committed.check)(&moved));
    }
}
