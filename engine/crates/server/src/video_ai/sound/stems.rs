//! The stems of media (video spec §15.1, §6.3, D9, D10): the job `stems`, which processes the
//! sound of media offline into the stems of Voice Isolation, the Dialogue Separator or the Music
//! Remixer (`process.rs`) and keeps them as the blocks of a series of the derived cache, which the
//! mixer mixes with the settings of each clip (`play/mix/stems.rs`, `plan.rs`).
//!
//! # What a job makes
//!
//! `stems {media, process, strong?, rate?, layout}`: the stems of the whole of the media's sound,
//! read as the mixer reads a clip of it whose channels are not mapped (`media_io::Sound`: at
//! [`RATE`], in `layout` channels, libav's layout of that many, counted in media time), into the
//! series that [`plan::stems_id`] names. Block `n` holds the frames from `n × BLOCK` to the one
//! before `(n + 1) × BLOCK` (the last block as long as the media): per stem, in the order of the
//! process, its samples as `f32` little-endian, interleaved over the channels.
//!
//! The channels are processed apart: for Voice Isolation and the Dialogue Separator each alone;
//! for the Music Remixer, whose model hears music in stereo, the first two channels together (the
//! left and the right of every layout of libav) and each other channel alone, its stems the mean
//! of the model's two of it.
//!
//! # Pieces, their overlap and what is kept
//!
//! The sound is processed in pieces of three blocks (30 s), each read with the second before it,
//! on which the piece before it ends: that second is cross-faded linearly from the one piece into
//! the other, so that no seam of the models is heard where two pieces meet. A block is put in the
//! series once it is final (the series writes each chunk once it is whole, and what is left at the
//! end): the first two blocks of a piece as it is made, its last once the piece after it is made
//! and cross-faded into it, or as it is where none follows. A job that is cancelled, fails or
//! gives way (an engine's own, video spec §7.3) stops before its next piece and keeps what it
//! made, the last block of its last piece as it is; asked again, it makes only the pieces that
//! hold a block that is missing, and the second read before a piece that follows a block held
//! already only warms its models up.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_ai::ranges::Ranges;
use clavilux_infer::{Cancel, Device};
use clavilux_model::audio::MOST_CHANNELS;
use clavilux_model::{Id, Media, Project};
use serde_json::{json, Value};

use super::plan::{self, Process, BLOCK, ENCODING, RATE, STEMS_CHUNK};
use super::process;
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io;
use crate::video_ai::store::{Series, SeriesId, StoreError};
use crate::video_ai::VideoParts;

/// The blocks of a piece: what is processed at once.
const BLOCKS_A_PIECE: i64 = 3;

/// The frames of a piece at [`RATE`]: 30 s.
const PIECE: i64 = BLOCKS_A_PIECE * BLOCK;

/// The frames of a second at [`RATE`].
const SECOND: i64 = 48_000;

/// The frames read before a piece, on which the piece before it ends, cross-faded from the one
/// into the other: a second.
const OVERLAP: i64 = SECOND;

/// How often a job tells how far it is, at the most (video spec §7.1).
const TELL_EVERY: Duration = Duration::from_millis(250);

/// The stage that a job tells as it processes.
const STAGE: &str = "processing";

/// The vocals, the drums and the bass that the Music Remixer makes of a stereo sound, each its
/// left and its right.
type Remixed = [(Vec<f32>, Vec<f32>); 3];

/// The fields of a job `stems`, read.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    /// The id of its media.
    media: String,
    process: Process,
    /// Samples a second: [`RATE`], the only rate that the stems are made at.
    rate: u32,
    /// The channels of the stems: its `layout`.
    channels: u16,
}

