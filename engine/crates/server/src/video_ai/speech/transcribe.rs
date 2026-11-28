//! The transcription of media (spec §12.1, requirements V1.1 and V1.7): the job `transcribe`, the
//! one maker of the `vad` series that every reader of speech calls ([`vad_of`], [`vad_id`]), the
//! transcription within a job of another kind ([`transcript_of`]), and the methods
//! `media.transcript` and `transcript.export`.
//!
//! A media is transcribed from its sound at 16 kHz mono (`media_io::Sound`). Silero's probability
//! of speech for each block of 512 samples (32 ms) is kept as the `vad` series of the media, made
//! where blocks are missing, a chunk of 4096 blocks at a time (each read with the second before it,
//! so that what a chunk holds is a function of the sound alone). Its segments of speech are merged
//! into chunks of at most 30 s (`silero::segments`, `silero::chunks`), which are a function of the
//! sound alone too, so that a job asked again makes the same chunks. Each chunk is recognised
//! (Qwen3-ASR and its forced aligner, or Whisper large-v3 turbo with the times of its
//! cross-attentions) and kept as an item of the `transcribe` series of the media and of what
//! decides its words, flushed at once, so that a job cancelled, failed or asked again goes on from
//! the chunks that are not there. The chunks are assembled into one transcript
//! (`columbina_ai::speech::assemble`), its words are given speakers where they are asked for
//! (`speech::speakers::assign`), and it is put into the pixel store and named by the media:
//! `set_media_ai {transcript}`, with `set_project_ai {speakers, voices}` where speakers were
//! given, one step, applied only where the media is still the file that it was made of.
//!
//! Which engine runs (§12.1, 1): the language asked is the job's, else the project's
//! Transcription Language, else Auto. Qwen3 runs where both of its models are installed and the
//! language is Auto or one of its aligner's eleven; Whisper where another is asked or Qwen3 is not
//! installed. With Auto, a media that Qwen3 finds to be of a language that its aligner does not
//! take is done again by Whisper where it is installed; else its words keep the times of their
//! chunks spread by their characters, and its engine ends `+even`. Silero is needed by both.
//!
//! The parts that run models are given them as closures over the runtime (`Run`) and as
//! recognisers of chunks (`Recogniser`), and read the sound through `Sounding` and the job through
//! `Running`, so that the tests give fakes of each and never a model's file.

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use columbina_ai::ranges::Ranges;
use columbina_ai::speech::assemble::{self, Chunk, Unit};
use columbina_ai::speech::captions::{self, Broken};
use columbina_ai::speech::textcut::{self, TimedWord};
use columbina_infer::audio::mel;
use columbina_infer::decode::Stepper;
use columbina_infer::models::speech::{qwen3_aligner, qwen3_asr, silero, whisper};
use columbina_infer::models::Run;
use columbina_infer::text::bpe::Vocabulary;
use columbina_infer::{Cancel, Device, InferError, Input, Runtime};
use columbina_model::captions::SubtitleSettings;
use columbina_model::transcript::{Transcript, TranscriptRef, VoicePrints, TRANSCRIPT_VERSION};
use columbina_model::{
    Cue, Id, Identity, Media, Project, Rate, Timecode, Timeline, Track, TrackKind,
};
use columbina_pixels::Store;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io;
use crate::video_ai::speech::speakers::Assigned;
use crate::video_ai::store::analyses;
use crate::video_ai::store::series::{Encoding, Series, SeriesId, StoreError};
use crate::video_ai::store::Stores;
use crate::video_ai::VideoParts;

/// The kind of the job, and of the series that keeps the chunks that it recognised.
const KIND: &str = "transcribe";

/// The kind of the series of the probabilities of speech.
const VAD: &str = "vad";

/// Silero VAD, which finds speech, and its file.
const SILERO: &str = "silero_vad";
const SILERO_FILE: &str = "silero_vad.onnx";

/// Qwen3-ASR, its forced aligner and the aligner's file, and Whisper large-v3 turbo (§8.2).
const QWEN3_ASR: &str = "qwen3_asr_06b";
const QWEN3_ALIGNER: &str = "qwen3_aligner_06b";
const ALIGNER_FILE: &str = "model_int8.onnx";
const WHISPER: &str = "whisper_large_v3_turbo";

/// The rate that speech is found and recognised at.
const RATE: u32 = 16_000;

/// A block of the `vad` series: 512 samples, 32 ms.
const BLOCK: usize = silero::CHUNK;
const BLOCK_US: i64 = 32_000;

/// The blocks of a chunk of the `vad` series (§6.3).
const VAD_CHUNK: u32 = 4096;

/// The blocks read before a chunk of the `vad` series to bring Silero's state to the sound, their
/// probabilities let go: about a second.
const WARM: i64 = 32;

/// The chunks of speech of a chunk of the `transcribe` series (§6.3).
const TRANSCRIBE_CHUNK: u32 = 16;

/// The longest chunk of speech: 30 s, in seconds and in samples.
const MOST_S: u32 = 30;
const MOST_SAMPLES: usize = 480_000;

/// Whisper's ids of the start of a transcript, of transcribing and of no timestamps (§8.4).
const SOT: u32 = 50_258;
const TRANSCRIBING: u32 = 50_360;
const NO_TIMESTAMPS: u32 = 50_364;

/// The samples of a frame of Whisper's encoder (20 ms), and the frames of its 30 s.
const ENCODED_SAMPLES: usize = 320;
const ENCODED_FRAMES: usize = 1500;

/// Where Whisper's decoding of a chunk is taken for silence: its probability of no speech above
/// 0.6 and its mean log-probability below −1, as openai/whisper takes it.
const NO_SPEECH: f32 = 0.6;
const LOW_LOGPROB: f32 = -1.0;

/// The stages that `video.job.progress` tells of a transcription: finding speech, recognising
/// it, giving it speakers, and writing the transcript.
const SPEECH: &str = "speech";
const RECOGNISING: &str = "recognising";
const SPEAKERS: &str = "speakers";
const WRITING: &str = "writing";

/// The shares of the job at which finding speech and recognising it end.
const FOUND_SHARE: f64 = 0.1;
const HEARD_SHARE: f64 = 0.9;

/// What `transcript.export` takes, as its refusals say it.
const EXPORT_TAKES: &str = r#"{"media": "m1"} or {"timeline": "t1", "tracks"?: ["A1"]}, "format"?: "text" | "srt" | "vtt", "speakers"?: true, "timecodes"?: true, "deleted"?: false, "max_line"?: 42, "lines"?: 2, "gap_frames"?: 0"#;

/// What a part of a transcription runs with: whether it is to stop, the cancel that every run of
/// a model is given, and where it tells how far it has come. A job's context is one; the tests
/// give a fake.
pub(crate) trait Running {
    /// Whether the job was cancelled.
    fn stopped(&self) -> bool;
    /// Whether the job is asked to give way to the user (§7.3).
    fn yields(&self) -> bool;
    /// The cancel of the job.
    fn cancel(&self) -> &Cancel;
    /// Tell how far it has come.
    fn tell(&mut self, progress: Progress);
}

impl Running for VideoJobContext<'_> {
    fn stopped(&self) -> bool {
        self.cancelled()
    }

    fn yields(&self) -> bool {
        self.should_yield()
    }

    fn cancel(&self) -> &Cancel {
        &self.cancel
    }

    fn tell(&mut self, progress: Progress) {
        (self.progress)(progress);
    }
}

/// The sound that a media is transcribed from: 16 kHz mono, in media time.
pub(crate) trait Sounding {
    /// How long it lasts, in microseconds.
    fn length_us(&self) -> i64;
    /// Its samples from `from_us` to `to_us`, silence beyond the media.
    fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure>;
}

impl Sounding for media_io::Sound {
    fn length_us(&self) -> i64 {
        self.duration_us()
    }

    fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure> {
        self.read(from_us, to_us).map_err(|fault| faulted(&fault))
    }
}

/// A piece of what a recogniser heard: its text, whether it is written joined to the piece before
/// it, and when it is said, in seconds from the start of its chunk (none where it could not be
/// aligned).
#[derive(Clone, Debug, PartialEq)]
struct Said {
    text: String,
    joined: bool,
    at: Option<(f64, f64)>,
}

/// What a recogniser heard in a chunk: its text, the language found (a short tag), and its pieces.
#[derive(Clone, Debug, Default, PartialEq)]
struct Heard {
    text: String,
    language: Option<String>,
    said: Vec<Said>,
}

/// What recognises the speech of a chunk (16 kHz mono, at most 30 s).
trait Recogniser {
    fn recognise(&mut self, samples: &[f32], cancel: &Cancel) -> Result<Heard, JobFailure>;
}

/// What makes the recogniser of a pass, the first time that a chunk of it is to be recognised.
type Ears<'a> = &'a mut dyn FnMut(&Pass) -> Result<Box<dyn Recogniser>, JobFailure>;

