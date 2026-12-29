//! What the Media Pool finds and sorts media by, made by the engine (video spec §13.3–§13.5, D22,
//! D23): smart bins and the automatic collections, the class of media's sound, and its beats.
//!
//! - **Smart bins** are the rules of `Project.ai.smart_bins`, each media tested by
//!   `clavilux_model::smart_bin::matches`; their members are worked out when they are asked
//!   for (`smart_bins.members`, and `media.list {smart_bin}` through [`members_of`]), never
//!   stored. A bin whose rules test a transcript is given the text of each media's transcript
//!   (its words not struck out, its silences left out), read from the pixel store and kept by its
//!   digest, which never names another text: [`TEXTS_MOST`] bytes of texts at most, all let go
//!   once more would be kept. The automatic collections that `Project.ai.auto_bins` turns on
//!   are one per named person (`people:<id>`, even of no media), one per category of sound that
//!   some media holds (`sound:<category>`) and one per label of sound held (`sound_label:<label>`,
//!   p. 415: "Each Category and Subcategory found … automatically creates Smart Bins").
//! - **`classify_sound {media: [ids]}`** reads each media's sound at 16 kHz, the mean of its
//!   channels, in the windows of `YAMNet` (0.975 s every 0.48 s, a last one of what no window
//!   held, filled with silence). A window whose RMS is below −60 dB of full scale is silent, and
//!   is never given to the model. Media is `silence` where at least 90 % of its windows are
//!   silent; else, of its other windows, `dialogue` where speech is the class that `YAMNet`
//!   scores highest in at least 40 %, else `music` where music is, else `effect`; media of no
//!   window (no sound) is `uncategorized`. Its labels, of dialogue, music and effect only, are the
//!   names of the classes of the five highest mean scores of at least 0.1 over its windows that
//!   are not silent, highest first. Without `YAMNet` only `silence` or `uncategorized` is told
//!   (`level/1`). A class set by hand (`manual`, the pool's Sound column) is kept as it was
//!   given: Clear Classification takes it away first. Media whose sound cannot be read (offline)
//!   is passed over and named in the result's `unread`; a job none of whose media can be read
//!   fails. The classes are committed as `set_media_ai {sound}` of each media whose class
//!   changed, one step, once each media is still the file and of the class that the job read.
//! - **`beats {media}`** reads the sound at 22 050 Hz, the mean of its channels, and finds its
//!   beats by Beat This where it is installed (its spectrogram, logits and peaks, in parts of ten
//!   minutes that share twenty seconds, so that a long recording is never held whole:
//!   `clavilux_ai::sound::beats::parts`), else by the DSP of `clavilux_ai::sound::beats`,
//!   which tells no downbeats. The tempo is 60 over the median interval, each measured over eight
//!   beats; the meter the median count of beats from one downbeat to the next where it is 3 or
//!   4, else 0. The `Beats` analysis is put in the pixel store and committed as
//!   `set_media_ai {beats}`, one step; `media.beats {media}` answers it.
//!
//! Neither job is ever the engine's own, and neither makes a series: their results are the
//! project's own (§7.6, §6.3).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use clavilux_ai::sound::beats as pulse;
use clavilux_infer::audio::mel;
use clavilux_infer::models::sound::{beat_this, yamnet};
use clavilux_infer::models::Run;
use clavilux_infer::{Cancel, InferError, Input, Runtime};
use clavilux_model::beats::{Beats, BeatsRef, BEATS_VERSION, LEAST_BPM, MOST_BPM};
use clavilux_model::project::{Id, Media, Project};
use clavilux_model::smart_bin::{self, RuleField, SmartBin};
use clavilux_model::sound_class::{SoundCategory, SoundClass, LONGEST_LABEL, MANUAL, MOST_LABELS};
use clavilux_model::transcript::Transcript;
use clavilux_pixels::{Digest, Store};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::Sound;
use crate::video_ai::store::SeriesId;
use crate::video_ai::VideoParts;

/// `YAMNet`, the model of the classes of sound, its file that runs and the names of its classes
/// (video spec §8.2).
const YAMNET: &str = "yamnet";
const YAMNET_FILE: &str = "yamnet.onnx";
const YAMNET_CLASSES: &str = "yamnet_class_map.csv";

/// Beat This, the model of beats, its file that runs and the filter bank of its spectrogram.
const BEAT_THIS: &str = "beat_this";
const BEAT_THIS_FILE: &str = "beat_this.onnx";
const BEAT_THIS_FILTERS: &str = "mel-filterbank.bin";

/// The bins and the mel bands of that filter bank, as its file holds them (513 × 128 floats).
const FILTER_BINS: usize = 513;
const FILTER_BANDS: usize = 128;

/// What told a class or found beats, as `SoundClass.model` and `BeatsRef.model` write it.
const BY_YAMNET: &str = "yamnet/1";
const BY_LEVEL: &str = "level/1";
const BY_BEAT_THIS: &str = "beat_this/1";
const BY_DSP: &str = "dsp/1";

/// The rate that the class of sound is told at (`YAMNet`'s).
const CLASS_RATE: u32 = 16_000;

/// A window whose RMS is below this share of full scale (−60 dB) is silent.
const SILENT_RMS: f32 = 0.001;

/// The least mean score of a label.
const LABEL_LEAST: f64 = 0.1;

/// The sound read at a time (30 s).
const BLOCK_US: i64 = 30_000_000;

/// The most channels that the sound of media is read in, as the engine's sound has them: the
/// channels of a file of more are mixed into these as it is read.
const MOST_CHANNELS: u16 = 24;

/// The parts that Beat This is run on, and what each shares with the next.
const PART_US: i64 = 600_000_000;
const SHARED_US: i64 = 20_000_000;

/// The most bytes of the texts of transcripts kept for the smart bins.
const TEXTS_MOST: usize = 64 << 20;

/// The stages of the jobs, as the page has words for them: reading the sound, running the model,
/// writing the result.
const READING: &str = "reading_sound";
const RUNNING: &str = "running_model";
const WRITING: &str = "writing";

/// The categories of sound, in the order that their collections are told.
const CATEGORIES: [SoundCategory; 5] = [
    SoundCategory::Dialogue,
    SoundCategory::Effect,
    SoundCategory::Music,
    SoundCategory::Silence,
    SoundCategory::Uncategorized,
];

/// What a job of this file is asked: its fields as `video.job` gives them, its kind among them.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Asked {
    ClassifySound { media: Vec<Id> },
    Beats { media: Id },
}

/// `classify_sound {media: [ids]}` (see the head of this module). Media whose sound cannot be
/// read (a file that is offline) is passed over, its class kept as it was, and named in the
/// result's `unread`.
///
/// # Errors
/// The params are not of the job (`job_fields`); a media is not in the project (`no_media`); the
/// sound of none of the media can be read (`failed`); `YAMNet` failed (`model`); the job was
/// cancelled (`cancelled`).
pub fn run_classify_sound(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let Asked::ClassifySound { media } = asked(params)? else {
        return Err(fields(
            "the job classify_sound names its media: {\"media\": [ids]}",
        ));
    };
    let project = context.parts.state.blocking_lock().snapshot();
    let chosen = chosen(&project, &media)?;
    let classifier = Classifier::of(&context.parts.ai)?;
    let mut told = Vec::with_capacity(chosen.len());
    let mut unread: Vec<(Id, JobFailure)> = Vec::new();
    for (at, one) in chosen.iter().enumerate() {
        let class = if let Some(manual) = kept(one) {
            manual
        } else {
            match classify(context, &classifier, one, at, chosen.len()) {
                Ok(class) => class,
                Err(failure) if failure.reason == UNREAD => {
                    unread.push((one.id.clone(), failure));
                    continue;
                }
                Err(failure) => return Err(failure),
            }
        };
        told.push(Told {
            media: one.id.clone(),
            identity: one.identity.digest.clone(),
            before: one.ai.sound.clone(),
            class,
        });
    }
    if told.is_empty() {
        if let Some((_, failure)) = unread.into_iter().next() {
            return Err(failure);
        }
        return Err(fields("the job names no media"));
    }
    (context.progress)(progress(WRITING, 1.0));
    let unread: Vec<Id> = unread.into_iter().map(|(id, _)| id).collect();
    let latest = context.parts.state.blocking_lock().snapshot();
    let mut skipped = Vec::new();
    told.retain(|entry| {
        let valid = latest.media.iter().any(|m| {
            m.id == entry.media && m.identity.digest == entry.identity && m.ai.sound == entry.before
        });
        if !valid {
            skipped.push(entry.media.clone());
        }
        valid
    });
    if told.is_empty() {
        return Err(JobFailure::new(
            "stale",
            "all analysed sources or labels changed",
        ));
    }
    let mut outcome = classified(told, &unread);
    if !skipped.is_empty() {
        outcome.result["skipped"] = json!(skipped);
    }
    Ok(outcome)
}