/// The fields of the job of `params` (its `kind` aside): `media`; `process`, one of `voice`,
/// `separate` and `remix`; `strong`, of `voice` alone, false where it is left out; `rate`, which
/// is [`RATE`] where it is given; and `layout`, the count of the channels, from 1 to the most of a
/// track ([`MOST_CHANNELS`]).
fn read_fields(params: &Value) -> Result<Asked, String> {
    let text = |field: &str| params.get(field).and_then(Value::as_str);
    let media = text("media")
        .ok_or("a job stems names its media: media")?
        .to_owned();
    let strong = match params.get("strong") {
        None | Some(Value::Null) => false,
        Some(value) => value.as_bool().ok_or("strong is true or false")?,
    };
    let name = text("process").ok_or("a job stems names its process: voice, separate or remix")?;
    let process = Process::named(name, strong).ok_or_else(|| {
        format!(
            "there is no process {name:?} of the stems that is strong as asked: a process is \
             voice, separate or remix, and only voice is strong"
        )
    })?;
    let rate = match params.get("rate") {
        None | Some(Value::Null) => RATE,
        Some(value) => value
            .as_u64()
            .and_then(|rate| u32::try_from(rate).ok())
            .ok_or("rate is a number of samples a second")?,
    };
    if rate != RATE {
        return Err(format!(
            "the stems are made at {RATE} samples a second, not at {rate}"
        ));
    }
    let most = u64::from(MOST_CHANNELS);
    let channels = params
        .get("layout")
        .and_then(Value::as_u64)
        .filter(|count| (1..=most).contains(count))
        .and_then(|count| u16::try_from(count).ok())
        .ok_or_else(|| format!("layout is the count of the channels of the stems, 1 to {most}"))?;
    Ok(Asked {
        media,
        process,
        rate,
        channels,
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

/// The frames of the sound of `media` at [`RATE`], counted as the mixer's reader counts them (its
/// duration, to the frame below).
fn frames_of(media: &Media) -> i64 {
    let duration = &media.facts.duration;
    if duration.scale == 0 {
        return 0;
    }
    let frames = i128::from(duration.ticks) * i128::from(RATE) / i128::from(duration.scale);
    i64::try_from(frames.max(0)).unwrap_or(i64::MAX)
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

/// What a job gives once it has made what its series lacked: no change, and the blocks held.
fn outcome(series: &Series) -> JobOutcome {
    JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_| true),
        result: json!({ "done": series.done() }),
        unrecorded: false,
    }
}

/// Run the job `stems`: every block of the stems of the media that its series lacks made and
/// kept; nothing changes in the project. Its result is the blocks held, as runs (`done`).
///
/// # Errors
/// Fields that it does not take, or that name no media of sound (`job_fields`); a model that is
/// not installed or that fails (`model`); the job was cancelled (`cancelled`) or gave way
/// (`yielded`); the media could not be read, or the derived cache written (`failed`).
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let project = context.parts.state.blocking_lock().snapshot();
    of_project(context, params, &project)
}

/// Make stems against the snapshot used by an enclosing mix, without queuing another job.
pub(super) fn of_project(
    context: &mut VideoJobContext<'_>,
    params: &Value,
    project: &Project,
) -> Result<JobOutcome, JobFailure> {
    let asked = read_fields(params).map_err(|message| JobFailure::new("job_fields", message))?;
    let parts = Arc::clone(&context.parts);
    let media = media_of(project, &asked.media)
        .map_err(|message| JobFailure::new("job_fields", message))?;
    let id = plan::stems_id(media, &asked.process, asked.rate, asked.channels);
    let series =
        Series::open(&parts.stores, &id, STEMS_CHUNK, ENCODING).map_err(|error| stored(&error))?;
    let making = Making {
        process: asked.process.clone(),
        channels: usize::from(asked.channels),
        length: frames_of(media),
    };
    let export = params
        .get("export_range")
        .and_then(|range| Some((range[0].as_str()?, range[1].as_i64()?, range[2].as_i64()?)));
    let mut preferred = Ranges::new();
    if let Some(audio) = media.facts.audio.as_ref() {
        for timeline in &project.timelines {
            let (from, to) = match export {
                Some((id, from, to)) if id == timeline.id => (from, to),
                Some(_) => continue,
                None => (i64::MIN, i64::MAX),
            };
            for piece in clavilux_model::resolve::sources_between(timeline, project, from, to) {
                if piece.media != media.id {
                    continue;
                }
                let start = i128::from(piece.source_start) * i128::from(RATE)
                    / i128::from(audio.rate.max(1));
                let duration = i128::from(piece.to - piece.from)
                    * i128::from(RATE)
                    * i128::from(piece.speed.0)
                    / (i128::from(timeline.sample_rate) * i128::from(piece.speed.1.max(1)));
                let end = if piece.reverse {
                    start - duration
                } else {
                    start + duration
                };
                // Include a second on either side, for the overlap between pieces.
                let first = (start.min(end) - i128::from(SECOND)).max(0) / i128::from(PIECE);
                let last = (start.max(end) + i128::from(SECOND)).max(0) / i128::from(PIECE);
                preferred.add(
                    i64::try_from(first).unwrap_or(i64::MAX),
                    i64::try_from(last).unwrap_or(i64::MAX),
                );
            }
        }
    }
    if making
        .lacking(&series.done())
        .iter()
        .all(|&piece| export.is_some() && !preferred.contains(piece))
    {
        return Ok(outcome(&series));
    }
    let sound = media_io::Sound::open(media, RATE, asked.channels)
        .map_err(|fault| JobFailure::new("failed", fault.message))?;
    let cancel = context.cancel.clone();
    let mut models = Models {
        parts: &parts,
        cancel: &cancel,
    };
    let mut sounds = OfMedia {
        sound,
        channels: making.channels,
    };
    let mut watching = Watching {
        preferred,
        export: export.is_some(),
        context,
        told: None,
    };
    making.make(&series, &mut sounds, &mut models, &mut watching)?;
    Ok(outcome(&series))
}

/// The lane of a job `stems` (video spec §7.3): the graphics card where its main model runs there
/// (`Voc_FT` of a strong Voice Isolation, else `DeepFilterNet3`; Spleeter of the Music Remixer),
/// else the processor, as is a job whose fields are not read.
#[must_use]
pub fn lane(parts: &VideoParts, params: &Value) -> Lane {
    let Ok(asked) = read_fields(params) else {
        return Lane::Cpu;
    };
    let main = asked.process.models().first().copied().unwrap_or_default();
    if parts.ai.device_of(main) == Device::Gpu {
        Lane::Gpu
    } else {
        Lane::Cpu
    }
}

/// The jobs `stems` that `project` asks of the engine (video spec §7.6): one of each media, process
/// and count of channels of the clips that have a plan with a process, on any timeline, in the
/// order of the timelines and of their clips. Nothing is read but the project; a project that sets
/// no sound by models asks none, without looking at its clips' sound.
#[must_use]
pub fn wanted(project: &Project) -> Vec<Value> {
    let mut jobs = Vec::new();
    if !plan::any_set(project) {
        return jobs;
    }
    for timeline in &project.timelines {
        plan::needed(project, timeline, (i64::MIN, i64::MAX), false, &mut jobs);
    }
    jobs
}

/// The series that a job of `params` makes, by the id of its media: the one that its plan names
/// (`plan::stems_id`), as the job opens it.
///
/// # Errors
/// Fields that it does not take, or that name no media of sound (`-32602`, `job_fields`).
pub fn series_ids(
    _parts: &VideoParts,
    project: &Project,
    params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    ids_of(project, params)
}

/// [`series_ids`], of `project` alone.
fn ids_of(project: &Project, params: &Value) -> Result<Vec<(Id, SeriesId)>, Fault> {
    let refused =
        |message: String| Fault::params(message).with_data(json!({"reason": "job_fields"}));
    let asked = read_fields(params).map_err(refused)?;
    let media = media_of(project, &asked.media).map_err(refused)?;
    let id = plan::stems_id(media, &asked.process, asked.rate, asked.channels);
    Ok(vec![(media.id.clone(), id)])
}

/// Where a job reads the sound that it processes: the media's (`media_io::Sound`) in the engine; a
/// sound made up in the tests.
trait Sounds {
    /// The frames from `from` to the one before `to` at [`RATE`], interleaved over the channels of
    /// the stems: silence beyond the media.
    fn read(&mut self, from: i64, to: i64) -> Result<Vec<f32>, JobFailure>;
}

/// What processes the channels of a piece (48 kHz, each as long as the sound given): the models of
/// `process.rs` in the engine; fakes in the tests. Each tells how far it is (0..1) to `progress`.
trait Processing {
    /// Voice Isolation of one channel: the voice.
    fn voice(
        &mut self,
        samples: &[f32],
        strong: bool,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<f32>, JobFailure>;

    /// The Dialogue Separator of one channel: the dialogue and its dry version.
    fn separate(
        &mut self,
        samples: &[f32],
        progress: &mut dyn FnMut(f64),
    ) -> Result<(Vec<f32>, Vec<f32>), JobFailure>;

    /// The Music Remixer of two channels: the vocals, the drums and the bass, each two channels.
    fn remix(
        &mut self,
        left: &[f32],
        right: &[f32],
        progress: &mut dyn FnMut(f64),
    ) -> Result<Remixed, JobFailure>;
}

/// What a job is told by, and tells: whether it is to stop now, and how far it is.
trait Watched {
    fn prioritize(&self, _pieces: &mut Vec<i64>) {}
    /// Why the job is to stop before its next piece (cancelled; or an engine's own that is to give
    /// way); none where it goes on.
    fn stopped(&mut self) -> Option<JobFailure>;

    /// It has made `share` (0..1) of what it makes; its series holds `done`.
    fn tell(&mut self, share: f64, done: &Ranges);
}

/// The sound of media for a job, in `channels` channels.
struct OfMedia {
    sound: media_io::Sound,
    channels: usize,
}

/// The microseconds of media time of frame `frames` at [`RATE`]: exact for whole seconds, the
/// only frames that a job reads from and to.
fn micros(frames: i64) -> i64 {
    frames * 125 / 6
}

/// `samples` made `len` long: cut, or followed by silence.
fn fitted(mut samples: Vec<f32>, len: usize) -> Vec<f32> {
    samples.resize(len, 0.0);
    samples
}

impl Sounds for OfMedia {
    fn read(&mut self, from: i64, to: i64) -> Result<Vec<f32>, JobFailure> {
        let read = self
            .sound
            .read(micros(from), micros(to))
            .map_err(|fault| JobFailure::new("failed", fault.message))?;
        let frames = usize::try_from(to - from).unwrap_or(0);
        Ok(fitted(read, frames * self.channels))
    }
}

/// The models of the engine, run as the job's cancel says.
struct Models<'a> {
    parts: &'a VideoParts,
    cancel: &'a Cancel,
}

impl Processing for Models<'_> {
    fn voice(
        &mut self,
        samples: &[f32],
        strong: bool,
        progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<f32>, JobFailure> {
        process::voice(self.parts, samples, strong, self.cancel, progress)
    }

    fn separate(
        &mut self,
        samples: &[f32],
        progress: &mut dyn FnMut(f64),
    ) -> Result<(Vec<f32>, Vec<f32>), JobFailure> {
        process::separate(self.parts, samples, self.cancel, progress)
    }

    fn remix(
        &mut self,
        left: &[f32],
        right: &[f32],
        progress: &mut dyn FnMut(f64),
    ) -> Result<Remixed, JobFailure> {
        // The Music Remixer has no Strong of its own (video spec §3.10): its vocals are Spleeter's.
        process::remix(self.parts, left, right, false, self.cancel, progress)
    }
}

/// The job as the queue runs it: its cancel, whether it is to give way, and its progress, told at
/// most every [`TELL_EVERY`].
struct Watching<'c, 'a> {
    preferred: Ranges,
    export: bool,
    context: &'c mut VideoJobContext<'a>,
    /// When it was last told.
    told: Option<Instant>,
}

impl Watched for Watching<'_, '_> {
    fn prioritize(&self, pieces: &mut Vec<i64>) {
        if self.export {
            pieces.retain(|piece| self.preferred.contains(*piece));
        } else {
            pieces.sort_by_key(|piece| !self.preferred.contains(*piece));
        }
    }

    fn stopped(&mut self) -> Option<JobFailure> {
        if self.context.cancelled() {
            Some(JobFailure::new("cancelled", "the job was cancelled"))
        } else if self.context.should_yield() {
            Some(JobFailure::new(
                "yielded",
                "the job gave way and keeps what it made",
            ))
        } else {
            None
        }
    }

    fn tell(&mut self, share: f64, done: &Ranges) {
        if self.told.is_some_and(|at| at.elapsed() < TELL_EVERY) {
            return;
        }
        self.told = Some(Instant::now());
        (self.context.progress)(Progress {
            stage: STAGE,
            share,
            done: Some(done.clone()),
            eta: None,
        });
    }
}

/// What a job makes: the stems of `process` of a sound of `length` frames at [`RATE`] in
/// `channels` channels.
#[derive(Clone, Debug, PartialEq)]
struct Making {
    process: Process,
    channels: usize,
    length: i64,
}

/// A block of the stems as it is put: its number, and per stem its samples interleaved over the
/// channels.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    block: i64,
    stems: Vec<Vec<f32>>,
}