/// The recognisers of speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asr {
    /// Qwen3-ASR, its words timed by Qwen3's forced aligner.
    Qwen3,
    /// Whisper large-v3 turbo, its words timed by its cross-attentions.
    Whisper,
}

impl Asr {
    /// Its name in the settings of a series.
    fn name(self) -> &'static str {
        match self {
            Asr::Qwen3 => "qwen3",
            Asr::Whisper => "whisper",
        }
    }
}

/// One run of speech recognition over the chunks of a media: what decides the words that it
/// hears, and so the settings of its `transcribe` series.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pass {
    asr: Asr,
    /// The language asked, a short tag; none for Auto.
    language: Option<String>,
    /// The models that it runs, each with its version, the recogniser first.
    models: Vec<(&'static str, String)>,
    /// Where the recogniser runs.
    device: Device,
}

impl Pass {
    /// What made a transcript of it: its models and their versions,
    /// `qwen3_asr_06b/1+qwen3_aligner_06b/1`.
    fn name(&self) -> String {
        self.models
            .iter()
            .map(|(model, version)| format!("{model}/{version}"))
            .collect::<Vec<_>>()
            .join("+")
    }

    /// The settings of its series (§6.3): its recogniser with its version and device class, and
    /// its engine, the models' versions, the language asked and the chunking.
    fn settings(&self) -> Value {
        let (model, version) = self
            .models
            .first()
            .map_or(("", ""), |(model, version)| (*model, version.as_str()));
        json!({
            "model": model,
            "version": version,
            "device": device_name(self.device),
            "engine": self.asr.name(),
            "models": self.name(),
            "language": self.language.as_deref().unwrap_or_default(),
            "chunking": {"most_s": MOST_S},
        })
    }

    /// The `transcribe` series of it of `media`.
    fn series_id(&self, media: &Media) -> SeriesId {
        SeriesId::new(KIND, &media.identity.digest, self.settings())
    }
}

/// The passes of a transcription: the first, and Whisper's, which does again a media that the
/// first, Qwen3's with Auto, found to be of a language that its aligner does not take.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    first: Pass,
    whisper: Option<Pass>,
}

/// The fields of a job `transcribe` (§7.2).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    media: Id,
    /// A short tag; empty or none for the project's, else Auto.
    #[serde(default)]
    language: Option<String>,
    /// Whether speakers are given to its words; none for the project's Speaker Detection.
    #[serde(default)]
    speakers: Option<bool>,
    /// Transcribed even where the media has a transcript of its file already.
    #[serde(default)]
    again: bool,
}

impl Asked {
    /// The fields of `params` (its `kind` aside).
    ///
    /// # Errors
    /// `job_fields` where they are not those of a job `transcribe`.
    fn of(params: &Value) -> Result<Asked, JobFailure> {
        let mut fields = params.as_object().cloned().unwrap_or_default();
        fields.remove("kind");
        let asked: Asked = serde_json::from_value(Value::Object(fields)).map_err(|error| {
            JobFailure::new(
                "job_fields",
                format!("a transcribe job takes media, language?, speakers? and again?: {error}"),
            )
        })?;
        if asked
            .language
            .as_ref()
            .is_some_and(|language| language.chars().count() > 35)
        {
            return Err(JobFailure::new(
                "job_fields",
                "a language is a short tag of at most 35 characters",
            ));
        }
        Ok(asked)
    }
}

/// A transcript of a media made within a job and put into the pixel store, the reference that a
/// commit names it by, and the speakers given to its words, where they were asked for.
struct Made {
    transcript: Transcript,
    reference: TranscriptRef,
    assigned: Option<Assigned>,
}

/// The `SeriesId` of the `vad` series of `media` (§6.3), for a reader that must not make it (a
/// draw, an RPC): its settings are exactly `{"model": "silero_vad", "version": "1", "device":
/// "cpu"}`.
#[must_use]
pub fn vad_id(media: &Media) -> SeriesId {
    SeriesId::new(
        VAD,
        &media.identity.digest,
        json!({"model": SILERO, "version": "1", "device": "cpu"}),
    )
}

/// The VAD series of `media` (§6.3, its settings exactly those of the table), made where items are
/// missing (Silero over the media's sound at 16 kHz mono, a block of 512 samples an item) and
/// given.
///
/// # Errors
/// `no_speech` for media without sound; `model` where Silero is not installed and blocks are
/// missing; `cancelled` and `yielded` between chunks of the series; what the sound or the cache of
/// AI refused.
pub fn vad_of(context: &mut VideoJobContext<'_>, media: &Media) -> Result<Series, JobFailure> {
    if media.facts.audio.is_none() {
        return Err(no_sound(&media.id));
    }
    let series = vad_series(&context.parts.stores, media)?;
    let mut sound = media_io::Sound::open(media, RATE, 1).map_err(|fault| faulted(&fault))?;
    let ai = Arc::clone(&context.parts.ai);
    let cancel = context.cancel.clone();
    let run = move |inputs: Vec<Input>| ai.run(SILERO, SILERO_FILE, inputs, &cancel);
    vad_with(&series, &mut sound, &run, context)?;
    Ok(series)
}

/// Transcribe `media` within a job of another kind: as the job `transcribe` does, without
/// committing; the transcript and the reference that a commit would write.
///
/// The transcript is put into the pixel store already. Where `speakers`, the speakers given are
/// told too: the caller puts their voices (`store::analyses::put`) and commits
/// `set_project_ai {speakers, voices}` with the reference, as the job `transcribe` does.
///
/// # Errors
/// As the job `transcribe`: `model` with the models to download, `no_speech` for media without
/// sound, `language` for a language that Qwen3-ASR does not know, `cancelled`, `yielded`, and what
/// the sound, the models or the stores refused.
pub fn transcript_of(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    language: Option<&str>,
    speakers: bool,
) -> Result<(Transcript, TranscriptRef, Option<Assigned>), JobFailure> {
    let project = context.parts.state.blocking_lock().snapshot();
    let made = made(context, &project, media, language, speakers)?;
    Ok((made.transcript, made.reference, made.assigned))
}

/// `video.job {"kind": "transcribe", "media", "language"?, "speakers"?, "again"?}` (§7.2, §12.1):
/// the media transcribed, its transcript committed as one step with the speakers given, where
/// they are asked for (the project's Speaker Detection by default). A media that has a transcript
/// of its file already, in the language asked and with speakers where they are asked for, is not
/// transcribed again unless `again`: its transcript is the result, and nothing is changed.
///
/// # Errors
/// `job_fields`; `no_media` where the media is not in the project; and those of
/// [`transcript_of`].
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let asked = Asked::of(params)?;
    let project = context.parts.state.blocking_lock().snapshot();
    let media = media_in(&project, &asked.media).ok_or_else(|| no_media(&asked.media))?;
    let speakers = asked.speakers.unwrap_or(project.ai.speaker_detection);
    if !asked.again {
        let language = language_asked(asked.language.as_deref(), &project);
        if let Some(kept) = already_made(&context.parts.pixels, media, language.as_deref(), speakers)
        {
            return Ok(kept);
        }
    }
    let made = made(context, &project, media, asked.language.as_deref(), speakers)?;
    let voices = made
        .assigned
        .as_ref()
        .map(|assigned| analyses::put(&context.parts.pixels, &assigned.voices))
        .transpose()
        .map_err(|fault| faulted(&fault))?;
    Ok(outcome(&project, media, &made, voices.as_deref()))
}

