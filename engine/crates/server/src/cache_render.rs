//! The render cache filled apart from the monitor (plan of phase 6, RC7, RC9, RC12 and RC19;
//! `studio6-research-cache` §4 and §6): one thread that makes the pictures of the source sides
//! of clips that the cache wants and the store lacks, tells the desktop which frames are cached,
//! and makes the jobs that the user asks for.
//!
//! - **What it works from.** The thread of the keys of the timeline monitor tells the [`Hub`] of
//!   each table that it makes, with the project that it was made of (`play::cache::Hub`): the
//!   timeline shown, its keys, and the clips that the cache can keep. No key is made twice, and
//!   nothing here takes the engine's lock (the notifications are sent as every other is).
//! - **What it makes** ([`plan`]). Of each clip that the cache can keep and that the mode wants
//!   cached (as the monitor writes it: the mode, the mark of the clip, and in Smart mode Smart's
//!   rule, [`smart`]), each frame whose key the store lacks: the nearest the playhead first,
//!   then outward. A frame of several such clips is made once, its layers read back together.
//! - **When.** Work done unasked: only while the permit allows it to start
//!   ([`crate::background`]: the user is there, has stopped for 5 s, the work is not paused),
//!   while neither monitor plays and no export of the queue runs, and while the cache has room.
//!   A frame being made is dropped when the permit says it must stop: before its pictures are
//!   read, before it is drawn, and before each picture is copied off the card.
//! - **How.** With a compositor, grades and decoders of its own, as an export draws (never the
//!   monitor's readers, whose read-ahead keeps only the latest asked), at most [`SESSIONS`] of
//!   them decoding on the card; its frames are drawn in a turn of the card given after the
//!   previews and the exports that wait ([`Graphics::background_turn`]); it waits for each frame
//!   before it starts the next. What it holds on the card is let go after [`RELEASE`] with no
//!   work.
//! - **Measured before stored.** In Smart mode a frame of a clip left Auto is stored only where
//!   it was slow to make, and a clip found fast is no longer made ([`smart::Heavy`]).
//! - **The indicator** ([`bands`]): which frames of the timeline shown are cached and which the
//!   cache wants and lacks, told as `cache.changed` when they change, at most every
//!   [`BANDS_EVERY`].
//! - **What no timeline asks for** ([`live_in`]): the keys of every frame that a timeline of the
//!   project asks for, so that `cache.clean` (`render_unused`) and the room deletes what none
//!   asks for.
//! - **Asked for** ([`job`]): `cache.render`, the clips chosen or the frames between two, made
//!   at once and told as `cache.progress`; `cache.cancel` ends it. Asked with `span`, the spans
//!   of the frames between two, or of the whole timeline ([`span::asked`]).
//! - **Spans** ([`span`], RC11): after the pictures of clips, the work done unasked makes the
//!   frames that the clips marked Render Cache Color Output lie over, each the canvas of its
//!   frame once every layer is on it.

pub(crate) mod bands;
pub(crate) mod job;
pub(crate) mod smart;
pub(crate) mod span;
#[cfg(test)]
mod stand_ins;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use clavilux_cache::key::Memo;
use clavilux_cache::Volume;
use clavilux_cache::{
    gate, payload, CacheError, ClipDigest, Entry, Format, Index, Key, Kind, Reader, Store,
};
use clavilux_compose::{Compositor, Gpu, Read as Given, ReadBack, Ready, Target};
use clavilux_media::Hardware;
use clavilux_model::project::{Clip, Project, TrackKind};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::background::Permit;
use crate::gpu::Graphics;
use crate::grading::{Grading, LutPlaces};
use crate::log::log;
use crate::play::cache::{kept_as, picture_of, Made, Mark, Marks, Mode, Side, Table};
use crate::play::sources::{Sessions, Sources};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Reply};
use crate::video_ai::draw::Wanted;

use bands::Bands;
use job::{Ask, Job, State as JobState};
use smart::Heavy;

/// How long the thread waits for something to change while it has nothing to do: the permit,
/// the playhead and the store are looked at again after it.
pub(crate) const POLL: Duration = Duration::from_millis(500);

/// How long the renderer keeps its compositor, decoders and grades with no work: then they are
/// let go, and what they held on the card with them.
pub(crate) const RELEASE: Duration = Duration::from_secs(30);

/// How often, at most, the bands are made again and told.
pub(crate) const BANDS_EVERY: Duration = Duration::from_millis(250);

/// How often, at most, the progress of a job is told, besides each change of its state.
pub(crate) const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// How many of the renderer's decoders may decode on the card at once.
pub(crate) const SESSIONS: usize = 2;

/// How far the playhead moves before the frames to make are put in order again.
pub(crate) const REPLAN: i64 = 48;

