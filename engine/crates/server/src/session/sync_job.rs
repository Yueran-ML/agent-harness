//! Sync by sound as a job: `multicam.create` by `sound`, `timeline.auto_align` and
//! `media.auto_sync_audio` by `waveform` (Reference Manual 20, pp. 890–891, 809–810 and
//! 438–443) answer `{"job": "sync-<n>"}` at once and read the sound of each media on a thread
//! of their own. Every connection is told `sync.analysis`: `{job, state: "running", read,
//! files, matched, pairs, done, total}` at most 4 times a second (files whose sound was read,
//! of all; pairs matched, of all; seconds of sound read, of all), and once how it ended: `done`
//! with what the method made, `failed` with why, or `cancelled`, when nothing was made.
//! `sync.cancel {job}` stops one.
//!
//! The features of the sound of each media ([`clavilux_sync::features()`]) are kept under the
//! cache of the project, `cache/sync/<id>-<digest>.csyf`, named by the identity of the media as
//! its waveform is: a second sync reads none of the sound but the short windows that measure a
//! pair to the sample ([`clavilux_sync::windows`]).

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use clavilux_media::{AudioDecoder, AudioFormat};
use clavilux_model::project::Media;
use clavilux_model::Project;
use clavilux_sync::{
    by_sound, coarse, fit, judged, windows, CoarseOptions, Extractor, Feature, Features,
    FineOptions, Matcher, Measure, Outcome, Pair, ANALYSIS_RATE,
};
use serde::Deserialize;
use serde_json::{json, value::RawValue, Value};
use tokio::sync::Mutex;

use super::{log_kicked, Connection, Engine, Kind, Limits, PreparedResult, Reply, State};
use super::{WorkedOut, WorkedOutError};
use crate::analysis;
use crate::rpc::{self, Fault};

/// The most syncs by sound that run at once (we decide): each reads its files as fast as it
/// can.
const MOST_JOBS: usize = 2;

/// How often a job tells how far it is, at the most.
const TELL_EVERY: Duration = Duration::from_millis(250);

/// The kind of the cache that features are kept in, a folder of `cache` in the project.
const CACHE: &str = "sync";

/// The most bytes of features that are read back from the cache: those of a day of sound are
/// 35 MB.
const MOST_CACHED: usize = 64 << 20;

/// The feature that sound is laid by.
const FEATURE: Feature = Feature::SpectralFlux;

/// Media of a list that is not synced, by its place in the list, and why.
pub(super) type Unsynced = (usize, &'static str);

/// What is made once the pairs are found, on the thread of the job: given what tells of the
/// job, who asked, the pairs found and the media not synced, how the job ended (`state` and
/// what it made, without `job`).
pub(super) type Finish = Box<dyn FnOnce(&Teller, Kind, Vec<Pair>, Vec<Unsynced>) -> Value + Send>;

/// The syncs that run, each with what stops it.
#[derive(Default)]
struct Jobs {
    next: AtomicU64,
    running: std::sync::Mutex<HashMap<String, Arc<AtomicBool>>>,
}

fn jobs() -> &'static Jobs {
    static JOBS: OnceLock<Jobs> = OnceLock::new();
    JOBS.get_or_init(Jobs::default)
}

impl Jobs {
    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<AtomicBool>>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether job `job` may make what it found: not where it was cancelled. Once this answers
/// yes the job is no longer running, so that a cancel that comes after is refused, and none
/// that was answered is missed.
fn claimed(job: &str, stop: &AtomicBool) -> bool {
    let mut running = jobs().running();
    if stop.load(Ordering::Acquire) {
        return false;
    }
    running.remove(job);
    true
}

/// The sound of media as a sync by sound reads it: the features of each, and windows of it.
pub(super) trait Heard {
    /// The features of media `at`; none where it has no sound, or its sound cannot be read.
    fn features(&self, at: usize) -> Option<&Features>;