/// The lane of a job `transcribe` (§7.3): the GPU's where the recogniser of the language that it
/// asks (Whisper for one that Qwen3's aligner does not take, else Qwen3-ASR) runs on the card. It
/// reads the job's fields alone, so that it is cheap: a job that names no language and finds the
/// project's to be another, or finds Qwen3 not installed, keeps the lane of Qwen3-ASR.
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    let language = params
        .get("language")
        .and_then(Value::as_str)
        .filter(|language| !language.is_empty());
    let model = if language.is_some_and(|language| !is_aligned(language)) {
        WHISPER
    } else {
        QWEN3_ASR
    };
    if parts.ai.device_of(model) == Device::Gpu {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// None: a transcription is asked for, never made by the engine of its own (§7.6).
pub fn wanted(_project: &Project) -> Vec<Value> {
    Vec::new()
}

/// The series that a job `transcribe` of `params` makes: the `vad` series of its media, and the
/// `transcribe` series of the first pass that it would run (none where no recogniser is
/// installed). The `vad` series counts blocks of 32 ms, the `transcribe` series chunks of speech.
///
/// # Errors
/// `-32602` where the fields are not those of a job `transcribe` (`job_fields`) or the media is
/// not in the project (`missing`).
pub fn series_ids(
    parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let asked = Asked::of(params).map_err(|failure| {
        Fault::params(failure.message).with_data(json!({"reason": "job_fields"}))
    })?;
    let media = media_in(project, &asked.media).ok_or_else(|| missing_media(&asked.media))?;
    let mut ids = vec![(media.id.clone(), vad_id(media))];
    let language = language_asked(asked.language.as_deref(), project);
    if let Ok(choice) = plan_of(&parts.ai, language.as_deref()) {
        ids.push((media.id.clone(), choice.first.series_id(media)));
    }
    Ok(ids)
}

/// The transcript of `media` made within a job (see the head of this module), of the project as
/// the job read it, with speakers where `speakers`; put into the pixel store.
fn made(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    media: &Media,
    language: Option<&str>,
    speakers: bool,
) -> Result<Made, JobFailure> {
    if media.facts.audio.is_none() {
        return Err(no_sound(&media.id));
    }
    let language = language_asked(language, project);
    let choice = plan_of(&context.parts.ai, language.as_deref())?;
    let mut sound = media_io::Sound::open(media, RATE, 1).map_err(|fault| faulted(&fault))?;
    let stores = Arc::clone(&context.parts.stores);
    let ai = Arc::clone(&context.parts.ai);
    let cancel = context.cancel.clone();
    let vad = move |inputs: Vec<Input>| ai.run(SILERO, SILERO_FILE, inputs, &cancel);
    let models = Arc::clone(&context.parts.ai);
    let mut ears = move |pass: &Pass| ears_of(&models, pass);
    let transcript = transcript_with(
        &stores,
        media,
        &choice,
        &mut sound,
        &vad,
        &mut ears,
        context,
    )?;
    let assigned = if speakers {
        Some(speakers_of(context, project, media, &transcript)?)
    } else {
        None
    };
    let transcript = match &assigned {
        Some(assigned) => assigned.transcript.clone(),
        None => transcript,
    };
    context.tell(Progress {
        stage: WRITING,
        share: 0.98,
        done: None,
        eta: None,
    });
    let digest = analyses::put(&context.parts.pixels, &transcript).map_err(|fault| faulted(&fault))?;
    let reference = TranscriptRef {
        digest,
        language: transcript.language.clone(),
        engine: transcript.engine.clone(),
        of: media.identity.digest.clone(),
        speakers: assigned.is_some(),
    };
    Ok(Made {
        transcript,
        reference,
        assigned,
    })
}

/// The speakers of the words of `transcript` of `media` (§12.2), given the project's speakers and
/// voices as the job read them.
fn speakers_of(
    context: &mut VideoJobContext<'_>,
    project: &Project,
    media: &Media,
    transcript: &Transcript,
) -> Result<Assigned, JobFailure> {
    context.tell(Progress {
        stage: SPEAKERS,
        share: HEARD_SHARE,
        done: None,
        eta: None,
    });
    let voices = project
        .ai
        .voices
        .as_deref()
        .map(|digest| analyses::get::<VoicePrints>(&context.parts.pixels, digest))
        .transpose()
        .map_err(|fault| faulted(&fault))?;
    crate::video_ai::speech::speakers::assign(
        context,
        media,
        transcript,
        &project.ai.speakers,
        voices.as_ref(),
        None,
    )
}

/// The language that a transcription asks for (§12.1, 1): `asked`, else the project's
/// Transcription Language; none (Auto) where neither names one.
fn language_asked(asked: Option<&str>, project: &Project) -> Option<String> {
    asked
        .filter(|language| !language.is_empty())
        .or_else(|| Some(project.ai.subtitles.language.as_str()).filter(|language| !language.is_empty()))
        .map(str::to_owned)
}

/// What a job `transcribe` gives of a media that has a transcript of its file already, in
/// `language` where one is asked and with speakers where `speakers`: that transcript as its
/// result, and nothing changed. None where it has none that would do, or it cannot be read.
fn already_made(
    pixels: &Store,
    media: &Media,
    language: Option<&str>,
    speakers: bool,
) -> Option<JobOutcome> {
    let reference = media.ai.transcript.as_ref()?;
    let current = reference.of == media.identity.digest
        && language.is_none_or(|language| language == reference.language)
        && (reference.speakers || !speakers);
    if !current {
        return None;
    }
    let transcript = read_transcript(pixels, &reference.digest).ok()?;
    Some(JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result: result_of(reference, &transcript),
        unrecorded: false,
    })
}

/// What a job `transcribe` of `media` of `project` commits of what it `made`: `set_project_ai
/// {speakers, voices}` where speakers were given (their voices put as `voices`), then
/// `set_media_ai {id, transcript}`, one step; applied only where the media is still there and of
/// the identity that it was made of, and, where speakers were given, the project's speakers and
/// voices are as the job read them.
fn outcome(project: &Project, media: &Media, made: &Made, voices: Option<&str>) -> JobOutcome {
    let mut changes = Vec::new();
    let with_speakers = made.assigned.is_some();
    if let Some(assigned) = &made.assigned {
        changes.push(json!({
            "op": "set_project_ai",
            "speakers": written(&assigned.speakers),
            "voices": voices,
        }));
    }
    changes.push(json!({
        "op": "set_media_ai",
        "id": media.id,
        "transcript": written(&made.reference),
    }));
    let result = result_of(&made.reference, &made.transcript);
    let (id, identity) = (media.id.clone(), media.identity.clone());
    let (speakers, read_voices) = (project.ai.speakers.clone(), project.ai.voices.clone());
    JobOutcome {
        changes,
        check: Box::new(move |now: &Project| {
            same_file(now, &id, &identity)
                && (!with_speakers || (now.ai.speakers == speakers && now.ai.voices == read_voices))
        }),
        result,
        unrecorded: false,
    }
}

/// The result of a job `transcribe` (§7.2): the transcript's digest, its language, how many words
/// it has (silences aside) and what made it.
fn result_of(reference: &TranscriptRef, transcript: &Transcript) -> Value {
    let words = transcript.words.iter().filter(|word| !word.silence).count();
    json!({
        "transcript": reference.digest,
        "language": reference.language,
        "words": words,
        "engine": reference.engine,
    })
}

/// `value` as JSON; nothing where it cannot be written (none of the engine's types).
fn written<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

/// Whether `project` has the media `id` of `identity`.
fn same_file(project: &Project, id: &str, identity: &Identity) -> bool {
    media_in(project, id).is_some_and(|media| media.identity == *identity)
}

/// The media `id` of `project`.
fn media_in<'a>(project: &'a Project, id: &str) -> Option<&'a Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// The engine that recognises speech in `language` (none: Auto) of the models that `installed`
/// says are there, and whether Whisper is there to do again what Qwen3 finds in a language that
/// its aligner does not take (§12.1, 1).
///
/// # Errors
/// `model`, with the model to download and what may stand in for it (`or`), where none that
/// would do is installed: Silero first, which both need; then Qwen3-ASR or its aligner, where the
/// language is one that Qwen3 aligns; else Whisper.
fn choose(language: Option<&str>, installed: &dyn Fn(&str) -> bool) -> Result<(Asr, bool), JobFailure> {
    if !installed(SILERO) {
        return Err(model_missing(SILERO, &[]));
    }
    let qwen3 = installed(QWEN3_ASR) && installed(QWEN3_ALIGNER);
    let whisper = installed(WHISPER);
    let aligned = language.is_none_or(is_aligned);
    if aligned && qwen3 {
        return Ok((Asr::Qwen3, whisper && language.is_none()));
    }
    if whisper {
        return Ok((Asr::Whisper, false));
    }
    if aligned {
        let model = if installed(QWEN3_ASR) {
            QWEN3_ALIGNER
        } else {
            QWEN3_ASR
        };
        return Err(model_missing(model, &[WHISPER]));
    }
    Err(model_missing(WHISPER, &[]))
}

/// The passes that transcribe speech in `language` (none: Auto) with the models of `ai`, as
/// [`choose`] chooses them.
fn plan_of(ai: &Runtime, language: Option<&str>) -> Result<Choice, JobFailure> {
    let installed = |model: &str| ai.status(model).is_some_and(|status| status.state.is_present());
    let (asr, again) = choose(language, &installed)?;
    Ok(Choice {
        first: pass_of(ai, asr, language),
        whisper: again.then(|| pass_of(ai, Asr::Whisper, None)),
    })
}

/// The pass of `asr` in `language` with the models of `ai`: their versions as its registry has
/// them, and the device of the recogniser.
fn pass_of(ai: &Runtime, asr: Asr, language: Option<&str>) -> Pass {
    let models: &[&'static str] = match asr {
        Asr::Qwen3 => &[QWEN3_ASR, QWEN3_ALIGNER],
        Asr::Whisper => &[WHISPER],
    };
    let version = |model: &str| {
        ai.registry()
            .model(model)
            .map_or_else(|| "1".to_owned(), |entry| entry.version.clone())
    };
    Pass {
        asr,
        language: language.map(str::to_owned),
        models: models.iter().map(|model| (*model, version(model))).collect(),
        device: models
            .first()
            .map_or(Device::Cpu, |model| ai.device_of(model)),
    }
}

