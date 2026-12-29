//! The Dialogue Leveler and the Dialogue Matcher (video spec §15.4, §15.5; requirements V5.5 and
//! V5.6): the job `leveler`, which makes the envelope of the gain that levels the dialogue of
//! media and keeps it as the series `leveler`; and the methods `sound.dialogue_profile` (Capture)
//! and `sound.match_dialogue` (Apply). The algorithms are those of
//! `clavilux_ai::sound::{leveler, matcher}`; here, what reads the sound, finds the speech, keeps
//! the envelope and works out the changes.
//!
//! # The job `leveler`
//!
//! `leveler {media, settings?, rate?}` (a Dialogue Leveler, a new one's where it is left out;
//! 48000 samples a second where it is left out): the speech of the media is found (its VAD
//! series, which transcription's `vad_of` makes where blocks of it are missing), its sound is read
//! at `rate` mixed to one channel and measured as BS.1770 measures it (the K filter of
//! `clavilux_audio::loudness`, in cells of 10 ms), and its envelope (`leveler::envelope`) is put
//! into the series that `sound::plan::leveler_id` names: the gain of each block of 100 ms of the
//! media, an `f32` little-endian in dB. The envelope is a function of the whole media (its target
//! is the median loudness of its speech), so a job measures all of it and puts the blocks that the
//! series lacks; one that is cancelled or gives way keeps nothing of what it measured, and asked
//! again measures again. A job whose series and whose media's VAD series hold every block reads
//! nothing; one whose series alone does makes the VAD series whole (for the methods below), and
//! succeeds whether or not that can be done. It runs on the processor, as Silero does. The engine
//! asks one as its own of each media and settings of a Leveler in force on a clip of a track of
//! sound: those that an export waits for (`sound::plan::needed`).
//!
//! # Capture and Apply
//!
//! A clip is measured over the part of its media that it plays, in the channels of its track, at
//! 48 kHz: its cells, its spectrum of speech (of its channels averaged) and its Volume block by
//! block (`matcher::measured`). Where the VAD series of its media lacks blocks of that part, a job
//! `leveler` of the media is asked, as the client, and waited for: it makes them (`vad_of`), so
//! that no method makes a series of another kind.
//!
//! - `sound.dialogue_profile {timeline, clip}`: the profile of the clip (`matcher::profile`), its
//!   own equaliser's response read as the engine's (`clavilux_audio::graph::eq_response`).
//! - `sound.match_dialogue {timeline, clips, profile, revision?}`: each clip measured and matched
//!   (`matcher::matched`), the changes worked out on the snapshot that was measured (D27): a
//!   `set_clip` of its equaliser, a `nudge_clip_gain` of its Volume and, where the profile is
//!   drier, a `set_clip_ai` of its sound by models with its Dialogue Separator's ambience lowered;
//!   one transaction of the client, bound to the revision of that snapshot, answered as
//!   `transaction.apply` answers.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_ai::ranges::Ranges;
use clavilux_ai::sound::leveler;
use clavilux_ai::sound::matcher::{self, Matched, Measured, Profile, Spectrum, BANDS};
use clavilux_audio::constants::LOUDNESS_CELLS_KEPT;
use clavilux_audio::graph::eq_response;
use clavilux_audio::loudness::{loudness_tap, KFilter};
use clavilux_audio::node::Layout;
use clavilux_infer::models::speech::silero::{self, VadOptions};
use clavilux_infer::Cancel;
use clavilux_model::audio::sound_ai::{self, DialogueLeveler, DialogueSeparator, SoundAi};
use clavilux_model::{
    span, AudioParam, Clip, Equalizer, Id, Media, Project, Rate, Time, Track, TrackFormat,
    TrackKind,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use super::plan::{self, ENCODING, LEVELER_CHUNK, RATE};
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io;
use crate::video_ai::speech::transcribe::{vad_id, vad_of};
use crate::video_ai::store::{Encoding, Series, SeriesId, StoreError};
use crate::video_ai::VideoParts;

/// The kind of the job, and of the series that it makes.
const KIND: &str = "leveler";

/// The methods of this module.
const PROFILE: &str = "sound.dialogue_profile";
const MATCH: &str = "sound.match_dialogue";

/// What the methods take, as a refusal of their params says it.
const PROFILE_TAKES: &str = r#"{"timeline": "t1", "clip": "c2"}"#;
const MATCH_TAKES: &str =
    r#"{"timeline": "t1", "clips": ["c3", ...], "profile": {...}, "revision"?: 12}"#;

/// The blocks of a chunk of the VAD series, and the microseconds of one block (32 ms of 16 kHz):
/// as transcription keeps it (§6.3).
const VAD_CHUNK: u32 = 4096;
const VAD_BLOCK_US: i64 = 32_000;

/// How much sound is read at once: 10 s.
const PIECE_US: i64 = 10_000_000;

/// The rates that a job measures at, at the lowest and at the highest.
const LOWEST_RATE: u32 = 8_000;
const HIGHEST_RATE: u32 = 384_000;

/// How often a job tells how far it is, at the most within a stage (video spec §7.1).
const TELL_EVERY: Duration = Duration::from_millis(250);

/// The stages that a job tells, by the names that the pages show them by.
const FINDING: &str = "finding_speech";
const READING: &str = "reading_sound";
const WRITING: &str = "writing";

/// The most clips matched to a profile at once.
const MOST_CLIPS: usize = 256;

/// A move of a Volume under this is none, so that a clip matched again moves by nothing (as
/// Level Matcher's).
const SMALLEST_GAIN_DB: f64 = 0.001;

// ---------------------------------------------------------------------------------------------
// The job `leveler`
// ---------------------------------------------------------------------------------------------

/// The fields of a job `leveler`, read.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    /// The id of its media.
    media: Id,
    /// The Leveler whose envelope it makes.
    settings: DialogueLeveler,
    /// The samples a second that the sound is measured at.
    rate: u32,
}

/// The fields of the job of `params` (its `kind` aside): `media`; `settings`, a Dialogue
/// Leveler, a new one's where it is left out or `null`, its Output Gain from 0 to 6 dB; and
/// `rate`, from 8000 to 384000, 48000 where it is left out.
fn read_fields(params: &Value) -> Result<Asked, String> {
    let media = params
        .get("media")
        .and_then(Value::as_str)
        .ok_or("a job leveler names its media: media")?
        .to_owned();
    let settings = match params.get("settings") {
        None | Some(Value::Null) => DialogueLeveler::default(),
        Some(value) => DialogueLeveler::deserialize(value)
            .map_err(|error| format!("settings are those of a Dialogue Leveler: {error}"))?,
    };
    let checked = SoundAi {
        dialogue_leveler: Some(settings),
        ..SoundAi::default()
    };
    if checked.check().is_err() {
        return Err("the Output Gain of a Dialogue Leveler is from 0 to 6 dB".to_owned());
    }
    let rate = match params.get("rate") {
        None | Some(Value::Null) => RATE,
        Some(value) => value
            .as_u64()
            .and_then(|rate| u32::try_from(rate).ok())
            .filter(|rate| (LOWEST_RATE..=HIGHEST_RATE).contains(rate))
            .ok_or_else(|| {
                format!(
                    "rate is a number of samples a second, from {LOWEST_RATE} to {HIGHEST_RATE}"
                )
            })?,
    };
    Ok(Asked {
        media,
        settings,
        rate,
    })
}

/// The media `id` of `project`, which has sound.
fn media_of<'a>(project: &'a Project, id: &str) -> Result<&'a Media, String> {
    let media = project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
        .ok_or_else(|| format!("there is no media {id}"))?;
    if media.facts.audio.is_none() {
        return Err(format!("media {id} has no sound"));
    }
    Ok(media)
}