/// `beats {media}` (see the head of this module).
///
/// # Errors
/// The params are not of the job (`job_fields`); the media is not in the project (`no_media`); it
/// has no sound, or no beats were found in it (`no_beats`); its sound cannot be read or the
/// analysis stored (`failed`); Beat This failed (`model`); the job was cancelled (`cancelled`).
pub fn run_beats(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let Asked::Beats { media } = asked(params)? else {
        return Err(fields("the job beats names its media: {\"media\": id}"));
    };
    let project = context.parts.state.blocking_lock().snapshot();
    let found = media_of(&project, &media)?;
    let Some(mut heard) = Heard::open(found, pulse::RATE)? else {
        return Err(no_beats(&media, "it has no sound"));
    };
    let (seconds, downbeats, model, confidence) = if installed(&context.parts.ai, BEAT_THIS) {
        let (seconds, downbeats) = by_model(context, &mut heard)?;
        (seconds, downbeats, BY_BEAT_THIS, None)
    } else {
        let (beats, confidence) = by_dsp(context, &mut heard)?;
        (beats, Vec::new(), BY_DSP, Some(confidence))
    };
    let Some(bpm) = pulse::tempo(&seconds) else {
        return Err(no_beats(&media, "none were found in its sound"));
    };
    (context.progress)(progress(WRITING, 0.0));
    let analysis = Beats {
        version: BEATS_VERSION,
        kind: "beats".to_owned(),
        media: found.identity.digest.clone(),
        beats_us: seconds.iter().map(|time| micros(*time)).collect(),
        downbeats: downbeats
            .iter()
            .filter_map(|beat| u32::try_from(*beat).ok())
            .collect(),
    };
    let beats = BeatsRef {
        digest: stored(&context.parts.pixels, &analysis)?,
        bpm: bpm.clamp(LEAST_BPM, MOST_BPM),
        meter: pulse::meter(&downbeats),
        model: model.to_owned(),
    };
    (context.progress)(progress(WRITING, 1.0));
    let mut result =
        json!({"bpm": beats.bpm, "meter": beats.meter, "beats": seconds.len(), "model": model});
    if let Some(peak) = confidence {
        result["confidence"] = json!(peak);
        if peak < 0.1 {
            result["reason"] = json!("weak_beat");
        }
    }
    let change = json!({"op": "set_media_ai", "id": found.id, "beats": beats});
    let (id, identity) = (found.id.clone(), found.identity.digest.clone());
    Ok(JobOutcome {
        changes: vec![change],
        check: Box::new(move |project: &Project| {
            project
                .media
                .iter()
                .any(|media| media.id == id && media.identity.digest == identity)
        }),
        result,
        unrecorded: false,
    })
}

/// The lane of a job of this file: the processor's, where `YAMNet`, Beat This (models of the
/// processor only, §8.2) and the DSP run.
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The series that a job of this file makes: none, its results being the project's own.
///
/// # Errors
/// Never: the signature is that of every file of kinds (§7.9).
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of every file of kinds (§7.9), which video.series asks by the kind"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// Whether `method` is one of this file's: `smart_bins.members` and `media.beats`.
pub fn is_method(method: &str) -> bool {
    matches!(method, "smart_bins.members" | "media.beats")
}

/// The params of `media.beats`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Of {
    media: Id,
}

/// `smart_bins.members {}` and `media.beats {media}`, worked out on a thread of their own (the
/// transcripts that smart bins test and the beats are read from the pixel store there).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let answer = match method {
        "smart_bins.members" => {
            rpc::no_params(method, params)?;
            let project = crate::session::snapshot(engine).await;
            let pixels = Arc::clone(engine.pixels());
            blocking(move || {
                let texts = texts_of(&project, &pixels, &project.ai.smart_bins);
                Ok(members(&project, &texts))
            })
            .await?
        }
        "media.beats" => {
            let asked: Of = rpc::params(method, r#"{"media": "m1"}"#, params)?;
            let project = crate::session::snapshot(engine).await;
            let pixels = Arc::clone(engine.pixels());
            blocking(move || beats_of(&project, &pixels, &asked.media)).await?
        }
        _ => {
            let fault = Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            );
            return Err(fault.into());
        }
    };
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// The ids of the media that the smart bin or the automatic collection `id` holds: what
/// `media.list {smart_bin}` lists (`session/overview.rs`), worked out on a thread of its own.
///
/// # Errors
/// There is no such smart bin in the project, nor such an automatic collection now (`-32602`,
/// `missing`).
pub(crate) async fn members_of(
    project: Arc<Project>,
    pixels: Arc<Store>,
    id: String,
) -> Result<BTreeSet<String>, Fault> {
    blocking(move || {
        collection(&project, &pixels, &id).ok_or_else(|| {
            Fault::params(format!(
                "there is no smart bin or collection {id} in the project"
            ))
            .with_data(json!({"reason": "missing", "smart_bin": id}))
        })
    })
    .await
}

/// Run `work` on a thread of its own, where it may read files.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

// ---- Smart bins and collections ----

/// The texts of the transcripts that smart bins test, by the digest of each.
type Texts = HashMap<String, Arc<str>>;

/// An automatic collection: its id, its name, and its media in the order of the project.
struct Collection<'a> {
    id: String,
    name: String,
    media: Vec<&'a str>,
}

/// What `smart_bins.members` answers: every smart bin with its media, in the order of the
/// project's list, and every automatic collection that the project turns on.
fn members(project: &Project, texts: &Texts) -> Value {
    let bins: Vec<Value> = project
        .ai
        .smart_bins
        .iter()
        .map(|bin| json!({"id": bin.id, "media": of_bin(project, bin, texts)}))
        .collect();
    let auto: Vec<Value> = automatic(project)
        .into_iter()
        .map(|found| json!({"id": found.id, "name": found.name, "media": found.media}))
        .collect();
    json!({"bins": bins, "auto": auto})
}

/// The ids of the media of `bin`, in the order of the project.
fn of_bin<'a>(project: &'a Project, bin: &SmartBin, texts: &Texts) -> Vec<&'a str> {
    project
        .media
        .iter()
        .filter(|media| smart_bin::matches(project, bin, media, text_of(media, texts)))
        .map(|media| media.id.as_str())
        .collect()
}

/// The text of the transcript of `media` that smart bins test, where it was read.
fn text_of<'a>(media: &Media, texts: &'a Texts) -> Option<&'a str> {
    let transcript = media.ai.transcript.as_ref()?;
    texts.get(&transcript.digest).map(AsRef::as_ref)
}

/// The automatic collections of the project: of each named person, where `auto_bins.people`;
/// of each category of sound and each label held, where `auto_bins.sound`. A person's collection
/// is told even of no media; a category or a label only where some media holds it.
fn automatic(project: &Project) -> Vec<Collection<'_>> {
    let mut found = Vec::new();
    let auto = project.ai.auto_bins;
    if auto.people {
        for person in project.ai.people.iter().filter(|one| !one.name.is_empty()) {
            let media = project
                .media
                .iter()
                .filter(|media| media.ai.people.contains(&person.id))
                .map(|media| media.id.as_str())
                .collect();
            found.push(Collection {
                id: format!("people:{}", person.id),
                name: person.name.clone(),
                media,
            });
        }
    }
    if auto.sound {
        for category in CATEGORIES {
            let media: Vec<&str> = project
                .media
                .iter()
                .filter(|media| {
                    media
                        .ai
                        .sound
                        .as_ref()
                        .is_some_and(|sound| sound.category == category)
                })
                .map(|media| media.id.as_str())
                .collect();
            if !media.is_empty() {
                found.push(Collection {
                    id: format!("sound:{}", category_id(category)),
                    name: category_name(category).to_owned(),
                    media,
                });
            }
        }
        let mut labels: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for media in &project.media {
            for label in media.ai.sound.iter().flat_map(|sound| &sound.labels) {
                let held = labels.entry(label.as_str()).or_default();
                if held.last() != Some(&media.id.as_str()) {
                    held.push(media.id.as_str());
                }
            }
        }
        found.extend(labels.into_iter().map(|(label, media)| Collection {
            id: format!("sound_label:{label}"),
            name: label.to_owned(),
            media,
        }));
    }
    found
}