/// How long the renderer waits after the cache was found full before it tries again.
pub(crate) const FULL_WAIT: Duration = Duration::from_mins(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the renderer tells the desktop: a method of a notification and its params. It is
/// called on the renderer's thread only.
pub(crate) type Notify = Arc<dyn Fn(&str, &Value) + Send + Sync>;

/// Where the playhead of the timeline monitor is, and whether either monitor plays or an export
/// runs: what work done unasked waits for.
pub(crate) struct Looks {
    /// The frame of the timeline that the monitor shows, where it shows one.
    pub(crate) playhead: Box<dyn Fn() -> Option<i64> + Send + Sync>,
    /// Whether a monitor plays, or an export runs.
    pub(crate) busy: Box<dyn Fn() -> bool + Send + Sync>,
}

/// What the renderer, the thread of the keys of the monitor and the methods share.
pub(crate) struct Hub {
    marks: Arc<dyn Marks>,
    notify: Notify,
    shared: Mutex<Shared>,
    wake: Condvar,
    heavy: Mutex<Heavy>,
    /// The frames that the monitor drew late while playing ([`span::Slow`]).
    slow: Mutex<span::Slow>,
    /// The frames that jobs asked to cache as spans ([`span::Asked`]).
    asked: Mutex<span::Asked>,
}

/// What the hub holds.
#[derive(Default)]
struct Shared {
    /// The table last made.
    made: Option<Made>,
    /// Goes up by one at each table made.
    generation: u64,
    /// The job asked for last.
    job: Option<Job>,
    /// How many jobs were asked for.
    jobs: u64,
    /// Whether something was asked that the renderer is to look at now.
    poked: bool,
    /// A new user job or a change to disk space invalidates the last full result.
    refresh_room: bool,
    /// Whether the engine ends.
    closing: bool,
    /// The bands last told, as `cache.changed` told them.
    bands: Option<Value>,
}

/// What the renderer finds when it looks at the hub.
struct Look {
    refresh_room: bool,
    made: Option<Made>,
    generation: u64,
    job: Option<Job>,
    closing: bool,
}

impl Hub {
    /// A hub that reads the settings of a project with `marks` and tells the desktop with
    /// `notify`.
    pub(crate) fn new(marks: Arc<dyn Marks>, notify: Notify) -> Arc<Self> {
        Arc::new(Self {
            marks,
            notify,
            shared: Mutex::default(),
            wake: Condvar::new(),
            heavy: Mutex::default(),
            slow: Mutex::default(),
            asked: Mutex::default(),
        })
    }

    /// The frames that jobs asked to cache as spans, of the timeline of `table` of `project`
    /// ([`span::Asked::runs`]), and what changes with them.
    pub(crate) fn asked_runs(&self, table: &Table, project: &Project) -> (Vec<(i64, i64)>, u64) {
        let asked = lock(&self.asked);
        (asked.runs(table, project), asked.version())
    }

    /// What changes whenever a job asks for spans anew.
    pub(crate) fn asked_version(&self) -> u64 {
        lock(&self.asked).version()
    }

    /// The slow runs of the timeline of `table` ([`span::Slow::runs`]), and what changes with
    /// them.
    pub(crate) fn slow_runs(&self, table: &Table) -> (Vec<(i64, i64)>, u64) {
        let slow = lock(&self.slow);
        (slow.runs(table), slow.version())
    }

    /// What changes whenever the monitor tells a frame drawn late anew.
    pub(crate) fn slow_version(&self) -> u64 {
        lock(&self.slow).version()
    }

    /// The table last made, where one was.
    pub(crate) fn latest(&self) -> Option<Made> {
        lock(&self.shared).made.clone()
    }

    /// What Smart mode found of the source sides of clips.
    pub(crate) fn verdicts(&self) -> MutexGuard<'_, Heavy> {
        lock(&self.heavy)
    }

    /// The job asked for last, as it is.
    #[cfg(test)]
    pub(crate) fn job(&self) -> Option<Job> {
        lock(&self.shared).job.clone()
    }

    /// What `cache.bands` answers: the bands last told, or null.
    pub(crate) fn bands(&self) -> Value {
        lock(&self.shared).bands.clone().unwrap_or(Value::Null)
    }

    /// A job of `ask` started: what `cache.render` answers.
    ///
    /// # Errors
    /// A job asked for before is not over: it is refused.
    pub(crate) fn ask(&self, ask: Ask) -> Result<Value, Fault> {
        let mut shared = lock(&self.shared);
        if shared.job.as_ref().is_some_and(|job| !job.state.ended()) {
            return Err(Fault::new(
                rpc::REFUSED,
                "a render of the cache asked for before is not over",
            ));
        }
        shared.jobs += 1;
        // Spans asked for are wanted for the session, of the timeline shown.
        let spans = shared
            .made
            .as_ref()
            .filter(|_| ask.span)
            .and_then(|made| made.project.timelines.get(made.table.timeline()))
            .map(|timeline| (timeline.id.clone(), ask.from, ask.to));
        let mut job = Job::new(shared.jobs, ask);
        job.timeline = shared.made.as_ref().and_then(|made| {
            made.project
                .timelines
                .get(made.table.timeline())
                .map(|tl| tl.id.clone())
        });
        let note = job.note();
        shared.job = Some(job);
        shared.refresh_room = true;
        shared.poked = true;
        drop(shared);
        if let Some((timeline, from, to)) = spans {
            lock(&self.asked).add(&timeline, from, to);
        }
        self.wake.notify_all();
        Ok(note)
    }

    pub(crate) fn room_changed(&self) {
        let mut shared = lock(&self.shared);
        shared.refresh_room = true;
        shared.poked = true;
        drop(shared);
        self.wake.notify_all();
    }

    /// The job `id` cancelled: what `cache.cancel` answers.
    ///
    /// # Errors
    /// No job is known by `id`.
    pub(crate) fn cancel(&self, id: &str) -> Result<Value, Fault> {
        let mut shared = lock(&self.shared);
        let job = shared
            .job
            .as_mut()
            .filter(|job| job.id == id)
            .ok_or_else(|| Fault::params(format!("there is no render of the cache {id}")))?;
        if !job.state.ended() {
            job.state = JobState::Cancelled;
        }
        let note = job.note();
        shared.poked = true;
        drop(shared);
        self.wake.notify_all();
        Ok(note)
    }

    /// Whether the job `id` was cancelled.
    fn cancelled(&self, id: &str) -> bool {
        lock(&self.shared)
            .job
            .as_ref()
            .is_some_and(|job| job.id == id && job.state == JobState::Cancelled)
    }

    /// `job` as the renderer has it now, kept unless it was cancelled meanwhile; whether it is
    /// kept.
    fn progress(&self, job: &Job) -> bool {
        let mut shared = lock(&self.shared);
        match shared.job.as_mut() {
            Some(held) if held.id == job.id && held.state != JobState::Cancelled => {
                *held = job.clone();
                true
            }
            _ => false,
        }
    }

    /// What the renderer looks at: at once where something changed since the table `seen` or
    /// `wait` is zero, else once something does or `wait` is over.
    fn look(&self, seen: u64, wait: Duration) -> Look {
        let mut shared = lock(&self.shared);
        if shared.generation == seen && !shared.poked && !shared.closing && !wait.is_zero() {
            shared = self
                .wake
                .wait_timeout(shared, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        shared.poked = false;
        Look {
            refresh_room: std::mem::take(&mut shared.refresh_room),
            made: shared.made.clone(),
            generation: shared.generation,
            job: shared.job.clone(),
            closing: shared.closing,
        }
    }

    /// The renderer is to end.
    fn close(&self) {
        lock(&self.shared).closing = true;
        self.wake.notify_all();
    }

    /// The keys of every frame that a timeline of `project` asks for, as the card that the last
    /// table was made for draws them; none where no table was made yet (nothing is then known
    /// to be unused).
    pub(crate) fn live(&self, project: &Project) -> Option<HashSet<Key>> {
        let made = self.latest()?;
        let mut live = live_in(&made, &Arc::new(project.clone()), Some(self));
        let (runs, _) = self.slow_runs(&made.table);
        live.extend(span::keys_of_runs(&made.table, &runs));
        Some(live)
    }
}

impl crate::play::cache::Hub for Hub {
    fn made(&self, made: Made) {
        let mut shared = lock(&self.shared);
        shared.made = Some(made);
        shared.generation += 1;
        drop(shared);
        self.wake.notify_all();
    }

    fn heavy(&self, project: &Project, clip: &Clip, source: Option<Key>) -> bool {
        self.verdicts()
            .keeps(smart::candidate(project, clip), source)
    }

    fn slow(&self, sources: &[Key]) {
        self.verdicts().slow(sources);
    }

    fn late_span(&self, frame: i64, key: Key) {
        lock(&self.slow).late(frame, key);
    }
}

/// As what kind of entry the source side of `clip` of `project`, whose digest is `source`, is
/// written, as the monitor writes it (`play::cache::Side::wanted`): the mode and the mark of the
/// clip, and in Smart mode, of a clip left Auto, Smart's rule; none of a clip whose layer comes
/// out of no composition, which the monitor never draws from the cache: one that has none and
/// is not drawn through an intermediate picture of its source (RC16). Of camera raw too, which
/// the monitor does not write and the renderer does, at the whole size.
#[must_use]
pub(crate) fn kind_of(
    marks: &dyn Marks,
    heavy: &Heavy,
    project: &Project,
    clip: &Clip,
    source: Option<Key>,
) -> Option<Kind> {
    if clip.fusion.is_none() && !clavilux_model::render_cache::held(project, clip) {
        return None;
    }
    let (mode, mark) = (marks.mode(project), marks.mark(project, clip));
    let kind = kept_as(mode, mark, marks.compositions_in_user_mode(project))?;
    let smart = (mode, mark) == (Mode::Smart, Mark::Auto);
    (!smart || heavy.keeps(smart::candidate(project, clip), source)).then_some(kind)
}

/// The clips of picture of the timeline of `table`, by their ids.
fn clips_of<'a>(project: &'a Project, table: &Table) -> HashMap<&'a str, &'a Clip> {
    project
        .timelines
        .get(table.timeline())
        .map(|timeline| {
            timeline
                .tracks
                .iter()
                .filter(|track| track.kind == TrackKind::Video)
                .flat_map(|track| &track.clips)
                .map(|clip| (clip.id.as_str(), &**clip))
                .collect()
        })
        .unwrap_or_default()
}

/// A frame to make: the frame of the timeline, and of each clip whose source side is made at
/// it, its id, the key of its picture and the kind of entry that it is written as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Due {
    /// The frame of the timeline.
    pub(crate) frame: i64,
    /// The pictures made at it.
    pub(crate) layers: Vec<(String, Key, Kind)>,
    /// The key of its span, where the canvas of the frame is made ([`span`]): then it has no
    /// layers.
    pub(crate) span: Option<Key>,
}

