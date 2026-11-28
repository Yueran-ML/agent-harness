//! Speaker Detection (video spec §12.2, requirement V1.2) and the editing of transcripts (§12.3,
//! V1.3).
//!
//! The voices of a project are remembered across its media (p. 854): every speaker found is kept
//! in the project's speakers (`ai.speakers`, shown as "Speaker 1", "Speaker 2" until named, and
//! named once for all), and the print of its voice in the project's voice prints (`ai.voices`, an
//! analysis of the pixel store, §5.2), so that media transcribed later is given the speakers
//! already heard where a voice is theirs.
//!
//! [`assign`] gives the words of a transcript their speakers: prints of CAM++ of windows of 1.5 s,
//! every 0.75 s, within the speech that the media's VAD series holds (made by
//! `transcribe::vad_of` where it is not yet), clustered by their cosine (average link, at
//! `SAME_SPEAKER` or into as many speakers as asked); each cluster given the speaker of the
//! project whose voice is nearest where it is near enough, else a new speaker whose id is made of
//! its print (`sp-` and 8 hexadecimal digits, D7); each word the speaker of the windows over its
//! middle; and the voices of the project moved by what was heard of them, each by as many windows
//! as it was made of. The job `speakers` does that for the media asked, or takes every speaker
//! away (`reset`); either commits as one step. `transcript.edit` applies the changes of the
//! Transcription window to a media's transcript (`Transcript::changed`) as one step of the one
//! who asked.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use columbina_ai::cluster;
use columbina_infer::audio::fbank;
use columbina_infer::models::speech::{campplus, silero};
use columbina_infer::models::Run;
use columbina_infer::{InferError, Input, Runtime};
use columbina_model::transcript::{
    Speaker, Transcript, TranscriptChange, TranscriptRef, Voice, VoicePrints, Word,
};
use columbina_model::{Id, Media, OpError, Project};
use columbina_pixels::{Digest, Store};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::Sound;
use crate::video_ai::speech::transcribe::vad_of;
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// The model whose prints tell voices apart (§8.2): CAM++ of 3D-Speaker, run on the processor.
const MODEL: &str = "campplus_zh_en";

/// Its file.
const FILE: &str = "campplus_zh_en_16k.onnx";

/// What the voice prints of a project say they were made by (§5.2).
const PRINTS_MODEL: &str = "campplus_zh_en/1";

/// The version of the voice prints (§5.2).
const PRINTS_VERSION: u32 = 1;

/// The rate of the sound that prints are taken of: the VAD's (§12.1).
const RATE: u32 = 16_000;

/// The samples of an item of the VAD series: 32 ms (§6.3).
const BLOCK: usize = 512;

/// A window whose print is taken: 1.5 s of speech (§12.2).
const WINDOW: usize = 24_000;

/// [`WINDOW`] in microseconds.
const WINDOW_US: i64 = 1_500_000;

/// From one window to the next: 0.75 s (§12.2).
const STEP: usize = 12_000;

/// The shortest speech whose print is taken: 0.4 s, a guess (a print of less is more of the room
/// than of the voice). The words of shorter speech take the speaker of the nearest window.
const SHORTEST: usize = 6_400;

/// The bins of the filter bank that CAM++ takes (§8.4).
const BINS: usize = 80;

/// The cosine at and above which two voices are one speaker's (§12.2): a guess.
const SAME_SPEAKER: f32 = 0.6;

/// How far a word that no window is over may be from the nearest window, to be given its
/// speaker: 1 s, a guess.
const REACH_US: i64 = 1_000_000;

/// What the VAD tells speech from the rest at: the defaults of §8.4, as transcription takes them.
const SPEECH_FOUND: silero::VadOptions = silero::VadOptions {
    threshold: 0.5,
    negative: 0.35,
    min_speech_ms: 250,
    min_silence_ms: 100,
    pad_ms: 30,
};

/// The stage of the progress in which the speech of the sound is found.
const SPEECH: &str = "speech";

/// The stage in which the prints of the speech are taken and the speakers told apart.
const SPEAKERS: &str = "speakers";

/// The stage in which the transcripts given speakers are written.
const WRITING: &str = "writing";

/// Speakers given to the words of a transcript (§12.2).
#[derive(Clone, Debug, PartialEq)]
pub struct Assigned {
    /// The transcript, each of its words of the speaker heard over it, or of none.
    pub transcript: Transcript,
    /// The speakers of the project, the new ones after those it had, in the order found.
    pub speakers: Vec<Speaker>,
    /// The voice prints of the project: of each of its speakers that has a voice, the voices
    /// heard moved toward what was heard of them, the new ones after the others.
    pub voices: VoicePrints,
}

/// Speakers given to the words of `transcript`, of `media` (§12.2): prints of CAM++ of windows
/// of 1.5 s every 0.75 s within the speech of the media's VAD series (made where items are
/// missing), L2-normalised; clustered at the cosine `SAME_SPEAKER`, or into `count` speakers;
/// each cluster given the speaker of `speakers` whose voice of `voices` is nearest where the
/// cosine is at least `SAME_SPEAKER`, else a new speaker (`sp-` and 8 hexadecimal digits of the
/// SHA-256 of its centroid's bytes, of no name); each word the speaker of the windows over its
/// middle (the one whose middle is nearest it), or of the nearest window within 1 s, and a
/// silence none; the voices moved, each by the windows of what was heard of it. Voices of no
/// speaker of `speakers`, or of another model, are not heard.
///
/// # Errors
/// CAM++ is not installed, or fails (`model`, its id in `result`); the job is cancelled
/// (`cancelled`); the speech of the media cannot be found (what `vad_of` fails with) or its sound
/// read (`failed`).
pub fn assign(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    transcript: &Transcript,
    speakers: &[Speaker],
    voices: Option<&VoicePrints>,
    count: Option<usize>,
) -> Result<Assigned, JobFailure> {
    let parts = Arc::clone(&context.parts);
    require(&parts.ai)?;
    tell(context, SPEECH, 0.0);
    let vad = vad_of(context, media)?;
    let mut sound = Sound::open(media, RATE, 1).map_err(|fault| unheard(media, &fault))?;
    let samples = samples_in(sound.duration_us());
    let blocks = samples.div_ceil(BLOCK);
    let mut probabilities = Vec::with_capacity(blocks);
    for block in 0..blocks {
        let held = vad.get(item_of(block)).map_err(|error| {
            failed(format!(
                "the speech of media {} cannot be read: {error}",
                media.id
            ))
        })?;
        probabilities.push(
            held.and_then(|bytes| bytes.first().copied())
                .map_or(0.0, |byte| f32::from(byte) / 255.0),
        );
    }
    let segments = silero::segments(&probabilities, &SPEECH_FOUND, samples);
    let cancel = context.cancel.clone();
    let run = |inputs: Vec<Input>| parts.ai.run(MODEL, FILE, inputs, &cancel);
    let printed = printed(context, media, &mut sound, &segments, &run)?;
    tell(context, SPEAKERS, 1.0);
    Ok(assigned(transcript, &printed, speakers, voices, count))
}

/// The params of the job `speakers` (§7.2), its `kind` among them.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Asked {
    /// The speakers of the words of `media` (of every media that has a transcript where none
    /// is named), told apart into `count` speakers where it is given; or, where `reset`, every
    /// speaker taken away.
    Speakers {
        #[serde(default)]
        media: Option<Vec<Id>>,
        #[serde(default)]
        count: Option<usize>,
        #[serde(default)]
        reset: bool,
    },
}