/// The ids of the media of the smart bin, or else of the automatic collection, `id`; none where
/// the project has neither. Only the transcripts that the bin tests are read.
fn collection(project: &Project, pixels: &Store, id: &str) -> Option<BTreeSet<String>> {
    if let Some(bin) = project.ai.smart_bins.iter().find(|bin| bin.id == id) {
        let texts = texts_of(project, pixels, std::slice::from_ref(bin));
        let media = of_bin(project, bin, &texts);
        return Some(media.into_iter().map(str::to_owned).collect());
    }
    automatic(project)
        .into_iter()
        .find(|found| found.id == id)
        .map(|found| found.media.into_iter().map(str::to_owned).collect())
}

/// The id of a category, as the project writes it.
fn category_id(category: SoundCategory) -> &'static str {
    match category {
        SoundCategory::Dialogue => "dialogue",
        SoundCategory::Effect => "effect",
        SoundCategory::Music => "music",
        SoundCategory::Silence => "silence",
        SoundCategory::Uncategorized => "uncategorized",
    }
}

/// The name of a category, as the manual names it (p. 413).
fn category_name(category: SoundCategory) -> &'static str {
    match category {
        SoundCategory::Dialogue => "Dialogue",
        SoundCategory::Effect => "Effect",
        SoundCategory::Music => "Music",
        SoundCategory::Silence => "Silence",
        SoundCategory::Uncategorized => "Uncategorized",
    }
}

/// The texts of the transcripts of the media of the project, by their digests, where one of
/// `bins` tests a transcript; none where none does (nothing is read then). A transcript that
/// cannot be read gives no text: a rule of it fails.
fn texts_of(project: &Project, pixels: &Store, bins: &[SmartBin]) -> Texts {
    let mut texts = Texts::new();
    let wanted = bins
        .iter()
        .flat_map(|bin| &bin.rules)
        .any(|rule| rule.field == RuleField::Transcript);
    if !wanted {
        return texts;
    }
    for media in &project.media {
        let Some(transcript) = &media.ai.transcript else {
            continue;
        };
        if texts.contains_key(&transcript.digest) {
            continue;
        }
        if let Some(text) = transcript_text(pixels, &transcript.digest) {
            texts.insert(transcript.digest.clone(), text);
        }
    }
    texts
}

/// The texts of transcripts read, by digest, and how many bytes they hold.
#[derive(Default)]
struct Kept {
    texts: HashMap<String, Arc<str>>,
    bytes: usize,
}

impl Kept {
    /// Keep `text` of `digest`, all that was kept let go first where it would hold more than
    /// [`TEXTS_MOST`] bytes.
    fn keep(&mut self, digest: &str, text: &Arc<str>) {
        if self.bytes + text.len() > TEXTS_MOST {
            self.texts.clear();
            self.bytes = 0;
        }
        self.bytes += text.len();
        self.texts.insert(digest.to_owned(), Arc::clone(text));
    }
}

/// The text of the transcript `digest` as a smart bin tests it (its words not struck out, its
/// silences left out), kept once it is read; none where it cannot be read. What is kept is of
/// every engine of the process: a digest names one transcript wherever it is.
fn transcript_text(pixels: &Store, digest: &str) -> Option<Arc<str>> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let kept = KEPT.get_or_init(Mutex::default);
    if let Some(text) = lock(kept).texts.get(digest) {
        return Some(Arc::clone(text));
    }
    let bytes = pixels.analysis(&Digest::parse(digest)?).ok()?;
    let transcript = Transcript::from_bytes(&bytes).ok()?;
    let text: Arc<str> = Arc::from(transcript.text(false, false));
    lock(kept).keep(digest, &text);
    Some(text)
}

/// The lock of `mutex`, taken also where a thread that held it panicked: what it guards is
/// whole at every step.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- Beats of media, as media.beats answers them ----

/// What `media.beats {media}` answers: the times of the beats of the media, its downbeats (indices
/// of the beats), its tempo and its meter.
///
/// # Errors
/// There is no such media (`-32602`, `missing`), it has no beats (`-32602`, `no_beats`), or its
/// analysis cannot be read (`-32002`, `beats`).
fn beats_of(project: &Project, pixels: &Store, id: &str) -> Result<Value, Fault> {
    let media = project
        .media
        .iter()
        .find(|media| media.id == id)
        .ok_or_else(|| {
            Fault::params(format!("there is no media {id} in the project"))
                .with_data(json!({"reason": "missing", "media": id}))
        })?;
    let Some(found) = &media.ai.beats else {
        return Err(
            Fault::params(format!("media {id} has no beats: the job beats finds them"))
                .with_data(json!({"reason": "no_beats", "media": id})),
        );
    };
    let analysis = read_beats(pixels, &found.digest)?;
    Ok(json!({
        "beats_us": analysis.beats_us,
        "downbeats": analysis.downbeats,
        "bpm": found.bpm,
        "meter": found.meter,
    }))
}

/// The `Beats` analysis of `digest`.
///
/// # Errors
/// It is not in the pixel store, or it is not an analysis of beats of this version (`-32002`,
/// `beats`).
fn read_beats(pixels: &Store, digest: &str) -> Result<Beats, Fault> {
    let unreadable = |why: String| {
        Fault::new(
            rpc::CANNOT_READ,
            format!("the beats {digest} cannot be read: {why}"),
        )
        .with_data(json!({"reason": "beats", "digest": digest}))
    };
    let parsed = Digest::parse(digest).ok_or_else(|| unreadable("it is no digest".to_owned()))?;
    let bytes = pixels
        .analysis(&parsed)
        .map_err(|error| unreadable(error.to_string()))?;
    Beats::from_bytes(&bytes).map_err(unreadable)
}

// ---- The classes of sound ----

/// What tells the class of sound: `YAMNet` and the names of its classes where it is installed,
/// else the level alone.
struct Classifier {
    names: Option<Vec<String>>,
}

impl Classifier {
    /// The classifier of what is installed.
    ///
    /// # Errors
    /// `YAMNet` is installed and the names of its classes cannot be read (`model`).
    fn of(runtime: &Runtime) -> Result<Classifier, JobFailure> {
        if !installed(runtime, YAMNET) {
            return Ok(Classifier { names: None });
        }
        let path = runtime
            .data_file(YAMNET, YAMNET_CLASSES)
            .map_err(|error| failure(YAMNET, &error))?;
        let csv = std::fs::read_to_string(&path)
            .map_err(|error| failure(YAMNET, &InferError::from(error)))?;
        Ok(Classifier {
            names: Some(yamnet::class_names(&csv)),
        })
    }

    /// The names of the classes, none without `YAMNet`.
    fn names(&self) -> &[String] {
        self.names.as_deref().unwrap_or_default()
    }

    /// What tells the class, as `SoundClass.model` writes it.
    fn model(&self) -> &'static str {
        if self.names.is_some() {
            BY_YAMNET
        } else {
            BY_LEVEL
        }
    }
}

/// What the job told of one media: its class as the job read it, and as the job has it.
struct Told {
    media: Id,
    /// The digest of its identity, which is to be the same when the classes are committed.
    identity: String,
    before: Option<SoundClass>,
    class: SoundClass,
}

/// The class of `media` set by hand, which the job keeps.
fn kept(media: &Media) -> Option<SoundClass> {
    media
        .ai
        .sound
        .as_ref()
        .filter(|class| class.model == MANUAL)
        .cloned()
}

/// What the job commits of what it told: `set_media_ai {sound}` of each media whose class
/// changed; the class of each as its result, with the media whose sound could not be read
/// (`unread`, where there is some); and that each media told is still the file it read, of the
/// class it read, as its check.
fn classified(told: Vec<Told>, unread: &[Id]) -> JobOutcome {
    let changes = told
        .iter()
        .filter(|one| one.before.as_ref() != Some(&one.class))
        .map(|one| json!({"op": "set_media_ai", "id": one.media, "sound": one.class}))
        .collect();
    let classes: Map<String, Value> = told
        .iter()
        .map(|one| (one.media.clone(), json!(one.class.category)))
        .collect();
    // A manual label can be first without being the classifier used for the rest.
    let model = told
        .iter()
        .find(|one| one.class.model != MANUAL)
        .or_else(|| told.first())
        .map(|one| &one.class.model);
    let mut result = json!({ "classes": classes, "model": model });
    if !unread.is_empty() {
        result["unread"] = json!(unread);
    }
    let read: Vec<(Id, String, Option<SoundClass>)> = told
        .into_iter()
        .map(|one| (one.media, one.identity, one.before))
        .collect();
    JobOutcome {
        changes,
        check: Box::new(move |project: &Project| {
            read.iter().all(|(id, identity, before)| {
                project.media.iter().any(|media| {
                    media.id == *id
                        && media.identity.digest == *identity
                        && media.ai.sound == *before
                })
            })
        }),
        result,
        unrecorded: false,
    }
}

