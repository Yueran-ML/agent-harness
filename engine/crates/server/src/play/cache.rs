//! The render cache as the timeline monitor reads and writes it (plan of phase 6, RC8 and RC14;
//! `studio6-research-cache` §7.1 and §6.3): the picture of the source side of a clip, which is
//! what comes out of its composition (or of its stabilizer), kept to the bit.
//!
//! - **Keys.** The keys of the timeline shown are kept in a table made by a thread of its own,
//!   made again from the table before whenever the monitor is given another project: only the
//!   clips that changed are written again (`clavilux_cache::key::Memo`). Neither the monitor
//!   nor the read-ahead of the tracks makes a key, and nothing here takes the engine's lock.
//!   Until the table of the very project shown is made, nothing is drawn from the cache.
//! - **Drawn from the cache.** A layer that comes out of a composition, of a clip that the cache
//!   keeps, whose frame has an entry, is drawn from the entry (`clavilux_compose::Source::Ready`):
//!   its source is neither read ahead nor decoded. The cache keeps the clips of picture that have
//!   a composition or a stabilizer, or that are drawn through an intermediate picture of their
//!   source (RC16, `clavilux_model::render_cache::held`: Optical Flow and camera raw), whose
//!   scale does not move (the size that a composition is drawn at follows it, and is in the key:
//!   [`Table::of`]); of camera raw, the settings in force and the whole size are in the keys too;
//!   and a layer is drawn from an entry only where the entry is of the size that the layer draws
//!   its composition at in this frame.
//! - **Read ahead.** The entries of the frames about to be shown are read into memory by a thread
//!   of their own ([`HELD`] of them at most).
//! - **Written.** When playback stops, the frame shown, drawn exactly and of originals alone,
//!   gives back the pictures of the compositions of the layers that the mode of the cache keeps
//!   ([`kept_as`]), and a thread of its own waits for the card and writes them into the store,
//!   within its room. The monitor waits for none of it: a frame given back while the writer is
//!   busy is let go. Of camera raw it gives back nothing: the monitor develops it at the tier
//!   that it shows, never at the whole size and at its best as a render does, and the entries of
//!   camera raw, whose keys say the whole size, are written by the renderer in the background
//!   alone (`crate::cache_render`), which develops it as an export does.
//!
//! The mode and the marks are the project's (RC5 puts them in the model): they are read here
//! through [`Marks`], which reads none ([`Unmarked`]: no mode, nothing written) until RC5 gives
//! the monitor one that reads them.
//!
//! The cache of spans, the picture of the timeline once every layer is on it, is read and
//! written beside it ([`span`], RC11).
#![allow(
    dead_code,
    reason = "the session gives the monitor no cache yet (RC3, RC5): only the tests do"
)]

pub(crate) mod span;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use clavilux_cache::key::Memo;
use clavilux_cache::payload::{self, Picture};
use clavilux_cache::{
    gate, Beside, ClipDigest, Engine, Entry, Format, Key, Keys, Kind, Outside, Reader, Store,
    Volume,
};
use clavilux_compose::fusion::drawn_size;
use clavilux_compose::{Gpu, Read as Given, Reading, Ready};
use clavilux_lut::Roots;
use clavilux_model::grade::Param;
use clavilux_model::project::{Clip, Id, Media, Project, TrackKind};
use clavilux_model::render_cache::held_with;
use serde::Serialize;
use serde_json::{json, Value};

use crate::log::log;

/// How many entries are held in memory, read ahead of the frames that show them: about 270 MB of
/// pictures of 1080p that keep their alpha.
pub(crate) const HELD: usize = 16;

/// How far ahead of the frame shown the entries are read, in frames.
pub(crate) const AHEAD: i64 = 4;

/// What the cache of a project keeps (Resolve's Render Cache: None, Smart, User).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Nothing is written; what is there is still drawn from.
    #[default]
    None,
    /// What the engine finds heavy, and what the user marked.
    Smart,
    /// What the user marked, and the compositions where the project says so.
    User,
}

/// What a clip is marked to have of its source side cached (Resolve's Render Cache Fusion
/// Output).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mark {
    /// As the mode says.
    #[default]
    Auto,
    /// Kept in either mode.
    On,
    /// Kept in neither.
    Off,
}

/// Where the monitor reads the settings of the cache of a project: its mode, the mark of each
/// clip, whether the User mode keeps compositions, and the format of the entries. Until RC5
/// puts them in the model none of them is set, and each answers what it is at first.
pub(crate) trait Marks: Send + Sync {
    /// The mode of the cache of `project`.
    fn mode(&self, _project: &Project) -> Mode {
        Mode::None
    }

    /// The mark of `clip` of `project`.
    fn mark(&self, _project: &Project, _clip: &Clip) -> Mark {
        Mark::Auto
    }

    /// Whether the User mode of `project` keeps the compositions that are not marked ("cache
    /// Fusion effects automatically in User mode", on at first).
    fn compositions_in_user_mode(&self, _project: &Project) -> bool {
        true
    }

    /// The format that the entries of `project` are written in: the lossless one at first.
    fn format(&self, _project: &Project) -> Format {
        Format::Lossless
    }
}

/// The settings of a project that sets nothing of its cache.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Unmarked;

impl Marks for Unmarked {}

/// As what kind of entry the source side of a clip marked `mark` is written under `mode`; none
/// where it is not written. The engine finds every composition heavy that draws a picture of
/// its own (the research's §6.1: a composition other than the one that a clip has at first, a
/// stabilizer with its analysis), which is what the compositor gives back.
#[must_use]
pub(crate) fn kept_as(mode: Mode, mark: Mark, compositions_in_user_mode: bool) -> Option<Kind> {
    match (mode, mark) {
        (Mode::None, _) | (_, Mark::Off) => None,
        (Mode::Smart | Mode::User, Mark::On) => Some(Kind::User),
        (Mode::Smart, Mark::Auto) => Some(Kind::Smart),
        (Mode::User, Mark::Auto) => compositions_in_user_mode.then_some(Kind::Smart),
    }
}