/// Whisper's pass of `found`, where the first pass of `choice` is Qwen3's with Auto, found a
/// language that Qwen3's aligner does not take, and Whisper is there (§12.1, 1).
fn whisper_after(choice: &Choice, found: &str) -> Option<Pass> {
    let whisper = choice.whisper.as_ref()?;
    let again = choice.first.asr == Asr::Qwen3
        && choice.first.language.is_none()
        && !found.is_empty()
        && !is_aligned(found);
    again.then(|| Pass {
        language: Some(found.to_owned()),
        ..whisper.clone()
    })
}

/// What made a transcript of the first pass of `choice` that found `found` and was not done
/// again: its models, and `+even` where they are Qwen3's and the language found is one that its
/// aligner does not take, so that its words were given the times of their chunks spread by their
/// characters.
fn first_name(choice: &Choice, found: &str) -> String {
    let name = choice.first.name();
    if choice.first.asr == Asr::Qwen3 && !found.is_empty() && !is_aligned(found) {
        format!("{name}+even")
    } else {
        name
    }
}

/// Whether Qwen3's aligner takes speech in `language`, a short tag (its region aside): one of its
/// eleven languages.
fn is_aligned(language: &str) -> bool {
    let primary = primary(language);
    qwen3_aligner::LANGUAGES
        .iter()
        .any(|aligned| aligned.eq_ignore_ascii_case(primary))
}

/// The language of a tag, its region and script aside: `pt` of `pt-BR`.
fn primary(language: &str) -> &str {
    language
        .split(|character| character == '-' || character == '_')
        .next()
        .unwrap_or(language)
}

/// The transcript of `media` made of `sound` (see the head of this module): its `vad` series made
/// where blocks are missing (by `vad`), its chunks recognised by the passes of `choice` (by the
/// recognisers that `ears` makes), each kept in its series of `stores`, and assembled.
fn transcript_with(
    stores: &Stores,
    media: &Media,
    choice: &Choice,
    sound: &mut dyn Sounding,
    vad: Run<'_>,
    ears: Ears<'_>,
    work: &mut dyn Running,
) -> Result<Transcript, JobFailure> {
    let speech = vad_series(stores, media)?;
    vad_with(&speech, sound, vad, work)?;
    let length_us = sound.length_us();
    let probabilities = probabilities_of(&speech, blocks_of(length_us))?;
    let chunks = chunks_of(&probabilities, samples_of(length_us));
    let first = pass_over(stores, media, &choice.first, &chunks, sound, ears, work)?;
    let found = choice
        .first
        .language
        .clone()
        .unwrap_or_else(|| assemble::language_of(&first));
    let (heard, engine) = if let Some(again) = whisper_after(choice, &found) {
        let heard = pass_over(stores, media, &again, &chunks, sound, ears, work)?;
        (heard, again.name())
    } else {
        let engine = first_name(choice, &found);
        (first, engine)
    };
    let language = match &choice.first.language {
        Some(asked) => asked.clone(),
        None => {
            let said = assemble::language_of(&heard);
            if said.is_empty() {
                found
            } else {
                said
            }
        }
    };
    Ok(assemble::transcript(
        &heard,
        &media.identity.digest,
        &language,
        &engine,
    ))
}

/// The chunks of `chunks` recognised by `pass`, kept in its `transcribe` series of `media`.
fn pass_over(
    stores: &Stores,
    media: &Media,
    pass: &Pass,
    chunks: &[Range<usize>],
    sound: &mut dyn Sounding,
    ears: Ears<'_>,
    work: &mut dyn Running,
) -> Result<Vec<Chunk>, JobFailure> {
    let series = Series::open(
        stores,
        &pass.series_id(media),
        TRANSCRIBE_CHUNK,
        Encoding::Packed,
    )
    .map_err(|error| stored(&error))?;
    recognised(
        &series,
        chunks,
        sound,
        &mut || ears(pass),
        work,
        [FOUND_SHARE, HEARD_SHARE],
    )
}

/// The `vad` series of `media`, opened.
fn vad_series(stores: &Stores, media: &Media) -> Result<Series, JobFailure> {
    Series::open(stores, &vad_id(media), VAD_CHUNK, Encoding::Packed)
        .map_err(|error| stored(&error))
}

/// Silero's probabilities (`run`) of the blocks of `sound` that `series` does not hold, put into
/// it a chunk of the series at a time and flushed as each is done: each chunk whole, read with the
/// blocks of about a second before it to bring Silero's state to the sound (their probabilities
/// let go), so that what a chunk holds is a function of the sound alone, wherever a job begins.
fn vad_with(
    series: &Series,
    sound: &mut dyn Sounding,
    run: Run<'_>,
    work: &mut dyn Running,
) -> Result<(), JobFailure> {
    let blocks = blocks_of(sound.length_us());
    let held = series.done();
    let chunk = i64::from(VAD_CHUNK);
    let chunks = ceil_div(blocks, chunk);
    for number in 0..chunks {
        let first = number * chunk;
        let last = (first + chunk).min(blocks) - 1;
        if held.gaps(first, last).is_empty() {
            continue;
        }
        stop(work)?;
        let from = first - first.min(WARM);
        let count = usize::try_from(last + 1 - from).unwrap_or(0) * BLOCK;
        let samples = exact(sound.samples(from * BLOCK_US, (last + 1) * BLOCK_US)?, count);
        let cancel = work.cancel().clone();
        let found = silero::probabilities(&samples, run, &cancel, &mut |_| {})
            .map_err(|error| inferred(SILERO, &error))?;
        let warm = usize::try_from(first - from).unwrap_or(0);
        for (index, block) in (warm..).zip(first..=last) {
            let probability = found.get(index).copied().unwrap_or(0.0);
            series
                .put(block, &[byte_of(probability)])
                .map_err(|error| stored(&error))?;
        }
        series.flush().map_err(|error| stored(&error))?;
        let made = usize::try_from(number + 1).unwrap_or(0);
        let all = usize::try_from(chunks).unwrap_or(1);
        work.tell(Progress {
            stage: SPEECH,
            share: FOUND_SHARE * fraction(made, all),
            done: Some(series.done()),
            eta: None,
        });
    }
    Ok(())
}

/// The probabilities of speech that `series` holds of its first `blocks` blocks (one not held:
/// none).
fn probabilities_of(series: &Series, blocks: i64) -> Result<Vec<f32>, JobFailure> {
    (0..blocks)
        .map(|block| {
            let held = series.get(block).map_err(|error| stored(&error))?;
            Ok(held
                .and_then(|bytes| bytes.first().copied())
                .map_or(0.0, |byte| f32::from(byte) / 255.0))
        })
        .collect()
}

/// The chunks of speech of `probabilities` of a sound of `samples` samples: Silero's segments at
/// its defaults (§8.4), merged into chunks of at most 30 s.
fn chunks_of(probabilities: &[f32], samples: usize) -> Vec<Range<usize>> {
    let options = silero::VadOptions {
        threshold: 0.5,
        negative: 0.35,
        min_speech_ms: 250,
        min_silence_ms: 100,
        pad_ms: 30,
    };
    let segments = silero::segments(probabilities, &options, samples);
    silero::chunks(&segments, MOST_SAMPLES)
}

/// Each chunk of `chunks` (samples of 16 kHz) recognised as an item of `series`, by its number, in
/// order: one that the series holds is read back; one that it does not is recognised (by the
/// recogniser that `ears` makes the first time that one is needed), put and flushed, so that a job
/// stopped between two chunks keeps every chunk that it recognised. Its progress runs over
/// `shares`.
fn recognised(
    series: &Series,
    chunks: &[Range<usize>],
    sound: &mut dyn Sounding,
    ears: &mut dyn FnMut() -> Result<Box<dyn Recogniser>, JobFailure>,
    work: &mut dyn Running,
    shares: [f64; 2],
) -> Result<Vec<Chunk>, JobFailure> {
    let total: usize = chunks.iter().map(ExactSizeIterator::len).sum();
    let mut made = Vec::with_capacity(chunks.len());
    let mut recogniser: Option<Box<dyn Recogniser>> = None;
    let mut done = Ranges::default();
    let (mut passed, mut heard) = (0_usize, 0_usize);
    let started = Instant::now();
    for (item, range) in (0_i64..).zip(chunks) {
        if let Some(chunk) = held_chunk(series, item)? {
            made.push(chunk);
        } else {
            stop(work)?;
            let samples = exact(
                sound.samples(us_of(range.start), us_of(range.end))?,
                range.len(),
            );
            let said = recognise_with(&mut recogniser, ears, &samples, work.cancel())?;
            let chunk = chunk_of(said, range);
            series
                .put(item, &bytes_of(&chunk)?)
                .map_err(|error| stored(&error))?;
            series.flush().map_err(|error| stored(&error))?;
            made.push(chunk);
            heard += range.len();
        }
        passed += range.len();
        add_blocks(&mut done, range);
        work.tell(Progress {
            stage: RECOGNISING,
            share: shares[0] + (shares[1] - shares[0]) * fraction(passed, total),
            done: Some(done.clone()),
            eta: eta(started, heard, total - passed),
        });
    }
    Ok(made)
}