impl Asked {
    /// The job of `params`.
    ///
    /// # Errors
    /// They are not of the job `speakers`, name a field that it does not take, give `reset` with
    /// `media` or `count`, ask for no speaker, or name no media (`job_fields`).
    fn of(params: &Value) -> Result<Asked, JobFailure> {
        let asked = Asked::deserialize(params)
            .map_err(|error| fields(&format!("the fields of the job speakers: {error}")))?;
        let Asked::Speakers {
            media,
            count,
            reset,
        } = &asked;
        if *reset && (media.is_some() || count.is_some()) {
            return Err(fields(
                "the job speakers with reset takes every speaker away, of every media: it takes \
                 no media and no count",
            ));
        }
        if *count == Some(0) {
            return Err(fields(
                "the job speakers is asked for no speaker: count is at least 1",
            ));
        }
        if media.as_ref().is_some_and(Vec::is_empty) {
            return Err(fields(
                "the job speakers is asked of no media: media names one at least, or is left out",
            ));
        }
        Ok(asked)
    }
}

/// Run the job `speakers` (§12.2): `reset` takes every speaker away from the words of every
/// transcript and from the project (its speakers and its voices), one step; else the speakers of
/// each media asked are given by [`assign`], the voices heard in one going on to the next, and
/// committed with the project's speakers and voices, one step. The result is `{speakers: [{id,
/// name}]}`: the speakers heard, in the order of the project's (none for `reset`).
///
/// # Errors
/// The fields are not the job's (`job_fields`); CAM++ is not installed (`model`); a media asked
/// is not in the project (`no_media`), or has no transcript that can be read (`no_transcript`),
/// or none has where none is asked; no speech is heard over the words of any (`no_speech`);
/// and as [`assign`].
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let Asked::Speakers {
        media,
        count,
        reset,
    } = Asked::of(params)?;
    let parts = Arc::clone(&context.parts);
    let project = parts.state.blocking_lock().snapshot();
    if reset {
        return reset_all(&parts.pixels, &project);
    }
    require(&parts.ai)?;
    let chosen = chosen(&project, media.as_deref())?;
    detect(context, &parts.pixels, &project, &chosen, count)
}

/// The lane of the job `speakers`: the processor's, where CAM++ runs (§8.2).
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The series that a job `speakers` makes: none of its own (the VAD series that it reads is
/// made by transcription's `vad_of`, whose series it is).
///
/// # Errors
/// Never: the signature of every kind's (§7.9).
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of every kind's series_ids (video spec §7.9): this kind makes none"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// A media whose speakers a job tells, and the reference of its transcript as the job read it.
struct Chosen<'p> {
    media: &'p Media,
    read: TranscriptRef,
}

/// The media of `project` that a job asks the speakers of, each once: those of `asked`, or every
/// media that has a transcript where none is asked.
///
/// # Errors
/// A media asked is not in the project (`no_media`) or has no transcript (`no_transcript`); no
/// media has one where none is asked (`no_transcript`).
fn chosen<'p>(project: &'p Project, asked: Option<&[Id]>) -> Result<Vec<Chosen<'p>>, JobFailure> {
    let Some(asked) = asked else {
        let every: Vec<Chosen<'p>> = project
            .media
            .iter()
            .filter_map(|media| {
                let read = media.ai.transcript.clone()?;
                Some(Chosen { media, read })
            })
            .collect();
        if every.is_empty() {
            return Err(JobFailure::new(
                "no_transcript",
                "no media of the project has a transcript",
            ));
        }
        return Ok(every);
    };
    let mut chosen: Vec<Chosen<'p>> = Vec::with_capacity(asked.len());
    for id in asked {
        if chosen.iter().any(|held| held.media.id == *id) {
            continue;
        }
        let media = project
            .media
            .iter()
            .find(|media| media.id == *id)
            .ok_or_else(|| {
                JobFailure::new("no_media", format!("there is no media {id} in the project"))
            })?;
        let read = media.ai.transcript.clone().ok_or_else(|| {
            JobFailure::new("no_transcript", format!("media {id} has no transcript"))
        })?;
        chosen.push(Chosen { media, read });
    }
    Ok(chosen)
}