/// For what the frames to make are found.
pub(crate) enum Wanting<'a> {
    /// The work done unasked: what the mode wants, as Smart found it so far.
    Background(&'a Heavy),
    /// A job asked for: the frames that it asks for, of every clip not marked Off, as the
    /// user's.
    Asked(&'a Ask),
}

/// The frames of the timeline of `table`, of `project` whose settings `marks` reads, that are
/// wanted for `wanting` and whose pictures `index` lacks: the nearest the frame `playhead`
/// first, then outward, of two as near the earlier first.
#[must_use]
pub(crate) fn plan(
    table: &Table,
    project: &Project,
    marks: &dyn Marks,
    index: &Index,
    playhead: i64,
    wanting: &Wanting<'_>,
) -> Vec<Due> {
    // A job asked for spans makes spans alone.
    if let Wanting::Asked(ask) = wanting {
        if ask.span {
            return span::asked(table, project, index, ask);
        }
    }
    let clips = clips_of(project, table);
    let keys = table.keys();
    let mut kept: Vec<&str> = table.kept().collect();
    kept.sort_unstable();
    let mut due: BTreeMap<i64, Vec<(String, Key, Kind)>> = BTreeMap::new();
    for id in kept {
        let Some(clip) = clips.get(id) else {
            continue;
        };
        let source = keys.clip(id).map(ClipDigest::source);
        let kind = match wanting {
            Wanting::Background(heavy) => kind_of(marks, heavy, project, clip, source),
            // Of every clip that comes out of a composition, its own or the one of a clip drawn
            // through an intermediate picture of its source (RC16), and is not marked Off.
            Wanting::Asked(_) => {
                let composed =
                    clip.fusion.is_some() || clavilux_model::render_cache::held(project, clip);
                (composed && marks.mark(project, clip) != Mark::Off).then_some(Kind::User)
            }
        };
        let (Some(kind), Some((from, to))) = (kind, keys.frames_of_clip(id)) else {
            continue;
        };
        for frame in from.max(0)..to {
            if let Wanting::Asked(ask) = wanting {
                if !ask.covers(id, frame) {
                    continue;
                }
            }
            let Some(key) = keys.clip_frame(id, frame) else {
                continue;
            };
            if !gate::cached(index, key, Reader::Player) {
                due.entry(frame)
                    .or_default()
                    .push((id.to_owned(), key, kind));
            }
        }
    }
    let mut due: Vec<Due> = due
        .into_iter()
        .map(|(frame, layers)| Due {
            frame,
            layers,
            span: None,
        })
        .collect();
    due.sort_by_key(|due| (due.frame.abs_diff(playhead), due.frame));
    // And then the spans, of the work done unasked.
    if let Wanting::Background(_) = wanting {
        due.extend(span::plan(table, project, marks, index, playhead));
    }
    due
}

/// The keys of every frame of the source sides of the clips that the cache can keep, of every
/// timeline of `project`, as the card that `made` was made for draws them: what the timelines of
/// the project ask of the cache.
#[cfg(test)]
#[must_use]
pub(crate) fn live_of(made: &Made, project: &Arc<Project>) -> HashSet<Key> {
    live_in(made, project, None)
}

fn live_in(made: &Made, project: &Arc<Project>, hub: Option<&Hub>) -> HashSet<Key> {
    let mut live = HashSet::new();
    for at in 0..project.timelines.len() {
        let drawn_as = (made.engine, made.most);
        let mut memo = Memo::default();
        let Some(table) = Table::of_timeline(project, at, drawn_as, &made.roots, &mut memo) else {
            continue;
        };
        let keys = table.keys();
        for id in table.kept() {
            if let Some((from, to)) = keys.frames_of_clip(id) {
                live.extend((from..to).filter_map(|frame| keys.clip_frame(id, frame)));
            }
        }
        live.extend(span::live(&table));
        if let Some(hub) = hub {
            let (asked, _) = hub.asked_runs(&table, project);
            live.extend(span::keys_of_runs(&table, &asked));
        }
    }
    live
}

/// The bands of [`bands_asked`] with no frames of jobs. The session asks for [`bands_asked`]
/// with the frames of its jobs; the tests ask for these.
#[cfg(test)]
#[must_use]
pub(crate) fn bands_of(
    made: &Made,
    marks: &dyn Marks,
    heavy: &Heavy,
    index: &Index,
    slow: &[(i64, i64)],
) -> Bands {
    bands_asked(made, marks, heavy, index, slow, &[])
}

/// The bands of the timeline of `made`, of the clips that the mode wants, as `index` has their
/// entries; in Smart mode of the frames of `slow`, the runs of frames that the monitor drew
/// late ([`span::Slow::runs`]); and in the band of spans, where the mode is not off, the frames
/// of `asked`, those that jobs asked to cache as spans ([`span::Asked::runs`]).
#[must_use]
pub(crate) fn bands_asked(
    made: &Made,
    marks: &dyn Marks,
    heavy: &Heavy,
    index: &Index,
    slow: &[(i64, i64)],
    asked: &[(i64, i64)],
) -> Bands {
    let project = &made.project;
    let table = &made.table;
    let Some(timeline) = project.timelines.get(table.timeline()) else {
        return Bands::default();
    };
    let clips = clips_of(project, table);
    let keys = table.keys();
    let mut wanted: Vec<&str> = table
        .kept()
        .filter(|id| {
            clips.get(id).is_some_and(|clip| {
                let source = keys.clip(id).map(ClipDigest::source);
                kind_of(marks, heavy, project, clip, source).is_some()
            })
        })
        .collect();
    wanted.sort_unstable();
    let on = marks.mode(project) != Mode::None;
    let mut spans: Vec<&str> = clips
        .iter()
        .filter(|(_, clip)| on && clip.cache.color_output)
        .map(|(id, _)| *id)
        .collect();
    spans.sort_unstable();
    let slow = if marks.mode(project) == Mode::Smart {
        slow
    } else {
        &[]
    };
    let asked = if on { asked } else { &[] };
    let runs: Vec<(i64, i64)> = slow.iter().chain(asked).copied().collect();
    let mut bands = bands::bands(&timeline.id, keys, index, &wanted, &spans, &runs);
    bands.span = span::without_raw(bands.span, table);
    bands
}

/// How long a frame of the timeline of `made` lasts.
fn frame_length(made: &Made) -> Duration {
    made.project.timelines.get(made.table.timeline()).map_or(
        Duration::from_millis(40),
        |timeline| {
            let rate = timeline.rate;
            Duration::from_secs_f64(f64::from(rate.den) / f64::from(rate.num.max(1)))
        },
    )
}

/// What the renderer draws with: a card, and a compositor, a picture of the size of the
/// timeline, grades and decoders of its own.
struct Drawing {
    gpu: Arc<Gpu>,
    compositor: Compositor,
    target: Target,
    grading: Grading,
    sources: Sources,
    size: (u32, u32),
    /// For whom its readers and its grades draw what models make (video spec §10.6), once they
    /// were told; none until then.
    drawn_for: Option<Wanted>,
}

impl Drawing {
    /// Its readers and its grades made to draw what models make for `wanted`, by the hooks of
    /// the engine's video parts that its readers hold (video spec §10.6): the work done unasked
    /// draws a stand-in where a result is not made (`Preview`), a job asked for makes it there
    /// and then, as an export does (`Export`).
    fn drawing_for(&mut self, wanted: Wanted) {
        if self.drawn_for == Some(wanted) {
            return;
        }
        let hooks = self.sources.video().0.clone();
        self.sources.set_video(hooks.clone(), wanted);
        self.grading.set_video(hooks, wanted);
        self.drawn_for = Some(wanted);
    }
}

/// A picture of a source side made at a frame, and how long the frame took to make.
pub(crate) struct Drawn {
    pub(crate) clip: String,
    pub(crate) key: Key,
    pub(crate) kind: Kind,
    pub(crate) ready: Ready,
    pub(crate) took: Duration,
}

/// Why a frame was not made.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    /// It was to stop: the permit says so, or its job was cancelled or waits.
    Stopped,
    /// It could not be drawn.
    Failed(String),
    /// It was drawn with a stand-in for what a model makes, or a plane of its grades was
    /// pending (video spec §10.6): it is dropped before it is read back, never written.
    Provisional,
}

