//! Create Subtitles from Audio, and subtitles and transcripts in SRT and `WebVTT` (video spec
//! §12.5, requirements V1.6 and V1.7): the job `subtitles`, and the methods `subtitles.import`,
//! `subtitles.export` and `transcript.import`.
//!
//! The job `subtitles` makes the subtitles of a timeline, or of a range of its frames, of what
//! its clips of sound say (Reference Manual 20, p. 1090). The media of the clips in the range
//! that have no transcript of their file are transcribed first, within the job
//! (`transcribe::transcript_of`), their words given speakers where the project detects them
//! (`speakers::assign`, the voices heard in one going on to the next). The words that the
//! timeline plays in the range (`textcut::timeline_words`, those that begin in it) are broken
//! into subtitles by the project's Subtitles and Transcription settings, with the `max_line`,
//! `lines` and `gap_frames` asked (`captions::break_cues`), each with its words. Where `YAMNet`
//! is installed, a pause of 3 s or more between words, whose sound as the tracks of sound play
//! it `YAMNet` hears as music (the mean of the highest score of music of each of its windows at
//! least 0.5), gets `[Music Playing]`. The subtitles are committed
//! with the transcripts made, as one step: into the track asked, else a new track
//! (`add_track`, of the language that most words are said in), by one
//! `cues_from` that keeps the subtitles of the track that lie wholly outside the range; and only
//! where the timeline, the media transcribed and the project's speakers are as the job read
//! them, so that the id of a new track is the one that `add_track` gave it on the project read.
//!
//! `subtitles.import` reads the subtitles of a text of `SubRip` or `WebVTT` (`captions::parse`)
//! into a new track of subtitles, of the language that the name of its file says
//! (`talk.zh.srt`), or in place of the subtitles of a track; `subtitles.export` writes the
//! subtitles of a track by the writers of an export's subtitles (`crate::srt`); and
//! `transcript.import` makes such a text the transcript of media (Import Subtitles of the
//! Transcription window, p. 862): each subtitle's text split into the units of Qwen3's aligner
//! (`qwen3_aligner::units`: CJK by the character, the rest by the word), its time spread over
//! them by their characters, a silence between two subtitles half a second apart or more, and a
//! sentence of each subtitle, the silence after it in it.

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use clavilux_ai::speech::captions::{self, Broken, Parsed};
use clavilux_ai::speech::textcut::{self, TimedWord};
use clavilux_infer::models::sound::yamnet;
use clavilux_infer::models::speech::qwen3_aligner;
use clavilux_infer::{InferError, Input};
use clavilux_model::captions::{CueWord, SubtitleSettings};
use clavilux_model::transcript::{
    Speaker, Transcript, TranscriptRef, VoicePrints, Word, SILENCE_US, TRANSCRIPT_VERSION,
};
use clavilux_model::{
    expand, Clip, CueItem, Edit, EditError, Id, Identity, Media, Op, Project, Rate, Shared,
    Timeline, Track, TrackKind,
};
use clavilux_pixels::Store;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply, State};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::Sound;
use crate::video_ai::speech::{speakers, transcribe};
use crate::video_ai::store::analyses;
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// What made a transcript that was read from subtitles (§12.5).
const ENGINE: &str = "srt";

/// `YAMNet`, which hears music (§8.2), and its file.
const YAMNET: &str = "yamnet";
const YAMNET_FILE: &str = "yamnet.onnx";

/// The shortest pause between words, in milliseconds, that may get `[Music Playing]` (§12.5).
const MUSIC_PAUSE_MS: i64 = 3000;

/// The mean score of music at and above which a pause gets `[Music Playing]` (§12.5).
const MUSIC_SCORE: f32 = 0.5;

/// The most characters of the text of a subtitle, as a track of subtitles holds it (the model's
/// bound of a cue's text).
const LONGEST_TEXT: usize = 1000;

/// The most bytes of the text of a file of subtitles that is read: 16 MiB (§12.5).
const LONGEST_FILE: usize = 16 << 20;

/// The most characters of a language asked, as a short tag of BCP 47.
const LONGEST_LANGUAGE: usize = 35;

/// The stages that `video.job.progress` tells of the job beyond those of a transcription:
/// hearing the pauses for music, and breaking the words into subtitles.
const HEARING: &str = "music";
const BREAKING: &str = "subtitles";

/// What the methods take, as their refusals say it.
const IMPORT_TAKES: &str = r#"{"timeline": "t1", "text": "1\n00:00:01,000 --> 00:00:02,000\nHello", "name"?: "talk.zh.srt", "track"?: "S1", "revision"?: 12}"#;
const EXPORT_TAKES: &str = r#"{"timeline": "t1", "track": "S1", "format": "srt" | "vtt"}"#;
const TRANSCRIPT_TAKES: &str = r#"{"media": "m1", "text": "1\n00:00:01,000 --> 00:00:02,000\nHello", "name"?: "talk.zh.srt", "revision"?: 12}"#;

/// The fields of a job `subtitles` (§7.2).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    timeline: Id,
    /// The first frame of the range; the timeline's first where none is given.
    #[serde(default)]
    from: Option<i64>,
    /// The frame after the last of the range; the timeline's end where none is given.
    #[serde(default)]
    to: Option<i64>,
    /// The track of subtitles whose subtitles in the range are replaced.
    #[serde(default)]
    track: Option<Id>,
    /// The language that media without a transcript are transcribed in, and that a new track
    /// is given: a short tag, or none for the project's (else Auto).
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    max_line: Option<u32>,
    #[serde(default)]
    lines: Option<u8>,
    #[serde(default)]
    gap_frames: Option<u32>,
}

impl Asked {
    /// The fields of `params` (its `kind` aside).
    ///
    /// # Errors
    /// `job_fields` where they are not those of a job `subtitles`, or the language is longer
    /// than a short tag.
    fn of(params: &Value) -> Result<Asked, JobFailure> {
        let mut fields = params.as_object().cloned().unwrap_or_default();
        fields.remove("kind");
        let asked: Asked = serde_json::from_value(Value::Object(fields)).map_err(|error| {
            wrong_fields(format!(
                "a subtitles job takes timeline, from?, to?, track?, language?, max_line?, \
                 lines? and gap_frames?: {error}"
            ))
        })?;
        if asked
            .language
            .as_ref()
            .is_some_and(|language| language.chars().count() > LONGEST_LANGUAGE)
        {
            return Err(wrong_fields(format!(
                "a language is a short tag of at most {LONGEST_LANGUAGE} characters"
            )));
        }
        Ok(asked)
    }
}

/// Where subtitles are put: a track of subtitles that is there, or a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Onto {
    Track(Id),
    New,
}

/// What puts subtitles on a track: the changes (an `add_track` of a new track, then a
/// `cues_from`), the track, and how many subtitles it then holds.
#[derive(Debug)]
struct Put {
    changes: Vec<Value>,
    track: Id,
    cues: usize,
}

/// A transcript that a job made of media that had none of its file.
struct Made {
    media: Id,
    identity: Identity,
    /// What the media named as its transcript when the job read it: none, or one of another
    /// file.
    read: Option<TranscriptRef>,
    reference: TranscriptRef,
    transcript: Arc<Transcript>,
}

/// The transcripts that a job made, and the project's speakers and voices that their words
/// were given, where the project detects speakers.
#[derive(Default)]
struct Heard {
    made: Vec<Made>,
    speakers: Option<(Vec<Speaker>, VoicePrints)>,
}

impl Heard {
    /// The transcript made of the media `media`, if one was.
    fn of(&self, media: &str) -> Option<Arc<Transcript>> {
        self.made
            .iter()
            .find(|made| made.media == media)
            .map(|made| Arc::clone(&made.transcript))
    }
}

/// What reads the transcripts that media name from the pixel store, each once: that of media
/// whose transcript is of its file as it is now; none of one of another file, or one that cannot
/// be read, so that such media is transcribed again.
struct Transcripts<'a> {
    pixels: &'a Store,
    read: RefCell<HashMap<String, Option<Arc<Transcript>>>>,
}

impl<'a> Transcripts<'a> {
    fn new(pixels: &'a Store) -> Self {
        Transcripts {
            pixels,
            read: RefCell::new(HashMap::new()),
        }
    }

    /// The transcript of `media`, where it is of its file as it is now.
    fn current(&self, media: &Media) -> Option<Arc<Transcript>> {
        let reference = media
            .ai
            .transcript
            .as_ref()
            .filter(|reference| reference.of == media.identity.digest)?;
        if let Some(found) = self.read.borrow().get(&reference.digest) {
            return found.clone();
        }
        let found = transcript_at(self.pixels, &reference.digest).map(Arc::new);
        self.read
            .borrow_mut()
            .insert(reference.digest.clone(), found.clone());
        found
    }
}