/// `part` of `whole`, as a share (all of nothing).
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of pieces and channels, far below 2^52"
)]
fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        part as f64 / whole as f64
    }
}

/// The share of the work of a piece of `units` runs of the models where run `unit` (from 0) has
/// done `within` of its own.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of the runs of a piece, a few"
)]
fn of_units(unit: usize, within: f64, units: usize) -> f64 {
    (unit as f64 + within.clamp(0.0, 1.0)) / units.max(1) as f64
}

/// The weight, at frame `index` of a cross-fade of `fade` frames, of the piece that comes in:
/// from near 0 to near 1, on a line.
#[allow(
    clippy::cast_precision_loss,
    reason = "a cross-fade is a second of frames, far below 2^24"
)]
fn fade_in(index: usize, fade: usize) -> f32 {
    (index as f32 + 0.5) / fade as f32
}

/// The frame at the end of the second in which frame `frames` lies: what a job reads to, so that
/// it reads whole seconds.
fn seconds_up(frames: i64) -> i64 {
    if frames <= 0 {
        0
    } else {
        ((frames - 1).div_euclid(SECOND) + 1) * SECOND
    }
}

/// The runs of the Music Remixer over `channels` channels, each the two channels given to its
/// model: the first two together, and each other alone (given as both).
fn remix_units(channels: usize) -> Vec<(usize, usize)> {
    if channels < 2 {
        return (0..channels).map(|at| (at, at)).collect();
    }
    std::iter::once((0, 1))
        .chain((2..channels).map(|at| (at, at)))
        .collect()
}