/// What the recogniser in `recogniser` hears in `samples`, made by `ears` where there is none yet.
fn recognise_with(
    recogniser: &mut Option<Box<dyn Recogniser>>,
    ears: &mut dyn FnMut() -> Result<Box<dyn Recogniser>, JobFailure>,
    samples: &[f32],
    cancel: &Cancel,
) -> Result<Heard, JobFailure> {
    if let Some(made) = recogniser {
        return made.recognise(samples, cancel);
    }
    recogniser.insert(ears()?).recognise(samples, cancel)
}

/// The chunk that `series` holds as item `item`, where it holds one that reads as a chunk.
fn held_chunk(series: &Series, item: i64) -> Result<Option<Chunk>, JobFailure> {
    let held = series.get(item).map_err(|error| stored(&error))?;
    Ok(held.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

/// The JSON of `chunk`, as its series keeps it.
fn bytes_of(chunk: &Chunk) -> Result<Vec<u8>, JobFailure> {
    serde_json::to_vec(chunk).map_err(|error| JobFailure::new("failed", error.to_string()))
}

/// The chunk that `heard` makes of the samples `range`: its pieces made units in media time, within
/// the chunk; spread over the chunk by their characters where any of them could not be timed.
fn chunk_of(heard: Heard, range: &Range<usize>) -> Chunk {
    let (from, to) = (us_of(range.start), us_of(range.end));
    let within = |seconds: f64| from.saturating_add(micros(seconds)).clamp(from, to);
    let timed: Option<Vec<Unit>> = heard
        .said
        .iter()
        .map(|said| {
            said.at.map(|(start, end)| Unit {
                text: said.text.clone(),
                start_us: within(start),
                end_us: within(end),
                joined: said.joined,
            })
        })
        .collect();
    let units = timed.unwrap_or_else(|| {
        let pieces: Vec<(String, bool)> = heard
            .said
            .iter()
            .map(|said| (said.text.clone(), said.joined))
            .collect();
        assemble::spread(&pieces, from, to)
    });
    Chunk {
        text: heard.text,
        language: heard.language.unwrap_or_default(),
        units,
    }
}

/// `runs` with the blocks of 32 ms that the samples `range` lie in.
fn add_blocks(runs: &mut Ranges, range: &Range<usize>) {
    if range.is_empty() {
        return;
    }
    let block = |sample: usize| i64::try_from(sample / BLOCK).unwrap_or(i64::MAX);
    runs.add(block(range.start), block(range.end - 1));
}

/// The recogniser of `pass`, of the models of `ai`.
fn ears_of(ai: &Arc<Runtime>, pass: &Pass) -> Result<Box<dyn Recogniser>, JobFailure> {
    let ears: Box<dyn Recogniser> = match pass.asr {
        Asr::Qwen3 => Box::new(Qwen3Ears::new(ai, pass.language.as_deref())?),
        Asr::Whisper => Box::new(WhisperEars::new(ai, pass.language.as_deref())?),
    };
    Ok(ears)
}

/// Qwen3-ASR and its forced aligner (§8.4): a chunk's mel encoded, recognised in the language
/// asked (none with Auto) and its ids read as text, its units aligned where its language is one
/// of the aligner's, else left for their chunk's time to be spread over them.
struct Qwen3Ears {
    ai: Arc<Runtime>,
    prompt: qwen3_asr::Prompt,
    /// The language asked: its name in Qwen3's prompts, and its tag.
    language: Option<(String, String)>,
    /// The vocabulary that the ids recognised are read by.
    text: Vocabulary,
    /// The aligner's vocabulary, that units are encoded by.
    aligner: Vocabulary,
    decoder: Stepper,
}

impl Qwen3Ears {
    /// The recogniser of `language` (none: Auto): its prompts and vocabularies read, its
    /// decoder's stepper made.
    fn new(ai: &Arc<Runtime>, language: Option<&str>) -> Result<Qwen3Ears, JobFailure> {
        let config = data_file(ai, QWEN3_ASR, "config.json")?;
        let prompt =
            qwen3_asr::Prompt::read(&config).map_err(|error| inferred(QWEN3_ASR, &error))?;
        let language = language
            .map(|tag| {
                prompt_name(&prompt, tag)
                    .map(|name| (name, tag.to_owned()))
                    .ok_or_else(|| unknown_language(tag))
            })
            .transpose()?;
        let words = data_file(ai, QWEN3_ASR, "vocab.json")?;
        let text =
            Vocabulary::read(&words, None, None).map_err(|error| inferred(QWEN3_ASR, &error))?;
        let units = data_file(ai, QWEN3_ALIGNER, "vocab.json")?;
        let merges = data_file(ai, QWEN3_ALIGNER, "merges.txt")?;
        let aligner = Vocabulary::read(&units, Some(merges.as_path()), None)
            .map_err(|error| inferred(QWEN3_ALIGNER, &error))?;
        let decoder = ai
            .stepper(QWEN3_ASR, "decoder")
            .map_err(|error| inferred(QWEN3_ASR, &error))?;
        Ok(Qwen3Ears {
            ai: Arc::clone(ai),
            prompt,
            language,
            text,
            aligner,
            decoder,
        })
    }
}

impl Recogniser for Qwen3Ears {
    fn recognise(&mut self, samples: &[f32], cancel: &Cancel) -> Result<Heard, JobFailure> {
        let (mel, frames) = mel::whisper(samples, None);
        let ai = &self.ai;
        let encoder = |inputs: Vec<Input>| ai.run(QWEN3_ASR, "encoder", inputs, cancel);
        let (audio, tokens) = qwen3_asr::encode(&mel, frames, &encoder)
            .map_err(|error| inferred(QWEN3_ASR, &error))?;
        let embed = |inputs: Vec<Input>| ai.run(QWEN3_ASR, "embed", inputs, cancel);
        self.decoder.reset();
        let asked = self.language.as_ref().map(|(name, _)| name.as_str());
        let recognised = qwen3_asr::recognise(
            &audio,
            tokens,
            asked,
            &self.prompt,
            &embed,
            &mut self.decoder,
            cancel,
        )
        .map_err(|error| inferred(QWEN3_ASR, &error))?;
        let text = self.text.decode(&recognised.text_ids, true).trim().to_owned();
        let language = match &self.language {
            Some((_, tag)) => Some(tag.clone()),
            None => recognised.language.as_deref().and_then(short_tag),
        };
        let units = qwen3_aligner::units(&text);
        if units.is_empty() || !language.as_deref().is_some_and(is_aligned) {
            return Ok(Heard {
                text,
                language,
                said: untimed(units),
            });
        }
        let aligner = |inputs: Vec<Input>| ai.run(QWEN3_ALIGNER, ALIGNER_FILE, inputs, cancel);
        let times = qwen3_aligner::align(&mel, frames, &units, &self.aligner, &aligner)
            .map_err(|error| inferred(QWEN3_ALIGNER, &error))?;
        if times.len() != units.len() {
            return Ok(Heard {
                text,
                language,
                said: untimed(units),
            });
        }
        let said = units
            .into_iter()
            .zip(times)
            .map(|(unit, at)| Said {
                text: unit.text,
                joined: unit.joined,
                at: Some(at),
            })
            .collect();
        Ok(Heard {
            text,
            language,
            said,
        })
    }
}

/// The pieces of `units`, none of them timed.
fn untimed(units: Vec<qwen3_aligner::Unit>) -> Vec<Said> {
    units
        .into_iter()
        .map(|unit| Said {
            text: unit.text,
            joined: unit.joined,
            at: None,
        })
        .collect()
}

/// The name that Qwen3's prompts give the language of `tag`, its region aside (`zh` → the prompt
/// of Chinese): the one whose short tag is it, or which is it.
fn prompt_name(prompt: &qwen3_asr::Prompt, tag: &str) -> Option<String> {
    let primary = primary(tag);
    prompt
        .languages
        .keys()
        .find(|name| {
            name.eq_ignore_ascii_case(tag)
                || qwen3_asr::tag_of(name).is_some_and(|found| found.eq_ignore_ascii_case(primary))
        })
        .cloned()
}

/// The short tag of the language that Qwen3 named (`Chinese` → `zh`), or the name itself where it
/// is a tag already (two or three letters); none where it is neither.
fn short_tag(name: &str) -> Option<String> {
    if let Some(tag) = qwen3_asr::tag_of(name) {
        return Some(tag.to_owned());
    }
    let tag = name.trim().to_ascii_lowercase();
    let is_tag = (2..=3).contains(&tag.len()) && tag.bytes().all(|byte| byte.is_ascii_lowercase());
    is_tag.then_some(tag)
}

/// Whisper large-v3 turbo (§8.4): a chunk's mel of 30 s encoded, its language detected (Auto) or
/// given, decoded with openai/whisper's fallback, its words timed by its cross-attentions; a chunk
/// that it takes for silence is heard as nothing.
struct WhisperEars {
    ai: Arc<Runtime>,
    vocabulary: Vocabulary,
    decoder: Stepper,
    /// The language asked: its token and its tag (one that Whisper has no token of is detected).
    language: Option<(u32, String)>,
}

impl WhisperEars {
    /// The recogniser of `language` (none: Auto): its vocabulary read, its decoder's stepper made.
    fn new(ai: &Arc<Runtime>, language: Option<&str>) -> Result<WhisperEars, JobFailure> {
        let words = data_file(ai, WHISPER, "vocab.json")?;
        let added = data_file(ai, WHISPER, "added_tokens.json")?;
        let vocabulary = Vocabulary::read(&words, None, Some(added.as_path()))
            .map_err(|error| inferred(WHISPER, &error))?;
        let decoder = ai
            .stepper(WHISPER, "decoder")
            .map_err(|error| inferred(WHISPER, &error))?;
        let language = language.and_then(|tag| {
            whisper::language_token(primary(tag), &vocabulary).map(|token| (token, tag.to_owned()))
        });
        Ok(WhisperEars {
            ai: Arc::clone(ai),
            vocabulary,
            decoder,
            language,
        })
    }
}

impl Recogniser for WhisperEars {
    fn recognise(&mut self, samples: &[f32], cancel: &Cancel) -> Result<Heard, JobFailure> {
        let failed = |error: InferError| inferred(WHISPER, &error);
        let (mel, _) = mel::whisper(samples, Some(whisper::FRAMES));
        let ai = &self.ai;
        let encoder = |inputs: Vec<Input>| ai.run(WHISPER, "encoder", inputs, cancel);
        let encoded = whisper::encode(&mel, &encoder).map_err(failed)?;
        let (token, tag) = if let Some((token, tag)) = &self.language {
            (*token, tag.clone())
        } else {
            self.decoder.reset();
            let (code, _) =
                whisper::detect_language(&encoded, &mut self.decoder, &self.vocabulary, cancel)
                    .map_err(failed)?;
            let token = whisper::language_token(&code, &self.vocabulary).ok_or_else(|| {
                JobFailure::new(
                    "model",
                    format!("Whisper found the language {code}, of which it has no token"),
                )
            })?;
            (token, code)
        };
        self.decoder.reset();
        let prompt = [SOT, token, TRANSCRIBING, NO_TIMESTAMPS];
        let decoded =
            whisper::decode(&encoded, &prompt, &mut self.decoder, cancel).map_err(failed)?;
        if decoded.no_speech > NO_SPEECH && decoded.avg_logprob < LOW_LOGPROB {
            return Ok(Heard {
                language: Some(tag),
                ..Heard::default()
            });
        }
        let text = self.vocabulary.decode(&decoded.tokens, true).trim().to_owned();
        let frames = samples
            .len()
            .div_ceil(ENCODED_SAMPLES)
            .min(ENCODED_FRAMES);
        self.decoder.reset();
        let timed = whisper::timings(
            &encoded,
            &decoded.tokens,
            frames,
            &mut self.decoder,
            &self.vocabulary,
            cancel,
        )
        .map_err(failed)?;
        let said = timed
            .into_iter()
            .map(|word| Said {
                text: word.text,
                joined: word.joined,
                at: Some((f64::from(word.start_s), f64::from(word.end_s))),
            })
            .collect();
        Ok(Heard {
            text,
            language: Some(tag),
            said,
        })
    }
}

/// The file `name` of `model` that does not run (its vocabulary, its configuration), checked.
fn data_file(ai: &Runtime, model: &str, name: &str) -> Result<PathBuf, JobFailure> {
    ai.data_file(model, name)
        .map_err(|error| inferred(model, &error))
}

/// Stop where the job is cancelled (`cancelled`) or asked to give way (`yielded`).
fn stop(work: &dyn Running) -> Result<(), JobFailure> {
    if work.stopped() {
        return Err(JobFailure::new("cancelled", "it was cancelled"));
    }
    if work.yields() {
        return Err(JobFailure::new(
            "yielded",
            "it gave way to the user, and goes on from where it stopped when it is asked again",
        ));
    }
    Ok(())
}

/// `samples` made `count` long: cut, or made longer with silence.
fn exact(mut samples: Vec<f32>, count: usize) -> Vec<f32> {
    samples.resize(count, 0.0);
    samples
}

/// How many blocks of 32 ms a sound of `length_us` has, the last of them in part.
fn blocks_of(length_us: i64) -> i64 {
    ceil_div(length_us.max(0), BLOCK_US)
}

/// How many samples of 16 kHz a sound of `length_us` has.
fn samples_of(length_us: i64) -> usize {
    usize::try_from(length_us.max(0).saturating_mul(2) / 125).unwrap_or(0)
}

/// The media time of sample `sample` of 16 kHz, in microseconds (62.5 a sample), rounded down.
fn us_of(sample: usize) -> i64 {
    i64::try_from(sample).map_or(i64::MAX, |sample| sample.saturating_mul(125) / 2)
}

/// `value` divided by `by` (above 0), rounded up, for a `value` of at least 0.
fn ceil_div(value: i64, by: i64) -> i64 {
    value / by + i64::from(value % by != 0)
}

/// `probability` as the byte that the `vad` series keeps of it: × 255, rounded.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a probability clamped to 0..1, times 255, is a byte"
)]
fn byte_of(probability: f32) -> u8 {
    (probability.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// `seconds` in whole microseconds, rounded; none where it is not a number.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a time within a chunk of 30 s, in microseconds"
)]
fn micros(seconds: f64) -> i64 {
    if seconds.is_finite() {
        (seconds * 1e6).round() as i64
    } else {
        0
    }
}