/// What gives the sound of media for the pauses that may be music: 16 kHz mono from `from_us`
/// to `to_us` of media time. The job's reads the media ([`Ears`]); the tests give a fake.
trait Hearing {
    fn heard(&mut self, media: &Media, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure>;
}

/// The sound of media as `YAMNet` takes it, each media opened once.
#[derive(Default)]
struct Ears {
    open: HashMap<Id, Sound>,
}

impl Hearing for Ears {
    fn heard(&mut self, media: &Media, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure> {
        let sound = match self.open.entry(media.id.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                entry.insert(Sound::open(media, yamnet::RATE, 1).map_err(|fault| faulted(&fault))?)
            }
        };
        sound.read(from_us, to_us).map_err(|fault| faulted(&fault))
    }
}

/// What splits the text of a subtitle into its units: each piece, and whether it is written
/// joined to the one before it.
type Split<'a> = &'a dyn Fn(&str) -> Vec<(String, bool)>;

/// `video.job {"kind": "subtitles", "timeline", "from"?, "to"?, "track"?, "language"?,
/// "max_line"?, "lines"?, "gap_frames"?}` (§7.2, §12.5): the subtitles of what the timeline's
/// clips say in the range, committed with the transcripts made, as one step (see the head of
/// this module). The result is `{track, cues}`: the track that holds them, and how many it
/// holds.
///
/// # Errors
/// `job_fields`; `no_timeline` where the timeline is not in the project; `subtitle_track` where
/// the track asked is not one of its tracks of subtitles; those of `transcribe::transcript_of`
/// and `speakers::assign` for media transcribed; `model` where `YAMNet` fails; `no_speech` where
/// nothing is said in the range; `refused` where a new track cannot be added.
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let asked = Asked::of(params)?;
    let parts = Arc::clone(&context.parts);
    let project = parts.state.blocking_lock().snapshot();
    let timeline = timeline_in(&project, &asked.timeline)
        .cloned()
        .ok_or_else(|| no_timeline(&asked.timeline))?;
    let mut settings = settings_of(&project.ai.subtitles, &asked)?;
    let defaults = SubtitleSettings::default();
    if asked.max_line.is_none() && project.ai.subtitles.max_line == defaults.max_line {
        settings.max_line = (timeline.width.saturating_mul(18) / timeline.height.max(1))
            .clamp(1, defaults.max_line);
        if asked.lines.is_none() {
            settings.lines = 2;
        }
    }
    let mut range = range_of(&asked)?;
    let onto = job_onto(&timeline, asked.track.as_deref())?;
    if let Onto::Track(id) = &onto {
        if let Some(track) = subtitle_track(&timeline, id) {
            for cue in &track.cues {
                let end = cue.start.saturating_add(cue.length);
                if cue.start < range.1 && end > range.0 {
                    range = (range.0.min(cue.start), range.1.max(end));
                }
            }
        }
    }
    let read = Transcripts::new(&parts.pixels);
    // A single outer clip can cover several source recordings. Remember each missing
    // transcript selected by the same resolver as the actual words, in the requested range.
    let missing = std::cell::RefCell::new(Vec::new());
    let (_, pending) =
        textcut::timeline_words(&project, &timeline, None, Some(range), &|media: &Media| {
            let current = read.current(media);
            if current.is_none() {
                missing.borrow_mut().push(media.id.clone());
            }
            current
        });
    let heard = transcribed(
        context,
        &project,
        &timeline,
        &pending,
        &missing.into_inner(),
        asked.language.as_deref(),
    )?;
    let (words, _) =
        textcut::timeline_words(&project, &timeline, None, Some(range), &|media: &Media| {
            heard.of(&media.id).or_else(|| read.current(media))
        });
    let words: Vec<TimedWord> = words
        .into_iter()
        .filter(|word| word.from >= range.0)
        .collect();
    let music = music_runs(context, &project, &timeline, &words, range)?;
    tell(context, BREAKING, 0.0);
    let broken = captions::break_cues(&words, &settings, timeline.rate, &music);
    let made = items_of(&broken, range);
    if made.is_empty() {
        return Err(JobFailure::new(
            "no_speech",
            format!(
                "nothing is said in the range of timeline {} that subtitles could be made of",
                timeline.id
            ),
        ));
    }
    let language = track_language(&project, &heard, &words, asked.language.as_deref());
    let put = put_on(&project, &timeline, &onto, &language, range, made)
        .map_err(|error| JobFailure::new("refused", error.to_string()))?;
    tell(context, BREAKING, 1.0);
    outcome(&parts.pixels, &project, &timeline, &heard, put)
}

/// The lane of a job `subtitles` (§7.2): that of a transcription in the language that it asks
/// (`transcribe::lane`), which it does for the media that have no transcript.
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    transcribe::lane(parts, params)
}

/// The series that a job `subtitles` of `params` makes: those of the transcription of each media
/// of a clip of sound in its range that has no transcript of its file (`transcribe::series_ids`
/// of a job `transcribe` of it in the language asked).
///
/// # Errors
/// `-32602` where the fields are not those of a job `subtitles` (`job_fields`) or the timeline is
/// not in the project (`missing`); and as `transcribe::series_ids`.
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let fields = |failure: JobFailure| {
        Fault::params(failure.message).with_data(json!({"reason": "job_fields"}))
    };
    let asked = Asked::of(params).map_err(fields)?;
    let range = range_of(&asked).map_err(fields)?;
    let timeline =
        timeline_in(project, &asked.timeline).ok_or_else(|| missing_timeline(&asked.timeline))?;
    let mut ids = Vec::new();
    for media in untranscribed(project, timeline, range) {
        let mut job = json!({"kind": "transcribe", "media": media.id});
        if let Some(language) = asked
            .language
            .as_deref()
            .filter(|language| !language.is_empty())
        {
            job["language"] = json!(language);
        }
        ids.extend(transcribe::series_ids(parts, project, &job)?);
    }
    Ok(ids)
}

/// The subtitle settings of a job: the project's, with the `max_line`, `lines` and `gap_frames`
/// that it asks.
///
/// # Errors
/// `job_fields` where they are not within their bounds (§3.8).
fn settings_of(project: &SubtitleSettings, asked: &Asked) -> Result<SubtitleSettings, JobFailure> {
    let settings = SubtitleSettings {
        max_line: asked.max_line.unwrap_or(project.max_line),
        lines: asked.lines.unwrap_or(project.lines),
        gap_frames: asked.gap_frames.unwrap_or(project.gap_frames),
        ..project.clone()
    };
    let fits = (1..=200).contains(&settings.max_line)
        && (1..=2).contains(&settings.lines)
        && settings.gap_frames <= 100;
    if fits {
        Ok(settings)
    } else {
        Err(wrong_fields(
            "max_line is 1 to 200 characters, lines 1 or 2, and gap_frames 0 to 100 frames",
        ))
    }
}

/// The frames `[from, to)` that a job makes subtitles of: from its `from` (the first frame where
/// none is given) to its `to` (the end of the timeline where none is given).
///
/// # Errors
/// `job_fields` where the range ends before it begins.
fn range_of(asked: &Asked) -> Result<(i64, i64), JobFailure> {
    let from = asked.from.unwrap_or(0).max(0);
    let to = asked.to.unwrap_or(i64::MAX);
    if to <= from {
        return Err(wrong_fields(format!(
            "the range of a subtitles job ends after it begins, and it is from {from} to {to}"
        )));
    }
    Ok((from, to))
}

/// Only a named track can have existing captions replaced.
///
/// # Errors
/// `subtitle_track` where `asked` is not a track of subtitles of `timeline`.
fn job_onto(timeline: &Timeline, asked: Option<&str>) -> Result<Onto, JobFailure> {
    if let Some(id) = asked {
        return subtitle_track(timeline, id)
            .map(|track| {
                if track.locked {
                    Err(JobFailure::new(
                        "locked",
                        format!("subtitle track {id} is locked"),
                    ))
                } else {
                    Ok(Onto::Track(track.id.clone()))
                }
            })
            .ok_or_else(|| {
                JobFailure::new(
                    "subtitle_track",
                    format!("{id} is no track of subtitles of timeline {}", timeline.id),
                )
            })?;
    }
    Ok(Onto::New)
}

/// The media of the clips `pending` of `timeline`, each once, transcribed in `language` (none:
/// the project's, else Auto), their words given speakers where the project detects them (the
/// voices heard in one going on to the next).
///
/// # Errors
/// As `transcribe::transcript_of` and `speakers::assign`; `failed` where a transcript or the
/// voices cannot be read or written.
fn transcribed(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    timeline: &Timeline,
    pending: &[Id],
    missing: &[Id],
    language: Option<&str>,
) -> Result<Heard, JobFailure> {
    let mut chosen = pending_media(project, timeline, pending);
    for id in missing {
        if !chosen.iter().any(|m| m.id == *id) {
            if let Some(media) = media_in(project, id) {
                chosen.push(media);
            }
        }
    }
    if chosen.is_empty() {
        return Ok(Heard::default());
    }
    let pixels = Arc::clone(&context.parts.pixels);
    let detect = project.ai.speaker_detection;
    let mut known = project.ai.speakers.clone();
    let mut prints = if detect {
        voices_of(&pixels, project)?
    } else {
        None
    };
    let mut made = Vec::with_capacity(chosen.len());
    let count = chosen.len();
    for (at, media) in chosen.into_iter().enumerate() {
        let start = share(at, count);
        let end = share(at + 1, count);
        let mid = if detect {
            start + (end - start) * 0.8
        } else {
            end
        };
        let (transcript, reference, _) = context.portion(start, mid, |job| {
            transcribe::transcript_of(job, media, language, false)
        })?;
        let (transcript, reference) = if detect {
            let assigned = context.portion(mid, end, |job| {
                speakers::assign(job, media, &transcript, &known, prints.as_ref(), None)
            })?;
            let digest =
                analyses::put(&pixels, &assigned.transcript).map_err(|fault| faulted(&fault))?;
            known = assigned.speakers;
            prints = Some(assigned.voices);
            let reference = TranscriptRef {
                digest,
                speakers: true,
                ..reference
            };
            (assigned.transcript, reference)
        } else {
            (transcript, reference)
        };
        made.push(Made {
            media: media.id.clone(),
            identity: media.identity.clone(),
            read: media.ai.transcript.clone(),
            reference,
            transcript: Arc::new(transcript),
        });
    }
    let given = if detect {
        prints.map(|prints| (known, prints))
    } else {
        None
    };
    Ok(Heard {
        made,
        speakers: given,
    })
}

/// The media of the clips `pending` of `timeline`, each once, in the order of the tracks and of
/// the clips on them.
fn pending_media<'p>(project: &'p Project, timeline: &Timeline, pending: &[Id]) -> Vec<&'p Media> {
    let mut chosen: Vec<&'p Media> = Vec::new();
    let clips = timeline
        .tracks
        .iter()
        .flat_map(|track| track.clips.iter())
        .filter(|clip| pending.contains(&clip.id));
    for clip in clips {
        let found = clip
            .media()
            .and_then(|id| media_in(project, id))
            .filter(|media| !chosen.iter().any(|held| held.id == media.id));
        if let Some(media) = found {
            chosen.push(media);
        }
    }
    chosen
}

/// The media of the clips of sound of `timeline` in `range` (those that `timeline_words` reads)
/// that have no transcript of their file, each once.
fn untranscribed<'p>(
    project: &'p Project,
    timeline: &Timeline,
    range: (i64, i64),
) -> Vec<&'p Media> {
    let mut found: Vec<&'p Media> = Vec::new();
    let sample = |at| clavilux_model::resolve::samples_at(at, timeline.rate, timeline.sample_rate);
    let pieces =
        clavilux_model::resolve::audio_between(timeline, project, sample(range.0), sample(range.1));
    let ids = audible_clips(timeline, range)
        .filter_map(Clip::media)
        .chain(
            pieces
                .iter()
                .filter(|p| p.outer.is_some())
                .map(|p| &p.media),
        );
    for id in ids {
        let media = media_in(project, id).filter(|media| {
            let current = media
                .ai
                .transcript
                .as_ref()
                .is_some_and(|reference| reference.of == media.identity.digest);
            !current && !found.iter().any(|held| held.id == media.id)
        });
        if let Some(media) = media {
            found.push(media);
        }
    }
    found
}