/// The speakers of `chosen` given by [`assign`], one media after another, and what commits them.
///
/// # Errors
/// As [`run`].
fn detect(
    context: &mut VideoJobContext<'_>,
    pixels: &Store,
    project: &Project,
    chosen: &[Chosen<'_>],
    count: Option<usize>,
) -> Result<JobOutcome, JobFailure> {
    let mut speakers = project.ai.speakers.clone();
    let mut voices = voices_of(pixels, project)?;
    let mut made = Vec::with_capacity(chosen.len());
    for each in chosen {
        let transcript = transcript_at(pixels, &each.read.digest).map_err(|message| {
            JobFailure::new(
                "no_transcript",
                format!(
                    "the transcript of media {} cannot be read: {message}",
                    each.media.id
                ),
            )
        })?;
        let assigned = assign(
            context,
            each.media,
            &transcript,
            &speakers,
            voices.as_ref(),
            count,
        )?;
        speakers = assigned.speakers;
        voices = Some(assigned.voices);
        made.push(assigned.transcript);
    }
    let heard = heard(&speakers, &made);
    if heard.is_empty() {
        return Err(JobFailure::new(
            "no_speech",
            "no speech was heard over the words of the media",
        ));
    }
    tell(context, WRITING, 0.95);
    let mut changes = Vec::new();
    let mut read = Vec::with_capacity(chosen.len());
    for (each, transcript) in chosen.iter().zip(&made) {
        let digest = put_transcript(pixels, transcript).map_err(|message| {
            failed(format!(
                "the transcript of media {} cannot be written: {message}",
                each.media.id
            ))
        })?;
        let reference = TranscriptRef {
            digest,
            speakers: true,
            ..each.read.clone()
        };
        if reference != each.read {
            changes.push(set_transcript(&each.media.id, &reference));
        }
        read.push((each.media.id.clone(), Some(each.read.clone())));
    }
    let voices = voices
        .filter(|prints| !prints.voices.is_empty())
        .map(|prints| put_voices(pixels, &prints))
        .transpose()
        .map_err(|message| {
            failed(format!(
                "the voice prints of the project cannot be written: {message}"
            ))
        })?;
    changes.extend(project_change(project, &speakers, voices.as_deref()));
    Ok(JobOutcome {
        changes,
        check: unchanged(read, project),
        result: json!({ "speakers": heard }),
        unrecorded: false,
    })
}

/// The job `speakers` with `reset` (§12.2, Reset Speaker Data, p. 850): every speaker taken
/// away from the words of every transcript of `project`, and from its speakers and voices. A
/// transcript that cannot be read keeps what it holds.
///
/// # Errors
/// A transcript cannot be written (`failed`).
fn reset_all(pixels: &Store, project: &Project) -> Result<JobOutcome, JobFailure> {
    let mut changes = Vec::new();
    let mut read = Vec::new();
    for media in &project.media {
        let Some(reference) = media.ai.transcript.as_ref() else {
            continue;
        };
        read.push((media.id.clone(), Some(reference.clone())));
        let Ok(transcript) = transcript_at(pixels, &reference.digest) else {
            continue;
        };
        let cleared = without_speakers(&transcript);
        let digest = if cleared == transcript {
            reference.digest.clone()
        } else {
            put_transcript(pixels, &cleared).map_err(|message| {
                failed(format!(
                    "the transcript of media {} cannot be written: {message}",
                    media.id
                ))
            })?
        };
        let made = TranscriptRef {
            digest,
            speakers: false,
            ..reference.clone()
        };
        if made != *reference {
            changes.push(set_transcript(&media.id, &made));
        }
    }
    changes.extend(project_change(project, &[], None));
    Ok(JobOutcome {
        changes,
        check: unchanged(read, project),
        result: json!({ "speakers": [] }),
        unrecorded: false,
    })
}

/// `transcript` with no speaker on any word.
fn without_speakers(transcript: &Transcript) -> Transcript {
    let mut cleared = transcript.clone();
    for word in &mut cleared.words {
        word.speaker = None;
    }
    cleared
}

/// The voice prints of `project`: none where it has none, or where they are of another model or
/// version (they are then made anew).
///
/// # Errors
/// They cannot be read (`failed`).
fn voices_of(pixels: &Store, project: &Project) -> Result<Option<VoicePrints>, JobFailure> {
    let Some(digest) = project.ai.voices.as_deref() else {
        return Ok(None);
    };
    let prints = voices_at(pixels, digest).map_err(|message| {
        failed(format!(
            "the voice prints of the project cannot be read: {message}"
        ))
    })?;
    Ok(Some(prints)
        .filter(|prints| prints.version == PRINTS_VERSION && prints.model == PRINTS_MODEL))
}

/// The speakers of `speakers` whose ids some word of `transcripts` names, in their order, as the
/// result of the job writes them: `{id, name}`.
fn heard(speakers: &[Speaker], transcripts: &[Transcript]) -> Vec<Value> {
    let named: BTreeSet<&str> = transcripts
        .iter()
        .flat_map(|transcript| &transcript.words)
        .filter_map(|word| word.speaker.as_deref())
        .collect();
    speakers
        .iter()
        .filter(|speaker| named.contains(speaker.id.as_str()))
        .map(|speaker| json!({"id": speaker.id, "name": speaker.name}))
        .collect()
}

/// The `set_project_ai` that gives `project` `speakers` and `voices`, of what differs alone;
/// none where nothing does (a change that changes nothing is no step, and alone is refused).
fn project_change(project: &Project, speakers: &[Speaker], voices: Option<&str>) -> Option<Value> {
    let mut change = serde_json::Map::new();
    if project.ai.speakers != speakers {
        change.insert("speakers".to_owned(), json!(speakers));
    }
    if project.ai.voices.as_deref() != voices {
        change.insert("voices".to_owned(), json!(voices));
    }
    if change.is_empty() {
        return None;
    }
    change.insert("op".to_owned(), json!("set_project_ai"));
    Some(Value::Object(change))
}

/// The `set_media_ai` that names `reference` the transcript of `media`.
fn set_transcript(media: &str, reference: &TranscriptRef) -> Value {
    json!({"op": "set_media_ai", "id": media, "transcript": reference})
}

/// The transcripts that a job read, by the ids of their media.
type Read = Vec<(Id, Option<TranscriptRef>)>;

/// Whether the project that a job commits to is as the job read it: of the speakers and the
/// voices of `project`, and each media of `read` of the transcript read (a speaker renamed, or a
/// transcript made or edited, while the job ran makes it stale).
fn unchanged(read: Read, project: &Project) -> Box<dyn Fn(&Project) -> bool + Send> {
    let speakers = project.ai.speakers.clone();
    let voices = project.ai.voices.clone();
    Box::new(move |now: &Project| {
        now.ai.speakers == speakers
            && now.ai.voices == voices
            && read
                .iter()
                .all(|(media, reference)| transcript_ref(now, media) == reference.as_ref())
    })
}

/// The reference of the transcript of `media` in `project`.
fn transcript_ref<'p>(project: &'p Project, media: &str) -> Option<&'p TranscriptRef> {
    project
        .media
        .iter()
        .find(|held| held.id == media)
        .and_then(|held| held.ai.transcript.as_ref())
}

/// A window of speech whose print is taken: its samples at 16 kHz from the media's origin,
/// `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    start: usize,
    end: usize,
}

impl Window {
    fn start_us(self) -> i64 {
        us_of(self.start)
    }

    fn end_us(self) -> i64 {
        us_of(self.end)
    }

    fn centre_us(self) -> i64 {
        us_of(self.start + (self.end - self.start) / 2)
    }
}

/// The windows of the speech `segment` (samples at 16 kHz): of 1.5 s, every 0.75 s from its
/// start, the last ending at its end; the whole of it where it is no longer; none where it is
/// shorter than `SHORTEST`.
fn windows_in(segment: &Range<usize>) -> Vec<Window> {
    let length = segment.end.saturating_sub(segment.start);
    if length < SHORTEST {
        return Vec::new();
    }
    if length <= WINDOW {
        return vec![Window {
            start: segment.start,
            end: segment.end,
        }];
    }
    let mut windows = Vec::new();
    let mut start = segment.start;
    while start + WINDOW < segment.end {
        windows.push(Window {
            start,
            end: start + WINDOW,
        });
        start += STEP;
    }
    windows.push(Window {
        start: segment.end - WINDOW,
        end: segment.end,
    });
    windows
}

/// The windows of speech of a media and their prints, in their order.
struct Printed {
    windows: Vec<Window>,
    prints: Vec<Vec<f32>>,
}

/// The prints of the windows of `segments` of the sound of `media` (`sound`, at 16 kHz): Kaldi's
/// filter bank of each, and CAM++ of it (`run`).
///
/// # Errors
/// The job is cancelled (`cancelled`); the sound cannot be read (`failed`); CAM++ fails
/// (`model`).
fn printed(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    sound: &mut Sound,
    segments: &[Range<usize>],
    run: Run<'_>,
) -> Result<Printed, JobFailure> {
    let planned: Vec<Vec<Window>> = segments.iter().map(windows_in).collect();
    let total = planned.iter().map(Vec::len).sum::<usize>();
    let mut printed = Printed {
        windows: Vec::with_capacity(total),
        prints: Vec::with_capacity(total),
    };
    let mut done = 0;
    for (segment, windows) in segments.iter().zip(planned) {
        if windows.is_empty() {
            continue;
        }
        let samples = sound
            .read(us_of(segment.start), us_of(segment.end))
            .map_err(|fault| unheard(media, &fault))?;
        for window in windows {
            if context.cancelled() {
                return Err(cancelled());
            }
            done += 1;
            let start = window
                .start
                .saturating_sub(segment.start)
                .min(samples.len());
            let end = window.end.saturating_sub(segment.start).min(samples.len());
            let (features, frames) = fbank::kaldi(&samples[start..end], BINS);
            if frames == 0 {
                continue;
            }
            let print = campplus::embedding(&features, frames, run)
                .map_err(|error| model_failure(&error))?;
            printed.windows.push(window);
            printed.prints.push(print);
            tell(context, SPEAKERS, share(done, total));
        }
    }
    Ok(printed)
}

/// The windows of a cluster of prints and their centroid (L2-normalised).
struct Cluster {
    centroid: Vec<f32>,
    windows: Vec<usize>,
}

/// The clusters of `prints` (`columbina_ai::cluster::agglomerate` at `SAME_SPEAKER`, or into
/// `count`), in the order of their first window.
fn clusters_of(prints: &[Vec<f32>], count: Option<usize>) -> Vec<Cluster> {
    if prints.is_empty() {
        return Vec::new();
    }
    let labels = cluster::agglomerate(prints, SAME_SPEAKER, count);
    let mut seen: Vec<usize> = Vec::new();
    let mut members: Vec<Vec<usize>> = Vec::new();
    for (window, label) in labels.iter().enumerate().take(prints.len()) {
        let at = if let Some(at) = seen.iter().position(|held| held == label) {
            at
        } else {
            seen.push(*label);
            members.push(Vec::new());
            members.len() - 1
        };
        members[at].push(window);
    }
    members
        .into_iter()
        .map(|windows| {
            let held: Vec<&[f32]> = windows
                .iter()
                .map(|&window| prints[window].as_slice())
                .collect();
            Cluster {
                centroid: cluster::centroid(&held),
                windows,
            }
        })
        .collect()
}