/// The cache of the project loaded, as whoever opens it gives it to the monitor
/// (`Timeline::use_cache`).
#[derive(Clone)]
pub(crate) struct Cache {
    /// The store of the project.
    pub(crate) store: Arc<Mutex<Store>>,
    /// Where its settings are read.
    pub(crate) marks: Arc<dyn Marks>,
    /// What tells how much of the volume of the store is free.
    pub(crate) volume: Arc<dyn Volume + Send + Sync>,
    /// What is told of each table of keys made, and asked whether Smart mode keeps a clip
    /// (`crate::cache_render`); none, as in the tests of the monitor, where nothing renders the
    /// cache in the background and Smart keeps every composition.
    pub(crate) hub: Option<Arc<dyn Hub>>,
}

/// A table of keys made by the thread of the keys, with what it was made of: what the renderer
/// of the cache and its indicator take (`crate::cache_render`).
#[derive(Clone)]
pub(crate) struct Made {
    /// The table.
    pub(crate) table: Arc<Table>,
    /// The project that it was made of.
    pub(crate) project: Arc<Project>,
    /// As what the card draws.
    pub(crate) engine: Engine,
    /// The largest side of a texture of the card.
    pub(crate) most: u32,
    /// Where the LUTs that the project names are found.
    pub(crate) roots: Roots,
}

/// What the monitor tells of its cache to whatever renders it in the background, and asks of
/// it (`crate::cache_render::Hub`).
pub(crate) trait Hub: Send + Sync {
    /// A table of keys was made.
    fn made(&self, made: Made);

    /// Whether Smart mode keeps the source side of `clip` of `project`, which the cache can keep,
    /// as Smart's rule has it; `source` is the digest of its source side.
    fn heavy(&self, project: &Project, clip: &Clip, source: Option<Key>) -> bool;

    /// The monitor drew late, while playing, a frame of the clips whose source sides have the
    /// digests `sources`.
    fn slow(&self, sources: &[Key]);

    /// The monitor drew late, while playing, the frame `frame` of its timeline, whose span has
    /// the key `key` (Smart's rule for spans, `crate::cache_render::span`). Nothing is done of
    /// it at first.
    fn late_span(&self, _frame: i64, _key: Key) {}
}

/// Whether the layers of the frame shown that the cache keeps were drawn from it: told beside
/// the late frames in the status of the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Hit {
    /// Every one that the mode keeps, and at least one, was drawn from an entry.
    Hit,
    /// One that the mode keeps had no entry, and was drawn from its source.
    Miss,
}