    /// Samples `range` of the sound of media `at`, mono at [`ANALYSIS_RATE`], counted from
    /// time 0 of its file; none where they cannot be read.
    fn window(&mut self, at: usize, range: Range<usize>) -> Option<Vec<f32>>;
}

/// Sound that is in memory, for the tests.
#[cfg(test)]
pub(super) struct InMemory {
    sounds: Vec<Option<Vec<f32>>>,
    features: Vec<Option<Features>>,
}

#[cfg(test)]
impl InMemory {
    /// The sound of each media, mono at [`ANALYSIS_RATE`], where it has one.
    pub(super) fn new(sounds: Vec<Option<Vec<f32>>>) -> Self {
        let features = sounds
            .iter()
            .map(|sound| {
                sound
                    .as_ref()
                    .and_then(|sound| clavilux_sync::features(sound, ANALYSIS_RATE, FEATURE).ok())
            })
            .collect();
        InMemory { sounds, features }
    }
}

#[cfg(test)]
impl Heard for InMemory {
    fn features(&self, at: usize) -> Option<&Features> {
        self.features.get(at)?.as_ref()
    }

    fn window(&mut self, at: usize, range: Range<usize>) -> Option<Vec<f32>> {
        Some(self.sounds.get(at)?.as_ref()?.get(range)?.to_vec())
    }
}

/// Sound read from the files of media: the features read before, and windows read as they
/// are asked for, each file opened once.
struct Files {
    paths: Vec<PathBuf>,
    features: Vec<Option<Features>>,
    decoders: Vec<Option<(AudioDecoder, i64)>>,
}

impl Heard for Files {
    fn features(&self, at: usize) -> Option<&Features> {
        self.features.get(at)?.as_ref()
    }