/// What draws the frames: its drawing is made when it is first wanted, on the card of the
/// engine, and let go after [`RELEASE`] with no work.
pub(crate) struct Maker {
    graphics: Arc<Graphics>,
    luts: LutPlaces,
    drawing: Option<Drawing>,
    used: Instant,
    /// The hooks of what models make (video spec §7.8), which the readers of its drawings are
    /// given, as a preview: off unless given ([`Maker::with_video`]).
    video: crate::video_ai::Hooks,
}

impl Maker {
    /// A maker that draws on the card of `graphics`, its LUTs found in `luts`.
    pub(crate) fn new(graphics: Arc<Graphics>, luts: LutPlaces) -> Self {
        Self {
            graphics,
            luts,
            drawing: None,
            used: Instant::now(),
            video: crate::video_ai::Hooks::default(),
        }
    }

    /// The same, its drawings reading what models make through `hooks` (video spec §7.8).
    #[must_use]
    pub(crate) fn with_video(mut self, hooks: crate::video_ai::Hooks) -> Self {
        self.video = hooks;
        self
    }

    /// Whether it holds a drawing.
    #[cfg(test)]
    pub(crate) const fn holds(&self) -> bool {
        self.drawing.is_some()
    }

    /// Let go of the drawing where it was not used for [`RELEASE`] at `now`.
    pub(crate) fn release_idle(&mut self, now: Instant) {
        if self.drawing.is_some() && now.saturating_duration_since(self.used) >= RELEASE {
            self.drawing = None;
        }
    }

    /// The drawing, made anew where there is none, its card was lost or is another, or the
    /// timeline is of another size.
    fn drawing(&mut self, size: (u32, u32)) -> Result<&mut Drawing, Halt> {
        let gpu = self
            .graphics
            .gpu()
            .map_err(|error| Halt::Failed(error.to_string()))?;
        let fresh = self.drawing.as_ref().is_none_or(|drawing| {
            !Arc::ptr_eq(&drawing.gpu, &gpu) || drawing.size != size || drawing.gpu.is_lost()
        });
        if fresh {
            self.drawing = None;
            let target = Target::preview(&gpu, size.0, size.1)
                .map_err(|error| Halt::Failed(error.to_string()))?;
            let sessions = Arc::new(Sessions::new(SESSIONS));
            let mut sources = Sources::with_sessions(Hardware::Auto, Arc::new(|_, _| {}), sessions);
            sources.set_video(self.video.clone(), crate::video_ai::draw::Wanted::Preview);
            self.drawing = Some(Drawing {
                compositor: Compositor::new(Arc::clone(&gpu)),
                target,
                grading: Grading::new(self.luts.clone()),
                sources,
                gpu,
                size,
                drawn_for: None,
            });
        }
        self.used = Instant::now();
        self.drawing
            .as_mut()
            .ok_or_else(|| Halt::Failed("no drawing".into()))
    }