/// What each voice heard again is moved by: the centroid of each cluster of it, and its windows.
type Moves = Vec<(Vec<f32>, u32)>;

/// The speakers of `transcript` of what its sound printed (see [`assign`]).
fn assigned(
    transcript: &Transcript,
    printed: &Printed,
    speakers: &[Speaker],
    voices: Option<&VoicePrints>,
    count: Option<usize>,
) -> Assigned {
    let known: Vec<Voice> = voices.map_or_else(Vec::new, |prints| {
        prints
            .voices
            .iter()
            .filter(|voice| speakers.iter().any(|speaker| speaker.id == voice.speaker))
            .cloned()
            .collect()
    });
    let mut list = speakers.to_vec();
    let mut heard = known.clone();
    let mut moves: Vec<Moves> = vec![Vec::new(); known.len()];
    let mut of_window = vec![String::new(); printed.windows.len()];
    for cluster in clusters_of(&printed.prints, count) {
        let windows = u32::try_from(cluster.windows.len()).unwrap_or(u32::MAX);
        let speaker = if let Some(at) = nearest(&known, &cluster.centroid) {
            moves[at].push((cluster.centroid.clone(), windows));
            known[at].speaker.clone()
        } else {
            let id = new_id(&cluster.centroid, &list);
            list.push(Speaker {
                id: id.clone(),
                name: String::new(),
            });
            heard.push(Voice {
                speaker: id.clone(),
                centroid: cluster.centroid.clone(),
                count: windows,
            });
            id
        };
        for &window in &cluster.windows {
            if let Some(held) = of_window.get_mut(window) {
                held.clone_from(&speaker);
            }
        }
    }
    for (voice, moved) in heard.iter_mut().zip(&moves) {
        if !moved.is_empty() {
            *voice = moved_voice(voice, moved);
        }
    }
    let mut made = transcript.clone();
    for word in &mut made.words {
        word.speaker = speaker_at(&printed.windows, &of_window, word);
    }
    Assigned {
        transcript: made,
        speakers: list,
        voices: VoicePrints {
            version: PRINTS_VERSION,
            kind: "voices".to_owned(),
            model: PRINTS_MODEL.to_owned(),
            voices: heard,
        },
    }
}

/// The place in `voices` of the one nearest `centroid` by their cosine, where that is at least
/// `SAME_SPEAKER` (the first of two as near); none where none is, or none is of its length.
fn nearest(voices: &[Voice], centroid: &[f32]) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (at, voice) in voices.iter().enumerate() {
        if voice.centroid.len() != centroid.len() {
            continue;
        }
        let cosine = cluster::cosine(&voice.centroid, centroid);
        if cosine >= SAME_SPEAKER && best.is_none_or(|(_, most)| cosine > most) {
            best = Some((at, cosine));
        }
    }
    best.map(|(at, _)| at)
}

/// The id of a new speaker whose voice is `centroid` (D7): `sp-` and the first 8 hexadecimal
/// digits of the SHA-256 of the centroid's bytes (little-endian floats), or the next 8 where
/// those are held by one of `speakers`.
fn new_id(centroid: &[f32], speakers: &[Speaker]) -> Id {
    let bytes: Vec<u8> = centroid
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let hex = format!("{:x}", Sha256::digest(&bytes));
    let taken = |id: &str| speakers.iter().any(|speaker| speaker.id == id);
    for at in (0..hex.len()).step_by(8) {
        let id = format!("sp-{}", &hex[at..at + 8]);
        if !taken(&id) {
            return id;
        }
    }
    let mut more = 2_u32;
    loop {
        let id = format!("sp-{}-{more}", &hex[..8]);
        if !taken(&id) {
            return id;
        }
        more += 1;
    }
}

/// `voice` moved by what was heard of it again (`moved`): the centroid of its windows and of
/// theirs, each by its count (L2-normalised), and the count of them all.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a centroid of unit length, made floats of 32 bits again as prints are"
)]
fn moved_voice(voice: &Voice, moved: &[(Vec<f32>, u32)]) -> Voice {
    let mut sum: Vec<f64> = voice
        .centroid
        .iter()
        .map(|value| f64::from(*value) * f64::from(voice.count))
        .collect();
    let mut count = voice.count;
    for (centroid, windows) in moved {
        for (held, value) in sum.iter_mut().zip(centroid) {
            *held += f64::from(*value) * f64::from(*windows);
        }
        count = count.saturating_add(*windows);
    }
    let length = sum.iter().map(|value| value * value).sum::<f64>().sqrt();
    let centroid = if length > 0.0 {
        sum.iter().map(|value| (value / length) as f32).collect()
    } else {
        voice.centroid.clone()
    };
    Voice {
        speaker: voice.speaker.clone(),
        centroid,
        count,
    }
}

/// The speaker of `word`: of the window over its middle whose own middle is nearest it, else of
/// the nearest window within `REACH_US`; none for a silence, or where no window is near.
/// `speakers` gives the speaker of each window, `""` for none.
fn speaker_at(windows: &[Window], speakers: &[String], word: &Word) -> Option<Id> {
    if word.silence || windows.len() != speakers.len() {
        return None;
    }
    let middle = word.start_us + (word.end_us - word.start_us) / 2;
    let after = windows.partition_point(|window| window.start_us() <= middle);
    let over = (0..after)
        .rev()
        .take_while(|&at| middle - windows[at].start_us() < WINDOW_US)
        .filter(|&at| middle < windows[at].end_us() && !speakers[at].is_empty())
        .min_by_key(|&at| (windows[at].centre_us() - middle).abs());
    let near = || {
        let before = after
            .checked_sub(1)
            .map(|at| (at, middle - windows[at].end_us()));
        let later = (after < windows.len()).then(|| (after, windows[after].start_us() - middle));
        [before, later]
            .into_iter()
            .flatten()
            .filter(|&(at, gap)| gap <= REACH_US && !speakers[at].is_empty())
            .min_by_key(|&(_, gap)| gap)
            .map(|(at, _)| at)
    };
    over.or_else(near).map(|at| speakers[at].clone())
}

/// The samples of 16 kHz that `duration_us` microseconds of media time hold.
fn samples_in(duration_us: i64) -> usize {
    usize::try_from(duration_us.max(0).saturating_mul(2) / 125).unwrap_or(0)
}

/// The media time of sample `sample` of 16 kHz, in microseconds (62.5 a sample).
fn us_of(sample: usize) -> i64 {
    i64::try_from(sample)
        .unwrap_or(i64::MAX)
        .saturating_mul(125)
        / 2
}

/// The item of the VAD series of block `block`.
fn item_of(block: usize) -> i64 {
    i64::try_from(block).unwrap_or(i64::MAX)
}

/// The share `done` of `total` is.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of windows, far below 2^52"
)]
fn share(done: usize, total: usize) -> f64 {
    done as f64 / total.max(1) as f64
}

/// Tell how far the job has come.
fn tell(context: &mut VideoJobContext<'_>, stage: &'static str, share: f64) {
    (context.progress)(Progress {
        stage,
        share,
        done: None,
        eta: None,
    });
}