/// The voice prints of the project's speakers, where it has some.
///
/// # Errors
/// `failed` where they cannot be read.
fn voices_of(pixels: &Store, project: &Project) -> Result<Option<VoicePrints>, JobFailure> {
    project
        .ai
        .voices
        .as_deref()
        .map(|digest| analyses::get::<VoicePrints>(pixels, digest))
        .transpose()
        .map_err(|fault| faulted(&fault))
}

/// The runs of frames of `timeline` in `range` that get `[Music Playing]`: where `YAMNet` is
/// installed, each pause between `words` of [`MUSIC_PAUSE_MS`] or more, within the frames that
/// its clips of sound cover, whose sound `YAMNet` hears as music; none where it is not.
///
/// # Errors
/// `model` or `cancelled` where `YAMNet` fails or the job is cancelled; `failed` where the sound
/// of media cannot be read.
fn music_runs(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    timeline: &Timeline,
    words: &[TimedWord],
    range: (i64, i64),
) -> Result<Vec<(i64, i64)>, JobFailure> {
    let ai = Arc::clone(&context.parts.ai);
    let installed = ai
        .status(YAMNET)
        .is_some_and(|status| status.state.is_present());
    let Some(extent) = audible(timeline, range).filter(|_| installed) else {
        return Ok(Vec::new());
    };
    let pauses = gaps(words, extent, frames_up(MUSIC_PAUSE_MS, timeline.rate));
    let cancel = context.cancel.clone();
    let run = move |inputs: Vec<Input>| ai.run(YAMNET, YAMNET_FILE, inputs, &cancel);
    let mut ears = Ears::default();
    let mut music = Vec::new();
    for (done, pause) in pauses.iter().enumerate() {
        tell(context, HEARING, share(done, pauses.len()));
        let scores = match mixed(project, timeline, *pause, &mut ears).and_then(|sound| {
            yamnet::scores(&sound, &run, &context.cancel).map_err(|error| inferred(&error))
        }) {
            Ok(scores) => scores,
            Err(error) if error.reason == "cancelled" || context.cancelled() => return Err(error),
            Err(error) => {
                crate::log::log(
                    "subtitle_music",
                    &json!({"range": pause, "message": error.message}),
                );
                continue;
            }
        };
        if mean_music(&scores) >= MUSIC_SCORE {
            music.push(*pause);
        }
    }
    Ok(music)
}

/// The clips that are on, of the tracks of sound of `timeline` that are on, that cover a frame of
/// `span` (`[from, to)`): those whose words `timeline_words` reads, and whose sound is heard.
fn audible_clips(timeline: &Timeline, span: (i64, i64)) -> impl Iterator<Item = &Clip> + '_ {
    timeline
        .tracks
        .iter()
        .filter(move |track| clavilux_model::resolve::heard(timeline, track))
        .flat_map(|track| track.clips.iter())
        .map(|clip| &**clip)
        .filter(move |clip| clip.enabled && clip.start < span.1 && clip.end() > span.0)
}

/// The frames of `range` that the clips of sound of `timeline` cover, from the first that one
/// covers to the last; none where none does.
fn audible(timeline: &Timeline, range: (i64, i64)) -> Option<(i64, i64)> {
    let first = audible_clips(timeline, range)
        .map(|clip| clip.start)
        .min()?;
    let end = audible_clips(timeline, range).map(Clip::end).max()?;
    Some((first.max(range.0), end.min(range.1)))
}

/// The runs of frames `[from, to)` within `extent` that no word of `words` is said over, each
/// `least` frames long at least: before the first word, between two, and after the last.
/// Silences and words struck out are said over by no one.
fn gaps(words: &[TimedWord], extent: (i64, i64), least: i64) -> Vec<(i64, i64)> {
    let mut spoken: Vec<(i64, i64)> = words
        .iter()
        .filter(|word| !word.silence && !word.deleted && !word.text.trim().is_empty())
        .map(|word| (word.from, word.to.max(word.from)))
        .collect();
    spoken.sort_unstable();
    let mut found = Vec::new();
    let mut free = extent.0;
    for (from, to) in spoken {
        let until = from.min(extent.1);
        if until - free >= least {
            found.push((free, until));
        }
        free = free.max(to);
    }
    if extent.1 - free >= least {
        found.push((free, extent.1));
    }
    found
}

/// The sound of the frames `pause` of `timeline` as its clips of sound play it, roughly: the
/// sound of the media of each clip that covers some of it, 16 kHz mono, added at its place in
/// the pause (neither the clips' levels nor their effects heard), each sample kept within −1..1.
///
/// # Errors
/// What `ears` fails with.
fn mixed(
    project: &Project,
    timeline: &Timeline,
    pause: (i64, i64),
    ears: &mut dyn Hearing,
) -> Result<Vec<f32>, JobFailure> {
    let mut mix = vec![0.0_f32; samples_of(pause.1 - pause.0, timeline.rate)];
    for clip in audible_clips(timeline, pause) {
        let Some(media) = clip
            .media()
            .and_then(|id| media_in(project, id))
            .filter(|media| media.facts.audio.is_some())
        else {
            continue;
        };
        let first = clip.start.max(pause.0);
        let end = clip.end().min(pause.1);
        let (from_us, to_us) =
            media_span(clip, first - clip.start, end - clip.start, timeline.rate);
        let heard = ears.heard(media, from_us, to_us)?;
        let offset = samples_of(first - pause.0, timeline.rate);
        for (sample, more) in mix.iter_mut().skip(offset).zip(heard) {
            *sample += more;
        }
    }
    for sample in &mut mix {
        *sample = sample.clamp(-1.0, 1.0);
    }
    Ok(mix)
}

/// The media time, in microseconds, that the frames `first..end` of `clip` (counted from its
/// first frame) show, from the lowest place to the highest, at the timeline's `rate`.
fn media_span(clip: &Clip, first: i64, end: i64, rate: Rate) -> (i64, i64) {
    let Some(source_in) = clip.source_in() else {
        return (0, 0);
    };
    let scale = source_in.scale.max(1);
    let one = clavilux_model::span::source_tick(clip, first, rate, scale);
    let other = clavilux_model::span::source_tick(clip, end, rate, scale);
    (us_of(one.min(other), scale), us_of(one.max(other), scale))
}

/// The highest score of the classes of music of one window of `YAMNet`.
fn music_score(row: &[f32; yamnet::CLASSES]) -> f32 {
    row[yamnet::MUSIC].iter().copied().fold(0.0, f32::max)
}

/// The mean, over the windows of `YAMNet` of a sound, of the highest score of music of each; 0
/// of a sound of no window.
#[allow(
    clippy::cast_precision_loss,
    reason = "a count of windows, far below where an f32 loses one"
)]
fn mean_music(rows: &[[f32; yamnet::CLASSES]]) -> f32 {
    if rows.is_empty() {
        return 0.0;
    }
    rows.iter().map(music_score).sum::<f32>() / rows.len() as f32
}

/// The subtitles of `broken` as the items of a `cues_from`, within the frames `range` (`[from,
/// to)`): each ended at `to` at most and begun at `from` at least, with the words that it then
/// holds, its text cut to the most that a subtitle holds; none that lasts no frame then.
fn items_of(broken: &[Broken], range: (i64, i64)) -> Vec<CueItem> {
    broken.iter().filter_map(|cue| within(cue, range)).collect()
}

/// The subtitle `cue` within the frames `[from, to)`, as an item of a `cues_from`; none where it
/// lasts no frame within them.
fn within(cue: &Broken, (from, to): (i64, i64)) -> Option<CueItem> {
    let start = cue.start.max(from).max(0);
    let end = cue.start.saturating_add(cue.length).min(to);
    if end <= start {
        return None;
    }
    let shift = start - cue.start;
    let length = end - start;
    let (text, kept) = fitted(&cue.text);
    let words = cue
        .words
        .iter()
        .filter(|word| word.to <= kept)
        .map(|word| {
            let at = (word.at - shift).clamp(0, length);
            let said_to = (word.at + word.length - shift).clamp(at, length);
            CueWord {
                at,
                length: said_to - at,
                ..*word
            }
        })
        .collect();
    Some(CueItem {
        start,
        length,
        text,
        words,
    })
}

/// `text` as a subtitle holds it: its first [`LONGEST_TEXT`] characters; and the characters of it
/// that are kept (every one where none is cut).
fn fitted(text: &str) -> (String, u32) {
    if text.chars().count() <= LONGEST_TEXT {
        return (text.to_owned(), u32::MAX);
    }
    let kept: String = text.chars().take(LONGEST_TEXT).collect();
    (kept, u32::try_from(LONGEST_TEXT).unwrap_or(u32::MAX))
}

/// The subtitles of a track that lie wholly outside the frames `[from, to)`, as items of a
/// `cues_from`: what a job that makes subtitles of the range keeps of the track.
fn kept_outside(track: &Track, (from, to): (i64, i64)) -> Vec<CueItem> {
    track
        .cues
        .iter()
        .filter(|cue| cue.start.saturating_add(cue.length) <= from || cue.start >= to)
        .map(|cue| CueItem {
            start: cue.start,
            length: cue.length,
            text: cue.text.clone(),
            words: cue.words.clone(),
        })
        .collect()
}

/// What puts `made` on the track of subtitles `onto` of `timeline` of `project`, within the
/// frames `range`: the track's subtitles that lie wholly outside the range kept, the others
/// replaced by one `cues_from`; a new track added first by `add_track`, of `language` (none where
/// it is empty), its id the one that `add_track` gives it on `project`.
///
/// # Errors
/// A new track cannot be added to the timeline.
fn put_on(
    project: &Project,
    timeline: &Timeline,
    onto: &Onto,
    language: &str,
    range: (i64, i64),
    made: Vec<CueItem>,
) -> Result<Put, EditError> {
    let (track, mut items, mut changes) = match onto {
        Onto::Track(id) => {
            let kept = timeline
                .tracks
                .iter()
                .find(|track| track.id == *id)
                .map(|track| kept_outside(track, range))
                .unwrap_or_default();
            (id.clone(), kept, Vec::new())
        }
        Onto::New => {
            let id = new_track(project, &timeline.id, language)?;
            let mut added =
                json!({"edit": "add_track", "timeline": timeline.id, "kind": "subtitle"});
            if !language.is_empty() {
                added["language"] = json!(language);
            }
            (id, Vec::new(), vec![added])
        }
    };
    items.extend(made);
    let cues = items.len();
    changes.push(json!({
        "edit": "cues_from",
        "timeline": timeline.id,
        "track": track,
        "items": items,
    }));
    Ok(Put {
        changes,
        track,
        cues,
    })
}