/// The class of the sound of `media`, the `at`th of `of` media of the job.
///
/// # Errors
/// Its sound cannot be read (`failed`); `YAMNet` failed (`model`); the job was cancelled.
fn classify(
    context: &mut VideoJobContext<'_>,
    classifier: &Classifier,
    media: &Media,
    at: usize,
    of: usize,
) -> Result<SoundClass, JobFailure> {
    let mut tally = Tally::default();
    if let Some(mut heard) = Heard::open(media, CLASS_RATE)? {
        let ai = Arc::clone(&context.parts.ai);
        let cancel = context.cancel.clone();
        let run = move |inputs: Vec<Input>| ai.run(YAMNET, YAMNET_FILE, inputs, &cancel);
        let model: Option<Run<'_>> = classifier.names.is_some().then_some(&run as Run<'_>);
        let stage = if model.is_some() { RUNNING } else { READING };
        let mut windows = Windows::default();
        while let Some(block) = heard.block()? {
            if context.cancelled() {
                return Err(cancelled());
            }
            tally.take(&mut windows, &block, model, &context.cancel)?;
            (context.progress)(progress(stage, share_of(at, of, heard.share())));
        }
        tally.finish(&mut windows, model, &context.cancel)?;
    }
    Ok(tally.class(classifier.names(), classifier.model()))
}

/// The share of a job of `of` items done at a share `within` of its `at`th.
#[allow(clippy::cast_precision_loss, reason = "counts of media and of parts")]
fn share_of(at: usize, of: usize, within: f64) -> f64 {
    (at as f64 + within) / of.max(1) as f64
}

/// What the windows of a media's sound were: how many, how many silent, how many scored by
/// `YAMNet` and in how many speech or music scored highest, and the sum of each class's scores
/// over those.
#[derive(Clone, Debug, Default, PartialEq)]
struct Tally {
    windows: usize,
    silent: usize,
    heard: usize,
    speech: usize,
    music: usize,
    sums: Vec<f64>,
}

impl Tally {
    /// The windows that `block` of the sound completes, each taken in ([`Tally::window`]).
    ///
    /// # Errors
    /// `YAMNet` failed (`model`), or the job was cancelled.
    fn take(
        &mut self,
        windows: &mut Windows,
        block: &[f32],
        model: Option<Run<'_>>,
        cancel: &Cancel,
    ) -> Result<(), JobFailure> {
        windows.push(block, &mut |window| self.window(window, model, cancel))
    }

    /// The last window of the sound, of what no window held, where there is some.
    ///
    /// # Errors
    /// `YAMNet` failed (`model`), or the job was cancelled.
    fn finish(
        &mut self,
        windows: &mut Windows,
        model: Option<Run<'_>>,
        cancel: &Cancel,
    ) -> Result<(), JobFailure> {
        windows.finish(&mut |window| self.window(window, model, cancel))
    }

    /// A window: silent, or else scored by `model` where there is one, or else only counted.
    ///
    /// # Errors
    /// `YAMNet` failed (`model`), or the job was cancelled.
    fn window(
        &mut self,
        window: &[f32],
        model: Option<Run<'_>>,
        cancel: &Cancel,
    ) -> Result<(), JobFailure> {
        if rms(window) < SILENT_RMS {
            self.silent();
            return Ok(());
        }
        let Some(run) = model else {
            self.unheard();
            return Ok(());
        };
        let mut samples = window.to_vec();
        samples.resize(yamnet::WINDOW, 0.0);
        let scores =
            yamnet::scores(&samples, run, cancel).map_err(|error| failure(YAMNET, &error))?;
        let Some(first) = scores.first() else {
            let error = InferError::Run("YAMNet gave no scores of a window".to_owned());
            return Err(failure(YAMNET, &error));
        };
        self.heard(first);
        Ok(())
    }

    /// A silent window.
    fn silent(&mut self) {
        self.windows += 1;
        self.silent += 1;
    }

    /// A window that is not silent and that no model scored.
    fn unheard(&mut self) {
        self.windows += 1;
    }

    /// A window that is not silent, with the scores of `YAMNet`'s classes.
    fn heard(&mut self, scores: &[f32]) {
        self.windows += 1;
        self.heard += 1;
        if self.sums.len() < scores.len() {
            self.sums.resize(scores.len(), 0.0);
        }
        for (sum, score) in self.sums.iter_mut().zip(scores) {
            *sum += f64::from(*score);
        }
        let top = scores
            .iter()
            .enumerate()
            .max_by(|one, other| one.1.total_cmp(other.1))
            .map(|(class, _)| class);
        if let Some(top) = top {
            if yamnet::SPEECH.contains(&top) {
                self.speech += 1;
            } else if yamnet::MUSIC.contains(&top) {
                self.music += 1;
            }
        }
    }

    /// The category that the windows tell (see the head of this module).
    fn category(&self) -> SoundCategory {
        if self.windows == 0 {
            SoundCategory::Uncategorized
        } else if self.silent * 10 >= self.windows * 9 {
            SoundCategory::Silence
        } else if self.heard == 0 {
            SoundCategory::Uncategorized
        } else if self.speech * 10 >= self.heard * 4 {
            SoundCategory::Dialogue
        } else if self.music * 10 >= self.heard * 4 {
            SoundCategory::Music
        } else {
            SoundCategory::Effect
        }
    }

    /// The names of the classes of the [`MOST_LABELS`] highest mean scores of at least
    /// [`LABEL_LEAST`] over the windows scored, highest first (the class of the lower number
    /// first of two alike): each once, and only a name that a label may be (1 to
    /// [`LONGEST_LABEL`] characters).
    #[allow(clippy::cast_precision_loss, reason = "a count of windows")]
    fn labels(&self, names: &[String]) -> Vec<String> {
        if self.heard == 0 {
            return Vec::new();
        }
        let heard = self.heard as f64;
        let mut means: Vec<(usize, f64)> = self
            .sums
            .iter()
            .map(|sum| sum / heard)
            .enumerate()
            .filter(|(_, mean)| *mean >= LABEL_LEAST)
            .collect();
        means.sort_by(|one, other| other.1.total_cmp(&one.1).then(one.0.cmp(&other.0)));
        let mut labels: Vec<String> = Vec::with_capacity(MOST_LABELS);
        for (class, _) in means {
            let Some(name) = names.get(class) else {
                continue;
            };
            let length = name.chars().count();
            if (1..=LONGEST_LABEL).contains(&length) && !labels.contains(name) {
                labels.push(name.clone());
            }
            if labels.len() == MOST_LABELS {
                break;
            }
        }
        labels
    }

    /// The class that the windows tell: its labels only of a category of sound that is heard
    /// (dialogue, music or effect).
    fn class(&self, names: &[String], model: &str) -> SoundClass {
        let category = self.category();
        let labels = match category {
            SoundCategory::Dialogue | SoundCategory::Music | SoundCategory::Effect => {
                self.labels(names)
            }
            SoundCategory::Silence | SoundCategory::Uncategorized => Vec::new(),
        };
        SoundClass {
            category,
            labels,
            model: model.to_owned(),
        }
    }
}

/// The root mean square of `samples`; 0 of none.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a count of samples, and a level of 0 to 1"
)]
fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let power: f64 = samples
        .iter()
        .map(|sample| f64::from(*sample) * f64::from(*sample))
        .sum();
    (power / samples.len() as f64).sqrt() as f32
}

/// The windows of `YAMNet` over sound given a block at a time: [`yamnet::WINDOW`] samples every
/// [`yamnet::HOP`], as `yamnet::windows` counts them, and a last one of what is left that no
/// window held (shorter: the model is given it filled with silence).
#[derive(Default)]
struct Windows {
    /// The samples from the start of the next window.
    carry: Vec<f32>,
    taken: usize,
}

impl Windows {
    /// Each whole window that `block` completes, given to `each`.
    ///
    /// # Errors
    /// What `each` fails with.
    fn push(
        &mut self,
        block: &[f32],
        each: &mut dyn FnMut(&[f32]) -> Result<(), JobFailure>,
    ) -> Result<(), JobFailure> {
        self.carry.extend_from_slice(block);
        let mut start = 0;
        while start + yamnet::WINDOW <= self.carry.len() {
            each(&self.carry[start..start + yamnet::WINDOW])?;
            self.taken += 1;
            start += yamnet::HOP;
        }
        self.carry.drain(..start);
        Ok(())
    }