    /// The pictures of the source sides of `due`, made of the project and the table of `made`:
    /// each layer of its clips that comes out of a composition, read back once the frame is
    /// drawn. `stop` is asked before the pictures are read, before the frame is drawn, and
    /// before each picture is copied off the card: where it says so, the frame is dropped.
    ///
    /// A layer whose key is not the one planned (its size on the timeline is no longer the one
    /// that its key was made with) is not made.
    ///
    /// # Errors
    /// [`Halt::Stopped`] where `stop` said so; [`Halt::Failed`] where the frame could not be
    /// drawn; [`Halt::Provisional`] where it was drawn with a stand-in for what a model makes.
    #[cfg(test)]
    pub(crate) fn make(
        &mut self,
        made: &Made,
        due: &Due,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Drawn>, Halt> {
        self.make_as(made, due, stop, Wanted::Preview)
    }

    /// Draw the planned frames for `wanted` (video spec §10.6): the work
    /// done unasked draws a stand-in where a result is not made, and the frame is then dropped
    /// before it is read back; a job asked for makes it there and then, as an export does.
    ///
    /// # Errors
    /// Stopped, failed, or provisional where the frame cannot be kept as planned.
    pub(crate) fn make_as(
        &mut self,
        made: &Made,
        due: &Due,
        stop: &dyn Fn() -> bool,
        wanted: Wanted,
    ) -> Result<Vec<Drawn>, Halt> {
        if let Some(key) = due.span {
            return self.make_span(made, due.frame, key, stop, wanted);
        }
        let started = Instant::now();
        let project = &made.project;
        let at = made.table.timeline();
        let timeline = project
            .timelines
            .get(at)
            .ok_or_else(|| Halt::Failed("the timeline is gone".into()))?;
        let mut layers = Vec::new();
        let mut asked: Vec<(usize, &(String, Key, Kind))> = Vec::new();
        for wanted in &due.layers {
            for layer in crate::render::clip_layers(project, timeline, &wanted.0, due.frame) {
                let scale = layer.transform.scale;
                let key = Side::key_of(&made.table, &layer.clip, due.frame, scale);
                if layer.fusion.is_none() || key != Some(wanted.1) {
                    continue;
                }
                asked.push((layers.len(), wanted));
                layers.push(layer);
            }
        }
        if layers.is_empty() {
            return Ok(Vec::new());
        }
        if stop() {
            return Err(Halt::Stopped);
        }
        let graphics = Arc::clone(&self.graphics);
        let drawing = self.drawing((timeline.width, timeline.height))?;
        drawing.drawing_for(wanted);
        let mut told =
            crate::render::scene_of_told(project, timeline, layers, &drawing.sources, &|_| None)
                .map_err(Halt::Failed)?;
        drawing.grading.update(&drawing.gpu, project, at);
        let pending = told.grade(project, &drawing.grading, due.frame);
        // A frame of a stand-in is never written, whoever drew it (video spec §0.12): it is
        // dropped before it is read back.
        if told.provisional || pending {
            return Err(Halt::Provisional);
        }
        {
            let _turn = graphics.background_turn();
            if stop() {
                return Err(Halt::Stopped);
            }
            drawing.compositor.read_back(ReadBack {
                layers: asked.iter().map(|(place, _)| *place).collect(),
                canvas: false,
            });
            drawing
                .compositor
                .render(&told.scene, &drawing.target)
                .map_err(|error| Halt::Failed(error.to_string()))?;
        }
        let readings = drawing.compositor.readings();
        let mut drawn = Vec::new();
        for reading in readings {
            let Given::Layer(place) = reading.read else {
                continue;
            };
            let Some((_, (clip, key, kind))) = asked.iter().find(|(at, _)| *at == place) else {
                continue;
            };
            if stop() {
                return Err(Halt::Stopped);
            }
            let ready = reading
                .wait()
                .map_err(|error| Halt::Failed(error.to_string()))?;
            drawn.push(Drawn {
                clip: clip.clone(),
                key: *key,
                kind: *kind,
                ready,
                took: started.elapsed(),
            });
        }
        Ok(drawn)
    }
}

/// What the renderer is given.
pub(crate) struct Setup {
    /// What it shares with the monitor and the methods.
    pub(crate) hub: Arc<Hub>,
    /// The store of the project, shared with the monitor.
    pub(crate) store: Arc<Mutex<Store>>,
    /// What tells how much of the volume of the store is free.
    pub(crate) volume: Arc<dyn Volume + Send + Sync>,
    /// Whether work done unasked may be done.
    pub(crate) permit: Permit,
    /// The card.
    pub(crate) graphics: Arc<Graphics>,
    /// Where the LUTs are found.
    pub(crate) luts: LutPlaces,
    /// The hooks of what models make (video spec §7.8), which the readers of each drawing of
    /// the renderer are given, as a preview.
    pub(crate) video: crate::video_ai::Hooks,
    /// The playhead, and whether anything plays or exports.
    pub(crate) looks: Looks,
}

/// The keys that the timelines ask for, with the table and the version of the slow runs that
/// they were made for.
type Live = ((u64, u64), Arc<HashSet<Key>>);

/// Where the renderer is.
struct Worker {
    setup: Setup,
    maker: Maker,
    /// The frames to make, in their order.
    plan: VecDeque<Due>,
    /// What the plan was made for: the table, the playhead, and whether for a job.
    planned: Option<(u64, i64, bool)>,
    /// The keys of the frames that could not be made, of the table they were made for.
    failed: (u64, HashSet<Key>),
    /// The keys that the timelines ask for, of the table and of the version of the slow runs
    /// that they were made for.
    live: Option<Live>,
    // Including frames already present before the plan started.
    wanted: HashSet<Key>,
    /// What the bands were last made of: the table, the bytes of the store, the verdicts.
    looked: Option<(u64, u64, u64)>,
    /// When the bands were last made.
    banded: Option<Instant>,
    /// The bands last told.
    told: Option<Bands>,
    /// When the cache was last found full.
    full: Option<Instant>,
    /// When the progress of the job was last told.
    progressed: Option<Instant>,
    /// The frames of the work done unasked that were drawn with a stand-in for what a model
    /// makes, left out of the plan for a while (video spec §10.6).
    aside: Aside,
}

/// The frames of the work done unasked that were drawn with a stand-in for what a model makes
/// (video spec §10.6): their keys, left out of the plan until the derived cache is written, the
/// engine's video parts are attached, or the table is another, so that they are not drawn again
/// and again while the jobs that make what they lack run.
#[derive(Default)]
pub(crate) struct Aside {
    /// The table that they were drawn of.
    generation: u64,
    /// What tells of the writes of the derived cache, once the engine's video parts are attached.
    written: Option<tokio::sync::watch::Receiver<u64>>,
    keys: HashSet<Key>,
}

impl Aside {
    /// `keys`, of a frame of the table `generation` drawn with a stand-in, left aside; those of
    /// another table let go. `written` tells of the writes of the derived cache from now on,
    /// where none did yet.
    pub(crate) fn set(
        &mut self,
        generation: u64,
        keys: impl IntoIterator<Item = Key>,
        written: Option<tokio::sync::watch::Receiver<u64>>,
    ) {
        if self.generation != generation {
            self.keys.clear();
            self.generation = generation;
        }
        if self.written.is_none() {
            self.written = written;
        }
        self.keys.extend(keys);
    }

    /// Whether the keys left aside may be drawn again, of the table `generation`: it is another,
    /// the derived cache was written since they were left aside, or the engine's video parts
    /// are attached (`attached`) where they were not when they were left aside. They are then
    /// let go.
    pub(crate) fn lapsed(&mut self, generation: u64, attached: bool) -> bool {
        if self.keys.is_empty() {
            return false;
        }
        let written = self.written.as_mut().is_some_and(|written| {
            let changed = written.has_changed().unwrap_or(false);
            if changed {
                written.mark_unchanged();
            }
            changed
        });
        let since = self.written.is_none() && attached;
        if self.generation != generation || written || since {
            self.keys.clear();
            self.written = None;
            return true;
        }
        false
    }

    /// Whether `key` is left aside.
    pub(crate) fn holds(&self, key: &Key) -> bool {
        self.keys.contains(key)
    }
}

impl Worker {
    fn new(setup: Setup) -> Self {
        let maker = Maker::new(Arc::clone(&setup.graphics), setup.luts.clone())
            .with_video(setup.video.clone());
        Self {
            setup,
            maker,
            plan: VecDeque::new(),
            planned: None,
            failed: (0, HashSet::new()),
            live: None,
            wanted: HashSet::new(),
            looked: None,
            banded: None,
            told: None,
            full: None,
            progressed: None,
            aside: Aside::default(),
        }
    }