/// The id that `add_track` gives a new track of subtitles of `language` on the timeline
/// `timeline` of `project`: the edit worked out on a copy of it.
///
/// # Errors
/// The edit is refused (the timeline is not there).
fn new_track(project: &Project, timeline: &str, language: &str) -> Result<Id, EditError> {
    let mut work = project.clone();
    let added = expand(
        &mut work,
        Edit::AddTrack {
            timeline: timeline.to_owned(),
            kind: TrackKind::Subtitle,
            index: None,
            name: None,
            language: (!language.is_empty()).then(|| language.to_owned()),
        },
    )?;
    added
        .done
        .iter()
        .find_map(|op| {
            if let Op::AddTrack { track, .. } = op {
                Some(track.id.clone())
            } else {
                None
            }
        })
        .ok_or(EditError::NoTrack {
            kind: TrackKind::Subtitle,
        })
}

/// The language of a new track of the subtitles of `words`: the one `asked`, else that of the
/// transcripts that most of the words are of (the first heard of those of as many), else the
/// project's Transcription Language; empty where that is no short tag of BCP 47.
fn track_language(
    project: &Project,
    heard: &Heard,
    words: &[TimedWord],
    asked: Option<&str>,
) -> String {
    if let Some(asked) = asked.filter(|asked| !asked.is_empty()) {
        return if is_tag(asked) {
            asked.to_owned()
        } else {
            String::new()
        };
    }
    let mut said: Vec<(&str, usize)> = Vec::new();
    for word in words.iter().filter(|word| !word.silence && !word.deleted) {
        let language = heard
            .made
            .iter()
            .find(|made| made.media == word.media)
            .map(|made| made.reference.language.as_str())
            .or_else(|| {
                media_in(project, &word.media)
                    .and_then(|media| media.ai.transcript.as_ref())
                    .map(|reference| reference.language.as_str())
            })
            .unwrap_or_default();
        if language.is_empty() {
            continue;
        }
        if let Some(at) = said.iter().position(|(held, _)| *held == language) {
            said[at].1 += 1;
        } else {
            said.push((language, 1));
        }
    }
    said.iter()
        .rev()
        .max_by_key(|(_, count)| *count)
        .map(|(language, _)| *language)
        .or(Some(project.ai.subtitles.language.as_str()))
        .filter(|language| is_tag(language))
        .map_or_else(String::new, str::to_owned)
}

/// What a job `subtitles` commits (§12.5): the project's speakers and voices where speakers were
/// given (the voices put as an analysis), the transcripts made, then `put`, one step; applied
/// only where the timeline, the media transcribed and the project's speakers are as the job read
/// them in `project` (so that a new track's id is the one that was worked out, and no subtitle
/// put on the track since is lost).
///
/// # Errors
/// `failed` where the voices cannot be written.
fn outcome(
    pixels: &Store,
    project: &Project,
    timeline: &Shared<Timeline>,
    heard: &Heard,
    put: Put,
) -> Result<JobOutcome, JobFailure> {
    let mut changes = Vec::with_capacity(heard.made.len() + put.changes.len() + 1);
    if let Some((speakers, voices)) = &heard.speakers {
        let digest = analyses::put(pixels, voices).map_err(|fault| faulted(&fault))?;
        changes.push(json!({"op": "set_project_ai", "speakers": speakers, "voices": digest}));
    }
    for made in &heard.made {
        changes.push(json!({"op": "set_media_ai", "id": made.media, "transcript": made.reference}));
    }
    changes.extend(put.changes);
    Ok(JobOutcome {
        changes,
        check: unchanged(project, timeline, heard),
        result: json!({"track": put.track, "cues": put.cues}),
        unrecorded: false,
    })
}

/// Whether a project is as a job read it in `project`: `timeline` as it was, each media of
/// `heard` of its file and naming the transcript it named, and the project's speakers and voices
/// as they were where speakers were given.
fn unchanged(
    project: &Project,
    timeline: &Shared<Timeline>,
    heard: &Heard,
) -> Box<dyn Fn(&Project) -> bool + Send> {
    let read = Shared::clone(timeline);
    let media: Vec<(Id, Identity, Option<TranscriptRef>)> = heard
        .made
        .iter()
        .map(|made| (made.media.clone(), made.identity.clone(), made.read.clone()))
        .collect();
    let speakers = heard
        .speakers
        .as_ref()
        .map(|_| (project.ai.speakers.clone(), project.ai.voices.clone()));
    Box::new(move |now: &Project| {
        let same_timeline = now
            .timelines
            .iter()
            .any(|held| held.id == read.id && *held == read);
        let same_media = media.iter().all(|(id, identity, transcript)| {
            media_in(now, id)
                .is_some_and(|held| held.identity == *identity && held.ai.transcript == *transcript)
        });
        let same_speakers = speakers.as_ref().is_none_or(|(speakers, voices)| {
            now.ai.speakers == *speakers && now.ai.voices == *voices
        });
        same_timeline && same_media && same_speakers
    })
}

/// Whether `method` is one of this module's: `subtitles.import`, `subtitles.export` and
/// `transcript.import`.
pub fn is_method(method: &str) -> bool {
    matches!(
        method,
        "subtitles.import" | "subtitles.export" | "transcript.import"
    )
}

/// The params of `subtitles.import`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    timeline: Id,
    /// The text of an SRT or `WebVTT` file, which the page reads through the bridge.
    text: String,
    /// The name of the file, whose language a new track takes (`talk.zh.srt`).
    #[serde(default)]
    name: Option<String>,
    /// The track of subtitles whose subtitles are replaced; a new track where none is given.
    #[serde(default)]
    track: Option<Id>,
    #[serde(default)]
    revision: Option<u64>,
}

/// The params of `subtitles.export`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    timeline: Id,
    track: Id,
    /// `srt` or `vtt`.
    format: String,
}

/// The params of `transcript.import`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TranscriptImport {
    media: Id,
    /// The text of an SRT or `WebVTT` file.
    text: String,
    /// The name of the file, whose language the transcript takes (`talk.zh.srt`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    revision: Option<u64>,
}

/// `subtitles.import {timeline, text, name?, track?, revision?}` → `{revision, track, cues}`,
/// `subtitles.export {timeline, track, format}` → `{text}`, and `transcript.import {media, text,
/// name?, revision?}` → `{revision, digest}` (§12.5, §19).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let result = match method {
        "subtitles.import" => {
            let asked: Import = rpc::params(method, IMPORT_TAKES, params)?;
            let state = Arc::clone(&engine.state);
            blocking(move || subtitles_imported(&state, kind, &asked)).await?
        }
        "subtitles.export" => {
            let asked: Export = rpc::params(method, EXPORT_TAKES, params)?;
            let project = crate::session::snapshot(engine).await;
            exported(&project, &asked)?
        }
        "transcript.import" => {
            let asked: TranscriptImport = rpc::params(method, TRANSCRIPT_TAKES, params)?;
            let state = Arc::clone(&engine.state);
            let pixels = Arc::clone(engine.pixels());
            blocking(move || transcript_imported(&state, &pixels, kind, &asked)).await?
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

/// `subtitles.import` (§12.5): the subtitles of `asked.text` put into a new track of subtitles of
/// the language of its name, or in place of the subtitles of `asked.track`, as one step of the
/// one who asked, while the state is held.
///
/// # Errors
/// `-32602` where the text is too large (`too_large`) or holds no subtitle (`srt`), the timeline
/// is not there (`missing`) or the track is not one of its tracks of subtitles
/// (`subtitle_track`); `-32001` where the project is at another revision than the one given
/// (`stale_revision`), or the transaction is refused.
fn subtitles_imported(state: &Mutex<State>, kind: Kind, asked: &Import) -> Result<Value, Fault> {
    let parsed = parsed_of(&asked.text)?;
    let mut state = state.blocking_lock();
    held_to(asked.revision, &state)?;
    let project = state.snapshot();
    let put = import_put(&project, asked, &parsed)?;
    let (track, cues) = (put.track.clone(), put.cues);
    let revision = state.apply_for(kind, put.changes)?;
    Ok(json!({"revision": revision, "track": track, "cues": cues}))
}

/// What puts the subtitles `parsed` of `asked` on their track (§12.5): a new track of the
/// language of the name of the file (none where it says none), or the track asked, all of whose
/// subtitles are replaced; their times made frames of the timeline, rounded, each begun no
/// earlier than the one before ends.
///
/// # Errors
/// `-32602` where the timeline is not there (`missing`) or the track is not one of its tracks of
/// subtitles (`subtitle_track`); `-32001` where a new track cannot be added.
fn import_put(project: &Project, asked: &Import, parsed: &[Parsed]) -> Result<Put, Fault> {
    let timeline =
        timeline_in(project, &asked.timeline).ok_or_else(|| missing_timeline(&asked.timeline))?;
    let onto = match &asked.track {
        Some(track) => Onto::Track(
            subtitle_track(timeline, track)
                .ok_or_else(|| no_subtitle_track(&timeline.id, track))?
                .id
                .clone(),
        ),
        None => Onto::New,
    };
    let language = language_of_name(asked.name.as_deref());
    let items = cues_of(parsed, timeline.rate);
    put_on(project, timeline, &onto, &language, (0, i64::MAX), items)
        .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()))
}

/// The subtitles `parsed` as items of a `cues_from` on a timeline of `rate`: their times made
/// frames, rounded; each begun no earlier than the one before ends, and lasting a frame at least;
/// their texts cut to the most that a subtitle holds.
fn cues_of(parsed: &[Parsed], rate: Rate) -> Vec<CueItem> {
    let mut items = Vec::with_capacity(parsed.len());
    let mut free = 0_i64;
    for subtitle in parsed {
        let start = frame_of_ms(subtitle.start_ms, rate).max(free);
        let end = frame_of_ms(subtitle.end_ms, rate).max(start.saturating_add(1));
        free = end;
        items.push(CueItem {
            start,
            length: end - start,
            text: fitted(&subtitle.text).0,
            words: Vec::new(),
        });
    }
    items
}