/// How long `media` lasts, in microseconds, rounded down (as `media_io::Sound` counts it).
fn length_us(media: &Media) -> i64 {
    micros(media.facts.duration.ticks, media.facts.duration.scale)
}

/// `ticks` of `scale` a second, in microseconds, rounded down; 0 of no scale.
fn micros(ticks: i64, scale: u32) -> i64 {
    if scale == 0 {
        return 0;
    }
    let micros = i128::from(ticks) * 1_000_000 / i128::from(scale);
    i64::try_from(micros).unwrap_or(if micros < 0 { i64::MIN } else { i64::MAX })
}

/// The failure of a job whose derived cache could not be read or written.
fn stored(error: &StoreError) -> JobFailure {
    JobFailure::new(
        if matches!(error, StoreError::Full) {
            "disk_space"
        } else {
            "failed"
        },
        error.to_string(),
    )
}

/// What a job gives once its series holds every block: no change, and the blocks held.
fn outcome(series: &Series) -> JobOutcome {
    JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_| true),
        result: json!({ "done": series.done() }),
        unrecorded: false,
    }
}

/// Run the job `leveler` (see the module): every block of the envelope of the media that its
/// series lacks made and kept; nothing changes in the project. Its result is the blocks held, as
/// runs (`done`).
///
/// # Errors
/// Fields that it does not take, or that name no media of sound (`job_fields`); Silero is not
/// installed where the speech of the media is not found yet (`model`); the job was cancelled
/// (`cancelled`) or gave way (`yielded`); the media could not be read, or the derived cache
/// written (`failed`).
pub fn run_leveler(
    context: &mut VideoJobContext<'_>,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let project = context.parts.state.blocking_lock().snapshot();
    leveler_of(context, params, &project)
}

/// Make the envelope against the same snapshot that an enclosing mix will measure.
pub(super) fn leveler_of(
    context: &mut VideoJobContext<'_>,
    params: &Value,
    project: &Project,
) -> Result<JobOutcome, JobFailure> {
    let asked = read_fields(params).map_err(|message| JobFailure::new("job_fields", message))?;
    let parts = Arc::clone(&context.parts);
    let media = media_of(project, &asked.media)
        .map_err(|message| JobFailure::new("job_fields", message))?;
    let id = plan::leveler_id(media, &asked.settings, asked.rate);
    let series = Series::open(&parts.stores, &id, LEVELER_CHUNK, ENCODING)
        .map_err(|error| stored(&error))?;
    let making = Making {
        settings: asked.settings,
        rate: asked.rate,
        length_us: length_us(media),
    };
    let held = series.done();
    let whole = making.lacking(&held).is_empty();
    if whole && speech_held(&parts, media, 0, making.length_us) {
        return Ok(outcome(&series));
    }
    (context.progress)(Progress {
        stage: FINDING,
        share: 0.0,
        done: Some(held),
        eta: None,
    });
    // The speech is found where it is missing, for the methods that measure clips of the media
    // too (see the module); where the envelope is whole already, finding it fails nothing.
    let vad = match vad_of(context, media) {
        Ok(vad) => vad,
        Err(_) if whole => return Ok(outcome(&series)),
        Err(failure) => return Err(failure),
    };
    if whole {
        return Ok(outcome(&series));
    }
    let segments = speech_in(&vad, 0, making.length_us).map_err(|error| stored(&error))?;
    let sound = media_io::Sound::open(media, asked.rate, 1)
        .map_err(|fault| JobFailure::new("failed", fault.message))?;
    let mut sounds = OfMedia { sound, start_us: 0 };
    let mut watching = Watching {
        context,
        told: None,
    };
    making.make(&series, &mut sounds, &segments, &mut watching)?;
    Ok(outcome(&series))
}

/// The lane of a job `leveler` (video spec §7.3): the processor, where Silero and the measure
/// run.
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The jobs `leveler` that `project` asks of the engine (video spec §7.6): one of each media and
/// settings of the Leveler in force on a clip of a track of sound, on any timeline, in the order
/// of the timelines and of their clips (those that an export of the timeline waits for,
/// `sound::plan::needed`). Nothing is read but the project; a project that sets no sound by
/// models asks none, without looking at its clips' sound.
#[must_use]
pub fn wanted(project: &Project) -> Vec<Value> {
    let mut jobs = Vec::new();
    if !plan::any_set(project) {
        return jobs;
    }
    for timeline in &project.timelines {
        plan::needed(project, timeline, (i64::MIN, i64::MAX), true, &mut jobs);
    }
    jobs.retain(|job| job.get("kind").and_then(Value::as_str) == Some(KIND));
    jobs
}

/// The series that a job of `params` makes, by the id of its media: the one that its plan names
/// (`sound::plan::leveler_id`), as the job opens it.
///
/// # Errors
/// Fields that it does not take, or that name no media of sound (`-32602`, `job_fields`).
pub fn series_ids(
    _parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let refused =
        |message: String| Fault::params(message).with_data(json!({"reason": "job_fields"}));
    let asked = read_fields(params).map_err(refused)?;
    let media = media_of(project, &asked.media).map_err(refused)?;
    let id = plan::leveler_id(media, &asked.settings, asked.rate);
    Ok(vec![(media.id.clone(), id)])
}

/// Where the sound measured is read from: a media's (`media_io::Sound`) in the engine; a sound
/// made up in the tests.
trait Sounds {
    /// The samples from `from_us` to `to_us` microseconds after the start of what is measured,
    /// interleaved over its channels; silence beyond the media.
    fn read(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure>;
}

/// The sound of a media from `start_us` of media time on.
struct OfMedia {
    sound: media_io::Sound,
    start_us: i64,
}

impl Sounds for OfMedia {
    fn read(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure> {
        self.sound
            .read(self.start_us + from_us, self.start_us + to_us)
            .map_err(|fault| JobFailure::new("failed", fault.message))
    }
}

/// What a measure is told by, and tells: whether it is to stop now, and how far it is.
trait Watched {
    /// Why it is to stop before its next piece (cancelled; or an engine's own job that is to give
    /// way); none where it goes on.
    fn stopped(&mut self) -> Option<JobFailure>;

    /// It is at `stage`, `share` (0 to 1) of the way, its series holding `done`.
    fn tell(&mut self, stage: &'static str, share: f64, done: Option<&Ranges>);
}

/// The job as the queue runs it: its cancel, whether it is to give way, and its progress, told at
/// most every [`TELL_EVERY`] within a stage.
struct Watching<'c, 'a> {
    context: &'c mut VideoJobContext<'a>,
    /// When it was last told, and of which stage.
    told: Option<(Instant, &'static str)>,
}

impl Watched for Watching<'_, '_> {
    fn stopped(&mut self) -> Option<JobFailure> {
        if self.context.cancelled() {
            Some(JobFailure::new("cancelled", "the job was cancelled"))
        } else if self.context.should_yield() {
            Some(JobFailure::new(
                "yielded",
                "the job gave way, and measures again when it is asked again",
            ))
        } else {
            None
        }
    }