    /// The pictures of `due`, a frame of the table `generation` drawn with a stand-in for what
    /// a model makes, left aside: out of the plan until the derived cache is written or the
    /// table is another.
    fn set_aside(&mut self, generation: u64, due: &Due) {
        let written = self.setup.video.parts().map(|parts| parts.stores.written());
        let keys = due.layers.iter().map(|(_, key, _)| *key).chain(due.span);
        self.aside.set(generation, keys, written);
    }

    /// Whether the frames left aside may be drawn again, of the table `generation`
    /// ([`Aside::lapsed`]): the plan is then to be made again.
    fn aside_lapsed(&mut self, generation: u64) -> bool {
        let attached = self.setup.video.parts().is_some();
        self.aside.lapsed(generation, attached)
    }

    /// Until the engine ends: what is to be done, done, a frame at a time.
    fn run(mut self) {
        let mut last_flush = Instant::now();
        let mut flushed = lock(&self.setup.store).access_clock();
        let mut seen = 0;
        let mut working = false;
        loop {
            let wait = if working { Duration::ZERO } else { POLL };
            let look = self.setup.hub.look(seen, wait);
            if look.closing || last_flush.elapsed() >= Duration::from_secs(60) {
                let store = lock(&self.setup.store);
                last_flush = Instant::now();
                if store.access_clock() != flushed {
                    match store.flush() {
                        Ok(()) => flushed = store.access_clock(),
                        Err(error) => crate::log::log(
                            "render_cache_flush",
                            &serde_json::json!({"message": error.to_string()}),
                        ),
                    }
                }
            }
            if look.closing {
                return;
            }
            seen = look.generation;
            if look.refresh_room {
                self.full = None;
                self.planned = None;
                self.failed.1.clear();
                self.looked = None;
            }
            let Some(made) = look.made else {
                working = false;
                continue;
            };
            self.tell_bands(&made, look.generation);
            working = match look.job {
                Some(job) if !job.state.ended() => self.step_job(&made, look.generation, job),
                _ => self.step_background(&made, look.generation),
            };
            if !working {
                self.maker.release_idle(Instant::now());
            }
        }
    }

    /// The bands of the timeline shown made again and told, where what they are made of changed
    /// and they were not made in the last [`BANDS_EVERY`]; told only where they changed.
    fn tell_bands(&mut self, made: &Made, generation: u64) {
        let now = Instant::now();
        if self
            .banded
            .is_some_and(|at| now.saturating_duration_since(at) < BANDS_EVERY)
        {
            return;
        }
        let bytes = lock(&self.setup.store).index().bytes();
        let slowed = self
            .setup
            .hub
            .slow_version()
            .wrapping_add(self.setup.hub.asked_version());
        let version = self.setup.hub.verdicts().version().wrapping_add(slowed);
        let looked = (generation, bytes, version);
        if self.looked == Some(looked) {
            return;
        }
        self.looked = Some(looked);
        self.banded = Some(now);
        let bands = {
            let (slow, _) = self.setup.hub.slow_runs(&made.table);
            let (asked, _) = self.setup.hub.asked_runs(&made.table, &made.project);
            let heavy = self.setup.hub.verdicts();
            let store = lock(&self.setup.store);
            let marks = &*self.setup.hub.marks;
            bands_asked(made, marks, &heavy, store.index(), &slow, &asked)
        };
        if self.told.as_ref() == Some(&bands) {
            return;
        }
        let note = json!({
            "timeline": bands.timeline,
            "revision": made.table.revision(),
            "clip": bands.clip,
            "span": bands.span,
        });
        lock(&self.setup.hub.shared).bands = Some(note.clone());
        (self.setup.hub.notify)("cache.changed", &note);
        self.told = Some(bands);
    }

    /// The frames to make found again, where the table, the playhead or what they are for
    /// moved, or none is left: for `ask`, or for the work done unasked.
    fn replan(&mut self, made: &Made, generation: u64, playhead: i64, ask: Option<&Ask>) {
        let asked = ask.is_some();
        let stale = self.plan.is_empty()
            || self.planned.is_none_or(|(table, at, was)| {
                table != generation || was != asked || at.abs_diff(playhead) > REPLAN.unsigned_abs()
            });
        if !stale {
            return;
        }
        if self.failed.0 != generation {
            self.failed = (generation, HashSet::new());
        }
        let empty = Index::default();
        let mut due = {
            let heavy = self.setup.hub.verdicts();
            let wanting = ask.map_or(Wanting::Background(&heavy), Wanting::Asked);
            plan(
                &made.table,
                &made.project,
                &*self.setup.hub.marks,
                &empty,
                playhead,
                &wanting,
            )
        };
        // And in Smart mode the slow runs, after all the rest; then what jobs asked for as spans
        // and an edit changed since.
        if !asked {
            let (runs, _) = self.setup.hub.slow_runs(&made.table);
            let (wanted, _) = self.setup.hub.asked_runs(&made.table, &made.project);
            let marks = &*self.setup.hub.marks;
            let index = &empty;
            span::add_slow(
                &mut due,
                &made.table,
                &made.project,
                marks,
                index,
                playhead,
                &runs,
            );
            span::add_asked(
                &mut due,
                &made.table,
                &made.project,
                marks,
                index,
                playhead,
                &wanted,
            );
        }
        let failed = &self.failed.1;
        // Of the work done unasked, the frames left aside, of a stand-in, wait too.
        let aside = &self.aside;
        self.wanted.clear();
        let store = lock(&self.setup.store);
        let mut skipped = |key: &Key| {
            self.wanted.insert(*key);
            failed.contains(key)
                || (!asked && aside.holds(key))
                || gate::cached(store.index(), *key, Reader::Player)
        };
        for frame in &mut due {
            frame.layers.retain(|(_, key, _)| !skipped(key));
            frame.span = frame.span.filter(|key| !skipped(key));
        }
        due.retain(|frame| !frame.layers.is_empty() || frame.span.is_some());
        self.plan = due.into();
        self.planned = Some((generation, playhead, asked));
    }

    /// `due` as it is still to be made: without the pictures that were written meanwhile (by
    /// the monitor), and, of the work done unasked, those of the source sides found fast.
    fn still_due(&self, made: &Made, mut due: Due, asked: bool) -> Due {
        let keys = made.table.keys();
        let heavy = self.setup.hub.verdicts();
        let store = lock(&self.setup.store);
        due.layers.retain(|(clip, key, kind)| {
            let fast = !asked
                && *kind == Kind::Smart
                && keys.clip(clip).is_some_and(|digest| {
                    heavy.verdict(digest.source()) == Some(smart::Verdict::Fast)
                });
            !fast && !gate::cached(store.index(), *key, Reader::Player)
        });
        due.span = due
            .span
            .filter(|key| !gate::cached(store.index(), *key, Reader::Player));
        due
    }