/// `subtitles.export` (§12.5): the subtitles of the track `asked.track` written as SRT or
/// `WebVTT` by the writers of an export's subtitles, from the timeline's frame 0.
///
/// # Errors
/// `-32602` where the timeline is not there (`missing`), the track is not one of its tracks of
/// subtitles (`subtitle_track`), or the format is neither (`format`).
fn exported(project: &Project, asked: &Export) -> Result<Value, Fault> {
    let timeline =
        timeline_in(project, &asked.timeline).ok_or_else(|| missing_timeline(&asked.timeline))?;
    let track = subtitle_track(timeline, &asked.track)
        .ok_or_else(|| no_subtitle_track(&timeline.id, &asked.track))?;
    let chosen = [track.id.clone()];
    let path = Path::new("subtitles.srt");
    let files = match asked.format.as_str() {
        "srt" => crate::srt::files(timeline, &chosen, path, 0..i64::MAX),
        "vtt" => crate::srt::vtt_files(timeline, &chosen, path, 0..i64::MAX),
        other => {
            return Err(Fault::params(format!(
                "subtitles are written as srt or vtt, and {other} is neither"
            ))
            .with_data(json!({"reason": "format", "format": other})))
        }
    };
    let text = files
        .into_iter()
        .next()
        .map(|(_, text)| text)
        .unwrap_or_default();
    Ok(json!({ "text": text }))
}

/// `transcript.import` (§12.5): the subtitles of `asked.text` made the transcript of its media,
/// put in the pixel store, and named by one `set_media_ai {transcript}`, a step of the one who
/// asked (none where the media names that transcript already).
///
/// # Errors
/// `-32602` where the text is too large (`too_large`) or holds no subtitle (`srt`), the media is
/// not there (`missing`), or the subtitles run past its end (`out_of_range`, `what: "srt"`);
/// `-32002` where the transcript cannot be written; `-32001` where the project is at another
/// revision than the one given (`stale_revision`), the media became another file while the
/// transcript was made (`stale`), or the transaction is refused.
fn transcript_imported(
    state: &Mutex<State>,
    pixels: &Store,
    kind: Kind,
    asked: &TranscriptImport,
) -> Result<Value, Fault> {
    let parsed = parsed_of(&asked.text)?;
    let project = {
        let state = state.blocking_lock();
        held_to(asked.revision, &state)?;
        state.snapshot()
    };
    let (media, transcript) = transcript_for(&project, asked, &parsed, &units_of)?;
    let digest = analyses::put(pixels, &transcript)?;
    let reference = TranscriptRef {
        digest: digest.clone(),
        language: transcript.language,
        engine: ENGINE.to_owned(),
        of: media.identity.digest.clone(),
        speakers: false,
    };
    let mut state = state.blocking_lock();
    let now = state.snapshot();
    let held = media_in(&now, &media.id).ok_or_else(|| missing_media(&media.id))?;
    if held.identity != media.identity {
        return Err(Fault::new(
            rpc::REFUSED,
            format!(
                "media {} became another file while its transcript was made of the subtitles, \
                 so nothing was applied",
                media.id
            ),
        )
        .with_data(json!({"reason": "stale"})));
    }
    let revision = if held.ai.transcript.as_ref() == Some(&reference) {
        state.revision()
    } else {
        let change = json!({"op": "set_media_ai", "id": media.id, "transcript": reference});
        state.apply_for(kind, vec![change])?
    };
    Ok(json!({"revision": revision, "digest": digest}))
}

/// The media of `asked` and the transcript of the subtitles `parsed` (see [`imported`]), its
/// units split by `split`, of the language of the name of the file.
///
/// # Errors
/// `-32602` where the media is not there (`missing`), or the subtitles run past its end
/// (`out_of_range`, `what: "srt"`): the times of the file are taken as media time from the
/// media's start, as the manual asks that they match the clip's (p. 862).
fn transcript_for<'p>(
    project: &'p Project,
    asked: &TranscriptImport,
    parsed: &[Parsed],
    split: Split<'_>,
) -> Result<(&'p Media, Transcript), Fault> {
    let media = media_in(project, &asked.media).ok_or_else(|| missing_media(&asked.media))?;
    let length_us = duration_us(media);
    // SRT uses milliseconds and the last cue is often rounded up by a video frame.
    if let Some(cue) = parsed.iter().find(|cue| {
        cue.start_ms.saturating_mul(1000) >= length_us
            || cue.end_ms.saturating_mul(1000) > length_us.saturating_add(250_000)
    }) {
        return Err(Fault::params(format!(
            "subtitle {}–{} ms runs past the end of media {} at {} ms",
            cue.start_ms,
            cue.end_ms,
            media.id,
            length_us / 1000
        ))
        .with_data(json!({"reason": "out_of_range", "what": "srt"})));
    }
    let language = language_of_name(asked.name.as_deref());
    let mut transcript = imported(parsed, &media.identity.digest, &language, split);
    let mut end = length_us;
    for word in transcript.words.iter_mut().rev() {
        if word.end_us <= end {
            break;
        }
        word.end_us = end;
        word.start_us = word.start_us.min(end - 1);
        end = word.start_us;
    }
    Ok((media, transcript))
}

/// The transcript of `subtitles` of the media of identity `media`, in `language`, made by
/// [`ENGINE`] (§12.5): each subtitle's text split into its units by `split` (those of no text
/// left out), its time from its start to its end spread over them by their characters (one at
/// least each), each word begun no earlier than the one before it ends and lasting a microsecond
/// at least; a silence between two subtitles [`SILENCE_US`] or more apart; a sentence of each
/// subtitle, the silence after it in it. A unit is joined to the one before as `split` says; the
/// first of a subtitle, where no silence is before it, where it and the word before are both of
/// CJK.
fn imported(subtitles: &[Parsed], media: &str, language: &str, split: Split<'_>) -> Transcript {
    let mut words: Vec<Word> = Vec::new();
    let mut sentences: Vec<[u32; 2]> = Vec::new();
    for subtitle in subtitles {
        let pieces: Vec<(String, bool)> = split(&subtitle.text)
            .into_iter()
            .filter(|(text, _)| !text.trim().is_empty())
            .collect();
        let Some((first_text, _)) = pieces.first() else {
            continue;
        };
        let free = words.last().map_or(0, |word| word.end_us);
        let start_us = subtitle.start_ms.saturating_mul(1000).max(free);
        let end_us = subtitle.end_ms.saturating_mul(1000).max(start_us);
        let paused = !words.is_empty() && start_us - free >= SILENCE_US;
        if paused {
            words.push(silence(free, start_us));
            if let Some(sentence) = sentences.last_mut() {
                sentence[1] = count(words.len());
            }
        }
        let joined = !paused
            && words
                .last()
                .is_some_and(|word| joins(&word.text, first_text));
        let first = count(words.len());
        words.extend(spread(&pieces, start_us, end_us, joined));
        sentences.push([first, count(words.len())]);
    }
    Transcript {
        version: TRANSCRIPT_VERSION,
        kind: "transcript".to_owned(),
        media: media.to_owned(),
        language: language.to_owned(),
        engine: ENGINE.to_owned(),
        words,
        sentences,
    }
}

/// The words of `pieces`, the time from `start_us` to `end_us` spread over them by their
/// characters, the first joined to the word before where `joined`, the others as their pieces say.
fn spread(pieces: &[(String, bool)], start_us: i64, end_us: i64, joined: bool) -> Vec<Word> {
    let weights: Vec<i128> = pieces
        .iter()
        .map(|(text, _)| i128::try_from(text.chars().count().max(1)).unwrap_or(1))
        .collect();
    let total = weights.iter().sum::<i128>().max(1);
    let length = i128::from(end_us - start_us);
    let at =
        |before: i128| start_us.saturating_add(i64::try_from(length * before / total).unwrap_or(0));
    let mut before = 0_i128;
    let mut free = start_us;
    pieces
        .iter()
        .zip(&weights)
        .enumerate()
        .map(|(index, ((text, piece_joined), weight))| {
            let from = at(before).max(free);
            before += weight;
            let to = at(before).max(from.saturating_add(1));
            free = to;
            Word {
                start_us: from,
                end_us: to,
                text: text.trim().to_owned(),
                confidence: 1.0,
                joined: if index == 0 { joined } else { *piece_joined },
                silence: false,
                deleted: false,
                speaker: None,
            }
        })
        .collect()
}

/// A silence of a transcript, from `from_us` to `to_us`.
fn silence(from_us: i64, to_us: i64) -> Word {
    Word {
        start_us: from_us,
        end_us: to_us,
        text: String::new(),
        confidence: 1.0,
        joined: false,
        silence: true,
        deleted: false,
        speaker: None,
    }
}

/// Whether a word that begins with `next` is written joined to one that ends with `before`: both
/// of CJK, its characters or its punctuation.
fn joins(before: &str, next: &str) -> bool {
    before.chars().next_back().is_some_and(cjk) && next.chars().next().is_some_and(cjk)
}

/// Whether `c` is of CJK: a character of a script written without spaces, or the punctuation of
/// CJK and the full-width forms.
fn cjk(c: char) -> bool {
    captions::unspaced(c)
        || ('\u{3000}'..='\u{303F}').contains(&c)
        || ('\u{FF00}'..='\u{FFEF}').contains(&c)
}

/// The units of the text of a subtitle as Qwen3's aligner splits a text (§8.4): CJK by the
/// character, the rest by the word, punctuation in the text of its unit.
fn units_of(text: &str) -> Vec<(String, bool)> {
    qwen3_aligner::units(text)
        .into_iter()
        .map(|unit| (unit.text, unit.joined))
        .collect()
}

/// The subtitles of the text of a file of `SubRip` or `WebVTT`.
///
/// # Errors
/// `-32602` where it is longer than [`LONGEST_FILE`] (`too_large`), or holds no subtitle that
/// can be read (`srt`).
fn parsed_of(text: &str) -> Result<Vec<Parsed>, Fault> {
    if text.len() > LONGEST_FILE {
        return Err(Fault::params(format!(
            "the text of subtitles is at most {LONGEST_FILE} bytes, and it is {}",
            text.len()
        ))
        .with_data(json!({"reason": "too_large"})));
    }
    let parsed = captions::parse(text).map_err(|message| unread(&message))?;
    if parsed.is_empty() {
        return Err(unread("not one subtitle is in it"));
    }
    Ok(parsed)
}