/// That CAM++ is installed, before anything is read (§7.1: a kind that needs a model that is not
/// installed fails at once).
///
/// # Errors
/// It is not (`model`, its id in `result`).
fn require(runtime: &Runtime) -> Result<(), JobFailure> {
    if runtime
        .status(MODEL)
        .is_some_and(|status| status.state.is_present())
    {
        Ok(())
    } else {
        Err(JobFailure {
            reason: "model",
            message: format!("the model {MODEL} is not installed"),
            result: Some(json!({ "model": MODEL })),
        })
    }
}

/// The failure of a run of CAM++ that met `error`: `cancelled` where it was cancelled, else
/// `model`.
fn model_failure(error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: "model",
        message: format!("{MODEL}: {error}"),
        result: Some(json!({ "model": MODEL })),
    }
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of a job that could not read or write what it needs.
fn failed(message: String) -> JobFailure {
    JobFailure::new("failed", message)
}

/// The failure of a job of `media`, whose sound could not be read.
fn unheard(media: &Media, fault: &Fault) -> JobFailure {
    failed(format!(
        "the sound of media {} cannot be read: {}",
        media.id, fault.message
    ))
}

/// The failure of a job asked with fields that it does not take.
fn fields(message: &str) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// The analysis of `digest` in the pixel store.
fn analysis_at(pixels: &Store, digest: &str) -> Result<Arc<Vec<u8>>, String> {
    let parsed = Digest::parse(digest)
        .ok_or_else(|| format!("{digest} is not the digest of an analysis"))?;
    pixels.analysis(&parsed).map_err(|error| error.to_string())
}

/// The transcript of `digest` in the pixel store, of the version that the engine reads.
fn transcript_at(pixels: &Store, digest: &str) -> Result<Transcript, String> {
    Transcript::from_bytes(&analysis_at(pixels, digest)?)
}

/// `transcript` put in the pixel store: its digest.
fn put_transcript(pixels: &Store, transcript: &Transcript) -> Result<String, String> {
    pixels
        .put_analysis(&transcript.to_bytes())
        .map(|digest| digest.hex())
        .map_err(|error| error.to_string())
}

/// The voice prints of `digest` in the pixel store.
fn voices_at(pixels: &Store, digest: &str) -> Result<VoicePrints, String> {
    serde_json::from_slice(&analysis_at(pixels, digest)?).map_err(|error| error.to_string())
}

/// `voices` put in the pixel store, as compact JSON of its fields in their order (§5): its
/// digest.
fn put_voices(pixels: &Store, voices: &VoicePrints) -> Result<String, String> {
    let bytes = serde_json::to_vec(voices).map_err(|error| error.to_string())?;
    pixels
        .put_analysis(&bytes)
        .map(|digest| digest.hex())
        .map_err(|error| error.to_string())
}

/// Whether `method` is one of this module's: `transcript.edit`.
pub fn is_method(method: &str) -> bool {
    method == "transcript.edit"
}

/// The params of `transcript.edit`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    media: Id,
    changes: Vec<TranscriptChange>,
    /// The revision that the edit was made at: refused as stale where the project is at another.
    #[serde(default)]
    revision: Option<u64>,
}

/// What `transcript.edit` takes, as its refusals say it.
const EDIT_TAKES: &str =
    r#"{"media": "m1", "changes": [{"kind": "delete", "from": 3, "to": 5}, ...], "revision"?: 12}"#;

/// `transcript.edit {media, changes, revision?}` → `{revision, digest}` (§12.2, §12.3): the
/// changes applied to the media's transcript in their order (`Transcript::changed`), the
/// transcript put in the pixel store and named by one `set_media_ai {transcript}`, one step of
/// the one who asked (none where it changes nothing); `digest` the transcript's then. A speaker
/// given words is one of the project's.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if method != "transcript.edit" {
        return Err(Fault::new(
            rpc::METHOD_NOT_FOUND,
            format!("there is no method {method}"),
        )
        .into());
    }
    let asked: Edit = rpc::params(method, EDIT_TAKES, params)?;
    if asked.changes.is_empty() {
        return Err(Fault::params("transcript.edit takes one change at least").into());
    }
    let parts = engine.video_parts();
    let result = blocking(move || edit(&parts, kind, &asked)).await?;
    Ok(answer(connection, id, &result))
}

/// `transcript.edit` worked out on the project as it is, and applied where the media's
/// transcript is still the one it read.
///
/// # Errors
/// `-32001` with reason `stale_revision` where `revision` is given and the project is at
/// another, or `stale` where the media's transcript changed while the edit was worked out; and
/// as [`worked_out`] and `transaction.apply`.
fn edit(parts: &VideoParts, kind: Kind, asked: &Edit) -> Result<Value, Fault> {
    let project = {
        let state = parts.state.blocking_lock();
        let now = state.revision();
        if let Some(expected) = asked.revision.filter(|expected| *expected != now) {
            return Err(crate::session::stale_revision(expected, now));
        }
        state.snapshot()
    };
    let worked = worked_out(&parts.pixels, &project, asked)?;
    let mut state = parts.state.blocking_lock();
    still_read(&state.snapshot(), &asked.media, &worked.read)?;
    let revision = if let Some(made) = &worked.made {
        state.apply_for(kind, vec![set_transcript(&asked.media, made)])?
    } else {
        state.revision()
    };
    drop(state);
    let digest = worked.made.as_ref().unwrap_or(&worked.read).digest.clone();
    Ok(json!({"revision": revision, "digest": digest}))
}

/// What an edit of a transcript read, and what it made: the reference of the transcript changed
/// and put, none where the changes change nothing.
struct Worked {
    read: TranscriptRef,
    made: Option<TranscriptRef>,
}

/// The changes of `asked` applied to the transcript of its media in `project`, and the result put
/// in `pixels`: its reference keeps the language, the engine and the media of the one read, and
/// says that its words were given speakers where the one read did or where a word has one now.
///
/// # Errors
/// `-32602` where there is no such media (`no_media`) or it has no transcript (`no_transcript`);
/// `-32002` where its transcript cannot be read or written; `-32001` where a change is refused,
/// as an operation of a transaction is (its place in `index`, beside the reason): one that does
/// not fit the words (`out_of_range`, `what: "transcript"`), or one that gives words a speaker
/// that the project has not (`missing`, `what: "speaker"`).
fn worked_out(pixels: &Store, project: &Project, asked: &Edit) -> Result<Worked, Fault> {
    let media = project
        .media
        .iter()
        .find(|held| held.id == asked.media)
        .ok_or_else(|| {
            Fault::params(format!("there is no media {} in the project", asked.media))
                .with_data(json!({"reason": "no_media"}))
        })?;
    let read = media.ai.transcript.clone().ok_or_else(|| {
        Fault::params(format!("media {} has no transcript", asked.media))
            .with_data(json!({"reason": "no_transcript"}))
    })?;
    let before = transcript_at(pixels, &read.digest).map_err(|message| {
        Fault::new(
            rpc::CANNOT_READ,
            format!(
                "the transcript of media {} cannot be read: {message}",
                asked.media
            ),
        )
    })?;
    let mut after = before.clone();
    for (index, change) in asked.changes.iter().enumerate() {
        if let TranscriptChange::Speaker {
            speaker: Some(speaker),
            ..
        } = change
        {
            if !project.ai.speakers.iter().any(|held| held.id == *speaker) {
                return Err(refused(
                    index,
                    &OpError::Missing {
                        what: "speaker",
                        id: speaker.clone(),
                    },
                ));
            }
        }
        after = after
            .changed(std::slice::from_ref(change))
            .map_err(|error| refused(index, &error))?;
    }
    let speakers = read.speakers || after.words.iter().any(|word| word.speaker.is_some());
    if after == before && speakers == read.speakers {
        return Ok(Worked { read, made: None });
    }
    let digest = put_transcript(pixels, &after).map_err(|message| {
        Fault::new(
            rpc::CANNOT_READ,
            format!(
                "the transcript of media {} cannot be written: {message}",
                asked.media
            ),
        )
    })?;
    let made = TranscriptRef {
        digest,
        speakers,
        ..read.clone()
    };
    Ok(Worked {
        made: Some(made).filter(|made| *made != read),
        read,
    })
}