    /// The keys that the timelines of the project of `made` ask for, and those of the slow runs
    /// of its timeline shown: made once for a table and its slow runs.
    fn live(&mut self, made: &Made, generation: u64) -> Arc<HashSet<Key>> {
        let hub = &self.setup.hub;
        let made_for = (
            generation,
            hub.slow_version().wrapping_add(hub.asked_version()),
        );
        if let Some((table, live)) = &self.live {
            if *table == made_for {
                return Arc::clone(live);
            }
        }
        let mut live = live_in(made, &made.project, Some(hub));
        let (runs, _) = self.setup.hub.slow_runs(&made.table);
        live.extend(span::keys_of_runs(&made.table, &runs));
        let live = Arc::new(live);
        self.live = Some((made_for, Arc::clone(&live)));
        live
    }

    /// `drawn` written into the store, in the format of the project, within its room; of the
    /// work done unasked, a frame of a source side left to Smart only where it was slow. How
    /// many were written; the cache is taken as full where one had no room.
    fn store(&mut self, made: &Made, generation: u64, drawn: Vec<Drawn>, asked: bool) -> usize {
        let frame = frame_length(made);
        let format: Format = self.setup.hub.marks.format(&made.project);
        let live = self.live(made, generation);
        let keys = made.table.keys();
        let mut written = 0;
        for drawn in drawn {
            // A canvas is put back only to the bit (`crate::play::cache::span`).
            let format = if drawn.kind == Kind::Span {
                Format::Lossless
            } else {
                format
            };
            if !asked && drawn.kind == Kind::Smart {
                let source = keys.clip(&drawn.clip).map(ClipDigest::source);
                let slow = source.is_none_or(|source| {
                    self.setup
                        .hub
                        .verdicts()
                        .measured(source, drawn.took, frame)
                });
                if !slow {
                    continue;
                }
            }
            let picture = picture_of(drawn.ready);
            let payload = match payload::encode(&picture, format) {
                Ok(payload) => payload,
                Err(error) => {
                    self.failed.1.insert(drawn.key);
                    log(
                        "cache_not_encoded",
                        &json!({"key": drawn.key.hex(), "error": error.to_string()}),
                    );
                    continue;
                }
            };
            let frames = [drawn.key];
            // What a job asked for is the user's, its spans too: deleted for room last.
            let kind = if asked { Kind::User } else { drawn.kind };
            let entry = Entry {
                key: drawn.key,
                kind,
                format,
                frames: &frames,
                payload: &payload,
            };
            let done = lock(&self.setup.store).write_preserving(
                &entry,
                &*self.setup.volume,
                &|key| live.contains(&key),
                &|key| self.wanted.contains(&key),
            );
            match done {
                Ok(_) => {
                    written += 1;
                    self.full = None;
                }
                Err(CacheError::Full { bytes }) => {
                    log("cache_full", &json!({ "bytes": bytes }));
                    self.full = Some(Instant::now());
                    break;
                }
                Err(error) => {
                    self.failed.1.insert(drawn.key);
                    log(
                        "cache_not_written",
                        &json!({"key": drawn.key.hex(), "error": error.to_string()}),
                    );
                }
            }
        }
        written
    }

    /// The pictures of `due` that were not drawn (their layers are no longer as their keys
    /// were made, or gave nothing back): not asked for again until the next table, so that a
    /// frame that cannot be made is not made again and again.
    fn unmade(&mut self, due: &Due, drawn: &[Drawn]) {
        let missing = due
            .layers
            .iter()
            .map(|(_, key, _)| *key)
            .chain(due.span)
            .filter(|key| drawn.iter().all(|made| made.key != *key));
        self.failed.1.extend(missing);
    }

    /// Whether the cache was found full in the last [`FULL_WAIT`].
    fn is_full(&self) -> bool {
        self.full.is_some_and(|at| at.elapsed() < FULL_WAIT)
    }

    /// The next frame of the work done unasked made, where it may be: whether one was.
    fn step_background(&mut self, made: &Made, generation: u64) -> bool {
        let project = &made.project;
        if self.setup.hub.marks.mode(project) == Mode::None {
            self.plan.clear();
            self.planned = None;
            return false;
        }
        let allowed = self.setup.permit.allowed(Instant::now());
        if !allowed.may_start() || (self.setup.looks.busy)() || self.is_full() {
            return false;
        }
        let playhead = (self.setup.looks.playhead)().unwrap_or(0);
        // What was left aside is planned again once the derived cache was written.
        if self.aside_lapsed(generation) {
            self.planned = None;
        }
        self.replan(made, generation, playhead, None);
        let Some(due) = self.plan.pop_front() else {
            return false;
        };
        let due = self.still_due(made, due, false);
        if due.layers.is_empty() && due.span.is_none() {
            return true;
        }
        let permit = self.setup.permit.clone();
        let stop = move || permit.allowed(Instant::now()).must_stop();
        match self.maker.make_as(made, &due, &stop, Wanted::Preview) {
            Ok(drawn) => {
                self.unmade(&due, &drawn);
                self.store(made, generation, drawn, false);
                true
            }
            Err(Halt::Stopped) => {
                self.plan.push_front(due);
                false
            }
            // A stand-in: not written, and not drawn again until what it lacks may be there.
            Err(Halt::Provisional) => {
                self.set_aside(generation, &due);
                true
            }
            Err(Halt::Failed(message)) => {
                log(
                    "cache_frame_failed",
                    &json!({"frame": due.frame, "message": message}),
                );
                self.failed
                    .1
                    .extend(due.layers.iter().map(|(_, key, _)| *key).chain(due.span));
                true
            }
        }
    }

    /// `job` told, where its state changed or it was not told in the last
    /// [`PROGRESS_EVERY`]; and kept as it is by the hub, unless it was cancelled meanwhile.
    fn tell_job(&mut self, job: &Job, changed: bool) {
        if !self.setup.hub.progress(job) {
            return;
        }
        let now = Instant::now();
        let due = self
            .progressed
            .is_none_or(|at| now.saturating_duration_since(at) >= PROGRESS_EVERY);
        if changed || due {
            self.progressed = Some(now);
            (self.setup.hub.notify)("cache.progress", &job.note());
        }
    }

    fn note_skipped(&self, made: &Made, job: &mut Job) {
        let clips = clips_of(&made.project, &made.table);
        let skipped = job
            .ask
            .clips
            .iter()
            .flatten()
            .filter_map(|id| {
                let reason = match clips.get(id.as_str()) {
                    None => "not on this timeline",
                    Some(clip) if self.setup.hub.marks.mark(&made.project, clip) == Mark::Off => {
                        "cache off"
                    }
                    Some(_) if !made.table.kept().any(|key| key == id.as_str()) => "not cacheable",
                    Some(_)
                        if !self
                            .plan
                            .iter()
                            .any(|f| f.layers.iter().any(|(c, _, _)| c == id)) =>
                    {
                        let keys = made.table.keys();
                        if keys.frames_of_clip(id).is_some_and(|(start, end)| {
                            (start.max(0)..end).any(|at| {
                                job.ask.covers(id, at)
                                    && keys
                                        .clip_frame(id, at)
                                        .is_some_and(|k| self.wanted.contains(&k))
                            })
                        }) {
                            return None;
                        }
                        "no eligible frames"
                    }
                    _ => return None,
                };
                Some(format!("{id}: {reason}"))
            })
            .collect::<Vec<_>>();
        if !skipped.is_empty() {
            job.message = Some(skipped.join(", "));
        }
        if self.plan.is_empty() && job.message.is_none() {
            job.message = Some(
                if self.wanted.is_empty() {
                    "no cacheable frames in this range"
                } else {
                    "all requested frames are already cached"
                }
                .into(),
            );
        }
    }