/// The language that the name of a file of subtitles says: the part before its extension where
/// it is a short tag of BCP 47 and something is before it (`zh` of `talk.zh.srt`); empty where
/// it says none.
fn language_of_name(name: Option<&str>) -> String {
    let Some(name) = name else {
        return String::new();
    };
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut parts = file.rsplit('.').skip(1);
    match (parts.next(), parts.next()) {
        (Some(language), Some(stem))
            if !stem.is_empty()
                && is_tag(language)
                && !matches!(
                    language.to_ascii_lowercase().as_str(),
                    "mov"
                        | "mkv"
                        | "avi"
                        | "wav"
                        | "mxf"
                        | "aac"
                        | "ogg"
                        | "mpg"
                        | "flv"
                        | "wmv"
                        | "wma"
                        | "ts"
                        | "vob"
                        | "aif"
                        | "dts"
                        | "mpa"
                ) =>
        {
            language.to_owned()
        }
        _ => String::new(),
    }
}

/// Whether `tag` is a short tag of BCP 47, as a track of subtitles takes one: a language of 2
/// or 3 letters, then subtags of 1 to 8 letters and digits, each after a `-`, in at most 35
/// characters.
fn is_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let language = parts.next().unwrap_or_default();
    tag.len() <= LONGEST_LANGUAGE
        && (2..=3).contains(&language.len())
        && language.bytes().all(|byte| byte.is_ascii_alphabetic())
        && parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

/// That the project is at `revision`, where one is given.
///
/// # Errors
/// `-32001` `stale_revision` where it is at another.
fn held_to(revision: Option<u64>, state: &State) -> Result<(), Fault> {
    let now = state.revision();
    match revision {
        Some(expected) if expected != now => Err(crate::session::stale_revision(expected, now)),
        _ => Ok(()),
    }
}

/// The transcript `digest` of `pixels`, where it is a transcript of this version: read as
/// `timeline.transcript` reads it, so that the clips that it tells as pending are those whose
/// media the job transcribes.
fn transcript_at(pixels: &Store, digest: &str) -> Option<Transcript> {
    analyses::get_of(pixels, digest, "transcript", TRANSCRIPT_VERSION).ok()
}

/// The timeline `id` of `project`.
fn timeline_in<'p>(project: &'p Project, id: &str) -> Option<&'p Shared<Timeline>> {
    project.timelines.iter().find(|timeline| timeline.id == id)
}

/// The media `id` of `project`.
fn media_in<'p>(project: &'p Project, id: &str) -> Option<&'p Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// The track of subtitles `id` of `timeline`.
fn subtitle_track<'t>(timeline: &'t Timeline, id: &str) -> Option<&'t Track> {
    timeline
        .tracks
        .iter()
        .map(|track| &**track)
        .find(|track| track.id == id && track.kind == TrackKind::Subtitle)
}

/// How long `media` lasts, in microseconds.
fn duration_us(media: &Media) -> i64 {
    us_of(media.facts.duration.ticks, media.facts.duration.scale)
}

/// `ticks` of `scale` in microseconds, rounded down.
fn us_of(ticks: i64, scale: u32) -> i64 {
    let us = (i128::from(ticks) * 1_000_000).div_euclid(i128::from(scale.max(1)));
    i64::try_from(us).unwrap_or(if us < 0 { i64::MIN } else { i64::MAX })
}

/// The frame of `rate` nearest to `ms` milliseconds (half a frame rounded up).
fn frame_of_ms(ms: i64, rate: Rate) -> i64 {
    let den = i128::from(rate.den.max(1));
    let frames = (i128::from(ms) * i128::from(rate.num) * 2 + den * 1000).div_euclid(den * 2000);
    i64::try_from(frames).unwrap_or(i64::MAX)
}

/// The frames of `rate` that `ms` milliseconds last, rounded up.
fn frames_up(ms: i64, rate: Rate) -> i64 {
    let den = i128::from(rate.den.max(1)) * 1000;
    let frames = (i128::from(ms) * i128::from(rate.num) + den - 1).div_euclid(den);
    i64::try_from(frames).unwrap_or(i64::MAX)
}

/// The samples of 16 kHz that `frames` frames of `rate` last, rounded down; none for fewer than
/// none.
fn samples_of(frames: i64, rate: Rate) -> usize {
    let samples = i128::from(frames.max(0)) * i128::from(yamnet::RATE) * i128::from(rate.den)
        / i128::from(rate.num.max(1));
    usize::try_from(samples).unwrap_or(0)
}

/// A count of words as a place among the words of a transcript.
fn count(words: usize) -> u32 {
    u32::try_from(words).unwrap_or(u32::MAX)
}

/// Tell how far a job has come, in `stage`.
fn tell(context: &mut VideoJobContext<'_>, stage: &'static str, share: f64) {
    (context.progress)(Progress {
        stage,
        share,
        done: None,
        eta: None,
    });
}

/// The share of `total` that `done` is.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of pauses, far below where an f64 loses one"
)]
fn share(done: usize, total: usize) -> f64 {
    if total == 0 {
        1.0
    } else {
        done as f64 / total as f64
    }
}

/// Fields of a job that it does not take as they are (`job_fields`).
fn wrong_fields(message: impl Into<String>) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// A timeline that is not in the project (`no_timeline`).
fn no_timeline(id: &str) -> JobFailure {
    JobFailure::new(
        "no_timeline",
        format!("there is no timeline {id} in the project"),
    )
}

/// What a run of `YAMNet` failed with: `cancelled`, or `model` with the model named.
fn inferred(error: &InferError) -> JobFailure {
    let mut failure = JobFailure::new(error.reason(), error.to_string());
    if failure.reason != "cancelled" {
        failure.result = Some(json!({ "model": YAMNET }));
    }
    failure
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

/// A timeline that is not in the project (`-32602`, `missing`).
fn missing_timeline(id: &str) -> Fault {
    Fault::params(format!("there is no timeline {id} in the project"))
        .with_data(json!({"reason": "missing", "timeline": id}))
}

/// A media that is not in the project (`-32602`, `missing`).
fn missing_media(id: &str) -> Fault {
    Fault::params(format!("there is no media {id} in the project"))
        .with_data(json!({"reason": "missing", "media": id}))
}

/// A track that is not one of subtitles of the timeline (`-32602`, `subtitle_track`).
fn no_subtitle_track(timeline: &str, track: &str) -> Fault {
    Fault::params(format!(
        "{track} is no track of subtitles of timeline {timeline}"
    ))
    .with_data(json!({"reason": "subtitle_track", "track": track}))
}

/// A text that holds no subtitle (`-32602`, `srt`).
fn unread(message: &str) -> Fault {
    Fault::params(format!(
        "the text is no SubRip or WebVTT that holds a subtitle: {message}"
    ))
    .with_data(json!({"reason": "srt"}))
}

/// Run `work` on a thread of its own, where it may block: lock the state, and read and write the
/// pixel store.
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
        Err(refused) => Reply::Refused(refused),
    }
}

#[cfg(test)]
mod tests {
    //! No bound of these tests is a guess: every value expected is worked out by hand from the
    //! rules of the module, at the 25 frames a second of the sample project (a frame is 40 ms),
    //! whose media `m1` lasts 10 s and is cut whole by the clips `c1` (V1) and `c2` (A1).

    use clavilux_model::{apply, Change, Cue, Time};

    use super::*;

    /// `changes` applied to `project` in their order, as a transaction applies them.
    fn applied(mut project: Project, changes: Vec<Value>) -> Project {
        for change in changes {
            match serde_json::from_value::<Change>(change).unwrap() {
                Change::Edit(edit) => {
                    expand(&mut project, edit).unwrap();
                }
                Change::Op(op) => {
                    apply(&mut project, op).unwrap();
                }
            }
        }
        project
    }