    fn tell(&mut self, stage: &'static str, share: f64, done: Option<&Ranges>) {
        let soon = self
            .told
            .is_some_and(|(at, told)| told == stage && at.elapsed() < TELL_EVERY);
        if soon {
            return;
        }
        self.told = Some((Instant::now(), stage));
        (self.context.progress)(Progress {
            stage,
            share,
            done: done.cloned(),
            eta: None,
        });
    }
}

/// Dropped when the connection aborts or cancels its measurement future.
struct StopMeasure(Cancel);

impl Drop for StopMeasure {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

struct Measuring<'a>(&'a Cancel);

impl Watched for Measuring<'_> {
    fn stopped(&mut self) -> Option<JobFailure> {
        self.0
            .is_cancelled()
            .then(|| JobFailure::new("cancelled", "measurement cancelled"))
    }

    fn tell(&mut self, _stage: &'static str, _share: f64, _done: Option<&Ranges>) {}
}

#[cfg(test)]
struct Quiet;

#[cfg(test)]
impl Watched for Quiet {
    fn stopped(&mut self) -> Option<JobFailure> {
        None
    }

    fn tell(&mut self, _stage: &'static str, _share: f64, _done: Option<&Ranges>) {}
}

/// What a job makes: the envelope of `settings` of a media of `length_us` microseconds, measured
/// at `rate`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Making {
    settings: DialogueLeveler,
    rate: u32,
    length_us: i64,
}

impl Making {
    /// How many blocks of 100 ms the envelope has.
    fn blocks(&self) -> usize {
        leveler::blocks_of(self.length_us)
    }

    /// The runs of the blocks of the envelope that `held` does not hold.
    fn lacking(&self, held: &Ranges) -> Vec<[i64; 2]> {
        match i64::try_from(self.blocks()) {
            Ok(count) if count > 0 => held.gaps(0, count - 1),
            _ => Vec::new(),
        }
    }