    fn window(&mut self, at: usize, range: Range<usize>) -> Option<Vec<f32>> {
        let slot = self.decoders.get_mut(at)?;
        if slot.is_none() {
            *slot = open_at_origin(&self.paths[at]);
        }
        let (decoder, origin) = slot.as_mut()?;
        let read = window_of(decoder, *origin, &range);
        if read.is_none() {
            // Opened again for the next window, from a state that is known.
            *slot = None;
        }
        read
    }
}

/// How sound is read to be synced: one channel at [`ANALYSIS_RATE`].
fn mono() -> AudioFormat {
    AudioFormat {
        rate: ANALYSIS_RATE,
        channels: 1,
    }
}

/// Match the timeline mixer: use the first picture as origin, or the audio start
/// for sound-only media. Keep the offset on the same sample clock as the decoder.
fn open_at_origin(path: &Path) -> Option<(AudioDecoder, i64)> {
    let decoder = AudioDecoder::open(path, Some(mono())).ok()?;
    let start = clavilux_media::video_start(path).unwrap_or_else(|_| decoder.start());
    let origin = i128::from(start.ticks) * i128::from(ANALYSIS_RATE) / i128::from(start.scale);
    Some((decoder, i64::try_from(origin).ok()?))
}

/// Samples `range` in media time, with silence where the file has nothing.
fn window_of(decoder: &mut AudioDecoder, origin: i64, range: &Range<usize>) -> Option<Vec<f32>> {
    let from = i64::try_from(range.start).ok()?.checked_add(origin)?;
    let to = i64::try_from(range.end).ok()?.checked_add(origin)?;
    decoder.seek(from).ok()?;
    let mut window = vec![0.0_f32; range.len()];
    while let Some(samples) = decoder.next().ok()? {
        for (at, sample) in (samples.start..).zip(&samples.data) {
            if at >= to {
                break;
            }
            if let Some(slot) = usize::try_from(at - from)
                .ok()
                .and_then(|at| window.get_mut(at))
            {
                *slot = *sample;
            }
        }
        let count = i64::try_from(samples.data.len()).unwrap_or(i64::MAX);
        if samples.start.saturating_add(count) >= to {
            break;
        }
    }
    Some(window)
}

/// The features of the sound of `media`, from the cache of the project at `project` where they
/// were kept, else read from its file and kept; `read` is told of each part of the sound read
/// (how many samples) and says whether to go on. Ok(None) of media without sound or whose sound
/// cannot be read; Err where it was stopped.
fn features_of(
    project: &Path,
    media: &Media,
    read: &mut dyn FnMut(u64) -> bool,
) -> Result<Option<Features>, Stopped> {
    if media.facts.audio.is_none() {
        return Ok(None);
    }
    let kept = analysis::cache_path(
        project,
        CACHE,
        &format!("{}-v2.csyf", analysis::stem(media)),
    );
    if let Some(found) = kept.as_deref().and_then(cached) {
        return Ok(Some(found));
    }
    let Some((mut decoder, origin)) = open_at_origin(Path::new(&media.path)) else {
        return Ok(None);
    };
    let Ok(mut extractor) = Extractor::new(ANALYSIS_RATE, FEATURE) else {
        return Ok(None);
    };
    let mut length: i64 = 0;
    loop {
        let samples = match decoder.next() {
            Ok(Some(samples)) => samples,
            Ok(None) => break,
            Err(_) => return Ok(None),
        };
        let start = samples.start.saturating_sub(origin);
        while start > length {
            let gap = usize::try_from((start - length).min(4096)).unwrap_or(0);
            extractor.push(&[0.0; 4096][..gap]);
            length += i64::try_from(gap).unwrap_or(0);
            if !read(0) {
                return Err(Stopped);
            }
        }
        let skip = usize::try_from(length.saturating_sub(start)).unwrap_or(usize::MAX);
        let audible = samples.data.get(skip..).unwrap_or_default();
        extractor.push(audible);
        let count = u64::try_from(samples.data.len()).unwrap_or(0);
        length = length.saturating_add(i64::try_from(audible.len()).unwrap_or(0));
        if !read(count) {
            return Err(Stopped);
        }
    }
    let features = extractor.finish();
    if let Some(path) = kept {
        analysis::save(&path, &features.to_bytes());
    }
    Ok(Some(features))
}

/// The features kept at `path`, where they are of this version, feature and rate.
fn cached(path: &Path) -> Option<Features> {
    let bytes = analysis::read_cache(path, MOST_CACHED)?;
    let features = Features::from_bytes(&bytes)?;
    (features.feature() == FEATURE && features.rate() == ANALYSIS_RATE).then_some(features)
}

/// The job was stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stopped;

/// Each pair of `wanted` of the media whose sound `heard` holds, aligned by it as the crate of
/// sync does: each judged by its features and, where taken, measured to the sample in windows
/// of the sound. Media without features is put in `unsynced` (`no_audio` where it has no
/// sound, else `cannot_read`) and its pairs are left out. `done` is told of each pair done and
/// says whether to go on.
///
/// # Errors
/// [`Stopped`] where `done` said not to go on.
pub(super) fn matched(
    media: &[Media],
    heard: &mut dyn Heard,
    wanted: &[(usize, usize)],
    unsynced: &mut Vec<Unsynced>,
    done: &mut dyn FnMut() -> bool,
) -> Result<Vec<Pair>, Stopped> {
    for (at, one) in media.iter().enumerate() {
        if heard
            .features(at)
            .is_some_and(clavilux_sync::Features::silent)
            && wanted.iter().any(|(a, b)| *a == at || *b == at)
        {
            unsynced.push((at, "silent"));
        } else if heard.features(at).is_none() && wanted.iter().any(|(a, b)| *a == at || *b == at) {
            let why = if one.facts.audio.is_none() {
                "no_audio"
            } else {
                "cannot_read"
            };
            unsynced.push((at, why));
        }
    }
    let options = FineOptions::default();
    let mut pairs = Vec::with_capacity(wanted.len());
    for &(first, second) in wanted {
        let outcome = match (heard.features(first), heard.features(second)) {
            (Some(a), Some(b)) if a.silent() || b.silent() => None,
            (Some(ours), Some(theirs)) => {
                let (long, other) = (ours.samples(), theirs.samples());
                let found = judged(coarse(ours, theirs, &CoarseOptions::default()));
                Some(found.map(|found| (found, long, other)))
            }
            _ => None,
        };
        let outcome = match outcome {
            Some(Ok((found, long, other))) => {
                let refined = refined(heard, (first, second), (long, other), &found, &options);
                let aligned = by_sound(ANALYSIS_RATE, long, other, &found, refined.as_ref());
                Some(Outcome::Aligned(aligned))
            }
            Some(Err(why)) => Some(Outcome::Failed(why)),
            None => None,
        };
        if let Some(outcome) = outcome {
            pairs.push(Pair {
                first,
                second,
                outcome,
            });
        }
        if !done() {
            return Err(Stopped);
        }
    }
    Ok(pairs)
}

/// The lag of a pair to the sample, about what its features found, from windows of its sound
/// as [`clavilux_sync::fine()`] measures sound in memory; none where no window measured
/// anything.
fn refined(
    heard: &mut dyn Heard,
    (first, second): (usize, usize),
    (long, other): (u64, u64),
    found: &clavilux_sync::Coarse,
    options: &FineOptions,
) -> Option<clavilux_sync::Fine> {
    let track = found.in_samples(ANALYSIS_RATE);
    let length = |samples: u64| usize::try_from(samples).unwrap_or(usize::MAX);
    let planned = windows(ANALYSIS_RATE, length(long), length(other), &track, options);
    let mut matcher = Matcher::new(ANALYSIS_RATE, options);
    let measures: Vec<Measure> = planned
        .iter()
        .filter_map(|window| {
            let ours = heard.window(first, window.first.clone())?;
            let theirs = heard.window(second, window.second.clone())?;
            matcher.measure(&ours, &theirs, window)
        })
        .collect();
    fit(&measures, planned.len(), ANALYSIS_RATE, options)
}

/// What tells every client of a job, and applies what it made.
pub(super) struct Teller {
    state: Arc<Mutex<State>>,
    limits: Limits,
    job: String,
}

impl Teller {
    /// Tells `sync.analysis` with `what`, the job's name added, from a task of the runtime.
    fn told_now(self, what: &Value) {
        let mut what = what.clone();
        what["job"] = json!(self.job);
        tokio::spawn(async move {
            let mut state = self.state.lock().await;
            state.broadcast(&rpc::notification_line("sync.analysis", &what));
            let kicked = std::mem::take(&mut state.kicked);
            drop(state);
            for (id, kind) in kicked {
                log_kicked(id, Some(kind), self.limits);
            }
        });
    }