    fn fail_frame(&mut self, job: &mut Job, due: &Due, message: String) {
        log(
            "cache_frame_failed",
            &json!({"job": job.id, "frame": due.frame, "message": message}),
        );
        self.failed
            .1
            .extend(due.layers.iter().map(|(_, key, _)| *key).chain(due.span));
        job.failed += 1;
        job.message.get_or_insert(message);
    }

    /// The next frame of the job `job` made: whether one was. It waits while the window is
    /// not in front; it ends when it has no frame left, is cancelled, or the cache is full.
    fn step_job(&mut self, made: &Made, generation: u64, mut job: Job) -> bool {
        let allowed = self.setup.permit.allowed(Instant::now());
        let current = made
            .project
            .timelines
            .get(made.table.timeline())
            .map(|tl| &tl.id);
        if job.timeline.is_none() {
            job.timeline = current.cloned();
        }
        if job.timeline.as_ref() != current || !job::goes_on(allowed) {
            if job.state != JobState::Paused {
                job.state = JobState::Paused;
                self.tell_job(&job, true);
            }
            return false;
        }
        let mut changed = false;
        if job.state == JobState::Paused {
            job.state = JobState::Running;
            changed = true;
        }
        let playhead = (self.setup.looks.playhead)().unwrap_or(0);
        self.replan(made, generation, playhead, Some(&job.ask));
        if job.total.is_none() {
            self.note_skipped(made, &mut job);
        }
        let total = Some(job.done + job.failed + self.plan.len());
        changed |= job.total != total;
        job.total = total;
        let Some(due) = self.plan.pop_front() else {
            job.state = if job.failed > 0 {
                JobState::Failed
            } else {
                JobState::Done
            };
            self.planned = None;
            self.tell_job(&job, true);
            return false;
        };
        let due = self.still_due(made, due, true);
        let hub = Arc::clone(&self.setup.hub);
        let permit = self.setup.permit.clone();
        let id = job.id.clone();
        let stop = move || hub.cancelled(&id) || !job::goes_on(permit.allowed(Instant::now()));
        match self.maker.make_as(made, &due, &stop, job::WANTED) {
            Ok(drawn) => {
                self.unmade(&due, &drawn);
                let count = drawn.len();
                let missing = due
                    .layers
                    .iter()
                    .map(|(_, k, _)| *k)
                    .chain(due.span)
                    .any(|key| drawn.iter().all(|item| item.key != key));
                self.full = None;
                if self.store(made, generation, drawn, true) < count {
                    job.failed += 1;
                    job.state = JobState::Failed;
                    job.message = Some("a render cache frame could not be written".into());
                    self.planned = None;
                    changed = true;
                } else if missing {
                    job.failed += 1;
                    job.message
                        .get_or_insert_with(|| "a requested cache layer was not drawn".into());
                } else {
                    job.done += 1;
                }
            }
            Err(Halt::Stopped) => {
                self.plan.push_front(due);
                return false;
            }
            // Asked for, what models make is made there and then: a stand-in is a result that
            // could not be made (its model is not installed, or the engine's video parts are not
            // attached yet), and the frame is not made, as one that cannot be drawn.
            Err(Halt::Provisional) => {
                let why = crate::video_ai::draw::failure()
                    .unwrap_or_else(|| "a result of a model is not made".to_owned());
                self.fail_frame(&mut job, &due, why);
            }
            Err(Halt::Failed(message)) => self.fail_frame(&mut job, &due, message),
        }
        if job.state == JobState::Failed && self.is_full() {
            job.message = Some("the render cache is full".into());
            changed = true;
        }
        self.tell_job(&job, changed);
        true
    }
}

/// The renderer of the cache: its thread, and the hub that it works from.
pub(crate) struct Renderer {
    hub: Arc<Hub>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Whether it has a thread: none where the project has no store.
    runs: bool,
}

impl Renderer {
    /// The renderer of `setup`, its thread started.
    pub(crate) fn start(setup: Setup) -> Self {
        let hub = Arc::clone(&setup.hub);
        let thread = std::thread::Builder::new()
            .name("clavilux-cache-render".into())
            .spawn(move || Worker::new(setup).run());
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                log(
                    "cache_render_not_started",
                    &json!({"error": error.to_string()}),
                );
                None
            }
        };
        Self {
            hub,
            runs: thread.is_some(),
            thread: Mutex::new(thread),
        }
    }

    /// A renderer of no thread, for a project that has no store: it renders nothing, and
    /// refuses what is asked of it.
    pub(crate) fn idle(hub: Arc<Hub>) -> Self {
        Self {
            hub,
            thread: Mutex::new(None),
            runs: false,
        }
    }

    /// The hub that it works from.
    pub(crate) const fn hub(&self) -> &Arc<Hub> {
        &self.hub
    }

    /// End its thread, once the frame that it makes is made.
    pub(crate) fn stop(&self) {
        self.hub.close();
        if let Some(thread) = lock(&self.thread).take() {
            let _ = thread.join();
        }
    }
}

/// Whether a method is one of this module.
pub(crate) fn is_method(method: &str) -> bool {
    matches!(method, "cache.bands" | "cache.render" | "cache.cancel")
}

/// The params of `cache.cancel`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    job: String,
}

/// The params of `cache.bands`, where it is given any: nothing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

/// What a method of this module answers, `runs` saying whether the renderer has a thread:
/// nothing is drawn or read here.
fn answer(hub: &Hub, runs: bool, method: &str, params: Option<&RawValue>) -> Result<Value, Fault> {
    match method {
        "cache.render" => {
            let ask: Ask = rpc::params(
                method,
                r#"{"clips"?: ["c1"], "from"?: 0, "to"?: 100, "span"?: false}"#,
                params,
            )?;
            if let (Some(from), Some(to)) = (ask.from, ask.to) {
                if to <= from {
                    return Err(Fault::params("cache.render takes a to after its from"));
                }
            }
            if ask.span && ask.clips.is_some() {
                return Err(Fault::params(
                    "cache.render takes clips or span, not both: spans are of frames",
                ));
            }
            if !runs {
                return Err(Fault::new(
                    rpc::REFUSED,
                    "the render cache of this project could not be opened",
                ));
            }
            hub.ask(ask)
        }
        "cache.cancel" => {
            let which: Which = rpc::params(method, r#"{"job": "cache-1"}"#, params)?;
            hub.cancel(&which.job)
        }
        _ => {
            if params.is_some_and(|params| params.get().trim() != "null") {
                let _: Nothing = rpc::params(method, "none, or {}", params)?;
            }
            Ok(hub.bands())
        }
    }
}

/// `cache.bands`, `cache.render` and `cache.cancel`.
pub(crate) fn call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let renderer = engine.cache_render();
    let answered = answer(renderer.hub(), renderer.runs, method, params)?;
    Ok(match connection.queue(rpc::result_line(id, &answered)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}