    /// Measure the sound that `sounds` reads, whose speech lies in `speech` (microseconds from its
    /// start), and put into `series` each block of its envelope that the series lacks, as
    /// `watched` tells and is told: nothing is put of a measure that stops.
    fn make(
        &self,
        series: &Series,
        sounds: &mut dyn Sounds,
        speech: &[[i64; 2]],
        watched: &mut dyn Watched,
    ) -> Result<(), JobFailure> {
        let blocks = self.blocks();
        let cells = cells_of(
            sounds,
            self.length_us,
            (Layout::Mono, self.rate),
            None,
            watched,
        )?;
        let momentary = leveler::momentary(&cells, blocks);
        let said = leveler::speech_blocks(speech, blocks);
        let gains = leveler::envelope(&momentary, &said, &self.settings);
        let held = series.done();
        for (block, gain) in gains.iter().enumerate() {
            let Ok(item) = i64::try_from(block) else {
                break;
            };
            if held.contains(item) {
                continue;
            }
            series
                .put(item, &gain.to_le_bytes())
                .map_err(|error| stored(&error))?;
        }
        series.flush().map_err(|error| stored(&error))?;
        watched.tell(WRITING, 1.0, Some(&series.done()));
        Ok(())
    }
}

/// `done` microseconds of `whole`, as a share from 0 to 1.
#[allow(
    clippy::cast_precision_loss,
    reason = "microseconds of media, far below 2^52"
)]
fn share_of(done: i64, whole: i64) -> f64 {
    if whole <= 0 {
        1.0
    } else {
        (done as f64 / whole as f64).clamp(0.0, 1.0)
    }
}

/// The mean of the channels of each frame of `samples`, which interleaves `channels`.
fn mono(samples: &[f32], channels: usize) -> Vec<f32> {
    let count = f32::from(u16::try_from(channels.max(1)).unwrap_or(u16::MAX));
    samples
        .chunks_exact(channels.max(1))
        .map(|frame| frame.iter().sum::<f32>() / count)
        .collect()
}

/// The energy after the K filter of BS.1770 (`clavilux_audio::loudness`, the weights of the
/// channels of `layout`) of each cell of 10 ms of the `length_us` microseconds that `sounds` reads
/// at `rate` in the channels of `layout`, read 10 s at a time; the channels averaged into
/// `spectrum` where it is given. The last cell, where it is not whole, is not counted (as BS.1770
/// drops a block that is not). It stops, as `watched` says, before each piece.
fn cells_of(
    sounds: &mut dyn Sounds,
    length_us: i64,
    (layout, rate): (Layout, u32),
    mut spectrum: Option<&mut Spectrum>,
    watched: &mut dyn Watched,
) -> Result<Vec<f64>, JobFailure> {
    let (mut tap, mut reader) = loudness_tap(rate, layout, false);
    let channels = layout.channels().max(1);
    // The tap keeps the cells of 320 ms: what it is given at once is read off it half as long.
    let most = (tap.cell() * LOUDNESS_CELLS_KEPT / 2).max(1);
    let mut cells = Vec::new();
    let mut planar: Vec<Vec<f32>> = vec![Vec::new(); channels];
    let mut from_us = 0;
    while from_us < length_us {
        if let Some(stop) = watched.stopped() {
            return Err(stop);
        }
        let to_us = from_us.saturating_add(PIECE_US).min(length_us);
        let read = sounds.read(from_us, to_us)?;
        let samples = &read[..read.len() / channels * channels];
        if let Some(spectrum) = spectrum.as_deref_mut() {
            spectrum.push(&mono(samples, channels));
        }
        for (channel, into) in planar.iter_mut().enumerate() {
            into.clear();
            into.extend(samples.iter().skip(channel).step_by(channels));
        }
        let frames = samples.len() / channels;
        let mut at = 0;
        while at < frames {
            let end = frames.min(at + most);
            let parts: Vec<&[f32]> = planar.iter().map(|channel| &channel[at..end]).collect();
            tap.take(&parts);
            reader.drain(|cell| cells.push(cell.energy));
            at = end;
        }
        from_us = to_us;
        watched.tell(READING, share_of(from_us, length_us), None);
    }
    Ok(cells)
}

/// The VAD blocks of a media of `length_us` microseconds (§6.3: one each 32 ms).
fn vad_blocks(length_us: i64) -> i64 {
    let length = length_us.max(0);
    length / VAD_BLOCK_US + i64::from(length % VAD_BLOCK_US != 0)
}

/// The runs of the VAD blocks over `from_us` to `to_us` of `media` that `series` (its VAD series)
/// does not hold.
fn vad_lacking(series: &Series, media: &Media, from_us: i64, to_us: i64) -> Vec<[i64; 2]> {
    let count = vad_blocks(length_us(media));
    let first = from_us.max(0) / VAD_BLOCK_US;
    let last = ((to_us - 1) / VAD_BLOCK_US).min(count - 1);
    if count == 0 || to_us <= from_us || last < first {
        return Vec::new();
    }
    series.done().gaps(first, last)
}

/// Whether the VAD series of `media` holds every block over `from_us` to `to_us`, without making
/// any.
fn speech_held(parts: &VideoParts, media: &Media, from_us: i64, to_us: i64) -> bool {
    Series::open(&parts.stores, &vad_id(media), VAD_CHUNK, Encoding::Packed)
        .is_ok_and(|series| vad_lacking(&series, media, from_us, to_us).is_empty())
}

/// The microseconds of sample `sample` of 16 kHz (62.5 each).
fn us_of_16k(sample: usize) -> i64 {
    i64::try_from(sample).map_or(i64::MAX, |sample| sample.saturating_mul(125) / 2)
}

/// The stretches of speech from `from_us` to `to_us` of a media whose VAD series is `series`:
/// Silero's segments (its defaults) of the probabilities that the series holds of the blocks of
/// 32 ms over them (a block not held is no speech), each in microseconds from `from_us`, within
/// the stretch.
fn speech_in(series: &Series, from_us: i64, to_us: i64) -> Result<Vec<[i64; 2]>, StoreError> {
    if to_us <= from_us {
        return Ok(Vec::new());
    }
    let first = from_us.max(0) / VAD_BLOCK_US;
    let last = (to_us - 1) / VAD_BLOCK_US;
    let mut probabilities = Vec::new();
    for block in first..=last {
        let held = series.get(block)?;
        let byte = held.and_then(|bytes| bytes.first().copied()).unwrap_or(0);
        probabilities.push(f32::from(byte) / 255.0);
    }
    let samples = probabilities.len() * silero::CHUNK;
    let origin = first * VAD_BLOCK_US;
    let length = to_us - from_us;
    let found = silero::segments(&probabilities, &VadOptions::default(), samples);
    Ok(found
        .into_iter()
        .filter_map(|segment| {
            let begins = (origin + us_of_16k(segment.start) - from_us).clamp(0, length);
            let ends = (origin + us_of_16k(segment.end) - from_us).clamp(0, length);
            (begins < ends).then_some([begins, ends])
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// Capture and Apply
// ---------------------------------------------------------------------------------------------

/// Whether `method` is one of this module's: `sound.dialogue_profile` and
/// `sound.match_dialogue`.
#[must_use]
pub fn is_method(method: &str) -> bool {
    matches!(method, PROFILE | MATCH)
}

/// The params of `sound.dialogue_profile`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileAsked {
    timeline: Id,
    clip: Id,
}

/// The params of `sound.match_dialogue`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchAsked {
    timeline: Id,
    clips: Vec<Id>,
    profile: Profile,
    /// The revision that it is asked at: refused as stale where the project is at another.
    #[serde(default)]
    revision: Option<u64>,
}

/// What is measured of a clip of sound, and what its match changes of it.
#[derive(Clone, Debug)]
struct Target {
    /// Its id.
    clip: Id,
    /// Its media, as the snapshot that it was found in has it.
    media: Media,
    /// The part of its media that it plays, in microseconds of media time.
    from_us: i64,
    to_us: i64,
    /// The channels of its track, as they are read and weighed.
    layout: Layout,
    /// Its Volume.
    volume: AudioParam,
    /// Its equaliser.
    eq: Equalizer,
    /// The Dialogue Leveler in force on it, else a new one: the settings of the job that finds the
    /// speech of its media where that is missing.
    leveler: DialogueLeveler,
    /// Its own sound by models.
    own: Option<SoundAi>,
    /// The Dialogue Separator in force on it.
    separator: Option<DialogueSeparator>,
    isolation: Option<f64>,
}

/// A refusal of params, of `reason`, saying `message`, naming `what` (`"clip"`, `"timeline"`) as
/// `id`.
fn refused_params(message: String, reason: &str, what: &str, id: &str) -> Fault {
    let mut data = Map::new();
    data.insert("reason".to_owned(), Value::from(reason));
    data.insert(what.to_owned(), Value::from(id));
    Fault::params(message).with_data(Value::Object(data))
}

/// The layout of the channels of `track`, as an analysis of its sound weighs them.
fn layout_of(track: &Track) -> Layout {
    let audio = &track.audio;
    match audio.format {
        TrackFormat::Mono => Layout::Mono,
        TrackFormat::Stereo => Layout::Stereo,
        TrackFormat::FiveOne => Layout::Surround51,
        TrackFormat::Adaptive => Layout::discrete(usize::from(audio.channels)),
    }
}

/// The places of its media, in ticks of `begins`'s scale, from which and to which `clip` (of a
/// timeline of `rate`, beginning in its media at `begins`) plays: the lowest of its path to where
/// it reaches, its speed points and all.
fn source_ticks(clip: &Clip, rate: Rate, begins: Time) -> (i64, i64) {
    if let Some(Ok(course)) = clip
        .retime
        .as_ref()
        .map(|retime| retime.course(clip.length))
    {
        let (lowest, _) = course.shown(0, 0, rate, begins.scale);
        let reach = course.reach(0, 0, rate, begins.scale);
        return (
            begins.ticks.saturating_add(lowest),
            begins.ticks.saturating_add(reach),
        );
    }
    let span = span::source_span(clip, rate, begins.scale);
    (begins.ticks, begins.ticks.saturating_add(span))
}

/// The clip `clip` of timeline `timeline` of `project`, as it is measured and matched.
///
/// # Errors
/// The timeline or the clip is not there (`-32602`, `missing`); the clip is not on a track of
/// sound (`not_sound`), or not cut from media that has sound (`no_media`).
fn target_of(project: &Project, timeline: &str, clip: &str) -> Result<Target, Fault> {
    let of = project
        .timelines
        .iter()
        .find(|of| of.id == timeline)
        .ok_or_else(|| {
            refused_params(
                format!("there is no timeline {timeline}"),
                "missing",
                "timeline",
                timeline,
            )
        })?;
    let (track, found) = of
        .tracks
        .iter()
        .find_map(|track| {
            track
                .clips
                .iter()
                .find(|found| found.id == clip)
                .map(|found| (&**track, &**found))
        })
        .ok_or_else(|| {
            refused_params(
                format!("there is no clip {clip} on timeline {timeline}"),
                "missing",
                "clip",
                clip,
            )
        })?;
    if track.kind != TrackKind::Audio {
        let message = format!("clip {clip} is not on a track of sound");
        return Err(refused_params(message, "not_sound", "clip", clip));
    }
    let media = found
        .media()
        .and_then(|media| project.media.iter().find(|of| of.id == *media))
        .map(|media| &**media)
        .filter(|media| media.facts.audio.is_some())
        .ok_or_else(|| {
            let message = format!("clip {clip} is not cut from media that has sound");
            refused_params(message, "no_media", "clip", clip)
        })?;
    let begins = found.source_in().unwrap_or(Time { ticks: 0, scale: 1 });
    let (first, last) = source_ticks(found, of.rate, begins);
    let length = length_us(media);
    let from_us = micros(first, begins.scale).clamp(0, length);
    let to_us = micros(last, begins.scale).clamp(from_us, length);
    let forced = sound_ai::in_force(found.ai.sound.as_ref(), track.audio.strip.sound_ai.as_ref());
    Ok(Target {
        clip: found.id.clone(),
        media: Media::clone(media),
        from_us,
        to_us,
        layout: layout_of(track),
        volume: found.gain_db.clone(),
        eq: found.eq.clone(),
        leveler: forced.dialogue_leveler.unwrap_or_default(),
        own: found.ai.sound.clone(),
        separator: forced.dialogue_separator,
        isolation: forced.voice_isolation.map(|v| v.amount),
    })
}

/// A refusal of a failure of the job that finds speech, of its reason, with what it found (a
/// model missing: `{"model"}`).
fn job_fault(failure: &JobFailure) -> Fault {
    let mut data = match &failure.result {
        Some(Value::Object(fields)) => fields.clone(),
        _ => Map::new(),
    };
    data.insert("reason".to_owned(), Value::from(failure.reason));
    Fault::new(rpc::REFUSED, failure.message.clone()).with_data(Value::Object(data))
}

/// A refusal of a derived cache that could not be read.
fn store_fault(error: &StoreError) -> Fault {
    Fault::new(rpc::CANNOT_READ, error.to_string()).with_data(json!({"reason": "failed"}))
}

/// The refusal of a clip in which no speech is heard.
fn no_speech(clip: &str) -> Fault {
    Fault::new(rpc::REFUSED, format!("no speech is heard in clip {clip}"))
        .with_data(json!({"reason": "no_speech", "clip": clip}))
}

/// The VAD series of the media of `target`, holding every block of the part that it plays: where
/// it does not, a job `leveler` of the media is asked as `asker` and waited for, which makes them.
///
/// # Errors
/// The cache cannot be read (`-32002`); the job failed (`-32001`, its reason: `model` where Silero
/// is not installed); the blocks are not there after it.
fn speech_series(
    parts: &VideoParts,
    asker: Kind,
    target: &Target,
    cancel: &Cancel,
) -> Result<Series, Fault> {
    let media = &target.media;
    let series = Series::open(&parts.stores, &vad_id(media), VAD_CHUNK, Encoding::Packed)
        .map_err(|error| store_fault(&error))?;
    if vad_lacking(&series, media, target.from_us, target.to_us).is_empty() {
        return Ok(series);
    }
    let job = plan::leveler_job(&media.id, &target.leveler);
    parts
        .jobs
        .ask_and_wait(asker, job, cancel)
        .map_err(|failure| job_fault(&failure))?;
    if vad_lacking(&series, media, target.from_us, target.to_us).is_empty() {
        Ok(series)
    } else {
        Err(Fault::new(
            rpc::CANNOT_READ,
            format!("the speech of media {} was not found", media.id),
        )
        .with_data(json!({"reason": "failed"})))
    }
}

/// The seconds of media time at the centre of block `block` of a part that begins at `from_us`.
#[allow(
    clippy::cast_precision_loss,
    reason = "microseconds of media, far below 2^52"
)]
fn centre_seconds(from_us: i64, block: usize) -> f64 {
    let block = i64::try_from(block).unwrap_or(i64::MAX);
    let centre = from_us
        .saturating_add(block.saturating_mul(leveler::BLOCK_US))
        .saturating_add(leveler::BLOCK_US / 2);
    centre as f64 / 1e6
}

/// The Volume of each of `blocks` blocks from `from_us` on, at its centre, in dB.
fn volume_of(volume: &AudioParam, from_us: i64, blocks: usize) -> Vec<f64> {
    if let Some(fixed) = volume.fixed() {
        return vec![fixed; blocks];
    }
    (0..blocks)
        .map(|block| volume.value_at(centre_seconds(from_us, block)))
        .collect()
}

/// What is measured of `target` (see the module), its speech found first where it is missing, as
/// `asker` asks.
///
/// # Errors
/// As [`speech_series`]; the sound of its media cannot be read (`-32002`).
fn measure(
    parts: &VideoParts,
    asker: Kind,
    target: &Target,
    cancel: &Cancel,
) -> Result<Measured, Fault> {
    if cancel.is_cancelled() {
        return Err(Fault::params("measurement cancelled").with_data(json!({"reason":"cancelled"})));
    }
    let vad = speech_series(parts, asker, target, cancel)?;
    let segments =
        speech_in(&vad, target.from_us, target.to_us).map_err(|error| store_fault(&error))?;
    let length_us = target.to_us - target.from_us;
    let blocks = leveler::blocks_of(length_us);
    let speech = leveler::speech_blocks(&segments, blocks);
    let channels = u16::try_from(target.layout.channels()).unwrap_or(2);
    let sound = media_io::Sound::open(&target.media, RATE, channels)?;
    let mut sounds = OfMedia {
        sound,
        start_us: target.from_us,
    };
    let mut spectrum = Spectrum::new(RATE, speech.clone());
    let cells = cells_of(
        &mut sounds,
        length_us,
        (target.layout, RATE),
        Some(&mut spectrum),
        &mut Measuring(cancel),
    )
    .map_err(|failure| Fault::new(rpc::CANNOT_READ, failure.message))?;
    let volume = volume_of(&target.volume, target.from_us, blocks);
    Ok(matcher::measured(&cells, &speech, &volume, &spectrum))
}

/// The power of the K filter of BS.1770 at the centre of each band, at 48 kHz: how much each band
/// counts in a loudness.
fn k_weights() -> [f64; BANDS] {
    let filter = KFilter::new(RATE);
    matcher::centres().map(|centre| filter.power_at(centre, RATE))
}

/// The response of a clip's equaliser at the centre of each band, in dB, as the engine's
/// equaliser gives it at 48 kHz (0 dB where it is off).
fn eq_db_of(eq: &Equalizer) -> [f64; BANDS] {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the centres of the bands as the curve of the equaliser takes them"
    )]
    let freqs: Vec<f32> = matcher::centres()
        .iter()
        .map(|&centre| centre as f32)
        .collect();
    let curve = eq_response(eq, RATE, &freqs);
    std::array::from_fn(|band| curve.get(band).map_or(0.0, |&db| f64::from(db)))
}