    /// The track `id` of the first timeline of `project`.
    fn track_of<'p>(project: &'p Project, id: &str) -> &'p Track {
        project.timelines[0]
            .tracks
            .iter()
            .map(|track| &**track)
            .find(|track| track.id == id)
            .unwrap()
    }

    /// The frames and the text of each subtitle of `track`.
    fn cues_on(track: &Track) -> Vec<(i64, i64, &str)> {
        track
            .cues
            .iter()
            .map(|cue| (cue.start, cue.length, cue.text.as_str()))
            .collect()
    }

    fn item(start: i64, length: i64, text: &str) -> CueItem {
        CueItem {
            start,
            length,
            text: text.into(),
            words: Vec::new(),
        }
    }

    fn cue(id: &str, start: i64, length: i64, text: &str) -> Cue {
        Cue {
            id: id.into(),
            start,
            length,
            text: text.into(),
            words: Vec::new(),
        }
    }

    fn cue_word(from: u32, to: u32, at: i64, length: i64) -> CueWord {
        CueWord {
            from,
            to,
            at,
            length,
        }
    }

    fn parsed(start_ms: i64, end_ms: i64, text: &str) -> Parsed {
        Parsed {
            start_ms,
            end_ms,
            text: text.into(),
        }
    }

    /// The sample project with a track of subtitles `S1`, above its tracks, that holds `cues`.
    fn with_subtitles(cues: Vec<Cue>) -> Project {
        let mut project = Project::sample();
        let mut track = Track::new("S1", TrackKind::Subtitle);
        track.cues = cues;
        project.timelines[0].tracks.push(Shared::new(track));
        project
    }

    /// A word said by no one from frame `from` to frame `to`, of the clip `c2` of `m1`.
    fn word(text: &str, from: i64, to: i64) -> TimedWord {
        TimedWord {
            clip: "c2".into(),
            track: "A1".into(),
            media: "m1".into(),
            word: 0,
            from,
            to,
            text: text.into(),
            joined: false,
            silence: false,
            deleted: false,
            speaker: None,
        }
    }

    /// Pieces split at spaces, none joined.
    fn by_spaces(text: &str) -> Vec<(String, bool)> {
        text.split_whitespace()
            .map(|piece| (piece.to_owned(), false))
            .collect()
    }

    /// Pieces of one character each, joined but the first.
    fn by_characters(text: &str) -> Vec<(String, bool)> {
        text.chars()
            .filter(|c| !c.is_whitespace())
            .zip(0..)
            .map(|(c, at)| (c.to_string(), at > 0))
            .collect()
    }

    /// The times of each word of `transcript`.
    fn times_of(transcript: &Transcript) -> Vec<(i64, i64)> {
        transcript
            .words
            .iter()
            .map(|word| (word.start_us, word.end_us))
            .collect()
    }

    /// The text of each word of `transcript`, a silence as `(...)`.
    fn texts_of(transcript: &Transcript) -> Vec<&str> {
        transcript
            .words
            .iter()
            .map(|word| {
                if word.silence {
                    "(...)"
                } else {
                    word.text.as_str()
                }
            })
            .collect()
    }

    /// What reads 16 kHz of `level` from each media, and keeps what was asked of it.
    struct Played {
        level: f32,
        asked: Vec<(Id, i64, i64)>,
    }

    impl Hearing for Played {
        fn heard(
            &mut self,
            media: &Media,
            from_us: i64,
            to_us: i64,
        ) -> Result<Vec<f32>, JobFailure> {
            self.asked.push((media.id.clone(), from_us, to_us));
            let samples = usize::try_from((to_us - from_us) * 16 / 1000).unwrap_or(0);
            Ok(vec![self.level; samples])
        }
    }

    #[test]
    fn a_job_is_read_without_its_kind_and_refuses_what_it_does_not_take() {
        let asked =
            Asked::of(&json!({"kind": "subtitles", "timeline": "t1", "to": 100, "lines": 2}))
                .unwrap();
        assert_eq!(range_of(&asked), Ok((0, 100)));
        let settings = settings_of(&SubtitleSettings::default(), &asked).unwrap();
        assert_eq!((settings.lines, settings.max_line), (2, 60));
        let wrong = Asked::of(&json!({"kind": "subtitles", "timeline": "t1", "speed": 2}));
        assert_eq!(wrong.unwrap_err().reason, "job_fields");
        let asked = Asked::of(&json!({"timeline": "t1", "max_line": 0})).unwrap();
        let refused = settings_of(&SubtitleSettings::default(), &asked).unwrap_err();
        assert_eq!(refused.reason, "job_fields");
        let asked = Asked::of(&json!({"timeline": "t1", "from": 50, "to": 50})).unwrap();
        assert_eq!(range_of(&asked).unwrap_err().reason, "job_fields");
    }

    #[test]
    fn subtitles_only_replace_an_explicitly_chosen_track() {
        let project = Project::sample();
        assert_eq!(job_onto(&project.timelines[0], None), Ok(Onto::New));
        let mut project = with_subtitles(Vec::new());
        let above = Track::new("S2", TrackKind::Subtitle);
        project.timelines[0].tracks.push(Shared::new(above));
        let timeline = &project.timelines[0];
        assert_eq!(job_onto(timeline, None), Ok(Onto::New));
        assert_eq!(job_onto(timeline, Some("S2")), Ok(Onto::Track("S2".into())));
        assert_eq!(job_onto(timeline, Some("S1")), Ok(Onto::Track("S1".into())));
        assert_eq!(
            job_onto(timeline, Some("A1")).unwrap_err().reason,
            "subtitle_track"
        );
    }

    #[test]
    fn a_new_track_of_subtitles_has_the_id_that_add_track_gives_it_and_the_language_given() {
        let project = Project::sample();
        let made = vec![item(10, 20, "你好")];
        let put = put_on(
            &project,
            &project.timelines[0],
            &Onto::New,
            "zh",
            (0, i64::MAX),
            made,
        )
        .unwrap();
        assert_eq!((put.track.as_str(), put.cues), ("S1", 1));
        let done = applied(project, put.changes);
        let track = track_of(&done, "S1");
        assert_eq!(track.language, "zh");
        assert_eq!(cues_on(track), [(10, 20, "你好")]);
    }

    #[test]
    fn subtitles_made_of_a_range_keep_the_subtitles_of_the_track_wholly_outside_it() {
        let project = with_subtitles(vec![
            cue("q10", 10, 10, "before"),
            cue("q11", 35, 10, "across"),
            cue("q12", 60, 10, "inside"),
            cue("q13", 200, 10, "after"),
        ]);
        let made = vec![item(45, 20, "new")];
        let onto = Onto::Track("S1".into());
        let put = put_on(&project, &project.timelines[0], &onto, "", (40, 100), made).unwrap();
        assert_eq!((put.track.as_str(), put.cues), ("S1", 3));
        let done = applied(project, put.changes);
        assert_eq!(
            cues_on(track_of(&done, "S1")),
            [(10, 10, "before"), (45, 20, "new"), (200, 10, "after")]
        );
    }

    #[test]
    fn subtitles_broken_past_the_range_are_cut_at_its_end_with_the_words_within_them() {
        let broken = vec![
            Broken {
                start: 90,
                length: 20,
                text: "Hello there".into(),
                words: vec![cue_word(0, 5, 0, 8), cue_word(6, 11, 8, 12)],
            },
            Broken {
                start: 100,
                length: 5,
                text: "late".into(),
                words: Vec::new(),
            },
        ];
        assert_eq!(
            items_of(&broken, (0, 100)),
            [CueItem {
                start: 90,
                length: 10,
                text: "Hello there".into(),
                words: vec![cue_word(0, 5, 0, 8), cue_word(6, 11, 8, 2)],
            }]
        );
        // A text longer than a subtitle holds is cut, and the words past the cut go with it.
        let long = Broken {
            start: 0,
            length: 10,
            text: "a".repeat(1005),
            words: vec![cue_word(0, 3, 0, 1), cue_word(1001, 1003, 1, 1)],
        };
        let items = items_of(std::slice::from_ref(&long), (0, 100));
        assert_eq!(items[0].text.chars().count(), 1000);
        assert_eq!(items[0].words, [cue_word(0, 3, 0, 1)]);
        // One begun before the range begins with it, its words moved back by as much.
        let early = Broken {
            start: 30,
            length: 20,
            text: "Early".into(),
            words: vec![cue_word(0, 5, 0, 15)],
        };
        assert_eq!(
            items_of(std::slice::from_ref(&early), (40, 100)),
            [CueItem {
                start: 40,
                length: 10,
                text: "Early".into(),
                words: vec![cue_word(0, 5, 0, 5)],
            }]
        );
    }

    #[test]
    fn the_media_of_the_clips_of_sound_in_range_without_a_transcript_of_their_file_are_transcribed()
    {
        let mut project = Project::sample();
        let pending = |project: &Project, range| -> Vec<Id> {
            untranscribed(project, &project.timelines[0], range)
                .iter()
                .map(|media| media.id.clone())
                .collect()
        };
        assert_eq!(pending(&project, (0, i64::MAX)), ["m1"]);
        assert_eq!(pending(&project, (100, 200)), [] as [Id; 0]);
        let chosen = pending_media(&project, &project.timelines[0], &["c1".into(), "c2".into()]);
        assert_eq!(chosen.len(), 1);
        // A transcript of another file is none; one of the file as it is now is one.
        let reference = |of: &str| TranscriptRef {
            digest: "1".repeat(64),
            language: "en".into(),
            engine: ENGINE.into(),
            of: of.into(),
            speakers: false,
        };
        project.media[0].ai.transcript = Some(reference(&"f".repeat(64)));
        assert_eq!(pending(&project, (0, i64::MAX)), ["m1"]);
        project.media[0].ai.transcript = Some(reference(&"0".repeat(64)));
        assert_eq!(pending(&project, (0, i64::MAX)), [] as [Id; 0]);
    }

    #[test]
    fn a_transcript_that_says_a_field_twice_is_read_by_the_job_as_by_timeline_transcript() {
        let pixels = Store::in_memory();
        let read = |json: &str| {
            let digest = pixels.put_analysis(json.as_bytes()).unwrap();
            transcript_at(&pixels, &digest.hex())
        };
        let subtitles = [parsed(0, 1000, "Hello.")];
        let transcript = imported(&subtitles, &"0".repeat(64), "en", &by_spaces);
        let once = serde_json::to_string(&transcript).unwrap();
        assert_eq!(read(&once).as_ref(), Some(&transcript));
        // Both read what the field says last: if the job could not read it, it would transcribe
        // media of which `timeline.transcript` tells no clip as pending.
        let twice = once.replacen('{', r#"{"kind":"voices","#, 1);
        assert_eq!(read(&twice).as_ref(), Some(&transcript));
        assert_eq!(read(&once.replacen("transcript", "voices", 1)), None);
    }

    #[test]
    fn an_import_goes_into_a_new_track_of_the_language_of_its_name_its_times_made_frames() {
        let project = Project::sample();
        let text = "1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>你好</i>\r\n\r\n\
                    2\r\n00:00:02,020 --> 00:00:04,000\r\n世界\r\n";
        let asked = Import {
            timeline: "t1".into(),
            text: text.into(),
            name: Some("talk.zh.srt".into()),
            track: None,
            revision: None,
        };
        let put = import_put(&project, &asked, &parsed_of(text).unwrap()).unwrap();
        assert_eq!((put.track.as_str(), put.cues), ("S1", 2));
        let done = applied(project, put.changes);
        let track = track_of(&done, "S1");
        assert_eq!(track.language, "zh");
        // 1 s is frame 25; the first is cut at 2.02 s, frame 50.5 rounded up; 4 s is frame 100.
        assert_eq!(cues_on(track), [(25, 26, "你好"), (51, 49, "世界")]);
        // Imported again into its track, the track's subtitles are all replaced.
        let text = "WEBVTT\n\n00:00.000 --> 00:01.000\nOnly <b>one</b>\n";
        let again = Import {
            timeline: "t1".into(),
            text: text.into(),
            name: None,
            track: Some("S1".into()),
            revision: None,
        };
        let put = import_put(&done, &again, &parsed_of(text).unwrap()).unwrap();
        let done = applied(done, put.changes);
        let track = track_of(&done, "S1");
        assert_eq!(
            (track.language.as_str(), cues_on(track)),
            ("zh", vec![(0, 25, "Only one")])
        );
    }

    #[test]
    fn an_import_names_a_timeline_and_a_track_of_subtitles_and_a_text_of_subtitles() {
        let project = Project::sample();
        let text = "1\n00:00:01,000 --> 00:00:02,000\nHi\n";
        let asked = |timeline: &str, track: Option<&str>| Import {
            timeline: timeline.into(),
            text: text.into(),
            name: None,
            track: track.map(Into::into),
            revision: None,
        };
        let reason = |fault: Fault| fault.data.unwrap()["reason"].clone();
        let parsed = parsed_of(text).unwrap();
        let refused = import_put(&project, &asked("t9", None), &parsed).unwrap_err();
        assert_eq!(reason(refused), "missing");
        let refused = import_put(&project, &asked("t1", Some("A1")), &parsed).unwrap_err();
        assert_eq!(reason(refused), "subtitle_track");
        assert_eq!(reason(parsed_of("no times here").unwrap_err()), "srt");
        assert_eq!(reason(parsed_of("WEBVTT\n\n").unwrap_err()), "srt");
    }

    #[test]
    fn a_track_of_subtitles_is_exported_as_srt_or_webvtt_that_reads_back_the_same() {
        let project = with_subtitles(vec![
            cue("q10", 25, 50, "Hello\nthere"),
            cue("q11", 100, 25, "<b>bold</b> & co"),
        ]);
        let export = |format: &str, track: &str| Export {
            timeline: "t1".into(),
            track: track.into(),
            format: format.into(),
        };
        let expected = [
            parsed(1000, 3000, "Hello\nthere"),
            parsed(4000, 5000, "<b>bold</b> & co"),
        ];
        for format in ["srt", "vtt"] {
            let written = exported(&project, &export(format, "S1")).unwrap();
            let text = written["text"].as_str().unwrap();
            assert_eq!(text.starts_with("WEBVTT"), format == "vtt");
            assert_eq!(captions::parse(text).unwrap(), expected);
        }
        let reason = |fault: Fault| fault.data.unwrap()["reason"].clone();
        assert_eq!(
            reason(exported(&project, &export("ass", "S1")).unwrap_err()),
            "format"
        );
        assert_eq!(
            reason(exported(&project, &export("srt", "A1")).unwrap_err()),
            "subtitle_track"
        );
    }

    #[test]
    fn english_subtitles_make_a_transcript_of_words_timed_by_their_characters_with_silences() {
        let subtitles = [
            parsed(1000, 2300, "Hello big\nworld."),
            parsed(3000, 4000, "Bye."),
            parsed(4200, 5000, "Again."),
        ];
        let transcript = imported(&subtitles, &"0".repeat(64), "en", &by_spaces);
        assert_eq!(
            texts_of(&transcript),
            ["Hello", "big", "world.", "(...)", "Bye.", "Again."]
        );
        // 1.3 s over 14 characters: 5, 3 and 6 of them.
        assert_eq!(
            times_of(&transcript),
            [
                (1_000_000, 1_464_285),
                (1_464_285, 1_742_857),
                (1_742_857, 2_300_000),
                (2_300_000, 3_000_000),
                (3_000_000, 4_000_000),
                (4_200_000, 5_000_000),
            ]
        );
        // A sentence of each subtitle, the silence after the first in it; 0.2 s is no silence.
        assert_eq!(transcript.sentences, [[0, 4], [4, 5], [5, 6]]);
        assert_eq!(
            (transcript.engine.as_str(), transcript.language.as_str()),
            ("srt", "en")
        );
        assert_eq!(
            transcript.words.iter().filter(|word| word.joined).count(),
            0
        );
    }

    #[test]
    fn chinese_subtitles_make_a_transcript_of_characters_joined_within_and_across_subtitles() {
        let subtitles = [parsed(0, 1000, "你好，"), parsed(1200, 2000, "世界。")];
        let transcript = imported(&subtitles, &"0".repeat(64), "zh", &by_characters);
        assert_eq!(texts_of(&transcript), ["你", "好", "，", "世", "界", "。"]);
        assert_eq!(
            times_of(&transcript),
            [
                (0, 333_333),
                (333_333, 666_666),
                (666_666, 1_000_000),
                (1_200_000, 1_466_666),
                (1_466_666, 1_733_333),
                (1_733_333, 2_000_000),
            ]
        );
        let joined: Vec<bool> = transcript.words.iter().map(|word| word.joined).collect();
        assert_eq!(joined, [false, true, true, true, true, true]);
        assert_eq!(transcript.sentences, [[0, 3], [3, 6]]);
    }

    #[test]
    fn the_aligner_splits_the_subtitles_of_media_into_characters_of_chinese_and_words_of_english() {
        let project = Project::sample();
        let asked = |text: &str| TranscriptImport {
            media: "m1".into(),
            text: text.into(),
            name: Some("talk.en.srt".into()),
            revision: None,
        };
        let text = "1\n00:00:01,000 --> 00:00:02,000\nHello big world\n";
        let (media, transcript) =
            transcript_for(&project, &asked(text), &parsed_of(text).unwrap(), &units_of).unwrap();
        assert_eq!(media.id, "m1");
        assert_eq!(texts_of(&transcript), ["Hello", "big", "world"]);
        assert_eq!(transcript.language, "en");
        let text = "1\n00:00:01,000 --> 00:00:02,000\n你好世界\n";
        let (_, transcript) =
            transcript_for(&project, &asked(text), &parsed_of(text).unwrap(), &units_of).unwrap();
        assert_eq!(texts_of(&transcript), ["你", "好", "世", "界"]);
        assert_eq!(transcript.sentences, [[0, 4]]);
    }

    #[test]
    fn subtitles_that_run_past_the_media_are_refused_as_out_of_range() {
        let project = Project::sample();
        let asked = |text: &str| TranscriptImport {
            media: "m1".into(),
            text: text.into(),
            name: None,
            revision: None,
        };
        let text = "1\n00:00:09,000 --> 00:00:10,500\nToo late\n";
        let refused = transcript_for(
            &project,
            &asked(text),
            &parsed_of(text).unwrap(),
            &by_spaces,
        )
        .unwrap_err();
        assert_eq!(
            refused.data,
            Some(json!({"reason": "out_of_range", "what": "srt"}))
        );
        let text = "1\n00:00:09,000 --> 00:00:10,000\nIn time\n";
        let taken = transcript_for(
            &project,
            &asked(text),
            &parsed_of(text).unwrap(),
            &by_spaces,
        );
        assert_eq!(taken.map(|(_, transcript)| transcript.words.len()), Ok(2));
        let refused = transcript_for(
            &project,
            &TranscriptImport {
                media: "m9".into(),
                ..asked(text)
            },
            &parsed_of(text).unwrap(),
            &by_spaces,
        )
        .unwrap_err();
        assert_eq!(refused.data.unwrap()["reason"], "missing");
    }

    #[test]
    fn the_language_of_a_file_of_subtitles_is_the_tag_before_its_extension() {
        assert_eq!(language_of_name(Some("talk.zh.srt")), "zh");
        assert_eq!(language_of_name(Some("C:\\subs\\film.en-GB.vtt")), "en-GB");
        assert_eq!(language_of_name(Some("talk.srt")), "");
        assert_eq!(language_of_name(Some("zh.srt")), "");
        assert_eq!(language_of_name(Some("my.talk.final.srt")), "");
        assert_eq!(language_of_name(None), "");
    }

    #[test]
    fn the_language_of_a_new_track_is_the_one_asked_else_that_of_most_words() {
        let mut project = Project::sample();
        project.media[0].ai.transcript = Some(TranscriptRef {
            digest: "1".repeat(64),
            language: "zh".into(),
            engine: ENGINE.into(),
            of: "0".repeat(64),
            speakers: false,
        });
        let words = [word("你", 0, 5), word("好", 5, 10)];
        let heard = Heard::default();
        assert_eq!(track_language(&project, &heard, &words, None), "zh");
        assert_eq!(track_language(&project, &heard, &words, Some("en")), "en");
        assert_eq!(track_language(&project, &heard, &words, Some("no tag")), "");
        assert_eq!(track_language(&project, &heard, &[], None), "");
    }

    #[test]
    fn pauses_of_three_seconds_without_words_are_where_music_may_be() {
        let mut words = vec![
            word("one", 0, 10),
            word("", 10, 100),
            word("struck", 40, 60),
            word("two", 100, 110),
            word("three", 120, 130),
        ];
        words[1].silence = true;
        words[2].deleted = true;
        let least = frames_up(MUSIC_PAUSE_MS, Rate { num: 25, den: 1 });
        assert_eq!(least, 75);
        assert_eq!(gaps(&words, (0, 300), least), [(10, 100), (130, 300)]);
        assert_eq!(gaps(&[], (0, 50), least), [] as [(i64, i64); 0]);
        assert_eq!(gaps(&[], (0, 80), least), [(0, 80)]);
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "shares that floats hold exactly, compared to the bit"
    )]
    fn the_music_of_a_pause_is_the_mean_of_the_highest_score_of_music_of_each_window() {
        let mut heard = [[0.0_f32; yamnet::CLASSES]; 2];
        heard[0][0] = 0.9; // speech, not music
        heard[0][132] = 0.75;
        heard[0][140] = 0.5;
        heard[1][200] = 0.25;
        assert_eq!(mean_music(&heard), 0.5);
        assert_eq!(mean_music(&[]), 0.0);
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "levels that floats hold exactly, compared to the bit"
    )]
    fn the_sound_of_a_pause_mixes_the_clips_of_sound_under_it_at_their_places() {
        let mut project = Project::sample();
        let start = Time {
            ticks: 0,
            scale: 15_360,
        };
        let clip = Clip::of_media("c5", "m1", start, 40, 20);
        let track = Track::new("A2", TrackKind::Audio).with_clips(vec![clip]);
        project.timelines[0].tracks.push(Shared::new(track));
        let mut played = Played {
            level: 0.25,
            asked: Vec::new(),
        };
        let timeline = &project.timelines[0];
        let mix = mixed(&project, timeline, (25, 50), &mut played).unwrap();
        // 25 frames of 40 ms at 16 kHz; the clip of A2 from frame 40 adds its frames 0 to 10.
        assert_eq!(mix.len(), 16_000);
        assert_eq!(
            played.asked,
            [
                ("m1".to_owned(), 1_000_000, 2_000_000),
                ("m1".to_owned(), 0, 400_000)
            ]
        );
        assert_eq!(
            (mix[0], mix[9599], mix[9600], mix[15_999]),
            (0.25, 0.25, 0.5, 0.5)
        );
        assert_eq!(audible(timeline, (0, i64::MAX)), Some((0, 100)));
    }

    #[test]
    fn times_are_made_frames_and_samples_of_the_rate_of_the_timeline() {
        let rate = Rate {
            num: 30_000,
            den: 1001,
        };
        // 1 s is 29.97 frames: frame 30 nearest; 2 s is 59.94, frame 60.
        assert_eq!(frame_of_ms(1000, rate), 30);
        assert_eq!(frame_of_ms(2000, rate), 60);
        assert_eq!(frames_up(1000, rate), 30);
        assert_eq!(samples_of(30, rate), 16_016);
        assert_eq!(us_of(15_360, 15_360), 1_000_000);
        assert_eq!(duration_us(&Project::sample().media[0]), 10_000_000);
    }
}