/// What [`Hit`] the status tells of a frame of which `hits` layers were drawn from the cache and
/// `misses` that the mode keeps were not: none of a frame with neither.
#[must_use]
pub(crate) const fn told(hits: usize, misses: usize) -> Option<Hit> {
    match (hits, misses) {
        (0, 0) => None,
        (_, 0) => Some(Hit::Hit),
        _ => Some(Hit::Miss),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `mutex` locked, where nobody holds it: what the monitor takes the store with, never waiting
/// for the writer.
fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// How long a frame drawn still waits for the store that another holds: longer than a write of
/// an entry takes, and short enough that a store held for good does not stop the monitor.
const PATIENCE: std::time::Duration = std::time::Duration::from_millis(500);

/// `mutex` locked, once whoever holds it lets it go within [`PATIENCE`]; else nothing, and the
/// monitor draws without it.
fn lock_within_patience<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    let until = std::time::Instant::now() + PATIENCE;
    loop {
        if let Some(guard) = try_lock(mutex) {
            return Some(guard);
        }
        if std::time::Instant::now() >= until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// What the cache has of a frame of a layer.
pub(crate) enum Lookup {
    /// The picture of its composition, made before.
    Made(Arc<Ready>),
    /// Nothing that the layer may be drawn from.
    Absent,
    /// The store is being written: not known now.
    Busy,
}

/// Of a clip that the cache keeps, the size of its composition and the size that it is drawn
/// at, and whether a source of camera raw develops it (with the settings in force in its key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    nominal: (u32, u32),
    drawn: (u32, u32),
    raw: bool,
}

/// What the table of keys is made for.
struct Job {
    revision: u64,
    project: Arc<Project>,
    timeline: usize,
    engine: Engine,
    /// The largest side of a texture of the card.
    most: u32,
    /// Where the LUTs that the project names are found.
    roots: Roots,
}

/// The names of the LUT files that `value`, a thing of the project as it is written, names: the
/// texts of a field whose name has `lut` in it, or is `1d` or `3d` (of a pair of LUTs), at any
/// depth, and of the lists and pairs under it.
fn lut_names(value: &Value, under: bool, names: &mut BTreeSet<String>) {
    match value {
        Value::String(name) if under && !name.is_empty() => {
            names.insert(name.clone());
        }
        Value::Array(items) => {
            for item in items {
                lut_names(item, under, names);
            }
        }
        Value::Object(fields) => {
            for (field, inner) in fields {
                let lut = under || field.contains("lut") || field == "1d" || field == "3d";
                lut_names(inner, lut, names);
            }
        }
        _ => {}
    }
}

/// What the LUT files that `project` names are on the disk, by their names: the length and the
/// time of each, as the cache of LUTs reads one again (`clavilux_lut::cache`), or that it is
/// missing. A LUT written over under its name gives the keys of the project anew.
fn luts_of(project: &Project, roots: &Roots) -> BTreeMap<String, String> {
    let mut names = BTreeSet::new();
    let mut take = |thing: Result<Value, serde_json::Error>| {
        if let Ok(value) = thing {
            lut_names(&value, false, &mut names);
        }
    };
    take(serde_json::to_value(&project.color));
    for media in &project.media {
        take(serde_json::to_value(media));
    }
    for group in &project.groups {
        take(serde_json::to_value(group));
    }
    for timeline in &project.timelines {
        for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
            take(serde_json::to_value(&clip.grade));
        }
        take(serde_json::to_value(&timeline.grade));
    }
    names
        .into_iter()
        .map(|name| {
            let said = match roots.resolve(&name).map(std::fs::metadata) {
                Ok(Ok(file)) => format!("{} {:?}", file.len(), file.modified().ok()),
                _ => "missing".to_owned(),
            };
            (name, said)
        })
        .collect()
}

/// The settings of camera raw in force of `clip` of `project`, cut from `media`, as they are
/// written: what the source of camera raw that reads its file now develops it with (of the clip,
/// over those of the media, over those of the project for that source). None of a clip of media
/// that no such source reads, or whose source cannot be used, and of a clip of no media.
fn raw_in_force(project: &Project, clip: &Clip, media: Option<&Media>) -> Option<Value> {
    let media = media?;
    let source = crate::raw_frames::source_of(media)?.ok()?;
    let settings = clavilux_model::raw::in_force(project, media, Some(clip), source.id());
    serde_json::to_value(settings).ok()
}

/// The keys of a timeline of a revision of a project, and the clips of it that the cache keeps.
pub(crate) struct Table {
    revision: u64,
    timeline: usize,
    keys: Keys,
    kept: HashMap<Id, Kept>,
    canvas: (f64, f64),
    most: u32,
    /// Which of its frames spans are kept of.
    spans: span::Spans,
}

impl Table {
    /// The table of `job`, made with what `memo` holds of the table before.
    fn of(job: &Job, memo: &mut Memo) -> Option<Table> {
        let project = &job.project;
        let timeline = project.timelines.get(job.timeline)?;
        let canvas = (f64::from(timeline.width), f64::from(timeline.height));
        let mut outside = Outside {
            luts: luts_of(project, &job.roots),
            ..Outside::default()
        };
        let mut kept = HashMap::new();
        let media: HashMap<&str, &Media> = project
            .media
            .iter()
            .map(|found| (found.id.as_str(), &**found))
            .collect();
        let clips = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
            .flat_map(|track| &track.clips);
        for clip in clips {
            let of = clip.media().and_then(|id| media.get(id.as_str())).copied();
            // A clip of Optical Flow or of camera raw without a composition is drawn through an
            // intermediate picture of its source where the cache may keep it (RC16), which is
            // kept as what comes out of a composition is.
            let held = of.is_some_and(|found| held_with(project.cache, clip, found));
            if clip.fusion.is_none() && clip.stabilize.is_none() && !held {
                continue;
            }
            let Param::Fixed(scale) = &clip.transform.scale else {
                continue;
            };
            let nominal = clavilux_model::fusion::size_of(clip, project, timeline);
            let Some(drawn) = drawn_size(nominal, canvas, *scale, job.most) else {
                continue;
            };
            let raw = raw_in_force(project, clip, of);
            kept.insert(
                clip.id.clone(),
                Kept {
                    nominal,
                    drawn,
                    raw: raw.is_some(),
                },
            );
            // Of camera raw, what it is developed with, and at the whole size, which is what
            // the cache is made of.
            outside.clips.insert(
                clip.id.clone(),
                Beside {
                    tier: 0,
                    raw,
                    drawn: Some(drawn),
                },
            );
        }
        let keys = Keys::of_memo(project, timeline, job.engine, &outside, memo);
        let spans = span::Spans::of(project, timeline, &keys);
        Some(Table {
            revision: job.revision,
            timeline: job.timeline,
            keys,
            kept,
            canvas,
            most: job.most,
            spans,
        })
    }

    /// The key of the frame `frame` of the timeline of the clip `clip`, whose layer is `scale`
    /// times as large there: of a clip that the cache keeps, where its composition is drawn at
    /// the size that its key was made with.
    fn key_of(&self, clip: &str, frame: i64, scale: f64) -> Option<(Key, Kept)> {
        let kept = *self.kept.get(clip)?;
        if drawn_size(kept.nominal, self.canvas, scale, self.most) != Some(kept.drawn) {
            return None;
        }
        Some((self.keys.clip_frame(clip, frame)?, kept))
    }

    /// The table of the timeline `timeline` of `project`, as `engine` draws it on a card whose
    /// textures are at most `most` wide, its LUTs found in `roots`, made with what `memo` holds:
    /// what the renderer of the cache makes of the timelines that no monitor shows (of no
    /// revision: 0).
    pub(crate) fn of_timeline(
        project: &Arc<Project>,
        timeline: usize,
        (engine, most): (Engine, u32),
        roots: &Roots,
        memo: &mut Memo,
    ) -> Option<Table> {
        let job = Job {
            revision: 0,
            project: Arc::clone(project),
            timeline,
            engine,
            most,
            roots: roots.clone(),
        };
        Table::of(&job, memo)
    }

    /// The revision of the project that it was made of.
    pub(crate) const fn revision(&self) -> u64 {
        self.revision
    }

    /// The place of its timeline in the project.
    pub(crate) const fn timeline(&self) -> usize {
        self.timeline
    }

    /// Its keys.
    pub(crate) const fn keys(&self) -> &Keys {
        &self.keys
    }

    /// The clips that the cache can keep, in no order.
    pub(crate) fn kept(&self) -> impl Iterator<Item = &str> {
        self.kept.keys().map(String::as_str)
    }

    /// Which of its frames spans are kept of.
    pub(crate) const fn spans(&self) -> &span::Spans {
        &self.spans
    }
}

/// What the read-ahead of a track asks of a frame of a clip whose layer, `scale` times as
/// large, comes out of a composition: whether it is drawn from the cache, so that its source
/// is not read.
pub type Skip = Arc<dyn Fn(&str, i64, f64) -> bool + Send + Sync>;

/// The pictures of entries held in memory, by their keys, the last read last.
#[derive(Default)]
struct Held {
    pictures: HashMap<Key, Arc<Ready>>,
    order: Vec<Key>,
}

impl Held {
    /// `ready`, the picture of the entry `key`, held; and as many let go as are beyond
    /// [`HELD`], those not `wanted` first, the oldest first.
    fn put(&mut self, key: Key, ready: Arc<Ready>, wanted: &[(Key, Format)]) {
        self.order.retain(|held| *held != key);
        self.order.push(key);
        self.pictures.insert(key, ready);
        while self.order.len() > HELD {
            let at = self
                .order
                .iter()
                .position(|held| wanted.iter().all(|(want, _)| want != held))
                .unwrap_or(0);
            let gone = self.order.remove(at);
            self.pictures.remove(&gone);
        }
    }
}

/// What a frame that stopped is asked to give back, and how each is written: by the place of
/// its layer in the scene, its key and its kind; and its canvas, by the key of its span.
pub(crate) struct Asking {
    layers: Vec<(usize, Key, Kind)>,
    span: Option<Key>,
    format: Format,
}

impl Asking {
    /// The places of the layers asked for.
    pub(crate) fn layers(&self) -> Vec<usize> {
        self.layers.iter().map(|(layer, _, _)| *layer).collect()
    }

    /// Whether the canvas is asked for.
    pub(crate) const fn canvas(&self) -> bool {
        self.span.is_some()
    }
}

/// What the writer is given: the pictures being copied off the card, and how each is written.
struct Write {
    pictures: Vec<(Reading, Key, Kind)>,
    format: Format,
}

/// The cache, its table and its threads, once it is given.
struct On {
    cache: Cache,
    jobs: mpsc::Sender<Job>,
    table: Arc<Mutex<Option<Arc<Table>>>>,
    asks: mpsc::Sender<Vec<(Key, Format)>>,
    held: Arc<Mutex<Held>>,
    /// At most one write waits for the writer: the monitor never waits for it.
    writes: mpsc::SyncSender<Write>,
    /// How many entries the writer wrote.
    written: Arc<AtomicUsize>,
}

/// The render cache as one monitor has it: nothing until it is given one
/// ([`Side::attach`]).
#[derive(Default)]
pub(crate) struct Side {
    on: Option<On>,
    /// Whether playback stopped and the frame shown since was not given back yet.
    stopped: bool,
    /// What the frame being drawn is asked to give back.
    asking: Option<Asking>,
    /// The spans ([`span`]).
    spans: span::Spanning,
}

impl Side {
    /// Use `cache` from now on, its threads started; or none, and the threads of the one before
    /// end once they are done.
    pub(crate) fn attach(&mut self, cache: Option<Cache>) {
        self.on = None;
        self.asking = None;
        self.spans = span::Spanning::default();
        let Some(cache) = cache else {
            return;
        };
        let (jobs, job_box) = mpsc::channel::<Job>();
        let table = Arc::new(Mutex::new(None));
        let (asks, ask_box) = mpsc::channel::<Vec<(Key, Format)>>();
        let held = Arc::new(Mutex::new(Held::default()));
        let (writes, write_box) = mpsc::sync_channel::<Write>(1);
        let written = Arc::new(AtomicUsize::new(0));
        let started = [
            std::thread::Builder::new()
                .name("clavilux-cache-keys".into())
                .spawn({
                    let table = Arc::clone(&table);
                    let hub = cache.hub.clone();
                    move || keep_keys(&job_box, &table, hub.as_deref())
                }),
            std::thread::Builder::new()
                .name("clavilux-cache-ahead".into())
                .spawn({
                    let store = Arc::clone(&cache.store);
                    let held = Arc::clone(&held);
                    move || read_ahead(&ask_box, &store, &held)
                }),
            std::thread::Builder::new()
                .name("clavilux-cache-write".into())
                .spawn({
                    let cache = cache.clone();
                    let written = Arc::clone(&written);
                    move || write_entries(&write_box, &cache, &written)
                }),
        ];
        if let Some(Err(error)) = started.into_iter().find(Result::is_err) {
            log(
                "cache_not_started",
                &json!({"monitor": "timeline", "error": error.to_string()}),
            );
            return;
        }
        self.spans = span::Spanning::started(Arc::clone(&cache.store));
        self.on = Some(On {
            cache,
            jobs,
            table,
            asks,
            held,
            writes,
            written,
        });
    }

    /// Whether a cache is given.
    pub(crate) const fn is_on(&self) -> bool {
        self.on.is_some()
    }

    /// The settings of the cache of `project`, as the cache given reads them: none where no
    /// cache is given.
    pub(crate) fn marks(&self) -> Option<&dyn Marks> {
        self.on.as_ref().map(|on| &*on.cache.marks)
    }

    /// How many entries were written since the cache was given.
    pub(crate) fn written(&self) -> usize {
        self.on
            .as_ref()
            .map_or(0, |on| on.written.load(Ordering::SeqCst))
    }

    /// Make the table of the keys of the timeline `timeline` of `project`, its revision
    /// `revision`, as `gpu` draws it, its LUTs found in `roots`: on the thread of the keys, the
    /// one asked last made, those before it let go.
    pub(crate) fn project(
        &self,
        revision: u64,
        project: &Arc<Project>,
        timeline: usize,
        gpu: Option<&Gpu>,
        roots: &Roots,
    ) {
        let (Some(on), Some(gpu)) = (&self.on, gpu) else {
            return;
        };
        let _ = on.jobs.send(Job {
            revision,
            project: Arc::clone(project),
            timeline,
            engine: Engine::of_this_build(gpu.is_software()),
            most: gpu.device().limits().max_texture_dimension_2d,
            roots: roots.clone(),
        });
    }

    /// The table of the keys of the timeline `timeline` of the revision `revision`, where it is
    /// made.
    pub(crate) fn table(&self, revision: u64, timeline: usize) -> Option<Arc<Table>> {
        let on = self.on.as_ref()?;
        lock(&on.table)
            .as_ref()
            .filter(|table| table.revision == revision && table.timeline == timeline)
            .cloned()
    }

    /// The key of the frame `frame` of the clip `clip`, `scale` times as large there, where the
    /// cache keeps it.
    pub(crate) fn key_of(table: &Table, clip: &str, frame: i64, scale: f64) -> Option<Key> {
        table.key_of(clip, frame, scale).map(|(key, _)| key)
    }

    /// The picture made before of the frame `frame` of the clip `clip`, `scale` times as large
    /// there: from memory, where it was read ahead, or read now. Absent where the cache has none
    /// that the player may take, of the size that the layer draws it at; and, where another
    /// holds the store ([`Lookup::Busy`]), not waited for while playing, and waited for a little
    /// by a `patient` look, of a frame drawn still ([`PATIENCE`]), as a span is.
    pub(crate) fn hit(
        &self,
        table: &Table,
        clip: &str,
        frame: i64,
        scale: f64,
        patient: bool,
    ) -> Lookup {
        let Some(on) = self.on.as_ref() else {
            return Lookup::Absent;
        };
        let Some((key, kept)) = table.key_of(clip, frame, scale) else {
            return Lookup::Absent;
        };
        if let Some(ready) = lock(&on.held).pictures.get(&key).cloned() {
            if (ready.width, ready.height) == kept.drawn && ready.nominal == kept.nominal {
                return Lookup::Made(ready);
            }
        }
        let store = if patient {
            lock_within_patience(&on.cache.store)
        } else {
            try_lock(&on.cache.store)
        };
        let Some(mut store) = store else {
            return Lookup::Busy;
        };
        let Some(found) =
            gate::found(store.index(), key, Reader::Player).filter(|found| found.at == 0)
        else {
            return Lookup::Absent;
        };
        let (entry, format) = (found.entry, found.format);
        let Ok(Some(bytes)) = store.read(entry, format) else {
            return Lookup::Absent;
        };
        drop(store);
        let Ok(picture) = payload::decode(&bytes, format) else {
            if let Some(mut store) = try_lock(&on.cache.store) {
                let _ = store.delete(entry, format);
            }
            return Lookup::Absent;
        };
        let ready = Arc::new(ready_of(picture));
        if (ready.width, ready.height) == kept.drawn && ready.nominal == kept.nominal {
            Lookup::Made(ready)
        } else {
            Lookup::Absent
        }
    }

    /// What the read-ahead of the tracks asks, of the table `table`: whether a frame of a clip
    /// is drawn from the cache. None where no cache is given.
    pub(crate) fn skip(&self, table: Arc<Table>) -> Option<Skip> {
        let store = Arc::clone(&self.on.as_ref()?.cache.store);
        Some(Arc::new(move |clip: &str, frame: i64, scale: f64| {
            table.key_of(clip, frame, scale).is_some_and(|(key, _)| {
                try_lock(&store)
                    .is_some_and(|store| gate::cached(store.index(), key, Reader::Player))
            })
        }))
    }

    /// Read ahead the entries of `frames`, the keys of the frames about to be shown, the
    /// nearest first.
    pub(crate) fn read_ahead(&self, frames: &[Key]) {
        let Some(on) = &self.on else {
            return;
        };
        let wanted: Vec<(Key, Format)> = {
            let Some(store) = try_lock(&on.cache.store) else {
                return;
            };
            frames
                .iter()
                .filter_map(|key| gate::found(store.index(), *key, Reader::Player))
                .filter(|found| found.at == 0)
                .map(|found| (found.entry, found.format))
                .collect()
        };
        if !wanted.is_empty() {
            let _ = on.asks.send(wanted);
        }
    }

    /// As what kind of entry the source side of `clip` of `project`, which `table` keeps, is
    /// written: as the mode and its mark say ([`kept_as`]), and in Smart mode, of a clip left
    /// Auto, only where Smart's rule finds it heavy (`crate::cache_render::smart`). Never of a
    /// clip of camera raw, which the monitor develops at the tier that it shows and not at its
    /// best: those entries are of the whole size, as their keys say, and the renderer in the
    /// background writes them.
    pub(crate) fn wanted(&self, table: &Table, project: &Project, clip: &Clip) -> Option<Kind> {
        let on = self.on.as_ref()?;
        if table.kept.get(&clip.id).is_some_and(|kept| kept.raw) {
            return None;
        }
        let marks = &*on.cache.marks;
        let (mode, mark) = (marks.mode(project), marks.mark(project, clip));
        let kind = kept_as(mode, mark, marks.compositions_in_user_mode(project))?;
        if (mode, mark) != (Mode::Smart, Mark::Auto) {
            return Some(kind);
        }
        let source = table.keys.clip(&clip.id).map(ClipDigest::source);
        let heavy = on
            .cache
            .hub
            .as_ref()
            .is_none_or(|hub| hub.heavy(project, clip, source));
        heavy.then_some(kind)
    }

    /// The frame shown of the layers of `clips` was drawn late while playing: those that the
    /// cache can keep are told slow, for Smart's rule.
    pub(crate) fn late(&self, table: Option<&Table>, clips: &[String]) {
        let (Some(on), Some(table)) = (self.on.as_ref(), table) else {
            return;
        };
        let Some(hub) = on.cache.hub.as_ref() else {
            return;
        };
        let sources: Vec<Key> = clips
            .iter()
            .filter(|clip| table.kept.contains_key(clip.as_str()))
            .filter_map(|clip| table.keys.clip(clip).map(ClipDigest::source))
            .collect();
        if !sources.is_empty() {
            hub.slow(&sources);
        }
    }

    /// Playback stopped: the next frame drawn exactly may be written.
    pub(crate) fn stopped(&mut self) {
        self.stopped = true;
    }

    /// Playback started: no frame is written until it stops.
    pub(crate) fn playing(&mut self) {
        self.stopped = false;
        self.asking = None;
    }

    /// Whether the frame being drawn is the first since playback stopped, with a cache given.
    pub(crate) const fn writes(&self) -> bool {
        self.stopped && self.on.is_some()
    }

    /// Ask the frame being drawn to give back the pictures of `layers`: by the place of each in
    /// the scene, its key and its kind, in `format`; and its canvas where `span`, the key of its
    /// span, is given, always lossless ([`span`]). The frame since playback stopped is then
    /// given back.
    pub(crate) fn ask(
        &mut self,
        layers: Vec<(usize, Key, Kind)>,
        span: Option<Key>,
        format: Format,
    ) {
        self.stopped = false;
        if !layers.is_empty() || span.is_some() {
            self.asking = Some(Asking {
                layers,
                span,
                format,
            });
        }
    }

    /// What the frame being drawn is asked to give back, taken.
    pub(crate) fn take_asking(&mut self) -> Option<Asking> {
        self.asking.take()
    }

    /// The pictures that the frame gave back (`given`) of what it was asked (`asking`), handed
    /// to the writer: let go where it is busy. A frame drawn with stand-ins (`provisional`)
    /// gives back nothing, and the next frame drawn exactly is asked again.
    pub(crate) fn give(&mut self, asking: &Asking, given: Vec<Reading>, provisional: bool) {
        let Some(on) = &self.on else {
            return;
        };
        if given.is_empty() && provisional {
            self.stopped = true;
            return;
        }
        let pictures: Vec<(Reading, Key, Kind)> = given
            .into_iter()
            .filter_map(|reading| {
                let (key, kind) = match reading.read {
                    Given::Layer(layer) => {
                        let (_, key, kind) =
                            *asking.layers.iter().find(|(at, _, _)| *at == layer)?;
                        (key, kind)
                    }
                    Given::Canvas => (asking.span?, Kind::Span),
                };
                Some((reading, key, kind))
            })
            .collect();
        if !pictures.is_empty() {
            let _ = on.writes.try_send(Write {
                pictures,
                format: asking.format,
            });
        }
    }
}

/// The render cache as an export reads it (RC8; the switch of the Deliver page is RC15): with
/// [`Reader::Export`], which takes nothing unless its switch is on, and then only what is kept
/// to the bit; only of a film of the rate of its timeline, whose frames are frames of the
/// timeline. An export never writes the cache. Nothing is read at first ([`Exporting::default`]):
/// whoever starts an export gives the store and the switch ([`Exporting::new`]).
#[derive(Default)]
pub(crate) struct Exporting {
    /// The store of the project, where there is one.
    pub(crate) store: Option<Arc<Mutex<Store>>>,
    /// The switch "use render cached images" of the export: off unless the user turns it on.
    pub(crate) use_cache: bool,
    /// The keys of the timeline exported, made at its first frame.
    table: Option<Arc<Table>>,
    /// How many pictures of layers were drawn from the cache.
    read: AtomicUsize,
}

impl Exporting {
    /// What an export whose switch "use render cached images" is `use_cache` reads of `store`,
    /// the store of the project where there is one: nothing where the switch is off.
    pub(crate) fn new(store: Option<Arc<Mutex<Store>>>, use_cache: bool) -> Self {
        Self {
            store: store.filter(|_| use_cache),
            use_cache,
            table: None,
            read: AtomicUsize::new(0),
        }
    }

    /// How many pictures of layers the export drew from the cache so far.
    pub(crate) fn read(&self) -> usize {
        self.read.load(Ordering::Relaxed)
    }

    /// Whether the export reads the cache at all.
    pub(crate) const fn reads(&self) -> bool {
        self.use_cache && self.store.is_some()
    }

    /// The keys of the timeline `timeline` of `project`, as `gpu` draws it, its LUTs found in
    /// `roots`, made once, on the thread of the export.
    pub(crate) fn prepare(
        &mut self,
        project: &Arc<Project>,
        timeline: usize,
        gpu: &Gpu,
        roots: &Roots,
    ) {
        if !self.reads() || self.table.is_some() {
            return;
        }
        let job = Job {
            revision: 0,
            project: Arc::clone(project),
            timeline,
            engine: Engine::of_this_build(gpu.is_software()),
            most: gpu.device().limits().max_texture_dimension_2d,
            roots: roots.clone(),
        };
        self.table = Table::of(&job, &mut Memo::default()).map(Arc::new);
    }

    /// What comes out of the composition of `layer` at the frame `frame` of the timeline, made
    /// before and kept to the bit, where the export may take it.
    pub(crate) fn drawn(
        &self,
        layer: &clavilux_model::resolve::Layer,
        frame: i64,
    ) -> Option<Arc<Ready>> {
        layer.fusion.as_ref()?;
        let table = self.table.as_deref()?;
        let store = self.store.as_ref()?;
        let (key, kept) = table.key_of(&layer.clip, frame, layer.transform.scale)?;
        let reader = Reader::Export {
            use_cache: self.use_cache,
        };
        let mut store = lock(store);
        let found = gate::found(store.index(), key, reader).filter(|found| found.at == 0)?;
        let ready = read_entry(&mut store, found.entry, found.format)?;
        let fits = (ready.width, ready.height) == kept.drawn && ready.nominal == kept.nominal;
        if fits {
            self.read.fetch_add(1, Ordering::Relaxed);
        }
        fits.then_some(ready)
    }
}

/// The picture of an entry as the compositor takes it.
fn ready_of(picture: Picture) -> Ready {
    let Picture {
        width,
        height,
        halves,
        nominal,
        early,
        media,
    } = picture;
    Ready {
        width,
        height,
        halves,
        nominal,
        early,
        media,
    }
}

/// The picture that the compositor gave back, as an entry holds it.
pub(crate) fn picture_of(ready: Ready) -> Picture {
    let Ready {
        width,
        height,
        halves,
        nominal,
        early,
        media,
    } = ready;
    Picture {
        width,
        height,
        halves,
        nominal,
        early,
        media,
    }
}

/// The picture of the entry `key` in `format` of `store`; none where it is not there, does not
/// hold what it says, or is not a picture.
fn read_entry(store: &mut Store, key: Key, format: Format) -> Option<Arc<Ready>> {
    let bytes = store.read(key, format).ok()??;
    let Ok(picture) = payload::decode(&bytes, format) else {
        // An entry whose bytes are whole and hold no picture is not drawn from, and goes: the
        // readers of the tracks, told that its frame is cached, would else wait for it.
        let _ = store.delete(key, format);
        return None;
    };
    Some(Arc::new(ready_of(picture)))
}

/// The thread of the keys: each table asked for made, the last asked first.
fn keep_keys(jobs: &mpsc::Receiver<Job>, table: &Mutex<Option<Arc<Table>>>, hub: Option<&dyn Hub>) {
    let mut memo = Memo::default();
    while let Ok(mut job) = jobs.recv() {
        while let Ok(newer) = jobs.try_recv() {
            job = newer;
        }
        let made = Table::of(&job, &mut memo).map(Arc::new);
        if let (Some(hub), Some(made)) = (hub, &made) {
            hub.made(Made {
                table: Arc::clone(made),
                project: Arc::clone(&job.project),
                engine: job.engine,
                most: job.most,
                roots: job.roots.clone(),
            });
        }
        *lock(table) = made;
    }
}

/// The thread that reads entries ahead: those last asked for, into memory.
fn read_ahead(asks: &mpsc::Receiver<Vec<(Key, Format)>>, store: &Mutex<Store>, held: &Mutex<Held>) {
    while let Ok(mut wanted) = asks.recv() {
        while let Ok(newer) = asks.try_recv() {
            wanted = newer;
        }
        for (key, format) in wanted.iter().take(HELD) {
            if lock(held).pictures.contains_key(key) {
                continue;
            }
            let ready = read_entry(&mut lock(store), *key, *format);
            if let Some(ready) = ready {
                lock(held).put(*key, ready, &wanted);
            }
        }
    }
}

/// The thread that writes entries: it waits for the card to copy each picture, and writes it
/// within the room of the store. The entries that no timeline asks for are not known here, so
/// room is made of the longest unused.
fn write_entries(writes: &mpsc::Receiver<Write>, cache: &Cache, written: &AtomicUsize) {
    while let Ok(write) = writes.recv() {
        for (reading, key, kind) in write.pictures {
            let picture = match reading.wait() {
                Ok(ready) => picture_of(ready),
                Err(error) => {
                    log(
                        "cache_not_read",
                        &json!({"key": key.hex(), "error": error.to_string()}),
                    );
                    continue;
                }
            };
            // A canvas is put back only to the bit ([`span`]).
            let format = if kind == Kind::Span {
                Format::Lossless
            } else {
                write.format
            };
            let Ok(payload) = payload::encode(&picture, format) else {
                continue;
            };
            let frames = [key];
            let entry = Entry {
                key,
                kind,
                format,
                frames: &frames,
                payload: &payload,
            };
            let done = lock(&cache.store).write(&entry, &*cache.volume, &|_: Key| true);
            match done {
                Ok(_) => {
                    written.fetch_add(1, Ordering::SeqCst);
                }
                Err(error) => log(
                    "cache_not_written",
                    &json!({"key": key.hex(), "error": error.to_string()}),
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_written_without_a_mode_nor_of_a_clip_marked_off() {
        for mark in [Mark::Auto, Mark::On, Mark::Off] {
            assert_eq!(kept_as(Mode::None, mark, true), None);
        }
        for mode in [Mode::None, Mode::Smart, Mode::User] {
            assert_eq!(kept_as(mode, Mark::Off, true), None);
        }
    }

    #[test]
    fn a_clip_marked_on_is_the_users_in_either_mode() {
        assert_eq!(kept_as(Mode::Smart, Mark::On, false), Some(Kind::User));
        assert_eq!(kept_as(Mode::User, Mark::On, false), Some(Kind::User));
    }

    #[test]
    fn smart_keeps_every_composition_and_user_those_the_project_says() {
        assert_eq!(kept_as(Mode::Smart, Mark::Auto, false), Some(Kind::Smart));
        assert_eq!(kept_as(Mode::User, Mark::Auto, true), Some(Kind::Smart));
        assert_eq!(kept_as(Mode::User, Mark::Auto, false), None);
    }

    #[test]
    fn a_frame_is_told_a_hit_where_nothing_that_the_mode_keeps_missed() {
        assert_eq!(told(0, 0), None);
        assert_eq!(told(2, 0), Some(Hit::Hit));
        assert_eq!(told(2, 1), Some(Hit::Miss));
        assert_eq!(told(0, 1), Some(Hit::Miss));
    }

    #[test]
    fn the_luts_of_a_project_are_found_by_their_fields_and_a_lut_written_over_is_another() {
        let value = serde_json::json!({
            "input_lut": {"1d": "a.cube", "3d": null},
            "nodes": [{"lut": "b.cube", "name": "not a lut"}],
            "luts": ["c.cube", ""],
        });
        let mut names = BTreeSet::new();
        lut_names(&value, false, &mut names);
        let found: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(found, ["a.cube", "b.cube", "c.cube"]);

        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::sample();
        project.color.input_lut.three = Some("look.cube".into());
        let roots = Roots {
            project: Some(dir.path().to_owned()),
            library: Vec::new(),
        };
        let missing = luts_of(&project, &roots);
        assert_eq!(
            missing.get("look.cube").map(String::as_str),
            Some("missing")
        );
        std::fs::write(dir.path().join("look.cube"), "LUT_3D_SIZE 2\n").unwrap();
        let written = luts_of(&project, &roots);
        std::fs::write(dir.path().join("look.cube"), "LUT_3D_SIZE 2\n# again\n").unwrap();
        let again = luts_of(&project, &roots);
        assert_ne!(written.get("look.cube"), missing.get("look.cube"));
        assert_ne!(again.get("look.cube"), written.get("look.cube"));
    }

    #[test]
    fn an_export_reads_the_cache_only_with_its_switch_on_and_a_store() {
        let dir = tempfile::tempdir().unwrap();
        let opened = Store::open(dir.path(), clavilux_cache::Budget::default()).unwrap();
        let store = Arc::new(Mutex::new(opened));
        assert!(!Exporting::default().reads());
        let off = Exporting::new(Some(Arc::clone(&store)), false);
        assert!(!off.reads());
        assert!(off.store.is_none());
        assert!(!Exporting::new(None, true).reads());
        let on = Exporting::new(Some(store), true);
        assert!(on.reads());
        assert_eq!(on.read(), 0);
    }

    #[test]
    fn the_settings_of_a_project_that_sets_nothing_keep_nothing() {
        let project = Project::sample();
        let marks = Unmarked;
        assert_eq!(marks.mode(&project), Mode::None);
        assert!(marks.compositions_in_user_mode(&project));
        assert_eq!(marks.format(&project), Format::Lossless);
    }

    /// A volume that has room.
    struct Roomy;

    impl Volume for Roomy {
        fn free_bytes(&self, _dir: &std::path::Path) -> std::io::Result<u64> {
            Ok(u64::MAX / 4)
        }
    }

    /// The sample, its clip c1 retimed by Optical Flow, and over it, on V2, c3: of m2, media of
    /// `CinemaDNG` that `LibRaw` develops, as its codec says (its file is never read here). The
    /// cache of the project is as it is at first, in Smart mode, and no clip is marked.
    fn routed() -> Project {
        use clavilux_model::project::Track;
        let mut project = Project::sample();
        project.timelines[0].tracks[0].clips[0].retime_process =
            clavilux_model::retime::RetimeProcess::OpticalFlow;
        let mut dng = Media::clone(&project.media[0]);
        dng.id = "m2".into();
        dng.path = "C:/media/A001/A001_000001.dng".into();
        if let Some(video) = dng.facts.video.as_mut() {
            video.codec = clavilux_media::cinema_dng::CODEC.into();
        }
        dng.read_by = Some(clavilux_media::cinema_dng::ID.into());
        project.media.push(dng.into());
        let start = clavilux_model::Time {
            ticks: 0,
            scale: 15360,
        };
        let raw = Clip::of_media("c3", "m2", start, 0, 50);
        project.timelines[0].tracks.push(
            Track::new("V2", TrackKind::Video)
                .with_clips(vec![raw])
                .into(),
        );
        project
    }

    /// The table of the keys of the first timeline of `project`, as a software adapter draws it.
    fn table_of(project: &Project) -> Table {
        let roots = Roots {
            project: None,
            library: Vec::new(),
        };
        Table::of_timeline(
            &Arc::new(project.clone()),
            0,
            (Engine::of_this_build(true), 8192),
            &roots,
            &mut Memo::default(),
        )
        .expect("the timeline is there")
    }

    /// The clips that `table` keeps, in their order.
    fn kept_of(table: &Table) -> Vec<&str> {
        let mut kept: Vec<&str> = table.kept().collect();
        kept.sort_unstable();
        kept
    }

    #[test]
    fn a_clip_of_optical_flow_or_of_camera_raw_is_kept_where_it_is_held_and_not_otherwise() {
        let project = routed();
        let table = table_of(&project);
        assert_eq!(kept_of(&table), ["c1", "c3"]);
        // Of camera raw that a source develops, by its codec; and not of the media of c1.
        assert_eq!(table.kept.get("c3").map(|kept| kept.raw), Some(true));
        assert_eq!(table.kept.get("c1").map(|kept| kept.raw), Some(false));
        // With the cache off neither is drawn through an intermediate picture, nor kept.
        let mut off = project.clone();
        off.cache.mode = clavilux_model::render_cache::CacheMode::Off;
        assert_eq!(kept_of(&table_of(&off)), [] as [&str; 0]);
        // In User mode, the one marked On.
        let mut user = project;
        user.cache.mode = clavilux_model::render_cache::CacheMode::User;
        user.timelines[0].tracks[0].clips[0].cache.fusion_output =
            clavilux_model::render_cache::Mark::On;
        assert_eq!(kept_of(&table_of(&user)), ["c1"]);
    }

    #[test]
    fn the_settings_of_camera_raw_in_force_are_in_the_keys_of_its_clip_and_of_no_other() {
        use clavilux_model::raw::{CameraRaw, RawValue};
        let exposed = || {
            CameraRaw(BTreeMap::from([(
                "exposure".to_owned(),
                RawValue::Number(1.0),
            )]))
        };
        let project = routed();
        let key = |project: &Project, clip: &str| table_of(project).keys().clip_frame(clip, 5);
        let mut set = project.clone();
        set.raw
            .insert(clavilux_media::cinema_dng::ID.to_owned(), exposed());
        assert_ne!(key(&set, "c3"), key(&project, "c3"));
        assert_eq!(key(&set, "c1"), key(&project, "c1"));
        // What the project sets for another source is not in force.
        let mut other = project.clone();
        other.raw.insert("blackmagic-raw".to_owned(), exposed());
        assert_eq!(key(&other, "c3"), key(&project, "c3"));
    }

    #[test]
    fn the_monitor_writes_no_picture_of_camera_raw_and_those_of_optical_flow_as_the_mode_says() {
        let dir = tempfile::tempdir().unwrap();
        let opened = Store::open(dir.path(), clavilux_cache::Budget::default()).unwrap();
        let mut side = Side::default();
        side.attach(Some(Cache {
            store: Arc::new(Mutex::new(opened)),
            marks: Arc::new(crate::cache_room::ProjectMarks),
            volume: Arc::new(Roomy),
            hub: None,
        }));
        let project = routed();
        let table = table_of(&project);
        let clip = |id: &str| {
            clavilux_model::raw::clip_of(&project, id)
                .expect("the clip is there")
                .clone()
        };
        assert_eq!(
            side.wanted(&table, &project, &clip("c1")),
            Some(Kind::Smart)
        );
        assert_eq!(side.wanted(&table, &project, &clip("c3")), None);
    }
}