    /// Tells `sync.analysis` with `what`, the job's name added.
    fn tell(&self, what: &Value) {
        let mut what = what.clone();
        what["job"] = json!(self.job);
        let mut state = self.state.blocking_lock();
        state.broadcast(&rpc::notification_line("sync.analysis", &what));
        let kicked = std::mem::take(&mut state.kicked);
        drop(state);
        for (id, kind) in kicked {
            log_kicked(id, Some(kind), self.limits);
        }
    }

    pub(super) fn snapshot(&self) -> (u64, Arc<Project>) {
        let state = self.state.blocking_lock();
        (state.history.revision(), state.history.snapshot())
    }

    /// Applies the changes that `work` makes of the project as one transaction made by `kind`,
    /// bound to `revision` where there is one.
    ///
    /// # Errors
    /// Why it was refused.
    pub(super) fn apply<W: WorkedOut>(
        &self,
        kind: Kind,
        revision: Option<u64>,
        work: impl FnOnce(&Project) -> Result<Vec<W>, Fault>,
    ) -> Result<PreparedResult, Fault> {
        let mut state = self.state.blocking_lock();
        let result = state.apply_changes_locked(kind, revision, None, Instant::now(), work);
        let kicked = std::mem::take(&mut state.kicked);
        drop(state);
        for (id, kind) in kicked {
            log_kicked(id, Some(kind), self.limits);
        }
        result.map_err(|error| match error {
            WorkedOutError::Input(fault) | WorkedOutError::Apply(fault) => fault,
        })
    }
}

/// How far a job is; it tells it every [`TELL_EVERY`], and says whether to go on.
struct Progress<'a> {
    teller: &'a Teller,
    stop: &'a AtomicBool,
    read: usize,
    files: usize,
    matched: usize,
    pairs: usize,
    /// Samples read, of all, at [`ANALYSIS_RATE`].
    done: u64,
    total: u64,
    told: Option<Instant>,
}