/// `part` of `whole`, a share of 0 to 1 (all of nothing).
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of samples and chunks, far below where an f64 loses one"
)]
fn fraction(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        part as f64 / whole as f64
    }
}

/// The seconds left of a recognition that took the time since `started` for `heard` samples, and
/// has `left` to go; none before it heard any.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of samples, far below where an f64 loses one"
)]
fn eta(started: Instant, heard: usize, left: usize) -> Option<f64> {
    (heard > 0).then(|| started.elapsed().as_secs_f64() / heard as f64 * left as f64)
}

/// A media of no sound, which has no speech (`no_speech`).
fn no_sound(id: &str) -> JobFailure {
    JobFailure::new("no_speech", format!("the media {id} has no sound"))
}

/// A media that is not in the project (`no_media`).
fn no_media(id: &str) -> JobFailure {
    JobFailure::new("no_media", format!("there is no media {id} in the project"))
}

/// A language that Qwen3-ASR has no prompt of (`language`).
fn unknown_language(tag: &str) -> JobFailure {
    JobFailure::new(
        "language",
        format!("Qwen3-ASR does not recognise the language {tag}"),
    )
}

/// The models that a job needs and are not installed (`model`, §7.1): `model` to download, and
/// what may stand in for it.
fn model_missing(model: &str, or: &[&str]) -> JobFailure {
    let mut result = json!({ "model": model });
    if !or.is_empty() {
        result["or"] = json!(or);
    }
    JobFailure {
        reason: "model",
        message: format!("the model {model} is not installed"),
        result: Some(result),
    }
}

/// What a run of `model` failed with: `cancelled`, or `model` with the model named.
fn inferred(model: &str, error: &InferError) -> JobFailure {
    let mut failure = JobFailure::new(error.reason(), error.to_string());
    if failure.reason == "model" {
        failure.result = Some(json!({ "model": model }));
    }
    failure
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

/// What a read or a write of the engine refused (the sound, the pixel store), as a job fails with
/// it.
fn faulted(fault: &Fault) -> JobFailure {
    JobFailure {
        reason: "failed",
        message: fault.message.clone(),
        result: fault.data.clone(),
    }
}

/// The name of a device class in the settings of a series.
fn device_name(device: Device) -> &'static str {
    match device {
        Device::Cpu => "cpu",
        Device::Gpu => "gpu",
    }
}

/// Whether `method` is one of this module's: `media.transcript` and `transcript.export`.
pub fn is_method(method: &str) -> bool {
    matches!(method, "media.transcript" | "transcript.export")
}