/// That the transcript of `media` in `now` is still `read`, which an edit was worked out on.
///
/// # Errors
/// It is not (`-32001`, reason `stale`): nothing is applied.
fn still_read(now: &Project, media: &str, read: &TranscriptRef) -> Result<(), Fault> {
    if transcript_ref(now, media) == Some(read) {
        Ok(())
    } else {
        Err(Fault::new(
            rpc::REFUSED,
            format!(
                "the transcript of media {media} changed while the edit was worked out, so \
                 nothing was applied"
            ),
        )
        .with_data(json!({"reason": "stale"})))
    }
}

/// The refusal of the change at `index` of an edit, as a transaction refuses an operation: the
/// error's reason and fields, its message, and `index`.
fn refused(index: usize, error: &OpError) -> Fault {
    let mut data = serde_json::to_value(error).unwrap_or(Value::Null);
    if let Some(fields) = data.as_object_mut() {
        fields.insert("index".to_owned(), json!(index));
    }
    Fault::new(
        rpc::REFUSED,
        format!("change {index} of the transcript was refused: {error}"),
    )
    .with_data(data)
}

/// Run `work` on a thread of its own, where it may block: read and write the pixel store, and
/// lock the state.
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
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | test | bound |
    //! |---|---|
    //! | the centroid of prints that are one print | its cosine with that print above 0.9999 |
    //! | a voice moved toward the windows heard of it | its second axis above 0 and below theirs, its length 1 within 1e-5 |

    use columbina_model::transcript::TRANSCRIPT_VERSION;
    use sha2::Digest as _;

    use super::*;

    /// The floats of a print of CAM++ (§8.2).
    const PRINT: usize = 192;

    /// A print of one axis.
    fn axis(at: usize) -> Vec<f32> {
        let mut print = vec![0.0; PRINT];
        print[at] = 1.0;
        print
    }

    /// A print of axis `at` leaning toward axis `toward` by `amount`, of length 1.
    fn leaning(at: usize, toward: usize, amount: f32) -> Vec<f32> {
        let length = amount.mul_add(amount, 1.0).sqrt();
        let mut print = vec![0.0; PRINT];
        print[at] = 1.0 / length;
        print[toward] = amount / length;
        print
    }

    /// `prints` of windows every 0.75 s from the start of the media, one after another.
    fn printed_by(prints: Vec<Vec<f32>>) -> Printed {
        let windows = (0..prints.len())
            .map(|at| Window {
                start: at * STEP,
                end: at * STEP + WINDOW,
            })
            .collect();
        Printed { windows, prints }
    }

    /// A word over the middle of window `at` of [`printed_by`]: 0.1 s on either side of it.
    fn word_over(text: &str, at: usize) -> Word {
        let centre = us_of(at * STEP + WINDOW / 2);
        Word {
            start_us: centre - 100_000,
            end_us: centre + 100_000,
            text: text.to_owned(),
            confidence: 1.0,
            joined: false,
            silence: false,
            deleted: false,
            speaker: None,
        }
    }

    /// A transcript of `words`, in one sentence.
    fn transcript_of(words: Vec<Word>) -> Transcript {
        let length = u32::try_from(words.len()).unwrap();
        Transcript {
            version: TRANSCRIPT_VERSION,
            kind: "transcript".to_owned(),
            media: "0".repeat(64),
            language: "en".to_owned(),
            engine: "test".to_owned(),
            words,
            sentences: vec![[0, length]],
        }
    }

    /// The speakers of the words of `transcript`.
    fn speakers_of(transcript: &Transcript) -> Vec<Option<&str>> {
        transcript
            .words
            .iter()
            .map(|word| word.speaker.as_deref())
            .collect()
    }

    fn speaker(id: &str, name: &str) -> Speaker {
        Speaker {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }

    fn voice(speaker: &str, centroid: Vec<f32>, count: u32) -> Voice {
        Voice {
            speaker: speaker.to_owned(),
            centroid,
            count,
        }
    }

    fn prints_of(voices: Vec<Voice>) -> VoicePrints {
        VoicePrints {
            version: PRINTS_VERSION,
            kind: "voices".to_owned(),
            model: PRINTS_MODEL.to_owned(),
            voices,
        }
    }

    /// The hexadecimal SHA-256 of the bytes of `centroid`, as new speakers are named by.
    fn digest_of(centroid: &[f32]) -> String {
        let bytes: Vec<u8> = centroid
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        format!("{:x}", Sha256::digest(&bytes))
    }

    /// The sample project, its media `m1` of `transcript` (put in `store`), of the speakers
    /// `speakers` and the voices `voices`.
    fn project_with(
        store: &Store,
        transcript: &Transcript,
        speakers: Vec<Speaker>,
        voices: Option<&VoicePrints>,
    ) -> Project {
        let mut project = Project::sample();
        let digest = put_transcript(store, transcript).unwrap();
        project.media[0].ai.transcript = Some(TranscriptRef {
            digest,
            language: "en".to_owned(),
            engine: "test".to_owned(),
            of: "0".repeat(64),
            speakers: transcript.words.iter().any(|word| word.speaker.is_some()),
        });
        project.ai.speakers = speakers;
        project.ai.voices = voices.map(|voices| put_voices(store, voices).unwrap());
        project
    }

    #[test]
    fn speech_is_printed_in_windows_of_a_second_and_a_half_every_three_quarters() {
        assert_eq!(
            windows_in(&(0..48_000)),
            [
                Window {
                    start: 0,
                    end: 24_000
                },
                Window {
                    start: 12_000,
                    end: 36_000
                },
                Window {
                    start: 24_000,
                    end: 48_000
                },
            ]
        );
        assert_eq!(
            windows_in(&(16_000..56_000)),
            [
                Window {
                    start: 16_000,
                    end: 40_000
                },
                Window {
                    start: 28_000,
                    end: 52_000
                },
                Window {
                    start: 32_000,
                    end: 56_000
                },
            ]
        );
        assert_eq!(
            windows_in(&(1_000..17_000)),
            [Window {
                start: 1_000,
                end: 17_000
            }]
        );
        assert_eq!(windows_in(&(0..6_000)), [] as [Window; 0]);
    }

    #[test]
    fn two_voices_give_two_new_speakers_and_each_word_the_one_of_the_window_over_its_middle() {
        let prints = vec![
            axis(0),
            axis(0),
            axis(0),
            axis(0),
            axis(1),
            axis(1),
            axis(1),
            axis(1),
        ];
        let words: Vec<Word> = (0..8).map(|at| word_over("word", at)).collect();
        let made = assigned(&transcript_of(words), &printed_by(prints), &[], None, None);
        assert_eq!(made.speakers.len(), 2);
        let (first, second) = (made.speakers[0].id.as_str(), made.speakers[1].id.as_str());
        assert_ne!(first, second);
        assert_eq!(
            speakers_of(&made.transcript),
            [
                Some(first),
                Some(first),
                Some(first),
                Some(first),
                Some(second),
                Some(second),
                Some(second),
                Some(second),
            ]
        );
        let names: Vec<&str> = made
            .speakers
            .iter()
            .map(|speaker| speaker.name.as_str())
            .collect();
        assert_eq!(names, ["", ""]);
        let heard: Vec<(&str, u32)> = made
            .voices
            .voices
            .iter()
            .map(|voice| (voice.speaker.as_str(), voice.count))
            .collect();
        assert_eq!(heard, [(first, 4), (second, 4)]);
        assert!(cluster::cosine(&made.voices.voices[0].centroid, &axis(0)) > 0.9999);
        assert!(cluster::cosine(&made.voices.voices[1].centroid, &axis(1)) > 0.9999);
        assert_eq!(
            (made.voices.version, made.voices.model.as_str()),
            (1, "campplus_zh_en/1")
        );
    }

    #[test]
    fn a_voice_near_one_of_the_project_is_given_its_speaker_and_moves_it_by_its_windows() {
        let known = speaker("sp-0000aaaa", "Ann");
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let near = leaning(0, 1, 0.2);
        let prints = vec![near.clone(); 4];
        let words: Vec<Word> = (0..4).map(|at| word_over("yes", at)).collect();
        let made = assigned(
            &transcript_of(words),
            &printed_by(prints),
            std::slice::from_ref(&known),
            Some(&library),
            None,
        );
        assert_eq!(made.speakers, std::slice::from_ref(&known));
        assert_eq!(speakers_of(&made.transcript), [Some("sp-0000aaaa"); 4]);
        let moved = &made.voices.voices[0];
        assert_eq!(
            (
                moved.speaker.as_str(),
                moved.count,
                made.voices.voices.len()
            ),
            ("sp-0000aaaa", 16, 1)
        );
        assert!(
            moved.centroid[1] > 0.0 && moved.centroid[1] < near[1],
            "{:?}",
            &moved.centroid[..2]
        );
        let length = moved
            .centroid
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        assert!((length - 1.0).abs() < 1e-5, "{length}");
    }

    #[test]
    fn a_new_speaker_is_named_sp_and_8_hex_of_the_sha_256_of_its_centroid_and_has_no_name() {
        let made = assigned(
            &transcript_of(vec![word_over("hi", 0)]),
            &printed_by(vec![axis(3), axis(3)]),
            &[],
            None,
            None,
        );
        let voice = &made.voices.voices[0];
        let id = format!("sp-{}", &digest_of(&voice.centroid)[..8]);
        assert_eq!(made.speakers, [speaker(&id, "")]);
        assert_eq!(voice.speaker, id);
        assert_eq!(speakers_of(&made.transcript), [Some(id.as_str())]);
    }

    #[test]
    fn a_new_speaker_whose_id_is_held_takes_the_next_8_hex_of_the_digest() {
        let centroid = axis(3);
        let digest = digest_of(&centroid);
        assert_eq!(new_id(&centroid, &[]), format!("sp-{}", &digest[..8]));
        let held = [speaker(&format!("sp-{}", &digest[..8]), "Ann")];
        assert_eq!(new_id(&centroid, &held), format!("sp-{}", &digest[8..16]));
    }

    #[test]
    fn count_tells_as_many_speakers_apart_however_unlike_their_voices() {
        let prints = vec![axis(0), axis(0), axis(1), axis(1)];
        let words: Vec<Word> = (0..4).map(|at| word_over("so", at)).collect();
        let one = assigned(
            &transcript_of(words.clone()),
            &printed_by(prints.clone()),
            &[],
            None,
            Some(1),
        );
        assert_eq!(one.speakers.len(), 1);
        let id = one.speakers[0].id.as_str();
        assert_eq!(speakers_of(&one.transcript), [Some(id); 4]);
        assert_eq!(one.voices.voices[0].count, 4);
        let two = assigned(
            &transcript_of(words),
            &printed_by(prints),
            &[],
            None,
            Some(2),
        );
        assert_eq!(two.speakers.len(), 2);
    }

    #[test]
    fn a_word_that_no_window_is_over_takes_the_nearest_within_a_second_and_a_silence_none() {
        // The windows of two prints end at 2.25 s.
        let near = Word {
            start_us: 2_600_000,
            end_us: 2_800_000,
            ..word_over("near", 0)
        };
        let far = Word {
            start_us: 4_000_000,
            end_us: 4_200_000,
            ..word_over("far", 0)
        };
        let pause = Word {
            silence: true,
            text: String::new(),
            ..word_over("", 1)
        };
        let made = assigned(
            &transcript_of(vec![word_over("over", 0), near, far, pause]),
            &printed_by(vec![axis(0), axis(0)]),
            &[],
            None,
            None,
        );
        let id = made.speakers[0].id.as_str();
        assert_eq!(
            speakers_of(&made.transcript),
            [Some(id), Some(id), None, None]
        );
    }

    #[test]
    fn a_sound_of_no_speech_gives_no_word_a_speaker_and_leaves_the_voices_as_they_were() {
        let known = speaker("sp-0000aaaa", "");
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let mut words = vec![word_over("hm", 0)];
        words[0].speaker = Some("sp-0000aaaa".to_owned());
        let made = assigned(
            &transcript_of(words),
            &printed_by(Vec::new()),
            std::slice::from_ref(&known),
            Some(&library),
            None,
        );
        assert_eq!(speakers_of(&made.transcript), [None]);
        assert_eq!(made.voices, library);
        assert_eq!(made.speakers, std::slice::from_ref(&known));
    }

    #[test]
    fn a_voice_of_a_speaker_that_the_project_no_longer_has_is_not_heard_again() {
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let made = assigned(
            &transcript_of(vec![word_over("hm", 0)]),
            &printed_by(vec![axis(0)]),
            &[],
            Some(&library),
            None,
        );
        assert_eq!(made.speakers.len(), 1);
        assert_ne!(made.speakers[0].id, "sp-0000aaaa");
        assert_eq!(made.voices.voices.len(), 1);
        assert_eq!(made.voices.voices[0].speaker, made.speakers[0].id);
    }

    #[test]
    fn reset_takes_every_speaker_away_from_the_words_of_every_transcript_and_from_the_project() {
        let store = Store::in_memory();
        let mut said = transcript_of(vec![word_over("one", 0), word_over("two", 1)]);
        said.words[0].speaker = Some("sp-0000aaaa".to_owned());
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let project = project_with(
            &store,
            &said,
            vec![speaker("sp-0000aaaa", "Ann")],
            Some(&library),
        );
        let outcome = reset_all(&store, &project).unwrap();
        assert_eq!(outcome.changes.len(), 2, "{:?}", outcome.changes);
        let set = &outcome.changes[0];
        assert_eq!(
            (set["op"].as_str(), set["id"].as_str()),
            (Some("set_media_ai"), Some("m1"))
        );
        assert!(set["transcript"].get("speakers").is_none(), "{set}");
        let cleared = transcript_at(&store, set["transcript"]["digest"].as_str().unwrap()).unwrap();
        assert_eq!(speakers_of(&cleared), [None, None]);
        assert_eq!(cleared.words[0].text, "one");
        assert_eq!(
            outcome.changes[1],
            json!({"op": "set_project_ai", "speakers": [], "voices": null})
        );
        assert_eq!(outcome.result, json!({"speakers": []}));
        assert!((outcome.check)(&project));
        let mut renamed = project.clone();
        renamed.ai.speakers[0].name = "Bea".to_owned();
        assert!(!(outcome.check)(&renamed));
    }

    #[test]
    fn reset_of_a_project_that_has_no_speaker_changes_nothing() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let outcome = reset_all(&store, &project).unwrap();
        assert_eq!(outcome.changes, [] as [Value; 0]);
    }

    #[test]
    fn the_job_takes_media_and_count_or_reset_alone() {
        let reason = |params: &Value| Asked::of(params).err().map(|failure| failure.reason);
        assert_eq!(reason(&json!({"kind": "speakers"})), None);
        assert_eq!(
            reason(&json!({"kind": "speakers", "media": ["m1"], "count": 2})),
            None
        );
        assert_eq!(reason(&json!({"kind": "speakers", "reset": true})), None);
        for refused in [
            json!({"kind": "speakers", "reset": true, "media": ["m1"]}),
            json!({"kind": "speakers", "reset": true, "count": 2}),
            json!({"kind": "speakers", "count": 0}),
            json!({"kind": "speakers", "media": []}),
            json!({"kind": "speakers", "language": "en"}),
            json!({"kind": "people"}),
        ] {
            assert_eq!(reason(&refused), Some("job_fields"), "{refused}");
        }
    }

    #[test]
    fn the_media_asked_are_taken_once_each_and_refused_where_not_there_or_not_transcribed() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let ids = |taken: Vec<Chosen<'_>>| -> Vec<String> {
            taken
                .into_iter()
                .map(|each| each.media.id.clone())
                .collect()
        };
        let reason = |result: Result<Vec<Chosen<'_>>, JobFailure>| {
            result.err().map(|failure| failure.reason)
        };
        assert_eq!(ids(chosen(&project, None).unwrap()), ["m1"]);
        let twice = ["m1".to_owned(), "m1".to_owned()];
        assert_eq!(ids(chosen(&project, Some(&twice[..])).unwrap()), ["m1"]);
        let missing = ["m9".to_owned()];
        assert_eq!(
            reason(chosen(&project, Some(&missing[..]))),
            Some("no_media")
        );
        let bare = Project::sample();
        assert_eq!(reason(chosen(&bare, None)), Some("no_transcript"));
        let first = ["m1".to_owned()];
        assert_eq!(
            reason(chosen(&bare, Some(&first[..]))),
            Some("no_transcript")
        );
    }

    #[test]
    fn the_project_is_changed_only_in_what_differs_and_the_result_names_the_speakers_heard() {
        let project = Project::sample();
        assert_eq!(project_change(&project, &[], None), None);
        let found = [speaker("sp-0000aaaa", "")];
        let voices = "a".repeat(64);
        assert_eq!(
            project_change(&project, &found, Some(voices.as_str())),
            Some(json!({
                "op": "set_project_ai",
                "speakers": [{"id": "sp-0000aaaa"}],
                "voices": voices
            }))
        );
        let mut said = transcript_of(vec![word_over("a", 0), word_over("b", 1)]);
        said.words[0].speaker = Some("sp-2".to_owned());
        said.words[1].speaker = Some("sp-1".to_owned());
        let list = [
            speaker("sp-1", "Ann"),
            speaker("sp-2", ""),
            speaker("sp-3", "Cy"),
        ];
        assert_eq!(
            heard(&list, &[said]),
            [
                json!({"id": "sp-1", "name": "Ann"}),
                json!({"id": "sp-2", "name": ""})
            ]
        );
    }

    #[test]
    fn an_edit_puts_the_transcript_changed_and_names_it_where_it_changes() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0), word_over("two", 1)]),
            vec![speaker("sp-0000aaaa", "Ann")],
            None,
        );
        let asked = Edit {
            media: "m1".to_owned(),
            changes: vec![
                TranscriptChange::Delete { from: 1, to: 2 },
                TranscriptChange::Speaker {
                    from: 0,
                    to: 1,
                    speaker: Some("sp-0000aaaa".to_owned()),
                },
            ],
            revision: None,
        };
        let worked = worked_out(&store, &project, &asked).unwrap();
        let made = worked.made.clone().expect("a transcript changed");
        assert_ne!(made.digest, worked.read.digest);
        assert!(made.speakers);
        assert_eq!(
            (
                made.language.as_str(),
                made.engine.as_str(),
                made.of.as_str()
            ),
            ("en", "test", worked.read.of.as_str())
        );
        let stored = transcript_at(&store, &made.digest).unwrap();
        assert_eq!(speakers_of(&stored), [Some("sp-0000aaaa"), None]);
        assert!(stored.words[1].deleted);
        let again = Edit {
            changes: vec![TranscriptChange::Undelete { from: 0, to: 1 }],
            ..asked
        };
        let unchanged = worked_out(&store, &project, &again).unwrap();
        assert!(
            unchanged.made.is_none(),
            "a change that changes nothing names nothing new"
        );
    }

    #[test]
    fn an_edit_is_refused_of_media_not_there_not_transcribed_or_of_a_speaker_not_the_projects() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let refusal = |project: &Project, media: &str, change: TranscriptChange| {
            let asked = Edit {
                media: media.to_owned(),
                changes: vec![change],
                revision: None,
            };
            worked_out(&store, project, &asked)
                .err()
                .expect("a refusal")
        };
        let delete = || TranscriptChange::Delete { from: 0, to: 1 };
        let missing = refusal(&project, "m9", delete());
        assert_eq!(
            (missing.code, missing.data),
            (rpc::INVALID_PARAMS, Some(json!({"reason": "no_media"})))
        );
        let bare = refusal(&Project::sample(), "m1", delete());
        assert_eq!(
            (bare.code, bare.data),
            (
                rpc::INVALID_PARAMS,
                Some(json!({"reason": "no_transcript"}))
            )
        );
        let stranger = refusal(
            &project,
            "m1",
            TranscriptChange::Speaker {
                from: 0,
                to: 1,
                speaker: Some("sp-0000bbbb".to_owned()),
            },
        );
        let data = stranger.data.expect("the refusal's fields");
        assert_eq!(
            (
                stranger.code,
                &data["index"],
                &data["reason"],
                &data["what"]
            ),
            (
                rpc::REFUSED,
                &json!(0),
                &json!("missing"),
                &json!("speaker")
            )
        );
        let past = refusal(&project, "m1", TranscriptChange::Delete { from: 0, to: 2 });
        let data = past.data.expect("the refusal's fields");
        assert_eq!(
            (&data["reason"], &data["what"]),
            (&json!("out_of_range"), &json!("transcript"))
        );
    }

    #[test]
    fn an_edit_is_refused_as_stale_where_the_transcript_is_not_the_one_that_it_read() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let asked = Edit {
            media: "m1".to_owned(),
            changes: vec![TranscriptChange::Delete { from: 0, to: 1 }],
            revision: None,
        };
        let worked = worked_out(&store, &project, &asked).unwrap();
        assert_eq!(still_read(&project, "m1", &worked.read), Ok(()));
        let edited = project_with(
            &store,
            &transcript_of(vec![word_over("won", 0)]),
            Vec::new(),
            None,
        );
        let stale = still_read(&edited, "m1", &worked.read).unwrap_err();
        assert_eq!(
            (stale.code, stale.data),
            (rpc::REFUSED, Some(json!({"reason": "stale"})))
        );
        let mut cleared = project.clone();
        cleared.media[0].ai.transcript = None;
        assert!(still_read(&cleared, "m1", &worked.read).is_err());
    }
}