impl Progress<'_> {
    /// Tells how far it is, where it was not told for a while or `now`; whether to go on.
    fn told(&mut self, now: bool) -> bool {
        if now || self.told.is_none_or(|told| told.elapsed() >= TELL_EVERY) {
            self.told = Some(Instant::now());
            #[allow(clippy::cast_precision_loss, reason = "seconds told")]
            let seconds =
                |samples: u64| (samples as f64 / f64::from(ANALYSIS_RATE) * 100.0).round() / 100.0;
            self.teller.tell(&json!({
                "state": "running",
                "read": self.read,
                "files": self.files,
                "matched": self.matched,
                "pairs": self.pairs,
                "done": seconds(self.done),
                "total": seconds(self.total.max(self.done)),
            }));
        }
        !self.stop.load(Ordering::Acquire)
    }
}

/// How many samples at [`ANALYSIS_RATE`] the sound of `media` lasts, as its facts say.
fn samples_of(media: &Media) -> u64 {
    if media.facts.audio.is_none() {
        return 0;
    }
    let duration = media.facts.duration;
    let samples =
        i128::from(duration.ticks) * i128::from(ANALYSIS_RATE) / i128::from(duration.scale.max(1));
    u64::try_from(samples).unwrap_or(0)
}

/// Reads the sound of `media`, matches the pairs `wanted` of them, and makes of them what
/// `finish` makes, unless it was stopped: how the job ended.
fn run(
    teller: &Teller,
    kind: Kind,
    project: &Path,
    media: &[Media],
    wanted: &[(usize, usize)],
    stop: &AtomicBool,
    finish: Finish,
) -> Value {
    let cancelled = json!({"state": "cancelled"});
    let mut progress = Progress {
        teller,
        stop,
        read: 0,
        files: media.len(),
        matched: 0,
        pairs: wanted.len(),
        done: 0,
        total: media.iter().map(samples_of).sum(),
        told: None,
    };
    progress.told(true);
    let mut features = Vec::with_capacity(media.len());
    for one in media {
        let read = features_of(project, one, &mut |count| {
            progress.done = progress.done.saturating_add(count);
            progress.told(false)
        });
        let Ok(read) = read else {
            return cancelled;
        };
        features.push(read);
        progress.read += 1;
        if !progress.told(true) {
            return cancelled;
        }
    }
    let mut heard = Files {
        paths: media.iter().map(|one| PathBuf::from(&one.path)).collect(),
        features,
        decoders: media.iter().map(|_| None).collect(),
    };
    let mut unsynced = Vec::new();
    let pairs = matched(media, &mut heard, wanted, &mut unsynced, &mut || {
        progress.matched += 1;
        progress.told(false)
    });
    drop(heard);
    let Ok(pairs) = pairs else {
        return cancelled;
    };
    progress.told(true);
    if !claimed(&teller.job, stop) {
        return cancelled;
    }
    finish(teller, kind, pairs, unsynced)
}