/// The params of `media.transcript`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    media: Id,
}

/// What `transcript.export` writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    /// Export Text: a line a sentence, with its timecode and its speaker.
    #[default]
    Text,
    /// Export Subtitles as `SubRip`.
    Srt,
    /// Export Subtitles as `WebVTT`.
    Vtt,
}

/// The params of `transcript.export` (§12.1).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    #[serde(default)]
    media: Option<Id>,
    #[serde(default)]
    timeline: Option<Id>,
    /// The tracks of the timeline whose clips' words are written: those of sound that are on
    /// where none are named.
    #[serde(default)]
    tracks: Option<Vec<Id>>,
    #[serde(default)]
    format: Format,
    #[serde(default = "yes")]
    speakers: bool,
    #[serde(default = "yes")]
    timecodes: bool,
    #[serde(default)]
    deleted: bool,
    #[serde(default)]
    max_line: Option<u32>,
    #[serde(default)]
    lines: Option<u8>,
    #[serde(default)]
    gap_frames: Option<u32>,
}

/// True, for what is on unless it is turned off.
fn yes() -> bool {
    true
}

/// `media.transcript` and `transcript.export` (§12.1).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let result = match method {
        "media.transcript" => {
            let asked: Named = rpc::params(method, r#"{"media": "m1"}"#, params)?;
            let project = crate::session::snapshot(engine).await;
            let pixels = Arc::clone(engine.pixels());
            blocking(move || {
                shown(&project, &asked.media, &|digest: &str| {
                    read_transcript(&pixels, digest)
                })
            })
            .await?
        }
        "transcript.export" => {
            let asked: Export = rpc::params(method, EXPORT_TAKES, params)?;
            let project = crate::session::snapshot(engine).await;
            let pixels = Arc::clone(engine.pixels());
            blocking(move || exported(&project, &asked, &loader(&pixels))).await?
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

/// What `media.transcript {media}` answers (§12.1): the transcript that the media names, read by
/// `read`, with its digest, and `stale` where it was made of another file than the media is now;
/// `null` where it names none.
///
/// # Errors
/// `-32602` `missing` where the media is not in the project; what `read` refused.
fn shown(
    project: &Project,
    id: &str,
    read: &dyn Fn(&str) -> Result<Transcript, Fault>,
) -> Result<Value, Fault> {
    let media = media_in(project, id).ok_or_else(|| missing_media(id))?;
    let Some(reference) = &media.ai.transcript else {
        return Ok(json!({"media": id, "transcript": null}));
    };
    let transcript = read(&reference.digest)?;
    let mut answer = json!({
        "media": id,
        "transcript": written(&transcript),
        "digest": reference.digest,
    });
    if reference.of != media.identity.digest {
        answer["stale"] = json!(true);
    }
    Ok(answer)
}

/// The transcript `digest` of the pixel store `pixels`.
///
/// # Errors
/// What the store refused; `-32002` `analysis` where the analysis is not a transcript of this
/// version.
fn read_transcript(pixels: &Store, digest: &str) -> Result<Transcript, Fault> {
    let transcript: Transcript = analyses::get(pixels, digest)?;
    if transcript.version != TRANSCRIPT_VERSION || transcript.kind != "transcript" {
        return Err(Fault::new(
            rpc::CANNOT_READ,
            format!("the analysis {digest} is not a transcript of version {TRANSCRIPT_VERSION}"),
        )
        .with_data(json!({"reason": "analysis", "digest": digest})));
    }
    Ok(transcript)
}

/// What reads the transcript that a media names from `pixels`, each read once: none where the
/// media names none or it cannot be read.
fn loader(pixels: &Store) -> impl Fn(&Media) -> Option<Arc<Transcript>> + '_ {
    let read: RefCell<HashMap<String, Option<Arc<Transcript>>>> = RefCell::new(HashMap::new());
    move |media: &Media| {
        let digest = &media.ai.transcript.as_ref()?.digest;
        if let Some(found) = read.borrow().get(digest) {
            return found.clone();
        }
        let found = read_transcript(pixels, digest).ok().map(Arc::new);
        read.borrow_mut().insert(digest.clone(), found.clone());
        found
    }
}

/// The words of what is exported, in its order, and what they are written with: the rate of
/// their frames, the timecode of their frame 0, and the sentence of each word of each media's
/// transcript, by the media's id.
struct Spoken {
    words: Vec<TimedWord>,
    rate: Rate,
    start: Timecode,
    sentences: HashMap<Id, Vec<u32>>,
}

impl Spoken {
    /// The sentence of its media's transcript that `word` is of.
    fn sentence(&self, word: &TimedWord) -> Option<u32> {
        let index = usize::try_from(word.word).ok()?;
        self.sentences.get(&word.media)?.get(index).copied()
    }
}

/// What `transcript.export` answers (§12.1): `{"text"}`, the words of a media (its transcript, in
/// frames of its rate from its start) or of a timeline (its clips' words, by
/// `textcut::timeline_words`, in frames of the timeline), written as text, SRT or `WebVTT`.
///
/// # Errors
/// `-32602` where it names neither a media nor a timeline, or both (`subject`), names what is not
/// in the project (`missing`), a media without a transcript (`no_transcript`), or subtitle
/// settings out of their bounds (`out_of_range`).
fn exported(
    project: &Project,
    asked: &Export,
    load: &dyn Fn(&Media) -> Option<Arc<Transcript>>,
) -> Result<Value, Fault> {
    let spoken = match (&asked.media, &asked.timeline) {
        (Some(media), None) if asked.tracks.is_none() => media_spoken(project, media, load)?,
        (None, Some(timeline)) => {
            timeline_spoken(project, timeline, asked.tracks.as_deref(), load)?
        }
        _ => {
            return Err(Fault::params(format!(
                "transcript.export names one of these: {EXPORT_TAKES}"
            ))
            .with_data(json!({"reason": "subject"})))
        }
    };
    let text = match asked.format {
        Format::Text => {
            let shown = Shown {
                speakers: asked.speakers,
                timecodes: asked.timecodes,
                deleted: asked.deleted,
            };
            text_of(&spoken, &names_of(project), shown)
        }
        Format::Srt | Format::Vtt => {
            let settings = settings_of(project, asked)?;
            subtitles_of(spoken, &settings, asked.format)
        }
    };
    Ok(json!({ "text": text }))
}

/// The words of the transcript of media `id`, in frames of its rate from its start.
fn media_spoken(
    project: &Project,
    id: &str,
    load: &dyn Fn(&Media) -> Option<Arc<Transcript>>,
) -> Result<Spoken, Fault> {
    let media = media_in(project, id).ok_or_else(|| missing_media(id))?;
    let transcript = load(media).ok_or_else(|| no_transcript(id))?;
    let rate = rate_of(project, media);
    let mut sentences = HashMap::new();
    sentences.insert(media.id.clone(), sentences_of_words(&transcript));
    Ok(Spoken {
        words: media_words(media, &transcript, rate),
        rate,
        start: media.facts.timecode.unwrap_or(Timecode::ZERO),
        sentences,
    })
}

/// The words of the clips of timeline `id` (of `tracks`, else those of sound that are on), in
/// frames of the timeline from its start.
fn timeline_spoken(
    project: &Project,
    id: &str,
    tracks: Option<&[Id]>,
    load: &dyn Fn(&Media) -> Option<Arc<Transcript>>,
) -> Result<Spoken, Fault> {
    let timeline = project
        .timelines
        .iter()
        .find(|timeline| timeline.id == id)
        .ok_or_else(|| missing_timeline(id))?;
    let (words, _pending) = textcut::timeline_words(project, timeline, tracks, None, load);
    let mut sentences: HashMap<Id, Vec<u32>> = HashMap::new();
    for word in &words {
        if let Entry::Vacant(slot) = sentences.entry(word.media.clone()) {
            if let Some(transcript) = media_in(project, &word.media).and_then(load) {
                slot.insert(sentences_of_words(&transcript));
            }
        }
    }
    Ok(Spoken {
        words,
        rate: timeline.rate,
        start: timeline.start_timecode,
        sentences,
    })
}

/// The words of `transcript` of `media` as words of a timeline in frames of `rate` from the
/// media's start: each from the frame that its start falls in to the first that begins at or
/// after its end (a frame at least).
fn media_words(media: &Media, transcript: &Transcript, rate: Rate) -> Vec<TimedWord> {
    (0_u32..)
        .zip(&transcript.words)
        .map(|(index, word)| {
            let from = frame_at(word.start_us, rate);
            TimedWord {
                clip: String::new(),
                track: String::new(),
                media: media.id.clone(),
                word: index,
                from,
                to: frame_after(word.end_us, rate).max(from + 1),
                text: word.text.clone(),
                joined: word.joined,
                silence: word.silence,
                deleted: word.deleted,
                speaker: word.speaker.clone(),
            }
        })
        .collect()
}

/// The sentence of each word of `transcript`.
fn sentences_of_words(transcript: &Transcript) -> Vec<u32> {
    let mut of = vec![0_u32; transcript.words.len()];
    for (sentence, [first, end]) in (0_u32..).zip(&transcript.sentences) {
        for word in *first..*end {
            if let Some(slot) = usize::try_from(word).ok().and_then(|word| of.get_mut(word)) {
                *slot = sentence;
            }
        }
    }
    of
}

/// The frame of `rate` that media time `us` falls in.
fn frame_at(us: i64, rate: Rate) -> i64 {
    let (ticks, per) = frame_ticks(us, rate);
    i64::try_from(ticks.div_euclid(per)).unwrap_or(i64::MAX)
}

/// The first frame of `rate` that begins at or after media time `us`.
fn frame_after(us: i64, rate: Rate) -> i64 {
    let (ticks, per) = frame_ticks(us, rate);
    let frames = ticks.div_euclid(per) + i128::from(ticks.rem_euclid(per) != 0);
    i64::try_from(frames).unwrap_or(i64::MAX)
}

/// Media time `us` and a frame of `rate`, both in ticks of a microsecond times `rate.num`.
fn frame_ticks(us: i64, rate: Rate) -> (i128, i128) {
    (
        i128::from(us) * i128::from(rate.num.max(1)),
        i128::from(rate.den.max(1)) * 1_000_000,
    )
}

/// The rate that the frames of `media` are counted at, for its timecodes and subtitles: its
/// picture's; for sound alone, that of the project's first timeline, else 24 frames a second.
fn rate_of(project: &Project, media: &Media) -> Rate {
    media
        .facts
        .video
        .as_ref()
        .map(|video| video.rate)
        .or_else(|| project.timelines.first().map(|timeline| timeline.rate))
        .unwrap_or(Rate { num: 24, den: 1 })
}

/// How Export Text writes words: with the name of their speaker, with the timecode of each line,
/// and with the words struck out.
#[derive(Clone, Copy, Debug)]
struct Shown {
    speakers: bool,
    timecodes: bool,
    deleted: bool,
}

/// What the words of a line of text share: the clip and the media that they are of, their
/// sentence, and their speaker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key<'a> {
    clip: &'a str,
    media: &'a str,
    sentence: Option<u32>,
    speaker: Option<&'a str>,
}