    /// The last window, of what is left that no window held, where there is some.
    ///
    /// # Errors
    /// What `each` fails with.
    fn finish(
        &mut self,
        each: &mut dyn FnMut(&[f32]) -> Result<(), JobFailure>,
    ) -> Result<(), JobFailure> {
        let seen = if self.taken > 0 {
            yamnet::WINDOW - yamnet::HOP
        } else {
            0
        };
        if self.carry.len() > seen {
            each(&self.carry)?;
            self.taken += 1;
        }
        self.carry.clear();
        Ok(())
    }
}

// ---- Beats ----

/// The beats of the sound by the DSP, in seconds.
///
/// # Errors
/// The sound cannot be read (`failed`), or the job was cancelled.
fn by_dsp(
    context: &mut VideoJobContext<'_>,
    heard: &mut Heard,
) -> Result<(Vec<f64>, f64), JobFailure> {
    let mut envelope = pulse::Envelope::new();
    while let Some(block) = heard.block()? {
        if context.cancelled() {
            return Err(cancelled());
        }
        envelope.push(&block);
        (context.progress)(progress(READING, heard.share()));
    }
    Ok(pulse::with_confidence(&envelope.finish()))
}

/// The beats of the sound by Beat This, in seconds, and its downbeats (indices of the beats),
/// a part of the sound at a time.
///
/// # Errors
/// The filter bank cannot be read or Beat This failed (`model`), the sound cannot be read
/// (`failed`), or the job was cancelled.
fn by_model(
    context: &mut VideoJobContext<'_>,
    heard: &mut Heard,
) -> Result<(Vec<f64>, Vec<usize>), JobFailure> {
    let filters = filter_bank(&context.parts.ai)?;
    let ai = Arc::clone(&context.parts.ai);
    let cancel = context.cancel.clone();
    let run = move |inputs: Vec<Input>| ai.run(BEAT_THIS, BEAT_THIS_FILE, inputs, &cancel);
    let cut = pulse::parts(heard.end_us, PART_US, SHARED_US);
    let mut merged = pulse::Merged::default();
    for (at, part) in cut.iter().enumerate() {
        if context.cancelled() {
            return Err(cancelled());
        }
        (context.progress)(progress(READING, share_of(at, cut.len(), 0.0)));
        let samples = heard.range(part.read[0], part.read[1])?;
        let (spect, frames) = mel::beat_this(&samples, &filters);
        drop(samples);
        (context.progress)(progress(RUNNING, share_of(at, cut.len(), 0.5)));
        let (beat, downbeat) = beat_this::logits(&spect, frames, &run, &context.cancel)
            .map_err(|error| failure(BEAT_THIS, &error))?;
        let (seconds, downbeats) = beat_this::peaks(&beat, &downbeat);
        merged.add(part, &seconds, &downbeats);
    }
    Ok((merged.seconds, merged.downbeats))
}

/// The filter bank of Beat This's spectrogram: [`FILTER_BINS`] rows of [`FILTER_BANDS`] floats.
///
/// # Errors
/// It cannot be read, or it is not of that size (`model`).
fn filter_bank(runtime: &Runtime) -> Result<Vec<f32>, JobFailure> {
    let path = runtime
        .data_file(BEAT_THIS, BEAT_THIS_FILTERS)
        .map_err(|error| failure(BEAT_THIS, &error))?;
    let bytes =
        std::fs::read(&path).map_err(|error| failure(BEAT_THIS, &InferError::from(error)))?;
    let (values, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() || values.len() != FILTER_BINS * FILTER_BANDS {
        let error = InferError::Corrupt(format!(
            "{BEAT_THIS_FILTERS}, which is not {FILTER_BINS} by {FILTER_BANDS} floats"
        ));
        return Err(failure(BEAT_THIS, &error));
    }
    Ok(values
        .iter()
        .map(|value| f32::from_le_bytes(*value))
        .collect())
}

/// Seconds as whole microseconds.
#[allow(
    clippy::cast_possible_truncation,
    reason = "times of media, far within an i64 of microseconds"
)]
fn micros(seconds: f64) -> i64 {
    (seconds * 1e6).round() as i64
}

/// The analysis `beats` put in the pixel store: its digest.
///
/// # Errors
/// It cannot be stored (`failed`).
fn stored(pixels: &Store, beats: &Beats) -> Result<String, JobFailure> {
    pixels
        .put_analysis(&beats.to_bytes())
        .map(|digest| digest.hex())
        .map_err(|error| JobFailure::new("failed", format!("the beats cannot be stored: {error}")))
}

// ---- Sound ----

/// The sound of media read a block of [`BLOCK_US`] at a time, at one rate, as the mean of its
/// channels.
struct Heard {
    sound: Sound,
    channels: usize,
    /// Where the next block is read from, and where the sound ends, in media time.
    at_us: i64,
    end_us: i64,
}

impl Heard {
    /// The sound of `media` at `rate`, from its start; none of media that has no sound.
    ///
    /// # Errors
    /// It cannot be opened (`failed`).
    fn open(media: &Media, rate: u32) -> Result<Option<Heard>, JobFailure> {
        let Some(audio) = &media.facts.audio else {
            return Ok(None);
        };
        let channels = audio.channels.clamp(1, MOST_CHANNELS);
        let sound = Sound::open(media, rate, channels).map_err(from_fault)?;
        let end_us = sound.duration_us();
        Ok(Some(Heard {
            sound,
            channels: usize::from(channels),
            at_us: 0,
            end_us,
        }))
    }

    /// The next block, none past the end.
    ///
    /// # Errors
    /// It cannot be read (`failed`).
    fn block(&mut self) -> Result<Option<Vec<f32>>, JobFailure> {
        if self.at_us >= self.end_us {
            return Ok(None);
        }
        let to = (self.at_us + BLOCK_US).min(self.end_us);
        let block = self.range(self.at_us, to)?;
        self.at_us = to;
        Ok(Some(block))
    }

    /// The samples from `from_us` up to `to_us`, read a block at a time.
    ///
    /// # Errors
    /// They cannot be read (`failed`).
    fn range(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure> {
        let mut samples = Vec::new();
        let mut at = from_us;
        while at < to_us {
            let to = (at + BLOCK_US).min(to_us);
            let interleaved = self.sound.read(at, to).map_err(from_fault)?;
            samples.extend(mono(&interleaved, self.channels));
            at = to;
        }
        Ok(samples)
    }

    /// How much of the sound the blocks read so far hold.
    #[allow(
        clippy::cast_precision_loss,
        reason = "microseconds of media within 2^53"
    )]
    fn share(&self) -> f64 {
        if self.end_us > 0 {
            self.at_us as f64 / self.end_us as f64
        } else {
            1.0
        }
    }
}

/// Interleaved samples of `channels` as the mean of the channels.
#[allow(clippy::cast_precision_loss, reason = "a count of channels")]
fn mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    let share = 1.0 / channels as f32;
    interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() * share)
        .collect()
}

// ---- What is asked, and failures ----

/// The params of a job of this file.
///
/// # Errors
/// They are of no kind of this file, or not what it takes (`job_fields`).
fn asked(params: &Value) -> Result<Asked, JobFailure> {
    Asked::deserialize(params).map_err(|error| fields(&format!("the params of the job: {error}")))
}

/// Whether `model` is on this computer and checked: installed, or imported by hand.
fn installed(runtime: &Runtime, model: &str) -> bool {
    runtime
        .status(model)
        .is_some_and(|status| status.state.is_present())
}

/// The media of the project that `ids` name, each once, in their order.
///
/// # Errors
/// They name none (`job_fields`), or one that the project has not (`no_media`).
fn chosen<'a>(project: &'a Project, ids: &[Id]) -> Result<Vec<&'a Media>, JobFailure> {
    if ids.is_empty() {
        return Err(fields("the job names no media"));
    }
    let mut chosen: Vec<&Media> = Vec::with_capacity(ids.len());
    for id in ids {
        let media = media_of(project, id)?;
        if !chosen.iter().any(|one| one.id == media.id) {
            chosen.push(media);
        }
    }
    Ok(chosen)
}

/// The media `id` of the project.
///
/// # Errors
/// The project has none (`no_media`).
fn media_of<'a>(project: &'a Project, id: &str) -> Result<&'a Media, JobFailure> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(AsRef::as_ref)
        .ok_or_else(|| JobFailure {
            reason: "no_media",
            message: format!("there is no media {id} in the project"),
            result: Some(json!({ "media": id })),
        })
}