/// `samples`, of one channel, laid on channel `channel` of `stem`, which interleaves `channels`
/// channels; a channel shorter than the stem leaves the rest of it as it was.
fn lay(stem: &mut [f32], samples: &[f32], channel: usize, channels: usize) {
    for (frame, sample) in stem.chunks_mut(channels).zip(samples) {
        if let Some(into) = frame.get_mut(channel) {
            *into = *sample;
        }
    }
}

/// `made` put into `series` as its block: each stem's samples after the one before, as `f32`
/// little-endian.
fn put(series: &Series, made: &Made) -> Result<(), JobFailure> {
    let length: usize = made.stems.iter().map(Vec::len).sum();
    let mut bytes = Vec::with_capacity(length * 4);
    for stem in &made.stems {
        for sample in stem {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
    }
    series
        .put(made.block, &bytes)
        .map_err(|error| stored(&error))
}

impl Making {
    /// How many blocks the stems have.
    fn blocks(&self) -> i64 {
        if self.length <= 0 {
            0
        } else {
            (self.length - 1).div_euclid(BLOCK) + 1
        }
    }

    /// How many pieces the sound is processed in.
    fn pieces(&self) -> i64 {
        let blocks = self.blocks();
        if blocks == 0 {
            0
        } else {
            (blocks - 1).div_euclid(BLOCKS_A_PIECE) + 1
        }
    }

    /// The blocks of piece `piece`.
    fn blocks_of(&self, piece: i64) -> Range<i64> {
        let first = piece * BLOCKS_A_PIECE;
        first..(first + BLOCKS_A_PIECE).min(self.blocks())
    }

    /// The frames that piece `piece` is read from and to: from the second before it (from 0 for
    /// the first) to its end, or to the end of the second in which the media ends.
    fn window(&self, piece: i64) -> (i64, i64) {
        let from = (piece * PIECE - OVERLAP).max(0);
        let to = ((piece + 1) * PIECE).min(seconds_up(self.length));
        (from, to)
    }

    /// The pieces that hold a block that `held` does not, in their order.
    fn lacking(&self, held: &Ranges) -> Vec<i64> {
        (0..self.pieces())
            .filter(|&piece| self.blocks_of(piece).any(|block| !held.contains(block)))
            .collect()
    }

    /// Make every block that `series` lacks of the sound that `sounds` reads, by `models`, as
    /// `watched` tells and is told; what was made is kept, however it ends (see the module).
    fn make(
        &self,
        series: &Series,
        sounds: &mut dyn Sounds,
        models: &mut dyn Processing,
        watched: &mut dyn Watched,
    ) -> Result<(), JobFailure> {
        let mut last = None;
        let made = self.pieces_made(series, (sounds, models, watched), &mut last);
        // The last block of the last piece made as it is, and what is put written.
        let kept = last
            .map_or(Ok(()), |last| put(series, &last))
            .and_then(|()| series.flush().map_err(|error| stored(&error)));
        made.and(kept)
    }

    /// The pieces that `series` lacks made in their order, each block put once it is final, the
    /// last block of the last piece made left in `last`.
    fn pieces_made(
        &self,
        series: &Series,
        (sounds, models, watched): (&mut dyn Sounds, &mut dyn Processing, &mut dyn Watched),
        last: &mut Option<Made>,
    ) -> Result<(), JobFailure> {
        let held = series.done();
        let mut pieces = self.lacking(&held);
        watched.prioritize(&mut pieces);
        let mut done = held.clone();
        watched.tell(0.0, &done);
        for (at, &piece) in pieces.iter().enumerate() {
            if let Some(stop) = watched.stopped() {
                return Err(stop);
            }
            let (from, to) = self.window(piece);
            let sound = sounds.read(from, to)?;
            let (base, part) = (share(at, pieces.len()), share(1, pieces.len()));
            let stems = self.processed(models, &sound, &mut |within| {
                watched.tell(base + within.clamp(0.0, 1.0) * part, &done);
            })?;
            let first = piece * BLOCKS_A_PIECE;
            if let Some(mut before) = last.take() {
                // The block before the piece, which its second before the piece ends on.
                if before.block + 1 == first {
                    self.fade(&mut before, &stems, piece * PIECE - from);
                }
                put(series, &before)?;
            }
            let blocks = self.blocks_of(piece);
            for block in blocks.clone() {
                if held.contains(block) {
                    continue;
                }
                let made = self.cut(&stems, from, block);
                if block + 1 == blocks.end && block + 1 < self.blocks() {
                    *last = Some(made);
                } else {
                    put(series, &made)?;
                }
            }
            done = series.done();
            watched.tell(share(at + 1, pieces.len()), &done);
        }
        Ok(())
    }

    /// The stems of a piece of `sound` (interleaved over the channels), each interleaved so too,
    /// as long: each channel or two given to `models` as the process asks (see the module).
    fn processed(
        &self,
        models: &mut dyn Processing,
        sound: &[f32],
        progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<Vec<f32>>, JobFailure> {
        let channels = self.channels.max(1);
        let frames = sound.len() / channels;
        let channel =
            |at: usize| -> Vec<f32> { sound.iter().skip(at).step_by(channels).copied().collect() };
        let mut stems = vec![vec![0.0_f32; frames * channels]; self.process.stems()];
        match &self.process {
            Process::Voice { strong } => {
                for at in 0..channels {
                    let mut told = |within: f64| progress(of_units(at, within, channels));
                    let voice = models.voice(&channel(at), *strong, &mut told)?;
                    lay(&mut stems[0], &voice, at, channels);
                }
            }
            Process::Separate => {
                for at in 0..channels {
                    let mut told = |within: f64| progress(of_units(at, within, channels));
                    let (dialogue, dry) = models.separate(&channel(at), &mut told)?;
                    lay(&mut stems[0], &dialogue, at, channels);
                    lay(&mut stems[1], &dry, at, channels);
                }
            }
            Process::Remix => {
                let units = remix_units(channels);
                for (unit, &(left, right)) in units.iter().enumerate() {
                    let mut told = |within: f64| progress(of_units(unit, within, units.len()));
                    let made = models.remix(&channel(left), &channel(right), &mut told)?;
                    for (stem, (lefts, rights)) in stems.iter_mut().zip(made) {
                        if left == right {
                            let mean: Vec<f32> = lefts
                                .iter()
                                .zip(&rights)
                                .map(|(one, other)| f32::midpoint(*one, *other))
                                .collect();
                            lay(stem, &mean, left, channels);
                        } else {
                            lay(stem, &lefts, left, channels);
                            lay(stem, &rights, right, channels);
                        }
                    }
                }
            }
        }
        Ok(stems)
    }

    /// The last `lead` frames of `before`, a block that ends where a piece begins, cross-faded
    /// into the first `lead` frames of the piece's `stems`, which were read before it.
    fn fade(&self, before: &mut Made, stems: &[Vec<f32>], lead: i64) {
        let channels = self.channels.max(1);
        let lead = usize::try_from(lead).unwrap_or(0);
        for (kept, coming) in before.stems.iter_mut().zip(stems) {
            let Some(into) = (kept.len() / channels).checked_sub(lead) else {
                continue;
            };
            for frame in 0..lead {
                let weight = fade_in(frame, lead);
                for channel in 0..channels {
                    let at = (into + frame) * channels + channel;
                    let from = frame * channels + channel;
                    if let (Some(sample), Some(new)) = (kept.get_mut(at), coming.get(from)) {
                        *sample = *sample * (1.0 - weight) + new * weight;
                    }
                }
            }
        }
    }

    /// Block `block` of the stems of a piece read from frame `from`: the frames of the block, to
    /// the end of the media.
    fn cut(&self, stems: &[Vec<f32>], from: i64, block: i64) -> Made {
        let channels = self.channels.max(1);
        let begins = block * BLOCK;
        let ends = ((block + 1) * BLOCK).min(self.length);
        let start = usize::try_from(begins - from).unwrap_or(0) * channels;
        let end = usize::try_from(ends - from).unwrap_or(0) * channels;
        let stems = stems
            .iter()
            .map(|stem| {
                let held = stem.get(start..end.min(stem.len())).unwrap_or_default();
                fitted(held.to_vec(), end.saturating_sub(start))
            })
            .collect();
        Made { block, stems }
    }
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | bound | what |
    //! |---|---|
    //! | `1e-6` | a sample of the stems is within this of what the fake processing made of it (a cross-fade of one value with itself rounds) |
    //! | `1e-5` | a sample of a cross-fade is within this of the line between the two pieces |

    use clavilux_model::audio::sound_ai::{DialogueLeveler, SoundAi, VoiceIsolation};

    use super::*;
    use crate::video_ai::store::Stores;

    /// How near a sample of the stems is to what the fake processing made of it.
    const NEAR: f32 = 1e-6;

    /// How near a sample of a cross-fade is to the line between two pieces.
    const RAMP: f32 = 1e-5;

    /// The voice of Voice Isolation, not strong.
    const VOICE: Process = Process::Voice { strong: false };

    /// The frames of 35 s: two pieces, the second of one block of 5 s.
    const LONG: i64 = 35 * 48_000;

    /// A sample of a sound made up, at `frame` of `channel`.
    #[allow(clippy::cast_precision_loss, reason = "the samples of a test")]
    fn value(frame: i64, channel: usize) -> f32 {
        (frame % 997) as f32 / 997.0 - 0.5 + channel as f32 * 0.125
    }

    /// A sound made up of `frames` frames of `channels` channels ([`value`], silence after), and
    /// the reads asked of it.
    struct MadeUp {
        frames: i64,
        channels: usize,
        reads: Vec<(i64, i64)>,
    }

    impl MadeUp {
        fn new(frames: i64, channels: usize) -> MadeUp {
            MadeUp {
                frames,
                channels,
                reads: Vec::new(),
            }
        }
    }

    impl Sounds for MadeUp {
        fn read(&mut self, from: i64, to: i64) -> Result<Vec<f32>, JobFailure> {
            self.reads.push((from, to));
            let mut samples = Vec::new();
            for frame in from..to {
                for channel in 0..self.channels {
                    let heard = (0..self.frames).contains(&frame);
                    samples.push(if heard { value(frame, channel) } else { 0.0 });
                }
            }
            Ok(samples)
        }
    }

    /// Processing by fixed rules: the voice half the sound; the dialogue half of it and its dry
    /// version a quarter; the vocals, the drums and the bass a tenth, a fifth and three tenths of
    /// each channel. Where `constant`, every sample of the stems of a run is the number of the run
    /// (1 for the first). It counts its runs.
    #[derive(Default)]
    struct Fake {
        runs: usize,
        constant: bool,
    }

    impl Fake {
        #[allow(clippy::cast_precision_loss, reason = "a count of runs, a few")]
        fn of(&self, samples: &[f32], by: f32) -> Vec<f32> {
            if self.constant {
                vec![self.runs as f32; samples.len()]
            } else {
                samples.iter().map(|sample| sample * by).collect()
            }
        }
    }

    impl Processing for Fake {
        fn voice(
            &mut self,
            samples: &[f32],
            _strong: bool,
            progress: &mut dyn FnMut(f64),
        ) -> Result<Vec<f32>, JobFailure> {
            self.runs += 1;
            progress(1.0);
            Ok(self.of(samples, 0.5))
        }

        fn separate(
            &mut self,
            samples: &[f32],
            progress: &mut dyn FnMut(f64),
        ) -> Result<(Vec<f32>, Vec<f32>), JobFailure> {
            self.runs += 1;
            progress(1.0);
            Ok((self.of(samples, 0.5), self.of(samples, 0.25)))
        }

        fn remix(
            &mut self,
            left: &[f32],
            right: &[f32],
            progress: &mut dyn FnMut(f64),
        ) -> Result<Remixed, JobFailure> {
            self.runs += 1;
            progress(1.0);
            Ok([0.1, 0.2, 0.3].map(|by| (self.of(left, by), self.of(right, by))))
        }
    }

    /// What a test's job is told by and tells: it gives way before its piece `stop` (from 0;
    /// never where none), and keeps what it is told.
    #[derive(Default)]
    struct Watch {
        asked: usize,
        stop: Option<usize>,
        told: Vec<(f64, Ranges)>,
    }

    impl Watched for Watch {
        fn stopped(&mut self) -> Option<JobFailure> {
            let now = self.asked;
            self.asked += 1;
            (self.stop == Some(now)).then(|| JobFailure::new("yielded", "the test gives way"))
        }

        fn tell(&mut self, share: f64, done: &Ranges) {
            self.told.push((share, done.clone()));
        }
    }

    /// The series of the stems of `process` of the sample's media in `channels` channels.
    fn series_of(stores: &Stores, process: &Process, channels: u16) -> Series {
        let project = Project::sample();
        let id = plan::stems_id(&project.media[0], process, RATE, channels);
        Series::open(stores, &id, STEMS_CHUNK, ENCODING).unwrap()
    }

    /// The samples of block `block` of `series`.
    fn samples_of(series: &Series, block: i64) -> Vec<f32> {
        let bytes = series.get(block).unwrap().unwrap();
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| f32::from_le_bytes(*word))
            .collect()
    }

    /// The runs of `first` to `last`.
    fn runs(first: i64, last: i64) -> Ranges {
        Ranges::from(vec![[first, last]])
    }

    /// Voice Isolation of a mono sound of 35 s.
    fn isolating() -> Making {
        Making {
            process: VOICE,
            channels: 1,
            length: LONG,
        }
    }

    #[test]
    fn a_job_makes_every_block_of_the_media_in_pieces_of_three_and_keeps_them_all() {
        let stores = Stores::in_memory();
        let series = series_of(&stores, &VOICE, 1);
        let mut sound = MadeUp::new(LONG, 1);
        let (mut fake, mut watch) = (Fake::default(), Watch::default());
        isolating()
            .make(&series, &mut sound, &mut fake, &mut watch)
            .unwrap();
        assert_eq!(series.done(), runs(0, 3));
        assert_eq!(fake.runs, 2);
        // The second piece read with the second before it, to the end of the media.
        assert_eq!(sound.reads, [(0, 1_440_000), (1_392_000, 1_680_000)]);
        for block in 0..4 {
            let held = samples_of(&series, block);
            let frames = if block == 3 { 240_000 } else { 480_000 };
            assert_eq!(held.len(), frames, "{block}");
            for (at, sample) in held.iter().enumerate() {
                let frame = block * BLOCK + i64::try_from(at).unwrap();
                let wanted = 0.5 * value(frame, 0);
                assert!((sample - wanted).abs() < NEAR, "{block} {at}");
            }
        }
        // Told from nothing to every block.
        assert_eq!(watch.told.first(), Some(&(0.0, Ranges::new())));
        assert_eq!(watch.told.last(), Some(&(1.0, runs(0, 3))));
    }

    #[test]
    #[allow(clippy::cast_precision_loss, reason = "the frames of a second")]
    fn two_pieces_meet_by_a_cross_fade_over_the_second_that_they_share() {
        let stores = Stores::in_memory();
        let series = series_of(&stores, &VOICE, 1);
        let mut fake = Fake {
            constant: true,
            ..Fake::default()
        };
        isolating()
            .make(
                &series,
                &mut MadeUp::new(LONG, 1),
                &mut fake,
                &mut Watch::default(),
            )
            .unwrap();
        // The first piece is 1 throughout, the second 2: the last second of the first piece goes
        // on a line from the one to the other.
        let ends = samples_of(&series, 2);
        let overlap = 480_000 - 48_000;
        assert!(ends[..overlap]
            .iter()
            .all(|sample| (sample - 1.0).abs() < NEAR));
        for at in [0, 1, 24_000, 47_999] {
            let wanted = 1.0 + (at as f32 + 0.5) / 48_000.0;
            assert!(
                (ends[overlap + at] - wanted).abs() < RAMP,
                "{at}: {}",
                ends[overlap + at]
            );
        }
        let next = samples_of(&series, 3);
        assert!(next.iter().all(|sample| (sample - 2.0).abs() < NEAR));
        assert!((samples_of(&series, 0)[0] - 1.0).abs() < NEAR);
    }

    #[test]
    fn a_job_that_gives_way_keeps_what_it_made_and_goes_on_from_the_blocks_missing() {
        let stores = Stores::in_memory();
        let series = series_of(&stores, &VOICE, 1);
        let mut fake = Fake {
            constant: true,
            ..Fake::default()
        };
        // It gives way before its second piece.
        let mut watch = Watch {
            stop: Some(1),
            ..Watch::default()
        };
        let failed = isolating()
            .make(&series, &mut MadeUp::new(LONG, 1), &mut fake, &mut watch)
            .unwrap_err();
        assert_eq!(failed.reason, "yielded");
        assert_eq!(fake.runs, 1);
        // The last block of the first piece is kept as it was made: no piece followed it.
        assert_eq!(series.done(), runs(0, 2));
        assert!(samples_of(&series, 2)
            .iter()
            .all(|sample| (sample - 1.0).abs() < NEAR));
        // Asked again, with the series opened anew as a job opens it, it makes the second piece
        // alone, read with the second before it, which warms its models up and is not faded in.
        let again = Series::open(&stores, series.id(), STEMS_CHUNK, ENCODING).unwrap();
        assert_eq!(again.done(), runs(0, 2));
        let mut sound = MadeUp::new(LONG, 1);
        let mut fresh = Fake {
            constant: true,
            ..Fake::default()
        };
        isolating()
            .make(&again, &mut sound, &mut fresh, &mut Watch::default())
            .unwrap();
        assert_eq!(fresh.runs, 1);
        assert_eq!(sound.reads, [(1_392_000, 1_680_000)]);
        assert_eq!(again.done(), runs(0, 3));
        assert!(samples_of(&again, 2)
            .iter()
            .all(|sample| (sample - 1.0).abs() < NEAR));
        assert_eq!(samples_of(&again, 3).len(), 240_000);
    }

    #[test]
    fn a_job_whose_blocks_are_all_held_reads_and_processes_nothing() {
        let stores = Stores::in_memory();
        let series = series_of(&stores, &VOICE, 1);
        isolating()
            .make(
                &series,
                &mut MadeUp::new(LONG, 1),
                &mut Fake::default(),
                &mut Watch::default(),
            )
            .unwrap();
        let mut sound = MadeUp::new(LONG, 1);
        let mut fake = Fake::default();
        let mut watch = Watch::default();
        isolating()
            .make(&series, &mut sound, &mut fake, &mut watch)
            .unwrap();
        assert_eq!(fake.runs, 0);
        assert_eq!(sound.reads, [] as [(i64, i64); 0]);
        assert_eq!(watch.told, [(0.0, runs(0, 3))]);
        assert_eq!(isolating().lacking(&series.done()), [] as [i64; 0]);
    }

    #[test]
    fn a_failure_of_the_models_keeps_what_was_made_before_it() {
        /// Processing that fails at its second run.
        struct Failing(usize);
        impl Processing for Failing {
            fn voice(
                &mut self,
                samples: &[f32],
                _strong: bool,
                _progress: &mut dyn FnMut(f64),
            ) -> Result<Vec<f32>, JobFailure> {
                self.0 += 1;
                if self.0 == 2 {
                    return Err(JobFailure::new("model", "the test's model fails"));
                }
                Ok(samples.to_vec())
            }

            fn separate(
                &mut self,
                _samples: &[f32],
                _progress: &mut dyn FnMut(f64),
            ) -> Result<(Vec<f32>, Vec<f32>), JobFailure> {
                Err(JobFailure::new("model", "not of this test"))
            }

            fn remix(
                &mut self,
                _left: &[f32],
                _right: &[f32],
                _progress: &mut dyn FnMut(f64),
            ) -> Result<Remixed, JobFailure> {
                Err(JobFailure::new("model", "not of this test"))
            }
        }
        let stores = Stores::in_memory();
        let series = series_of(&stores, &VOICE, 1);
        let failed = isolating()
            .make(
                &series,
                &mut MadeUp::new(LONG, 1),
                &mut Failing(0),
                &mut Watch::default(),
            )
            .unwrap_err();
        assert_eq!(failed.reason, "model");
        let again = Series::open(&stores, series.id(), STEMS_CHUNK, ENCODING).unwrap();
        assert_eq!(again.done(), runs(0, 2));
    }

    #[test]
    fn the_separator_makes_two_stems_of_each_channel_and_the_remixer_three() {
        let stores = Stores::in_memory();
        // 12 s of stereo: one piece of two blocks, the second of 2 s.
        let separating = Making {
            process: Process::Separate,
            channels: 2,
            length: 12 * 48_000,
        };
        let series = series_of(&stores, &Process::Separate, 2);
        let mut fake = Fake::default();
        separating
            .make(
                &series,
                &mut MadeUp::new(12 * 48_000, 2),
                &mut fake,
                &mut Watch::default(),
            )
            .unwrap();
        assert_eq!(fake.runs, 2);
        assert_eq!(series.done(), runs(0, 1));
        let block = samples_of(&series, 1);
        let frames = 96_000;
        assert_eq!(block.len(), frames * 2 * 2);
        for frame in [0, 1, 50_000, 95_999] {
            for channel in 0..2 {
                let heard = value(480_000 + i64::try_from(frame).unwrap(), channel);
                let dialogue = block[frame * 2 + channel];
                let dry = block[(frames + frame) * 2 + channel];
                assert!((dialogue - 0.5 * heard).abs() < NEAR, "{frame} {channel}");
                assert!((dry - 0.25 * heard).abs() < NEAR, "{frame} {channel}");
            }
        }
        // Three channels: the first two together, the third alone.
        assert_eq!(remix_units(3), [(0, 1), (2, 2)]);
        assert_eq!(remix_units(1), [(0, 0)]);
        let remixing = Making {
            process: Process::Remix,
            channels: 3,
            length: 4 * 48_000,
        };
        let series = series_of(&stores, &Process::Remix, 3);
        let mut fake = Fake::default();
        remixing
            .make(
                &series,
                &mut MadeUp::new(4 * 48_000, 3),
                &mut fake,
                &mut Watch::default(),
            )
            .unwrap();
        assert_eq!(fake.runs, 2);
        let block = samples_of(&series, 0);
        let frames = 4 * 48_000;
        assert_eq!(block.len(), frames * 3 * 3);
        for (stem, by) in [0.1_f32, 0.2, 0.3].into_iter().enumerate() {
            for channel in 0..3 {
                let frame = 1_000;
                let heard = value(1_000, channel);
                let made = block[(stem * frames + frame) * 3 + channel];
                assert!((made - by * heard).abs() < NEAR, "{stem} {channel}");
            }
        }
    }

    #[test]
    fn the_pieces_of_a_sound_are_of_three_blocks_each_read_with_the_second_before_it() {
        let making = Making {
            process: VOICE,
            channels: 2,
            length: 95 * 48_000 + 7,
        };
        // 95 s and 7 frames: ten blocks, the last of 5 s and 7 frames, in four pieces.
        assert_eq!(making.blocks(), 10);
        assert_eq!(making.pieces(), 4);
        assert_eq!(making.blocks_of(3), 9..10);
        assert_eq!(making.window(0), (0, 1_440_000));
        assert_eq!(making.window(1), (1_392_000, 2_880_000));
        // To the end of the second in which the media ends.
        assert_eq!(making.window(3), (4_272_000, 96 * 48_000));
        let none = Making {
            length: 0,
            ..making.clone()
        };
        assert_eq!((none.blocks(), none.pieces()), (0, 0));
        // The pieces that hold a block missing.
        let mut held = Ranges::new();
        held.add(0, 5);
        held.add(7, 8);
        assert_eq!(making.lacking(&held), [2, 3]);
        assert_eq!(seconds_up(1), 48_000);
        assert_eq!(seconds_up(48_000), 48_000);
        assert_eq!(micros(48_000), 1_000_000);
    }

    #[test]
    fn the_fields_of_a_job_are_read_and_what_it_does_not_take_is_refused() {
        let read = |fields: Value| {
            read_fields(&fields)
                .map(|asked| (asked.media, asked.process, asked.rate, asked.channels))
        };
        assert_eq!(
            read(json!({"kind": "stems", "media": "m1", "process": "voice", "layout": 2})),
            Ok(("m1".to_owned(), VOICE, RATE, 2))
        );
        assert_eq!(
            read(
                json!({"media": "m1", "process": "voice", "strong": true, "rate": 48000,
                "layout": 1})
            ),
            Ok(("m1".to_owned(), Process::Voice { strong: true }, RATE, 1))
        );
        assert_eq!(
            read(json!({"media": "m1", "process": "remix", "strong": false, "layout": 24})),
            Ok(("m1".to_owned(), Process::Remix, RATE, 24))
        );
        for refused in [
            json!({"process": "voice", "layout": 2}),
            json!({"media": "m1", "process": "louder", "layout": 2}),
            json!({"media": "m1", "process": "remix", "strong": true, "layout": 2}),
            json!({"media": "m1", "process": "voice", "strong": "yes", "layout": 2}),
            json!({"media": "m1", "process": "voice", "rate": 44100, "layout": 2}),
            json!({"media": "m1", "process": "voice", "layout": 0}),
            json!({"media": "m1", "process": "voice", "layout": 25}),
            json!({"media": "m1", "process": "voice"}),
        ] {
            assert!(read_fields(&refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_series_of_a_job_is_the_one_that_its_plan_names() {
        let mut project = Project::sample();
        let fields = json!({"kind": "stems", "media": "m1", "process": "separate", "layout": 2});
        let ids = ids_of(&project, &fields).unwrap();
        let id = plan::stems_id(&project.media[0], &Process::Separate, RATE, 2);
        assert_eq!(ids, [("m1".to_owned(), id)]);
        let missing = json!({"media": "m9", "process": "separate", "layout": 2});
        let fault = ids_of(&project, &missing).unwrap_err();
        assert_eq!(fault.data.unwrap()["reason"], "job_fields");
        // Media without sound has no stems.
        project.media[0].facts.audio = None;
        assert!(ids_of(&project, &fields).is_err());
        // The media of the sample lasts 10 s: one block.
        let sample = Project::sample();
        assert_eq!(frames_of(&sample.media[0]), 480_000);
    }

    #[test]
    fn the_engine_wants_the_stems_of_each_media_whose_clips_have_a_process() {
        let mut project = Project::sample();
        assert_eq!(wanted(&project), [] as [Value; 0]);
        let isolated = SoundAi {
            voice_isolation: Some(VoiceIsolation::default()),
            ..SoundAi::default()
        };
        project.timelines[0].tracks[1].audio.strip.sound_ai = Some(isolated);
        assert_eq!(
            wanted(&project),
            [
                json!({"kind": "stems", "media": "m1", "process": "voice", "strong": false,
                "rate": 48000, "layout": 2})
            ]
        );
        // The Dialogue Leveler alone has no stems: its envelope is the leveler's job.
        let levelled = SoundAi {
            dialogue_leveler: Some(DialogueLeveler::default()),
            ..SoundAi::default()
        };
        project.timelines[0].tracks[1].audio.strip.sound_ai = Some(levelled);
        assert_eq!(wanted(&project), [] as [Value; 0]);
    }
}