/// The profile of `target` (Capture), measured as `asker` asks.
///
/// # Errors
/// As [`measure`]; no speech is heard in it (`-32001`, `no_speech`).
fn profile_of(
    parts: &VideoParts,
    asker: Kind,
    target: &Target,
    cancel: &Cancel,
) -> Result<Profile, Fault> {
    let measured = measure(parts, asker, target, cancel)?;
    matcher::profile(&measured, &eq_db_of(&target.eq), &k_weights())
        .ok_or_else(|| no_speech(&target.clip))
}

/// The changes that match each of `matched` (a clip and what its match sets) of timeline
/// `timeline`, as the wire writes them: a `set_clip` of its equaliser; a `nudge_clip_gain` of its
/// Volume, keys and all, not of the clips linked to it, where it moves by
/// [`SMALLEST_GAIN_DB`] or more; and, where its ambience is lowered, a `set_clip_ai` of its own
/// sound by models with the Dialogue Separator in force (a new one where none is), on, at that
/// ambience.
fn changes_of(timeline: &str, matched: &[(&Target, Matched)]) -> Vec<Value> {
    let mut changes = Vec::with_capacity(matched.len() * 3);
    for (target, made) in matched {
        changes.push(json!({
            "op": "set_clip",
            "timeline": timeline,
            "id": target.clip,
            "eq": made.eq,
        }));
        if made.gain_db.abs() >= SMALLEST_GAIN_DB {
            changes.push(json!({
                "edit": "nudge_clip_gain",
                "timeline": timeline,
                "clips": [target.clip],
                "delta_db": made.gain_db,
                "linked": false,
            }));
        }
        if let Some(ambience_db) = made.ambience_db {
            let separator = DialogueSeparator {
                on: true,
                ambience_db,
                ..target.separator.unwrap_or_else(|| DialogueSeparator {
                    // Enabling the separator supersedes Voice Isolation.
                    // Carry over its attenuation of the background stem.
                    background_db: -0.6 * target.isolation.unwrap_or(0.0),
                    ..DialogueSeparator::default()
                })
            };
            let sound = SoundAi {
                dialogue_separator: Some(separator),
                ..target.own.clone().unwrap_or_default()
            };
            changes.push(json!({
                "op": "set_clip_ai",
                "timeline": timeline,
                "clip": target.clip,
                "sound": sound,
            }));
        }
    }
    changes
}

/// The changes that match `targets` of timeline `timeline` to `profile` (Apply), each measured as
/// `asker` asks; a clip in which no speech is heard is left as it is.
///
/// # Errors
/// As [`measure`]; no speech is heard in any of them (`-32001`, `no_speech`).
fn worked_out(
    parts: &VideoParts,
    asker: Kind,
    timeline: &str,
    profile: &Profile,
    targets: &[Target],
    cancel: &Cancel,
) -> Result<(Vec<Value>, Vec<Id>), Fault> {
    let mut skipped = Vec::new();
    let weights = k_weights();
    let mut matched = Vec::with_capacity(targets.len());
    for target in targets {
        let measured = measure(parts, asker, target, cancel)?;
        let ambience = target
            .separator
            .map_or(0.0, |separator| separator.ambience_db);
        if let Some(made) = matcher::matched(profile, &measured, &weights, ambience) {
            matched.push((target, made));
        } else {
            skipped.push(target.clip.clone());
        }
    }
    if matched.is_empty() {
        return Err(
            Fault::new(rpc::REFUSED, "no speech is heard in any of the clips")
                .with_data(json!({"reason": "no_speech"})),
        );
    }
    Ok((changes_of(timeline, &matched), skipped))
}