/// What a job tells of how far it has come within `stage`.
fn progress(stage: &'static str, share: f64) -> Progress {
    Progress {
        stage,
        share: share.clamp(0.0, 1.0),
        done: None,
        eta: None,
    }
}

/// The failure of a job asked with fields that it does not take.
fn fields(message: &str) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of the job `beats` of media `id`, in which none were found.
fn no_beats(id: &str, why: &str) -> JobFailure {
    JobFailure {
        reason: "no_beats",
        message: format!("no beats were found in media {id}: {why}"),
        result: Some(json!({ "media": id })),
    }
}

/// The failure of a job whose run of `model` met `error`: `cancelled` where the run was
/// cancelled, else the inference error's reason, with the model named in the result.
fn failure(model: &str, error: &InferError) -> JobFailure {
    if matches!(error, InferError::Cancelled) {
        return cancelled();
    }
    JobFailure {
        reason: error.reason(),
        message: format!("{model}: {error}"),
        result: Some(json!({ "model": model })),
    }
}

/// The reason of the failure of a job whose sound could not be read.
const UNREAD: &str = "failed";

/// The failure of a job whose sound could not be read: the fault's words, and its data.
fn from_fault(fault: Fault) -> JobFailure {
    JobFailure {
        reason: UNREAD,
        message: fault.message,
        result: fault.data,
    }
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests: none is guessed (the classes, the members and the windows are
    //! counted exactly). The rules of smart bins are tested in the model's own tests
    //! (`model/tests/smart_bins.rs`); the parts of Beat This and the DSP in
    //! `clavilux_ai::sound::beats`.

    use clavilux_infer::{Output, OutputData};
    use clavilux_model::Shared;

    use super::*;

    /// A class of sound, as the project writes it.
    fn class(category: &str, labels: &[&str], model: &str) -> SoundClass {
        serde_json::from_value(json!({"category": category, "labels": labels, "model": model}))
            .unwrap()
    }

    /// A smart bin of `rules` (each a field, a test and a value), of Match All where `all`.
    fn bin(id: &str, all: bool, rules: &[[&str; 3]]) -> SmartBin {
        let rules: Vec<Value> = rules
            .iter()
            .map(|[field, test, value]| json!({"field": field, "test": test, "value": value}))
            .collect();
        let bin = json!({"id": id, "name": format!("Bin {id}"), "all": all, "rules": rules});
        serde_json::from_value(bin).unwrap()
    }

    /// Three media: a talk (`m1`, the sample's, with Ada in it, its sound dialogue labelled
    /// speech in a small room), a song (`m2`, sound alone, its sound music labelled music and
    /// guitar) and a photo (`m3`, a still of no sound and no class); the people Ada and one not
    /// named.
    fn project() -> Project {
        let mut project = Project::sample();
        let talk = (*project.media[0]).clone();
        let mut song = talk.clone();
        song.id = "m2".to_owned();
        song.name = "song.wav".to_owned();
        song.facts.video = None;
        let mut photo = talk;
        photo.id = "m3".to_owned();
        photo.name = "photo.png".to_owned();
        photo.facts.audio = None;
        if let Some(video) = photo.facts.video.as_mut() {
            video.still = true;
        }
        project.media.push(Shared::new(song));
        project.media.push(Shared::new(photo));
        project.ai.people =
            serde_json::from_value(json!([{"id": "pe-1", "name": "Ada"}, {"id": "pe-2"}])).unwrap();
        let talk = Shared::make_mut(&mut project.media[0]);
        talk.ai.people = vec!["pe-1".to_owned()];
        talk.ai.sound = Some(class(
            "dialogue",
            &["Speech", "Inside, small room"],
            "yamnet/1",
        ));
        Shared::make_mut(&mut project.media[1]).ai.sound =
            Some(class("music", &["Music", "Guitar"], "yamnet/1"));
        project
    }

    #[test]
    fn the_members_of_the_smart_bins_and_of_the_automatic_collections_are_told() {
        let mut project = project();
        project.ai.smart_bins = vec![
            bin("f1", true, &[["sound_category", "is", "dialogue"]]),
            bin(
                "f2",
                false,
                &[["kind", "is", "still"], ["name", "contains", "song"]],
            ),
        ];
        project.ai.auto_bins =
            serde_json::from_value(json!({"people": true, "sound": true})).unwrap();
        let told = members(&project, &Texts::new());
        assert_eq!(
            told,
            json!({
                "bins": [{"id": "f1", "media": ["m1"]}, {"id": "f2", "media": ["m2", "m3"]}],
                "auto": [
                    {"id": "people:pe-1", "name": "Ada", "media": ["m1"]},
                    {"id": "sound:dialogue", "name": "Dialogue", "media": ["m1"]},
                    {"id": "sound:music", "name": "Music", "media": ["m2"]},
                    {"id": "sound_label:Guitar", "name": "Guitar", "media": ["m2"]},
                    {"id": "sound_label:Inside, small room", "name": "Inside, small room", "media": ["m1"]},
                    {"id": "sound_label:Music", "name": "Music", "media": ["m2"]},
                    {"id": "sound_label:Speech", "name": "Speech", "media": ["m1"]},
                ],
            })
        );
    }

    #[test]
    fn a_collection_of_a_label_holds_each_media_of_it_and_one_of_a_class_set_by_hand_too() {
        let mut project = project();
        project.ai.auto_bins = serde_json::from_value(json!({"sound": true})).unwrap();
        Shared::make_mut(&mut project.media[2]).ai.sound =
            Some(class("effect", &["Guitar"], "manual"));
        let found = automatic(&project);
        let ids: Vec<&str> = found.iter().map(|one| one.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "sound:dialogue",
                "sound:effect",
                "sound:music",
                "sound_label:Guitar",
                "sound_label:Inside, small room",
                "sound_label:Music",
                "sound_label:Speech",
            ]
        );
        assert_eq!(found[3].media, ["m2", "m3"]);
        assert_eq!(found[1].media, ["m3"]);
    }

    #[test]
    fn automatic_collections_are_made_only_where_the_project_turns_them_on() {
        let mut project = project();
        assert_eq!(automatic(&project).len(), 0);
        project.ai.auto_bins = serde_json::from_value(json!({"people": true})).unwrap();
        let ids: Vec<String> = automatic(&project).into_iter().map(|one| one.id).collect();
        assert_eq!(ids, ["people:pe-1"]);
        // A named person seen in no media has a collection of no media; one not named has none.
        Shared::make_mut(&mut project.media[0]).ai.people = Vec::new();
        let found = automatic(&project);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].media, [] as [&str; 0]);
    }

    #[test]
    fn a_collection_is_found_by_its_id_whether_a_smart_bin_or_an_automatic_one() {
        let mut project = project();
        project.ai.smart_bins = vec![bin("f1", true, &[["kind", "is_not", "audio"]])];
        project.ai.auto_bins = serde_json::from_value(json!({"sound": true})).unwrap();
        let pixels = Store::in_memory();
        let ids = |found: Option<BTreeSet<String>>| -> Option<Vec<String>> {
            found.map(|set| set.into_iter().collect())
        };
        assert_eq!(
            ids(collection(&project, &pixels, "f1")),
            Some(vec!["m1".to_owned(), "m3".to_owned()])
        );
        assert_eq!(
            ids(collection(&project, &pixels, "sound_label:Guitar")),
            Some(vec!["m2".to_owned()])
        );
        assert_eq!(collection(&project, &pixels, "people:pe-1"), None);
        assert_eq!(collection(&project, &pixels, "f9"), None);
    }

    #[test]
    fn the_texts_of_transcripts_are_read_only_for_a_rule_of_transcripts() {
        let pixels = Store::in_memory();
        let transcript = json!({
            "version": 1, "kind": "transcript", "media": "0".repeat(64), "language": "en",
            "engine": "whisper/1",
            "words": [
                {"start_us": 0, "end_us": 400_000, "text": "Hello"},
                {"start_us": 400_000, "end_us": 900_000, "text": "world."},
            ],
            "sentences": [[0, 2]],
        });
        let digest = pixels
            .put_analysis(&serde_json::to_vec(&transcript).unwrap())
            .unwrap()
            .hex();
        let mut project = project();
        Shared::make_mut(&mut project.media[0]).ai.transcript = Some(
            serde_json::from_value(json!({
                "digest": digest, "language": "en", "engine": "whisper/1", "of": "0".repeat(64),
            }))
            .unwrap(),
        );
        project.ai.smart_bins = vec![bin("f1", true, &[["kind", "is", "video"]])];
        assert_eq!(texts_of(&project, &pixels, &project.ai.smart_bins).len(), 0);
        project.ai.smart_bins = vec![bin("f1", true, &[["transcript", "contains", "WORLD"]])];
        let texts = texts_of(&project, &pixels, &project.ai.smart_bins);
        assert!(texts[&digest].contains("world"), "{}", texts[&digest]);
        assert_eq!(
            members(&project, &texts)["bins"],
            json!([{"id": "f1", "media": ["m1"]}])
        );
        assert_eq!(
            collection(&project, &pixels, "f1").map(|set| set.into_iter().collect::<Vec<_>>()),
            Some(vec!["m1".to_owned()])
        );
        // A transcript that the store does not hold gives no text: the rule fails.
        if let Some(named) = Shared::make_mut(&mut project.media[0])
            .ai
            .transcript
            .as_mut()
        {
            named.digest = "a".repeat(64);
        }
        assert_eq!(collection(&project, &pixels, "f1"), Some(BTreeSet::new()));
    }

    #[test]
    fn the_beats_of_media_are_read_of_their_analysis() {
        let pixels = Store::in_memory();
        let analysis = json!({
            "version": 1, "kind": "beats", "media": "0".repeat(64),
            "beats_us": [250_000, 750_000, 1_250_000], "downbeats": [0],
        });
        let digest = pixels
            .put_analysis(&serde_json::to_vec(&analysis).unwrap())
            .unwrap()
            .hex();
        let mut project = project();
        Shared::make_mut(&mut project.media[0]).ai.beats = Some(
            serde_json::from_value(
                json!({"digest": digest, "bpm": 120.0, "meter": 4, "model": "beat_this/1"}),
            )
            .unwrap(),
        );
        assert_eq!(
            beats_of(&project, &pixels, "m1").unwrap(),
            json!({"beats_us": [250_000, 750_000, 1_250_000], "downbeats": [0], "bpm": 120.0, "meter": 4})
        );
        let reason = |fault: Fault| (fault.code, fault.data.unwrap()["reason"].clone());
        assert_eq!(
            reason(beats_of(&project, &pixels, "m2").unwrap_err()),
            (rpc::INVALID_PARAMS, json!("no_beats"))
        );
        assert_eq!(
            reason(beats_of(&project, &pixels, "m9").unwrap_err()),
            (rpc::INVALID_PARAMS, json!("missing"))
        );
        let elsewhere = Store::in_memory();
        assert_eq!(
            reason(beats_of(&project, &elsewhere, "m1").unwrap_err()),
            (rpc::CANNOT_READ, json!("beats"))
        );
    }

    /// The scores of one window whose class `top` scores 0.9, and `others` as given.
    fn scores(top: usize, others: &[(usize, f32)]) -> Vec<f32> {
        let mut scores = vec![0.0; 521];
        scores[top] = 0.9;
        for (class, score) in others {
            scores[*class] = *score;
        }
        scores
    }

    /// A class of speech, one of music, and one of neither (`Siren`), as `YAMNet` numbers them.
    const SPEECH: usize = 0;
    const MUSIC: usize = 137;
    const SIREN: usize = 390;

    /// Names of classes as a class map gives them.
    fn names() -> Vec<String> {
        (0..521).map(|class| format!("class {class}")).collect()
    }

    /// A fake `YAMNet`, which scores every window that it is given `scores`.
    fn fake(scores: &[f32]) -> impl Fn(Vec<Input>) -> Result<Vec<Output>, InferError> + '_ {
        move |inputs: Vec<Input>| {
            assert_eq!(inputs[0].shape(), [yamnet::WINDOW]);
            Ok(vec![Output {
                name: "scores".to_owned(),
                shape: vec![1, 521],
                data: OutputData::F32(scores.to_vec()),
            }])
        }
    }

    /// A tone of 440 Hz at 16 kHz of `seconds`, its peak `level` of full scale.
    #[allow(clippy::cast_precision_loss, reason = "counts of samples")]
    fn tone(seconds: usize, level: f32) -> Vec<f32> {
        (0..seconds * 16_000)
            .map(|at| level * (2.0 * std::f32::consts::PI * 440.0 * at as f32 / 16_000.0).sin())
            .collect()
    }

    /// The class that the windows of `sound` (16 kHz mono) tell, given a second at a time as the
    /// job gives its blocks, scored by `model` where there is one.
    fn class_of(sound: &[f32], model: Option<Run<'_>>) -> SoundClass {
        let cancel = Cancel::new();
        let mut tally = Tally::default();
        let mut windows = Windows::default();
        for block in sound.chunks(16_000) {
            tally.take(&mut windows, block, model, &cancel).unwrap();
        }
        tally.finish(&mut windows, model, &cancel).unwrap();
        let by = if model.is_some() { BY_YAMNET } else { BY_LEVEL };
        tally.class(&names(), by)
    }

    #[test]
    fn silence_is_silence_and_its_windows_are_never_given_to_the_model() {
        let never = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            unreachable!("YAMNet is not run on silence")
        };
        assert_eq!(
            class_of(&vec![0.0; 10 * 16_000], Some(&never)),
            class("silence", &[], "yamnet/1")
        );
    }

    #[test]
    fn speech_on_top_is_dialogue_music_on_top_is_music_and_other_sounds_are_effects() {
        let sound = tone(5, 0.5);
        let speech = scores(SPEECH, &[(SIREN, 0.3)]);
        assert_eq!(
            class_of(&sound, Some(&fake(&speech))),
            class("dialogue", &["class 0", "class 390"], "yamnet/1")
        );
        let music = scores(MUSIC, &[]);
        assert_eq!(
            class_of(&sound, Some(&fake(&music))),
            class("music", &["class 137"], "yamnet/1")
        );
        let siren = scores(SIREN, &[(SPEECH, 0.2)]);
        assert_eq!(
            class_of(&sound, Some(&fake(&siren))),
            class("effect", &["class 390", "class 0"], "yamnet/1")
        );
    }

    #[test]
    fn a_sound_of_no_samples_is_uncategorized() {
        let speech = scores(SPEECH, &[]);
        assert_eq!(
            class_of(&[], Some(&fake(&speech))),
            class("uncategorized", &[], "yamnet/1")
        );
        assert_eq!(
            Tally::default().class(&names(), BY_YAMNET),
            class("uncategorized", &[], "yamnet/1")
        );
    }

    #[test]
    fn without_yamnet_a_loud_sound_is_uncategorized_and_a_quiet_one_silence() {
        assert_eq!(
            class_of(&tone(5, 0.5), None),
            class("uncategorized", &[], "level/1")
        );
        assert_eq!(
            class_of(&tone(5, 0.0005), None),
            class("silence", &[], "level/1")
        );
    }

    #[test]
    fn a_model_that_fails_fails_the_job_as_model_and_one_cancelled_as_cancelled() {
        let broken = |_: Vec<Input>| -> Result<Vec<Output>, InferError> {
            Err(InferError::Run("broken".to_owned()))
        };
        let mut tally = Tally::default();
        let failed = tally
            .window(&tone(1, 0.5), Some(&broken), &Cancel::new())
            .unwrap_err();
        assert_eq!(failed.reason, "model_run");
        assert_eq!(failed.result, Some(json!({"model": "yamnet"})));
        let cancel = Cancel::new();
        cancel.cancel();
        let speech = scores(SPEECH, &[]);
        let stopped = tally
            .window(&tone(1, 0.5), Some(&fake(&speech)), &cancel)
            .unwrap_err();
        assert_eq!(stopped.reason, "cancelled");
    }

    #[test]
    fn a_sound_silent_in_nine_windows_of_ten_is_silence() {
        let mut tally = Tally::default();
        for _ in 0..9 {
            tally.silent();
        }
        tally.heard(&scores(SPEECH, &[]));
        assert_eq!(tally.category(), SoundCategory::Silence);
        let mut louder = Tally::default();
        for _ in 0..8 {
            louder.silent();
        }
        louder.heard(&scores(SIREN, &[]));
        louder.heard(&scores(SIREN, &[]));
        assert_eq!(louder.category(), SoundCategory::Effect);
    }

    #[test]
    fn speech_on_top_in_two_windows_of_five_is_dialogue_before_music() {
        let mut tally = Tally::default();
        tally.silent();
        for top in [SPEECH, SPEECH, MUSIC, MUSIC, SIREN] {
            tally.heard(&scores(top, &[]));
        }
        assert_eq!(tally.category(), SoundCategory::Dialogue);
        let mut fewer = Tally::default();
        for top in [SPEECH, MUSIC, MUSIC, SIREN, SIREN] {
            fewer.heard(&scores(top, &[]));
        }
        assert_eq!(fewer.category(), SoundCategory::Music);
        let mut neither = Tally::default();
        for top in [SPEECH, MUSIC, SIREN, SIREN, SIREN] {
            neither.heard(&scores(top, &[]));
        }
        assert_eq!(neither.category(), SoundCategory::Effect);
    }

    #[test]
    fn the_labels_are_the_names_of_the_five_highest_mean_scores_of_a_tenth_or_more() {
        let mut tally = Tally::default();
        let others = [
            (1, 0.5),
            (2, 0.3),
            (3, 0.3),
            (4, 0.2),
            (5, 0.15),
            (6, 0.11),
            (7, 0.05),
        ];
        tally.heard(&scores(SIREN, &others));
        tally.heard(&scores(SIREN, &others));
        let told = tally.class(&names(), BY_YAMNET);
        assert_eq!(told.category, SoundCategory::Effect);
        assert_eq!(
            told.labels,
            ["class 390", "class 1", "class 2", "class 3", "class 4"]
        );
        let mut halved = Tally::default();
        halved.heard(&scores(SIREN, &[(1, 0.15)]));
        halved.heard(&scores(SIREN, &[]));
        assert_eq!(halved.labels(&names()), ["class 390"]);
    }

    #[test]
    fn a_label_is_only_a_name_that_a_label_may_be_and_each_is_told_once() {
        let mut tally = Tally::default();
        tally.heard(&scores(SIREN, &[(1, 0.5), (2, 0.4), (3, 0.3)]));
        let mut named = names();
        named[1] = String::new();
        named[2] = "class 390".to_owned();
        named[3] = "x".repeat(LONGEST_LABEL + 1);
        assert_eq!(tally.labels(&named), ["class 390"]);
        // A class past the names of the map is no label.
        assert_eq!(tally.labels(&names()[..1]), [] as [String; 0]);
    }

    #[test]
    fn a_class_set_by_hand_is_kept_as_it_was_given_and_changes_nothing() {
        let project = project();
        let manual = class("effect", &["Guitar"], "manual");
        let mut song = (*project.media[1]).clone();
        assert_eq!(kept(&song), None);
        song.ai.sound = Some(manual.clone());
        assert_eq!(kept(&song), Some(manual.clone()));
        let told = vec![
            Told {
                media: "m2".to_owned(),
                identity: "0".repeat(64),
                before: Some(manual.clone()),
                class: manual,
            },
            Told {
                media: "m1".to_owned(),
                identity: "0".repeat(64),
                before: project.media[0].ai.sound.clone(),
                class: class("music", &["Music"], "yamnet/1"),
            },
        ];
        let outcome = classified(told, &[]);
        assert_eq!(
            outcome.changes,
            [
                json!({"op": "set_media_ai", "id": "m1", "sound": {"category": "music", "labels": ["Music"], "model": "yamnet/1"}})
            ]
        );
        assert_eq!(
            outcome.result,
            json!({"classes": {"m1": "music", "m2": "effect"}, "model": "yamnet/1"})
        );
        // m2's class as read is not the one that the project holds: the project changed.
        assert!(!(outcome.check)(&project));
    }

    #[test]
    fn media_whose_sound_cannot_be_read_is_named_in_the_result_and_left_as_it_was() {
        let project = project();
        let told = vec![Told {
            media: "m1".to_owned(),
            identity: "0".repeat(64),
            before: project.media[0].ai.sound.clone(),
            class: class("music", &[], "yamnet/1"),
        }];
        let outcome = classified(told, &["m2".to_owned()]);
        assert_eq!(
            outcome.result,
            json!({"classes": {"m1": "music"}, "model": "yamnet/1", "unread": ["m2"]})
        );
        assert_eq!(outcome.changes.len(), 1);
        assert!((outcome.check)(&project));
        // A sound that cannot be read fails as UNREAD, which the job passes over.
        let failure = from_fault(Fault::new(rpc::CANNOT_READ, "offline"));
        assert_eq!(failure.reason, UNREAD);
    }

    #[test]
    fn the_classes_are_committed_only_where_the_media_is_still_as_the_job_read_it() {
        let project = project();
        let told = |identity: &str| {
            vec![Told {
                media: "m1".to_owned(),
                identity: identity.to_owned(),
                before: project.media[0].ai.sound.clone(),
                class: class("music", &[], "yamnet/1"),
            }]
        };
        assert!((classified(told(&"0".repeat(64)), &[]).check)(&project));
        assert!(!(classified(told(&"1".repeat(64)), &[]).check)(&project));
    }

    /// The lengths of the windows of `total` samples given in blocks of `block`.
    fn windows_of(total: usize, block: usize) -> Vec<usize> {
        let sound = vec![0.1_f32; total];
        let mut windows = Windows::default();
        let mut lengths = Vec::new();
        for part in sound.chunks(block) {
            windows
                .push(part, &mut |window| {
                    lengths.push(window.len());
                    Ok(())
                })
                .unwrap();
        }
        windows
            .finish(&mut |window| {
                lengths.push(window.len());
                Ok(())
            })
            .unwrap();
        lengths
    }

    #[test]
    fn the_windows_are_yamnet_s_every_hop_and_a_last_one_takes_what_is_left() {
        let (window, hop) = (yamnet::WINDOW, yamnet::HOP);
        assert_eq!(windows_of(0, 1000), [] as [usize; 0]);
        assert_eq!(windows_of(100, 1000), [100]);
        assert_eq!(windows_of(window, 1000), [window]);
        assert_eq!(windows_of(window + hop, 1000), [window, window]);
        assert_eq!(
            windows_of(window + hop + 1, 1000),
            [window, window, window - hop + 1]
        );
        assert_eq!(
            windows_of(10 * hop + window, 777),
            windows_of(10 * hop + window, 50_000)
        );
        // As many as YAMNet frames a sound in: one, and one more for each hop that the sound
        // reaches past the first window.
        for total in [100, window, window + hop + 1, 10 * hop + window + 5] {
            let framed = 1 + total.saturating_sub(window).div_ceil(hop);
            assert_eq!(windows_of(total, 4096).len(), framed);
        }
    }

    #[test]
    fn the_sound_of_a_model_is_the_mean_of_the_channels() {
        assert_eq!(mono(&[1.0, 3.0, 2.0, 4.0], 2), [2.0, 3.0]);
        assert_eq!(mono(&[1.0, 2.0, 3.0], 3), [2.0]);
        assert_eq!(mono(&[0.5, 0.25], 1), [0.5, 0.25]);
        assert!(rms(&[0.0005; 100]) < SILENT_RMS);
        assert!(rms(&[0.002; 100]) > SILENT_RMS);
        assert!(rms(&[]) < SILENT_RMS);
    }

    #[test]
    fn the_params_of_the_jobs_are_read_by_their_kind_and_others_refused() {
        assert!(matches!(
            asked(&json!({"kind": "classify_sound", "media": ["m1", "m2"]})),
            Ok(Asked::ClassifySound { media }) if media == ["m1", "m2"]
        ));
        assert!(matches!(
            asked(&json!({"kind": "beats", "media": "m1"})),
            Ok(Asked::Beats { media }) if media == "m1"
        ));
        let refused = |params: &Value| asked(params).err().map(|failure| failure.reason);
        assert_eq!(
            refused(&json!({"kind": "beats", "media": "m1", "speed": 2})),
            Some("job_fields")
        );
        assert_eq!(refused(&json!({"kind": "beats"})), Some("job_fields"));
        assert_eq!(
            refused(&json!({"kind": "people", "media": ["m1"]})),
            Some("job_fields")
        );
        let project = project();
        let chose = |ids: &[&str]| -> Result<Vec<String>, &'static str> {
            let ids: Vec<Id> = ids.iter().map(|id| (*id).to_owned()).collect();
            chosen(&project, &ids)
                .map(|found| found.iter().map(|one| one.id.clone()).collect())
                .map_err(|failure| failure.reason)
        };
        assert_eq!(
            chose(&["m2", "m1", "m2"]),
            Ok(vec!["m2".to_owned(), "m1".to_owned()])
        );
        assert_eq!(chose(&[]), Err("job_fields"));
        assert_eq!(chose(&["m1", "m9"]), Err("no_media"));
    }
}