/// A line of Export Text being made: what its words share, the frame of its first, its text.
struct Line<'a> {
    key: Key<'a>,
    frame: i64,
    text: String,
}

/// The text of `spoken` as Export Text writes it (p. 862): a line for each run of the words of one
/// sentence of one clip said by one speaker, `[HH:MM:SS:FF] Speaker: text`, the timecode that of
/// its first word (from the start of the media or of the timeline), the speaker by its name or as
/// "Speaker N" by its place among the project's (`names`); silences left out, and words struck
/// out unless `shown.deleted`. Each line ends with a line feed.
fn text_of(spoken: &Spoken, names: &HashMap<&str, String>, shown: Shown) -> String {
    let mut text = String::new();
    let mut open: Option<Line<'_>> = None;
    for word in spoken
        .words
        .iter()
        .filter(|word| !word.silence && (shown.deleted || !word.deleted))
    {
        let key = Key {
            clip: &word.clip,
            media: &word.media,
            sentence: spoken.sentence(word),
            speaker: word.speaker.as_deref(),
        };
        if let Some(line) = open.as_mut().filter(|line| line.key == key) {
            if !word.joined {
                line.text.push(' ');
            }
            line.text.push_str(&word.text);
            continue;
        }
        if let Some(line) = open.take() {
            write_line(&mut text, &line, spoken, names, shown);
        }
        open = Some(Line {
            key,
            frame: word.from,
            text: word.text.clone(),
        });
    }
    if let Some(line) = open {
        write_line(&mut text, &line, spoken, names, shown);
    }
    text
}

/// `line` written at the end of `text`.
fn write_line(
    text: &mut String,
    line: &Line<'_>,
    spoken: &Spoken,
    names: &HashMap<&str, String>,
    shown: Shown,
) {
    if line.text.is_empty() {
        return;
    }
    if shown.timecodes {
        let timecode = spoken.start.after(line.frame, spoken.rate).text(spoken.rate);
        write!(text, "[{timecode}] ").expect("writing a String");
    }
    if let Some(speaker) = line.key.speaker.filter(|_| shown.speakers) {
        let name = names.get(speaker).map_or(speaker, String::as_str);
        write!(text, "{name}: ").expect("writing a String");
    }
    text.push_str(&line.text);
    text.push('\n');
}

/// The names that Export Text gives the speakers of `project`, by their ids: each its name, or
/// "Speaker N" by its place where it has none.
fn names_of(project: &Project) -> HashMap<&str, String> {
    (1_usize..)
        .zip(&project.ai.speakers)
        .map(|(place, speaker)| {
            let name = if speaker.name.is_empty() {
                format!("Speaker {place}")
            } else {
                speaker.name.clone()
            };
            (speaker.id.as_str(), name)
        })
        .collect()
}

/// The subtitle settings of an export of subtitles: the project's, with the `max_line`, `lines`
/// and `gap_frames` that `asked` gives.
///
/// # Errors
/// `-32602` `out_of_range` where they are not within their bounds (§3.8).
fn settings_of(project: &Project, asked: &Export) -> Result<SubtitleSettings, Fault> {
    let base = &project.ai.subtitles;
    let settings = SubtitleSettings {
        max_line: asked.max_line.unwrap_or(base.max_line),
        lines: asked.lines.unwrap_or(base.lines),
        gap_frames: asked.gap_frames.unwrap_or(base.gap_frames),
        ..base.clone()
    };
    let fits = (1..=200).contains(&settings.max_line)
        && (1..=2).contains(&settings.lines)
        && settings.gap_frames <= 100;
    if fits {
        Ok(settings)
    } else {
        Err(Fault::params(
            "max_line is 1 to 200 characters, lines 1 or 2, and gap_frames 0 to 100",
        )
        .with_data(json!({"reason": "out_of_range", "what": "subtitle_settings"})))
    }
}

/// The words of `spoken` (those struck out and the silences left out) broken into subtitles by
/// `captions::break_cues` with `settings`, in frames of its rate from its frame 0, written as SRT
/// or `WebVTT` by `crate::srt`'s writers.
fn subtitles_of(spoken: Spoken, settings: &SubtitleSettings, format: Format) -> String {
    let rate = spoken.rate;
    let words: Vec<TimedWord> = spoken
        .words
        .into_iter()
        .filter(|word| !word.deleted && !word.silence)
        .collect();
    let broken = captions::break_cues(&words, settings, rate, &[]);
    written_subtitles(&broken, rate, format)
}

/// `broken`, subtitles in frames of `rate` from frame 0, written as SRT or `WebVTT`: as a track of
/// subtitles of a timeline of that rate, by the writers of an export's subtitles, its whole length
/// from its frame 0.
fn written_subtitles(broken: &[Broken], rate: Rate, format: Format) -> String {
    const TRACK: &str = "S1";
    let mut track = Track::new(TRACK, TrackKind::Subtitle);
    track.cues = (1_usize..)
        .zip(broken)
        .map(|(number, cue)| Cue {
            id: format!("q{number}"),
            start: cue.start,
            length: cue.length,
            text: cue.text.clone(),
            words: Vec::new(),
        })
        .collect();
    let mut timeline = Timeline::new("transcript", "Transcript", rate);
    timeline.tracks = columbina_model::shared::shared([track]);
    let chosen = [TRACK.to_owned()];
    let path = Path::new("transcript.srt");
    let files = if format == Format::Vtt {
        crate::srt::vtt_files(&timeline, &chosen, path, 0..i64::MAX)
    } else {
        crate::srt::files(&timeline, &chosen, path, 0..i64::MAX)
    };
    files
        .into_iter()
        .next()
        .map(|(_, text)| text)
        .unwrap_or_default()
}

/// A media that is not in the project (`-32602`, `missing`).
fn missing_media(id: &str) -> Fault {
    Fault::params(format!("there is no media {id} in the project"))
        .with_data(json!({"reason": "missing", "media": id}))
}

/// A timeline that is not in the project (`-32602`, `missing`).
fn missing_timeline(id: &str) -> Fault {
    Fault::params(format!("there is no timeline {id} in the project"))
        .with_data(json!({"reason": "missing", "timeline": id}))
}

/// A media that has no transcript to export (`-32602`, `no_transcript`).
fn no_transcript(id: &str) -> Fault {
    Fault::params(format!("the media {id} has no transcript"))
        .with_data(json!({"reason": "no_transcript", "media": id}))
}

/// `work` on a blocking thread of the runtime: what reads the pixel store and writes what is
/// exported.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}