/// Refuse clips that are none, more than [`MOST_CLIPS`], or one named twice (`-32602`, `clips`).
fn check_clips(clips: &[Id]) -> Result<(), Fault> {
    let refused = |message: String| Fault::params(message).with_data(json!({"reason": "clips"}));
    if clips.is_empty() || clips.len() > MOST_CLIPS {
        return Err(refused(format!(
            "a match takes from 1 to {MOST_CLIPS} clips, not {}",
            clips.len()
        )));
    }
    let mut seen = BTreeSet::new();
    if let Some(twice) = clips.iter().find(|clip| !seen.insert(clip.as_str())) {
        return Err(refused(format!("clip {twice} is named twice")));
    }
    Ok(())
}

/// The answer `result` to the request `id`, queued on `connection`.
fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}

/// `sound.dialogue_profile`: the profile of the clip, measured off the state on a thread of its
/// own.
///
/// # Errors
/// As [`target_of`] and [`profile_of`].
async fn captured(engine: &Engine, asker: Kind, params: ProfileAsked) -> Result<Profile, Fault> {
    let project = crate::session::snapshot(engine).await;
    let target = target_of(&project, &params.timeline, &params.clip)?;
    let parts = engine.video_parts();
    let stop = StopMeasure(Cancel::new());
    let cancel = stop.0.clone();
    tokio::task::spawn_blocking(move || profile_of(&parts, asker, &target, &cancel))
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// `sound.match_dialogue`: the clips measured off the state on a thread of their own, against the
/// project at the revision asked (else as it is), and the changes applied as one transaction of
/// the client bound to that revision, answered as `transaction.apply` answers.
///
/// # Errors
/// The clips or the profile are not ones that it takes (`-32602`, `clips`, `profile`); the
/// project is at another revision than the one given, or changed while the clips were measured
/// (`-32001`, `stale_revision`); as [`target_of`] and [`worked_out`]; the transaction is refused.
async fn apply_match(
    engine: &Engine,
    connection: &Connection,
    asker: Kind,
    id: &RawValue,
    params: MatchAsked,
) -> Result<Reply, Reply> {
    check_clips(&params.clips)?;
    if !params.profile.is_usable() {
        let fault = Fault::params(format!(
            "a profile is one that sound.dialogue_profile answers: of {}, of numbers",
            matcher::MODEL
        ))
        .with_data(json!({"reason": "profile"}));
        return Err(fault.into());
    }
    let (project, revision) = {
        let state = engine.state.lock().await;
        let now = state.revision();
        if let Some(expected) = params.revision.filter(|expected| *expected != now) {
            return Err(crate::session::stale_revision(expected, now).into());
        }
        (state.snapshot(), now)
    };
    let targets = params
        .clips
        .iter()
        .map(|clip| target_of(&project, &params.timeline, clip))
        .collect::<Result<Vec<Target>, Fault>>()?;
    let parts = engine.video_parts();
    let (timeline, profile) = (params.timeline, params.profile);
    let stop = StopMeasure(Cancel::new());
    let cancel = stop.0.clone();
    let (changes, skipped) = tokio::task::spawn_blocking(move || {
        worked_out(&parts, asker, &timeline, &profile, &targets, &cancel)
    })
    .await
    .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
    crate::session::apply_with_skipped(
        engine,
        connection,
        asker,
        id,
        Some(revision),
        skipped,
        move |_| Ok(changes),
    )
    .await
}

/// `sound.dialogue_profile` and `sound.match_dialogue` (video spec §15.5, §19).
///
/// # Errors
/// The params are not those of the method, or what they name is not there (`-32602`); and as
/// each method says (see [`captured`], [`apply_match`]); a method that is not of this module
/// (`-32601`).
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    match method {
        PROFILE => {
            let asked: ProfileAsked = rpc::params(method, PROFILE_TAKES, params)?;
            let profile = captured(engine, kind, asked).await?;
            Ok(answer(connection, id, &json!({ "profile": profile })))
        }
        MATCH => {
            let asked: MatchAsked = rpc::params(method, MATCH_TAKES, params)?;
            apply_match(engine, connection, kind, id, asked).await
        }
        other => {
            Err(Fault::new(rpc::METHOD_NOT_FOUND, format!("there is no method {other}")).into())
        }
    }
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | bound | what |
    //! |---|---|
    //! | `0.05` dB | a gain of the envelope settled in the middle of 10 s of a steady tone is within this of its share of the difference (the K filter's start and the windows across a change of level are far off) |
    //! | `1e-6` | the energy of a cell of a steady tone of 1 kHz is within this share of the tone's mean square times the K filter's power at 1 kHz |

    use clavilux_model::{Change, History};

    use super::*;
    use crate::video_ai::store::Stores;

    /// How near a settled gain of a measured tone is to its share of the difference, in dB.
    const SETTLED: f64 = 0.05;

    /// A sound made up of a tone of 1 kHz at `rate` in one channel, of an amplitude that changes
    /// at each of `levels` (microseconds from the start, and the amplitude from there); and the
    /// reads asked of it.
    struct Tone {
        rate: u32,
        levels: Vec<(i64, f32)>,
        reads: Vec<(i64, i64)>,
    }

    impl Tone {
        /// The amplitude at sample `sample`.
        fn amplitude(&self, sample: i64) -> f32 {
            let at = sample * 1_000_000 / i64::from(self.rate);
            self.levels
                .iter()
                .rev()
                .find(|(from, _)| *from <= at)
                .map_or(0.0, |(_, amplitude)| *amplitude)
        }
    }

    impl Sounds for Tone {
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "the samples of a test"
        )]
        fn read(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, JobFailure> {
            self.reads.push((from_us, to_us));
            let rate = i64::from(self.rate);
            let (first, last) = (from_us * rate / 1_000_000, to_us * rate / 1_000_000);
            Ok((first..last)
                .map(|sample| {
                    let phase = std::f64::consts::TAU * 1000.0 * sample as f64 / rate as f64;
                    self.amplitude(sample) * phase.sin() as f32
                })
                .collect())
        }
    }

    /// What a test's job is told by and tells: it stops before its first piece where `stop` is
    /// set, and keeps the stages it is told.
    #[derive(Default)]
    struct Watch {
        stop: bool,
        told: Vec<&'static str>,
    }

    impl Watched for Watch {
        fn stopped(&mut self) -> Option<JobFailure> {
            self.stop
                .then(|| JobFailure::new("yielded", "the test gives way"))
        }

        fn tell(&mut self, stage: &'static str, _share: f64, _done: Option<&Ranges>) {
            self.told.push(stage);
        }
    }

    /// The series of the envelope of `settings` of the sample's media.
    fn series_of(stores: &Stores, settings: &DialogueLeveler) -> Series {
        let project = Project::sample();
        let id = plan::leveler_id(&project.media[0], settings, RATE);
        Series::open(stores, &id, LEVELER_CHUNK, ENCODING).unwrap()
    }

    /// The gain of block `block` of `series`, in dB.
    fn gain_at(series: &Series, block: i64) -> f64 {
        let bytes = series.get(block).unwrap().unwrap();
        f64::from(f32::from_le_bytes(
            <[u8; 4]>::try_from(&bytes[..4]).unwrap(),
        ))
    }

    /// Three stretches of 10 s of a tone: soft, 10 dB louder, and 10 dB louder again.
    fn three_levels() -> Tone {
        let step = 10.0_f32.powf(0.5);
        Tone {
            rate: RATE,
            levels: vec![
                (0, 0.05),
                (10_000_000, 0.05 * step),
                (20_000_000, 0.05 * step * step),
            ],
            reads: Vec::new(),
        }
    }

    #[test]
    fn the_fields_of_a_job_are_read_and_what_it_does_not_take_is_refused() {
        let read = read_fields(&json!({"kind": "leveler", "media": "m1"})).unwrap();
        assert_eq!(read.media, "m1");
        assert_eq!(read.settings, DialogueLeveler::default());
        assert_eq!(read.rate, RATE);
        let lifted = DialogueLeveler {
            preset: sound_ai::LevelerPreset::LiftSoft,
            output_gain_db: 3.0,
            ..DialogueLeveler::default()
        };
        let read =
            read_fields(&json!({"media": "m1", "settings": lifted, "rate": 44_100})).unwrap();
        assert_eq!((read.settings, read.rate), (lifted, 44_100));
        for refused in [
            json!({"settings": {}}),
            json!({"media": 1}),
            json!({"media": "m1", "settings": {"preset": "louder"}}),
            json!({"media": "m1", "settings": {"output_gain_db": 7.0}}),
            json!({"media": "m1", "settings": {"gain": 1.0}}),
            json!({"media": "m1", "rate": 4000}),
            json!({"media": "m1", "rate": "fast"}),
        ] {
            assert!(read_fields(&refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_series_of_a_job_is_the_one_that_the_plan_names() {
        let project = Project::sample();
        let settings = DialogueLeveler {
            background_reduction: true,
            ..DialogueLeveler::default()
        };
        let fields =
            json!({"kind": "leveler", "media": "m1", "settings": settings, "rate": 48_000});
        let asked = read_fields(&fields).unwrap();
        let media = media_of(&project, &asked.media).unwrap();
        let id = plan::leveler_id(media, &settings, RATE);
        assert_eq!(id.kind, KIND);
        assert_eq!(plan::leveler_id(media, &asked.settings, asked.rate), id);
        // Media that is not there, or has no sound, has none.
        assert!(media_of(&project, "m9").is_err());
        let mut silent = project.clone();
        silent.media[0].facts.audio = None;
        assert!(media_of(&silent, "m1").is_err());
        // The sample's media lasts 10 s: 100 blocks.
        let making = Making {
            settings,
            rate: RATE,
            length_us: length_us(media),
        };
        assert_eq!(making.blocks(), 100);
        assert_eq!(making.lacking(&Ranges::new()), [[0, 99]]);
        assert_eq!(
            making.lacking(&Ranges::from(vec![[0, 99]])),
            [] as [[i64; 2]; 0]
        );
    }

    #[test]
    fn the_engine_wants_a_leveler_of_each_media_and_settings_in_force_on_a_clip_of_sound() {
        let mut project = Project::sample();
        assert_eq!(wanted(&project), [] as [Value; 0]);
        let settings = DialogueLeveler {
            output_gain_db: 2.0,
            ..DialogueLeveler::default()
        };
        let levelled = SoundAi {
            dialogue_leveler: Some(settings),
            ..SoundAi::default()
        };
        project.timelines[0].tracks[1].audio.strip.sound_ai = Some(levelled);
        assert_eq!(
            wanted(&project),
            [json!({"kind": "leveler", "media": "m1", "settings": settings, "rate": 48_000})]
        );
        // Voice Isolation alone is the stems job's, not this one's.
        let isolated = SoundAi {
            voice_isolation: Some(sound_ai::VoiceIsolation::default()),
            ..SoundAi::default()
        };
        project.timelines[0].tracks[1].audio.strip.sound_ai = Some(isolated);
        assert_eq!(wanted(&project), [] as [Value; 0]);
    }

    #[test]
    fn a_job_puts_the_envelope_of_each_block_that_its_series_lacks() {
        let stores = Stores::in_memory();
        let settings = DialogueLeveler::default();
        let series = series_of(&stores, &settings);
        // A block held already is kept as it is.
        series.put(7, &99.0_f32.to_le_bytes()).unwrap();
        series.flush().unwrap();
        let making = Making {
            settings,
            rate: RATE,
            length_us: 30_000_000,
        };
        let mut sound = three_levels();
        let mut watch = Watch::default();
        making
            .make(&series, &mut sound, &[[0, 30_000_000]], &mut watch)
            .unwrap();
        assert_eq!(series.done(), Ranges::from(vec![[0, 299]]));
        assert_eq!(gain_at(&series, 7), 99.0);
        // The target is the middle stretch: the soft one is lifted by half of its 10 dB, the loud
        // one cut by half of its.
        assert!(
            (gain_at(&series, 50) - 5.0).abs() < SETTLED,
            "{}",
            gain_at(&series, 50)
        );
        assert!(
            gain_at(&series, 150).abs() < SETTLED,
            "{}",
            gain_at(&series, 150)
        );
        assert!(
            (gain_at(&series, 250) + 5.0).abs() < SETTLED,
            "{}",
            gain_at(&series, 250)
        );
        // Read 10 s at a time, and told as it read and wrote.
        assert_eq!(
            sound.reads,
            [
                (0, 10_000_000),
                (10_000_000, 20_000_000),
                (20_000_000, 30_000_000)
            ]
        );
        assert_eq!(watch.told.last(), Some(&WRITING));
        assert!(watch.told.contains(&READING));
    }

    #[test]
    fn a_job_that_is_stopped_puts_nothing() {
        let stores = Stores::in_memory();
        let settings = DialogueLeveler::default();
        let series = series_of(&stores, &settings);
        let making = Making {
            settings,
            rate: RATE,
            length_us: 30_000_000,
        };
        let mut watch = Watch {
            stop: true,
            ..Watch::default()
        };
        let failed = making
            .make(&series, &mut three_levels(), &[[0, 30_000_000]], &mut watch)
            .unwrap_err();
        assert_eq!(failed.reason, "yielded");
        assert_eq!(series.done(), Ranges::new());
    }

    #[test]
    fn a_job_whose_envelope_is_whole_ends_done_whether_or_not_its_speech_can_be_found() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let jobs = Arc::new(crate::video_ai::jobs::VideoJobs::new());
        let playing = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let parts = VideoParts::for_tests(dir.path(), jobs, &runtime, &playing);
        let settings = DialogueLeveler::default();
        let params =
            json!({"kind": "leveler", "media": "m1", "settings": settings, "rate": 48_000});
        let mut progress = |_: Progress| {};
        let never = || false;
        // Nothing is made yet, and the sample's media is no file: its speech cannot be found.
        {
            let mut context =
                VideoJobContext::for_tests("vj1", KIND, Arc::clone(&parts), &mut progress, &never);
            assert!(run_leveler(&mut context, &params).is_err());
        }
        // Every block held: the job is done, though the speech still cannot be found.
        let series = series_of(&parts.stores, &settings);
        for block in 0..100 {
            series.put(block, &0.0_f32.to_le_bytes()).unwrap();
        }
        series.flush().unwrap();
        let mut context =
            VideoJobContext::for_tests("vj2", KIND, Arc::clone(&parts), &mut progress, &never);
        let done = run_leveler(&mut context, &params).unwrap();
        assert_eq!(done.result, json!({"done": [[0, 99]]}));
        assert_eq!(done.changes, [] as [Value; 0]);
    }

    #[test]
    fn the_cells_of_a_tone_are_its_power_through_the_k_filter() {
        let mut tone = Tone {
            rate: RATE,
            levels: vec![(0, 0.5)],
            reads: Vec::new(),
        };
        let mut spectrum = Spectrum::new(RATE, vec![true; 20]);
        let cells = cells_of(
            &mut tone,
            2_000_000,
            (Layout::Mono, RATE),
            Some(&mut spectrum),
            &mut Quiet,
        )
        .unwrap();
        assert_eq!(cells.len(), 200);
        let wanted = 0.125 * KFilter::new(RATE).power_at(1000.0, RATE);
        // Past the filter's start, each cell is the tone's power through it.
        assert!(cells[10..]
            .iter()
            .all(|cell| (cell / wanted - 1.0).abs() < 1e-6));
        assert!(spectrum.frames() > 0);
    }

    #[test]
    fn the_speech_of_a_stretch_is_read_from_the_vad_series() {
        let stores = Stores::in_memory();
        let project = Project::sample();
        let media = &project.media[0];
        let vad = Series::open(&stores, &vad_id(media), VAD_CHUNK, Encoding::Packed).unwrap();
        for block in 0..313 {
            let byte = if (10..40).contains(&block) { 255 } else { 0 };
            vad.put(block, &[byte]).unwrap();
        }
        vad.flush().unwrap();
        // Speech from block 10 to the one before 40, widened by Silero's 30 ms.
        assert_eq!(
            speech_in(&vad, 0, 3_200_000).unwrap(),
            [[290_000, 1_310_000]]
        );
        // From 1 s on, the same speech as it lies after the start of the stretch.
        assert_eq!(
            speech_in(&vad, 1_000_000, 3_200_000).unwrap(),
            [[0, 310_000]]
        );
        assert_eq!(speech_in(&vad, 5, 5).unwrap(), [] as [[i64; 2]; 0]);
        // 10 s of media: 313 blocks of 32 ms, all of which the series holds.
        assert_eq!(vad_blocks(length_us(media)), 313);
        assert_eq!(vad_lacking(&vad, media, 0, 10_000_000), [] as [[i64; 2]; 0]);
        assert_eq!(vad_lacking(&vad, media, 0, 20_000_000), [] as [[i64; 2]; 0]);
    }

    #[test]
    fn a_clip_of_sound_is_measured_over_the_part_of_its_media_that_it_plays() {
        let project = Project::sample();
        // The clip of A1: 100 frames at 25 a second from the start of its media.
        let target = target_of(&project, "t1", "c2").unwrap();
        assert_eq!((target.from_us, target.to_us), (0, 4_000_000));
        assert_eq!(target.layout, Layout::Stereo);
        assert_eq!(target.leveler, DialogueLeveler::default());
        assert_eq!(target.separator, None);
        let reason = |fault: Fault| fault.data.map(|data| data["reason"].clone());
        assert_eq!(
            reason(target_of(&project, "t1", "c1").unwrap_err()),
            Some(json!("not_sound"))
        );
        assert_eq!(
            reason(target_of(&project, "t1", "c9").unwrap_err()),
            Some(json!("missing"))
        );
        assert_eq!(
            reason(target_of(&project, "t9", "c2").unwrap_err()),
            Some(json!("missing"))
        );
        // A clip trimmed into its media and played twice as fast reads twice its length from there.
        let mut faster = project.clone();
        let clip = &mut faster.timelines[0].tracks[1].clips[0];
        clip.speed = clavilux_model::Speed { num: 2, den: 1 };
        clip.length = 50;
        *clip.source_in_mut().unwrap() = Time {
            ticks: 15_360,
            scale: 15_360,
        };
        let target = target_of(&faster, "t1", "c2").unwrap();
        assert_eq!((target.from_us, target.to_us), (1_000_000, 5_000_000));
    }

    #[test]
    fn matching_sets_the_equaliser_moves_the_volume_and_lowers_the_ambience_in_one_transaction() {
        let project = Project::sample();
        let target = target_of(&project, "t1", "c2").unwrap();
        let eq = Equalizer {
            on: true,
            ..Equalizer::clip()
        };
        let made = Matched {
            gain_db: 3.0,
            eq: eq.clone(),
            ambience_db: Some(-6.0),
        };
        let changes = changes_of("t1", &[(&target, made)]);
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0]["op"], "set_clip");
        assert_eq!(changes[0]["id"], "c2");
        assert_eq!(
            changes[1],
            json!({"edit": "nudge_clip_gain", "timeline": "t1", "clips": ["c2"],
                "delta_db": 3.0, "linked": false})
        );
        assert_eq!(changes[2]["op"], "set_clip_ai");
        // The model takes them as one transaction.
        let mut history = History::new(project);
        let inputs: Vec<Change> = changes
            .into_iter()
            .map(|change| serde_json::from_value(change).unwrap())
            .collect();
        history
            .change(inputs, "desktop", |change, _| change)
            .unwrap();
        let after = history.project();
        let clip = &after.timelines[0].tracks[1].clips[0];
        assert_eq!(clip.eq, eq);
        assert_eq!(clip.gain_db, AudioParam::Fixed(3.0));
        let separator = clip
            .ai
            .sound
            .as_ref()
            .and_then(|sound| sound.dialogue_separator)
            .unwrap();
        assert!(separator.on);
        assert!((separator.ambience_db + 6.0).abs() < 1e-12);
        assert!(separator.voice_db.abs() < 1e-12);
    }

    #[test]
    fn a_gain_too_small_moves_no_volume_and_a_profile_not_drier_sets_no_separator() {
        let project = Project::sample();
        let target = target_of(&project, "t1", "c2").unwrap();
        let made = Matched {
            gain_db: 0.000_5,
            eq: Equalizer {
                on: true,
                ..Equalizer::clip()
            },
            ambience_db: None,
        };
        let changes = changes_of("t1", &[(&target, made)]);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["op"], "set_clip");
    }

    #[test]
    fn the_clips_of_a_match_are_from_1_to_256_each_named_once() {
        assert!(check_clips(&["c2".to_owned()]).is_ok());
        let reason = |clips: &[Id]| {
            check_clips(clips)
                .unwrap_err()
                .data
                .map(|data| data["reason"].clone())
        };
        assert_eq!(reason(&[]), Some(json!("clips")));
        assert_eq!(
            reason(&["c2".to_owned(), "c2".to_owned()]),
            Some(json!("clips"))
        );
        let many: Vec<Id> = (0..257).map(|at| format!("c{at}")).collect();
        assert_eq!(reason(&many), Some(json!("clips")));
        assert!(is_method("sound.dialogue_profile"));
        assert!(is_method("sound.match_dialogue"));
        assert!(!is_method("sound.level"));
    }

    #[test]
    fn a_failure_of_the_job_that_finds_speech_is_refused_by_its_reason_with_what_it_found() {
        let failure = JobFailure {
            reason: "model",
            message: "Silero VAD is not installed".to_owned(),
            result: Some(json!({"model": "silero_vad"})),
        };
        let fault = job_fault(&failure);
        assert_eq!(fault.code, rpc::REFUSED);
        assert_eq!(
            fault.data,
            Some(json!({"model": "silero_vad", "reason": "model"}))
        );
        assert_eq!(
            job_fault(&JobFailure::new("cancelled", "it was")).data,
            Some(json!({"reason": "cancelled"}))
        );
    }
}