/// Starts a sync by sound of `media`, the pairs `wanted` of them, as a job: its name answered,
/// then the job run on a thread of its own, which makes what `finish` makes of what it found.
pub(super) fn start(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    media: Vec<Media>,
    wanted: Vec<(usize, usize)>,
    finish: Finish,
) -> Result<Reply, Reply> {
    let stop = Arc::new(AtomicBool::new(false));
    let job = {
        let mut running = jobs().running();
        if running.len() >= MOST_JOBS {
            return Err(Fault::new(
                rpc::REFUSED,
                format!("{MOST_JOBS} syncs by sound are running already"),
            )
            .with_data(json!({"reason": "busy"}))
            .into());
        }
        let job = format!("sync-{}", jobs().next.fetch_add(1, Ordering::Relaxed) + 1);
        running.insert(job.clone(), Arc::clone(&stop));
        job
    };
    let reply = match connection.queue(rpc::result_line(id, &json!({"job": job}))) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    };
    let teller = Teller {
        state: Arc::clone(&engine.state),
        limits: engine.limits,
        job: job.clone(),
    };
    let project = PathBuf::from(&engine.project);
    let started = std::thread::Builder::new()
        .name("clavilux-sync".into())
        .spawn({
            let job = job.clone();
            move || {
                let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(&teller, kind, &project, &media, &wanted, &stop, finish)
                })).unwrap_or_else(|_| json!({
                    "state": "failed", "reason": "failed", "message": "audio sync ended unexpectedly"
                }));
                jobs().running().remove(&job);
                teller.tell(&ended);
            }
        });
    if let Err(error) = started {
        jobs().running().remove(&job);
        let message = format!("the thread of the sync cannot be started: {error}");
        crate::log::log("sync_failed", &json!({"job": job, "message": message}));
        Teller {
            state: Arc::clone(&engine.state),
            limits: engine.limits,
            job,
        }
        .told_now(&json!({"state": "failed", "message": message}));
    }
    Ok(reply)
}

/// What `sync.cancel` takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cancel {
    job: String,
}

/// `sync.cancel`: stops a job that runs; it ends `cancelled`, and makes nothing.
pub(super) fn cancel(params: Option<&RawValue>) -> Result<Value, Fault> {
    let request: Cancel = rpc::params("sync.cancel", r#"{"job": "sync-1"}"#, params)?;
    let running = jobs().running();
    let Some(stop) = running.get(&request.job) else {
        return Err(Fault::new(
            rpc::REFUSED,
            format!("there is no sync {} running", request.job),
        )
        .with_data(json!({"reason": "missing", "job": request.job})));
    };
    stop.store(true, Ordering::Release);
    Ok(json!({}))
}

/// How a job of `method` ended whose transaction was refused, with why and the media that were
pub(super) fn report_drift(
    row: &mut Value,
    alignment: clavilux_sync::Alignment,
    rate: clavilux_model::Rate,
) {
    if let Some(drift) = alignment.sound.and_then(|sound| sound.drift) {
        row["drift"] = json!({
            "ppm": drift.ppm, "seconds": drift.apart, "frames": drift.frames_apart(rate),
            "warns": drift.warns(rate), "over": drift.over, "rms": drift.rms,
        });
    }
}

pub(super) fn failures(what: &str, reasons: impl Iterator<Item = &'static str>) -> String {
    let reasons: std::collections::BTreeSet<_> =
        reasons.map(|reason| reason.replace('_', " ")).collect();
    let details = reasons.into_iter().collect::<Vec<_>>().join(", ");
    if details.is_empty() {
        what.to_owned()
    } else {
        format!("{what}: {details}")
    }
}

/// not synced (`told`).
pub(super) fn refused(method: &str, fault: &Fault, told: &[Value]) -> Value {
    json!({
        "state": "failed",
        "method": method,
        "message": fault.message,
        "refused": fault,
        "unsynced": told,
    })
}

/// Every pair of `count` media, each once, the first of each earlier in the list.
pub(super) fn every_pair(count: usize) -> Vec<(usize, usize)> {
    (0..count)
        .flat_map(|first| (first + 1..count).map(move |second| (first, second)))
        .collect()
}

#[cfg(test)]
#[path = "sync_job_tests.rs"]
mod tests;
