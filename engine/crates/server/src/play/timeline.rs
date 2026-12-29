//! The timeline monitor. Decode workers prepare pictures; this thread owns the clock and
//! compositor, and never holds the project/session lock while waiting for a picture or GPU.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clavilux_compose::{
    Compositor, Inner as SceneInner, LayerColor, Scene, SceneLayer, Source as LayerSource, Target,
    Text,
};
use clavilux_media::Hardware;
use clavilux_model::project::{Clip, Track, TrackKind};
use clavilux_model::{resolve, Facts, Grade, Identity, Media, Project, Proxy, Time, VideoFacts};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::ahead::{Request, TrackReader, Want};
use super::sources::{Read, Sources};
use super::{Action, Notify};
use crate::compare::{Change, Comparison};
use crate::fusion_view::{Told as FusionTold, View as FusionView};
use crate::gpu::{Graphics, Subscription};
use crate::grading::{Grading, LutPlaces, MissingLut};
use crate::highlight::Highlight;
use crate::log::log;
use crate::presentation::{self, FrameSnapshot, Origin, Registry};
use crate::rpc::{self, Fault};
use crate::scopes::{Scopes, Shown};
use crate::transport::clock::{self, Clock};
use crate::transport::{Again, Sound, SoundSlot, Source, POOL_BYTES, SETTLE, TOLD_EVERY};
use crate::view::{Monitor, ViewSlot};
use crate::viewer_preview::Preview;
use clavilux_model::keyframes::KeyClock;

const SEEK_WAIT: Duration = Duration::from_secs(5);

/// How often a monitor that is still, and shows a frame drawn while the pipelines of its grades
/// were being made, looks whether they are made, to draw it again.
const COMPILED_POLL: Duration = Duration::from_millis(10);

/// How far ahead of the picture the sound is started again after a session that was slow to
/// start (T5's review), the picture going on by the clock of the system until it is heard.
const REJOIN_LEAD: Duration = Duration::from_millis(500);

/// How long a session of grains of scrubbing is kept once its last grain was asked for (T18),
/// so that the grains of a drag play in one: after that, it ends.
const SCRUB_IDLE: Duration = Duration::from_secs(1);

/// How long a session of grains of scrubbing told to fade out is kept before it ends (T18's
/// review): the sound ahead of the device, its latency, and the fade.
const SCRUB_FADE_OUT: Duration = Duration::from_millis(100);

/// The frames that Play In to Out plays, from the first to the last (`transport.play_range`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PlayRange {
    pub from: i64,
    pub to: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the state of the monitor as the protocol writes it, a field each"
)]
pub struct Status {
    pub monitor: Monitor,
    pub timeline: Option<String>,
    pub frame: Option<i64>,
    pub playing: bool,
    pub speed: i32,
    pub exact: bool,
    pub last: Option<i64>,
    pub shown: Option<i64>,
    pub late: u64,
    pub sound: Sound,
    /// Runs of the active device session that lacked enough mixed samples.
    pub audio_short_runs: u64,
    /// Read-ahead misses since this playback session started.
    pub audio_underruns: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound_message: Option<String>,
    pub source: Option<Source>,
    pub proxies: bool,
    /// Whether dragging the playhead plays the sound under it (`transport.scrub_audio`, Timeline ›
    /// Audio Scrubbing, p. 731; on at first).
    pub scrub_audio: bool,
    /// The LUTs that the grades of the timeline name and that cannot be read (left out where
    /// there are none).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing_luts: Vec<MissingLut>,
    /// Optical Flow was unavailable, so Frame Blend was used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_error: Option<String>,
    /// Unreadable sources of the displayed picture or monitored sound.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing_media: Vec<super::mix::MissingMedia>,
    /// Nested sound clips at unsupported speeds or sample rates.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unplayable_audio: Vec<String>,
    /// The Highlight mode that the monitor shows, where one is on (`viewer.highlight`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight: Option<Highlight>,
    /// The Fusion view that the monitor shows in place of the frame of the timeline, where one
    /// is on (`viewer.fusion`): the picture of a node of the composition of a clip, whether
    /// it is drawn at the frame shown, and where it lies in the frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fusion: Option<FusionTold>,
    /// Whether the monitor shows the picture without its grades (`viewer.bypass`, Bypass
    /// Color); left out where it does not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bypass: bool,
    /// The Live Preview that the monitor shows, where one is on (`viewer.preview`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// Whether the view shows the Color Viewer LUT (`viewer.lut`); written only where it does
    /// not.
    #[serde(skip_serializing_if = "crate::viewer_preview::is_on")]
    pub viewer_lut: bool,
    /// Whether the colour management that the project asks for is being made, the colour in
    /// force shown meanwhile; left out where it is not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub color_pending: bool,
    /// Why the colour management that the project asks for could not be made, while it cannot;
    /// left out where it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_error: Option<String>,
    /// The frame of the timeline that each reference of the wipe or split screen shows for the
    /// frame shown, as it moves with the playhead (`viewer.wipe`, `viewer.split`); left out
    /// where nothing is compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compared: Option<Vec<Option<i64>>>,
    /// Whether automation is recorded as the timeline plays (`automation.record`, T16); left
    /// out where it is not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub recording: bool,
    /// Session-only preview playback of automation.
    pub automation_playback: bool,
    /// Whether All Read is on while automation is recorded (`automation.all_read`, T16b): what
    /// is touched is heard and not written; left out where it is not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub all_read: bool,
    /// Whether playing goes round at the end, or the end of the range played (`transport.loop`,
    /// Loop, p. 3744); left out where it does not.
    #[serde(rename = "loop", skip_serializing_if = "std::ops::Not::not")]
    pub looping: bool,
    /// The range that Play In to Out plays while it plays (`transport.play_range`, p. 3745);
    /// left out otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<PlayRange>,
    /// Whether the layers of the frame shown that the render cache keeps were drawn from it:
    /// told only where a cache is given and the frame has such a layer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache: Option<super::cache::Hit>,
    /// The Multicam Viewer, where it is shown (`multicam.viewer`): told only then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multicam: Option<super::multicam::Told>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            monitor: Monitor::Timeline,
            timeline: None,
            frame: None,
            playing: false,
            speed: 1,
            exact: true,
            last: None,
            shown: None,
            late: 0,
            sound: Sound::None,
            sound_reason: None,
            audio_short_runs: 0,
            audio_underruns: 0,
            sound_message: None,
            source: None,
            proxies: true,
            scrub_audio: true,
            missing_luts: Vec::new(),
            flow_error: None,
            missing_media: Vec::new(),
            unplayable_audio: Vec::new(),
            highlight: None,
            fusion: None,
            bypass: false,
            preview: None,
            viewer_lut: true,
            color_pending: false,
            color_error: None,
            compared: None,
            recording: false,
            automation_playback: true,
            all_read: false,
            looping: false,
            range: None,
            cache: None,
            multicam: None,
        }
    }
}

#[derive(Default)]
struct Shared {
    status: Status,
    loading: usize,
    stopped: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stopped() -> Fault {
    Fault::new(rpc::TRANSPORT_FAILED, "the timeline transport has stopped")
        .with_data(json!({"reason":"failed"}))
}

fn not_loaded() -> Fault {
    Fault::new(
        rpc::TRANSPORT_FAILED,
        "no timeline is loaded in the transport",
    )
    .with_data(json!({"reason":"not_loaded"}))
}

enum Command {
    Load {
        revision: u64,
        project: Arc<Project>,
        id: String,
        reply: oneshot::Sender<Result<Status, Fault>>,
    },
    Act(Action),
    Project(u64, Arc<Project>),
    Proxy(String),
    Redraw,
    Window(crate::window::Update),
    FreezeAt {
        timeline: String,
        revision: u64,
        frame: i64,
        capture: u64,
        reply: oneshot::Sender<Result<(), Fault>>,
    },
    Pause(oneshot::Sender<()>),
    Digest(oneshot::Sender<Result<Value, Fault>>),
    /// What is shown, for the scopes to measure.
    Shown(oneshot::Sender<Result<Shown, Fault>>),
    /// What the frame is compared with (`viewer.wipe`, `viewer.split`).
    Compare(Change, oneshot::Sender<Result<Value, Fault>>),
    /// The frame itself, not what it is compared with, for a still (`still.grab`).
    Original(oneshot::Sender<Result<crate::stills::Frame, Fault>>),
    /// The Highlight mode that is shown (`viewer.highlight`).
    Highlight(Option<Highlight>, oneshot::Sender<Value>),
    /// The Fusion view that is shown (`viewer.fusion`).
    Fusion(Option<FusionView>, oneshot::Sender<Result<Value, Fault>>),
    /// The Live Preview that is shown (`viewer.preview`).
    Preview(Option<Preview>, oneshot::Sender<Value>),
    /// Whether the view shows the Color Viewer LUT (`viewer.lut`).
    ViewerLut(bool, oneshot::Sender<Value>),
    /// Whether the grades are left out of the picture (`viewer.bypass`).
    Bypass(bool, oneshot::Sender<Value>),
    /// The recording of automation (T16): turned on or off, a control touched, Punch In, and
    /// what writes a pass.
    Automation(super::record::Order),
    /// The render cache of the project loaded, or none (RC8).
    Cache(Option<super::cache::Cache>),
    /// The hooks of what models make (video spec §7.8), which the readers, the comparisons and
    /// the sound of the monitor draw and mix with.
    Video(crate::video_ai::Hooks),
    /// The Multicam Viewer, shown into the view given or no longer (`multicam.viewer`).
    Multicam(
        super::multicam::Asked,
        super::multicam::Shown,
        oneshot::Sender<Value>,
    ),
    Stop,
}

struct Inner {
    inbox: mpsc::Sender<Command>,
    shared: Arc<Mutex<Shared>>,
    _graphics: Subscription,
}

#[derive(Clone)]
pub struct Timeline(Arc<Inner>);

pub struct Loading(oneshot::Receiver<Result<Status, Fault>>);

impl Loading {
    pub async fn done(self) -> Result<Value, Fault> {
        let status = self.0.await.map_err(|_| stopped())??;
        Ok(json!(status))
    }
}

impl Timeline {
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing monitor services plus its frame registry"
    )]
    pub fn new(
        graphics: Arc<Graphics>,
        view: ViewSlot,
        frames: Registry,
        notify: Notify,
        again: Again,
        sound: crate::audio::Kind,
        luts: LutPlaces,
        scopes: Scopes,
        held: Arc<AtomicBool>,
    ) -> Self {
        let (inbox, received) = mpsc::channel();
        frames.redraw_on_invalidate(Monitor::Timeline, {
            let inbox = inbox.clone();
            Arc::new(move || {
                let _ = inbox.send(Command::Redraw);
            })
        });
        let shared = Arc::new(Mutex::new(Shared::default()));
        let subscription = graphics.subscribe({
            let inbox = inbox.clone();
            move |_| {
                let _ = inbox.send(Command::Redraw);
            }
        });
        // The colour management of a project made ready on a thread of its own: draw again.
        let wake: Arc<dyn Fn() + Send + Sync> = {
            let inbox = Mutex::new(inbox.clone());
            Arc::new(move || {
                let _ = lock(&inbox).send(Command::Redraw);
            })
        };
        let started = std::thread::Builder::new()
            .name("clavilux-timeline".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || {
                    let _guard = Guard {
                        shared: Arc::clone(&shared),
                        notify: Arc::clone(&notify),
                    };
                    Worker {
                        inbox: received,
                        shared,
                        notify,
                        view,
                        frames,
                        revision: 0,
                        window: crate::window::Update::default(),
                        frozen: 0,
                        graphics,
                        multicam: super::multicam::Grid::new(Arc::clone(&again)),
                        sources: Sources::new(Hardware::Auto, again),
                        grading: Grading::monitor(luts, wake),
                        scopes,
                        output: None,
                        compare: Comparison::new(),
                        status: Status::default(),
                        project: None,
                        timeline: None,
                        indexed: RefCell::new(None),
                        generation: 0,
                        readers: BTreeMap::new(),
                        reader_budget: 0,
                        previous: BTreeMap::new(),
                        compositor: None,
                        targets: Vec::new(),
                        current: None,
                        refused: None,
                        aside: false,
                        held,
                        clock: None,
                        sound: SoundSlot::new(sound),
                        playback: super::sound::Playback::new(),
                        automation: super::record::Automation::default(),
                        joining: None,
                        sound_late: false,
                        underruns_before: 0,
                        mixed_from: None,
                        scrub_until: None,
                        speed_change: None,
                        heard: Cell::new(0),
                        fine: None,
                        epoch: Instant::now(),
                        settle: None,
                        told: None,
                        cache: super::cache::Side::default(),
                        stand_ins: StandIns::default(),
                    }
                    .run();
                }
            });
        if let Err(error) = started {
            lock(&shared).stopped = true;
            log(
                "transport_error",
                &json!({"monitor":"timeline", "message":error.to_string()}),
            );
        }
        Self(Arc::new(Inner {
            inbox,
            shared,
            _graphics: subscription,
        }))
    }

    fn send(&self, command: Command) -> Result<(), Fault> {
        if lock(&self.0.shared).stopped {
            return Err(stopped());
        }
        self.0.inbox.send(command).map_err(|_| stopped())
    }

    pub fn status(&self) -> Value {
        json!(lock(&self.0.shared).status)
    }

    pub fn check_loaded(&self) -> Result<(), Fault> {
        let shared = lock(&self.0.shared);
        if shared.stopped {
            Err(stopped())
        } else if shared.status.timeline.is_none() && shared.loading == 0 {
            Err(not_loaded())
        } else {
            Ok(())
        }
    }

    pub fn begin_load(
        &self,
        revision: u64,
        project: Arc<Project>,
        id: String,
    ) -> Result<Loading, Fault> {
        let (reply, receiver) = oneshot::channel();
        lock(&self.0.shared).loading += 1;
        if let Err(error) = self.send(Command::Load {
            revision,
            project,
            id,
            reply,
        }) {
            lock(&self.0.shared).loading -= 1;
            return Err(error);
        }
        Ok(Loading(receiver))
    }

    pub fn act(&self, action: Action) {
        let _ = self.send(Command::Act(action));
    }
    pub fn project_changed(&self, revision: u64, project: &Arc<Project>) {
        let _ = self.send(Command::Project(revision, Arc::clone(project)));
    }
    pub fn proxy_ready(&self, media: &str) {
        let _ = self.send(Command::Proxy(media.into()));
    }
    /// Draw from, and write into, `cache`, the render cache of the project loaded, from now on;
    /// or from none. Whoever opens the store of a project gives it here.
    #[allow(
        dead_code,
        reason = "called once the store of a project is opened (RC3, RC5)"
    )]
    pub(crate) fn use_cache(&self, cache: Option<super::cache::Cache>) {
        let _ = self.send(Command::Cache(cache));
    }

    /// Draw and mix what models make through `hooks` from now on (video spec §7.8): the readers
    /// of the monitor and of its comparisons as a preview draws, and its sound.
    pub(crate) fn use_video(&self, hooks: crate::video_ai::Hooks) {
        let _ = self.send(Command::Video(hooks));
    }

    pub fn redraw(&self) {
        let _ = self.send(Command::Redraw);
    }

    pub fn window(&self, update: crate::window::Update) {
        let _ = self.send(Command::Window(update));
    }

    pub fn freeze_at(
        &self,
        timeline: String,
        revision: u64,
        frame: i64,
        capture: u64,
    ) -> Result<oneshot::Receiver<Result<(), Fault>>, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::FreezeAt {
            timeline,
            revision,
            frame,
            capture,
            reply,
        })?;
        Ok(receiver)
    }
    pub fn stop(&self) {
        let _ = self.send(Command::Stop);
    }

    /// Tells the thread of the monitor an order of the recording of automation (T16).
    ///
    /// # Errors
    /// The monitor has stopped.
    pub(crate) fn automation(&self, order: super::record::Order) -> Result<(), Fault> {
        self.send(Command::Automation(order))
    }

    pub async fn pause(&self) -> Result<(), Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Pause(reply))?;
        receiver.await.map_err(|_| stopped())
    }

    /// The frame shown, as it was composed.
    pub async fn shown(&self) -> Result<Shown, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Shown(reply))?;
        receiver.await.map_err(|_| stopped())?
    }

    pub async fn digest(&self) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Digest(reply))?;
        receiver.await.map_err(|_| stopped())?
    }

    /// Change what the frame is compared with, and give what it is compared with now.
    pub async fn compare(&self, change: Change) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Compare(change, reply))?;
        receiver.await.map_err(|_| stopped())?
    }

    /// The frame shown, as it was composed, before it was compared with anything; with the
    /// project and timeline it was drawn of.
    pub async fn original(&self) -> Result<crate::stills::Frame, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Original(reply))?;
        receiver.await.map_err(|_| stopped())?
    }

    /// Show a Highlight mode, or none, and give the mode shown now.
    pub async fn highlight(&self, highlight: Option<Highlight>) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Highlight(highlight, reply))?;
        receiver.await.map_err(|_| stopped())
    }

    /// Show a Fusion view, or none, and give the view shown now.
    ///
    /// # Errors
    /// The monitor has stopped; or, of a view that is on, no timeline is loaded, or the timeline
    /// has no such clip of picture, or the composition of the clip no such node.
    pub async fn fusion(&self, view: Option<FusionView>) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Fusion(view, reply))?;
        receiver.await.map_err(|_| stopped())?
    }

    /// Show the picture without its grades, or with them, and say which it shows now.
    pub async fn bypass(&self, on: bool) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Bypass(on, reply))?;
        receiver.await.map_err(|_| stopped())
    }

    /// Show a Live Preview, or none, and give the preview shown now.
    pub async fn preview(&self, preview: Option<Preview>) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Preview(preview, reply))?;
        receiver.await.map_err(|_| stopped())
    }

    /// Show the Color Viewer LUT on the view, or not, and say which it does now.
    pub async fn viewer_lut(&self, on: bool) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::ViewerLut(on, reply))?;
        receiver.await.map_err(|_| stopped())
    }

    /// Show the Multicam Viewer into `shown` as `asked`, or no longer, and say what it shows.
    pub(crate) async fn multicam(
        &self,
        asked: super::multicam::Asked,
        shown: super::multicam::Shown,
    ) -> Result<Value, Fault> {
        let (reply, receiver) = oneshot::channel();
        self.send(Command::Multicam(asked, shown, reply))?;
        receiver.await.map_err(|_| stopped())
    }
}

struct Guard {
    shared: Arc<Mutex<Shared>>,
    notify: Notify,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let status = {
            let mut shared = lock(&self.shared);
            shared.stopped = true;
            shared.loading = 0;
            shared.status = Status::default();
            json!(shared.status)
        };
        (self.notify)(&status);
    }
}

#[derive(Clone)]
struct Previous {
    read: Read,
    origin: Origin,
}

struct Worker {
    inbox: mpsc::Receiver<Command>,
    shared: Arc<Mutex<Shared>>,
    notify: Notify,
    view: ViewSlot,
    frames: Registry,
    revision: u64,
    window: crate::window::Update,
    frozen: u64,
    graphics: Arc<Graphics>,
    sources: Sources,
    /// The grades of the timeline loaded, ready on the card.
    grading: Grading,
    /// What the frames are put out as, as the scopes and the view were last told.
    output: Option<crate::managed::Output>,
    /// The scopes of the timeline monitor, told each frame shown.
    scopes: Scopes,
    /// What the frame is compared with: a wipe or a split screen.
    compare: Comparison,
    status: Status,
    project: Option<Arc<Project>>,
    timeline: Option<usize>,
    /// The project loaded with the index of its timeline, as it was last asked for
    /// ([`Worker::snapshot`]).
    indexed: RefCell<Option<Arc<resolve::Snapshot>>>,
    generation: u64,
    readers: BTreeMap<String, TrackReader>,
    reader_budget: usize,
    previous: BTreeMap<(String, String), Previous>,
    compositor: Option<Compositor>,
    targets: Vec<Arc<Target>>,
    current: Option<Arc<Target>>,
    /// Why the frame at the playhead is not drawn, where the software adapter refused its grade
    /// ([`clavilux_compose::software::is_refusal`]): the view shows black in its place, and a
    /// still or a digest of it is refused with the same error ([`Worker::draw`]).
    refused: Option<Fault>,
    /// Whether the frame being drawn is drawn aside, for a still, and not shown: handed to no
    /// view and told to no scope ([`Worker::graded_original`]).
    aside: bool,
    /// Whether the monitor shows a photo in place of its timeline (`crate::photo::monitor`):
    /// its frames are then handed to no view and told to no scope. It is looked at while the
    /// view is locked, as the photo monitor sets it.
    held: Arc<AtomicBool>,
    clock: Option<Clock>,
    sound: SoundSlot,
    /// The sound of the timeline as it plays: its graph, the thread of the mix, and the changes
    /// of the project sent to it (plan T5).
    playback: super::sound::Playback,
    /// The recording of automation (plan T16).
    automation: super::record::Automation,
    /// Where a session started ahead of the picture, after one that was slow to start, starts
    /// sounding: the picture goes by the clock of the system until its sound is heard.
    joining: Option<i128>,
    /// The first graph of the session was slow to start: the picture goes by the clock of the
    /// system, and the sound joins it once that graph is ready.
    sound_late: bool,
    underruns_before: u64,
    /// The sample of the timeline that the mixer that plays started at, and the timeline's
    /// rate of samples: where the sound is, for the test hook to tell.
    mixed_from: Option<(i64, u32)>,
    /// When the session of grains of scrubbing that plays ends, its last grain long played (T18).
    scrub_until: Option<Instant>,
    /// The change of speed of the sound heard last, and whether the clock of the picture is yet
    /// to take it: the instant of the sound (`clock_now`) from which it plays at that speed
    /// (T18's review: the picture changes its speed when that instant comes, not before).
    speed_change: Option<(i128, i32, bool)>,
    heard: Cell<i128>,
    fine: Option<crate::timer::Fine>,
    epoch: Instant,
    settle: Option<Instant>,
    told: Option<Instant>,
    /// The render cache, where one is given (RC8, RC14).
    cache: super::cache::Side,
    /// The Multicam Viewer, drawn after each frame where it is shown (plan C5).
    multicam: super::multicam::Grid,
    /// The stand-ins for what models make in the frame shown (video spec §10.1).
    stand_ins: StandIns,
}

/// How the pictures inside a picture made of what a track of another timeline shows were read
/// ([`Worker::nested_scene`]).
struct Within {
    missing: Vec<super::mix::MissingMedia>,
    /// Whether each is the very picture asked for.
    exact: bool,
    sources: SourcesRead,
    /// Whether any is a stand-in for what a model makes ([`crate::video_ai::draw::Drawn`]).
    stand_in: bool,
}

/// The kinds of files read for the pictures inside a nested timeline.
#[derive(Default)]
struct SourcesRead {
    /// Whether any is of the original.
    original: bool,
    /// Whether any is of a proxy.
    proxy: bool,
}

/// How often, at most, the monitor looks whether the derived cache was written while the frame
/// that it shows is still and has a stand-in for what a model makes (video spec §10.1).
const STAND_IN_EVERY: Duration = Duration::from_millis(250);

/// What the monitor knows of the stand-ins for what models make in the frame that it shows
/// (video spec §2, §10.1): whether it has any, which makes the frame provisional (not exact,
/// never written to the render cache, and not late), and how it learns that the derived cache
/// was written since, so as to draw the frame again, at most every [`STAND_IN_EVERY`].
#[derive(Default)]
struct StandIns {
    /// Whether the frame shown, or a reference that it is compared with, has a stand-in.
    shown: bool,
    /// What tells of the chunks written to the derived cache of the engine's video parts, once
    /// they are attached; none before.
    written: Option<tokio::sync::watch::Receiver<u64>>,
    /// When the derived cache was last looked at for the frame shown.
    looked: Option<Instant>,
}

impl Worker {
    fn now(&self) -> i128 {
        i128::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(i128::MAX)
    }

    fn clock_now(&self) -> i128 {
        if self.status.sound != Sound::On {
            return self.now();
        }
        if let Some(output) = self.sound.working() {
            if let Some(samples) = output.played(Instant::now()) {
                let heard = i128::from(samples) * clock::NANOS / i128::from(output.format().rate);
                self.heard.set(self.heard.get().max(heard));
            }
        }
        self.heard.get()
    }

    /// The project and the timeline loaded with the index of the timeline, which the frames
    /// drawn and the readers of the tracks ask in place of looking through the tracks for
    /// every frame. It is made when it is first asked for, and again once the project or the
    /// timeline loaded is another: it holds the very project that it is of, so that it is
    /// never asked of one that has changed. None where nothing is loaded.
    fn snapshot(&self) -> Option<Arc<resolve::Snapshot>> {
        let mut held = self.indexed.borrow_mut();
        let (Some(project), Some(at)) = (&self.project, self.timeline) else {
            *held = None;
            return None;
        };
        if let Some(snapshot) = held.as_ref().filter(|held| held.is_of(project, at)) {
            return Some(Arc::clone(snapshot));
        }
        *held = resolve::Snapshot::of(Arc::clone(project), at).map(Arc::new);
        Option::clone(&held)
    }

    fn has_sound(&self) -> bool {
        self.project
            .as_ref()
            .zip(self.timeline)
            .is_some_and(|(project, index)| {
                project.timelines[index].tracks.iter().any(|track| {
                    track.enabled
                        && track.kind == TrackKind::Audio
                        && track.clips.iter().any(|clip| clip.enabled)
                })
            })
    }

    fn begin_playback(&mut self, clock: Clock) {
        self.status.playing = true;
        self.cache.playing();
        // A new session starts exactly at the requested position. Time spent setting
        // up the timer or waiting to be scheduled has played no samples yet.
        self.start_sound_at(clock, clock.since());
    }

    fn restart_sound(&mut self) {
        // An edit during playback keeps the position already reached by the clock.
        if let Some(clock) = self.clock {
            self.start_sound_at(clock, self.clock_now());
        }
    }

    fn start_sound_at(&mut self, clock: Clock, at: i128) {
        let place = clock.place(at);
        self.playback.stop();
        self.sound.stop();
        self.joining = None;
        self.sound_late = false;
        self.status.sound_reason = None;
        self.underruns_before = self.playback.counts().0;
        self.status.audio_short_runs = 0;
        self.status.audio_underruns = 0;
        self.status.sound = if self.has_sound() {
            Sound::Off
        } else {
            Sound::None
        };
        self.clock = Some(Clock::at(place, clock.speed(), clock.rate(), self.now()));
        self.scrub_until = None;
        self.speed_change = None;
        if !self.has_sound() {
            return;
        }
        let (Some(project), Some(index)) = (&self.project, self.timeline) else {
            return;
        };
        let timeline = &project.timelines[index];
        // At any speed, forward or backward, its pitch following it (T18).
        let speed = clock.speed();
        let nanos = Clock::at(place, 1, clock.rate(), 0).media_nanos(0);
        let from = i64::try_from(nanos * i128::from(timeline.sample_rate) / clock::NANOS);
        let started = from.as_ref().ok().copied();
        let result = from
            .map_err(|_| "timeline audio start is outside sample time".to_owned())
            .and_then(|from| {
                let output = self.sound.ready().ok_or("audio output is unavailable")?;
                self.playback
                    .start(output, Arc::clone(project), index, (from, speed))
            });
        match result {
            Ok(()) => {
                self.status.sound = Sound::On;
                self.heard.set(0);
                self.clock = Some(Clock::at(place, speed, clock.rate(), 0));
                self.mixed_from = started.map(|from| (from, timeline.sample_rate));
                // A pass of the recording of automation, where it is on (T16).
                if let Some(from) = started {
                    self.automation.begin(project, index, from);
                }
            }
            Err(message) => {
                self.status.sound = Sound::Unavailable;
                self.status.sound_message = Some(message.clone());
                log(
                    "sound_unavailable",
                    &json!({"monitor":"timeline","message":message}),
                );
            }
        }
    }

    /// Starts the sound again where the picture will be [`REJOIN_LEAD`] on, the picture going on
    /// by the clock of the system until it is heard ([`Worker::check_sound`]): after a session
    /// that was slow to start (T5's review). The graph is built again as the one that was slow
    /// was, now quickly (its media read once, its decoders kept); where it is slow again, the
    /// picture steps back to the sound when it comes.
    fn rejoin_sound(&mut self) {
        let (Some(clock), Some(project), Some(index)) = (self.clock, &self.project, self.timeline)
        else {
            return;
        };
        // At the speed asked for last, which a change still in flight may not have brought the
        // picture to yet (T18's review).
        let clock = clock.with_speed(self.status.speed, self.now());
        self.clock = Some(clock);
        self.speed_change = None;
        if !self.has_sound() {
            return;
        }
        log(
            "transport_sound_rejoins",
            &json!({"monitor":"timeline",
                "built_ms": self.playback.last_start().as_millis(),
                "lead_ms": REJOIN_LEAD.as_millis()}),
        );
        let lead = REJOIN_LEAD;
        let place = clock.place(self.now())
            + i128::try_from(lead.as_nanos()).unwrap_or(0)
                * i128::from(clock.speed())
                * i128::from(clock.rate().num);
        let timeline = &project.timelines[index];
        let nanos = Clock::at(place, 1, clock.rate(), 0).media_nanos(0);
        let Ok(from) = i64::try_from(nanos * i128::from(timeline.sample_rate) / clock::NANOS)
        else {
            return;
        };
        let rate = timeline.sample_rate;
        let project = Arc::clone(project);
        let Some(output) = self.sound.ready() else {
            return;
        };
        match self
            .playback
            .start(output, project, index, (from, clock.speed()))
        {
            Ok(()) => {
                self.joining = Some(place);
                self.mixed_from = Some((from, rate));
            }
            Err(message) => log(
                "sound_unavailable",
                &json!({"monitor":"timeline","message":message}),
            ),
        }
    }

    /// What the thread that builds the mix has done taken: where the first graph of a session
    /// is slow to start, the picture goes on by the clock of the system and the sound joins it
    /// once that graph is ready; where the device or the graph of the session failed, playing
    /// goes on by the clock of the system.
    fn check_sound(&mut self) {
        let event = self.playback.poll();
        if self.status.sound == Sound::On && !self.playback.scrubbing() {
            self.status.audio_underruns = self
                .playback
                .counts()
                .0
                .saturating_sub(self.underruns_before);
            self.status.audio_short_runs = self
                .sound
                .working()
                .map_or(0, crate::audio::Output::short_runs);
        }
        if let Some(clips) = self.playback.take_unplayable() {
            if self.status.unplayable_audio != clips {
                self.status.unplayable_audio = clips;
                self.tell(true);
            }
        }
        if let (Some(place), Some(clock)) = (self.joining, self.clock) {
            let heard = self
                .sound
                .working()
                .and_then(|output| output.played(Instant::now()))
                .is_some();
            if heard {
                self.joining = None;
                self.sound_late = false;
                self.status.sound = Sound::On;
                self.heard.set(0);
                self.clock = Some(Clock::at(place, clock.speed(), clock.rate(), 0));
                log(
                    "transport_sound_back",
                    &json!({"monitor":"timeline","message":"the sound joins the picture"}),
                );
                self.tell(true);
            }
        }
        match &event {
            Some(super::sound::Event::Slow) if self.status.sound == Sound::On => {
                if let Some(clock) = self.clock {
                    let place = clock.place(self.heard.get());
                    self.clock = Some(Clock::at(place, clock.speed(), clock.rate(), self.now()));
                }
                self.status.sound = Sound::Unavailable;
                self.status.sound_reason = Some("buffering");
                self.sound_late = true;
                log(
                    "transport_sound_late",
                    &json!({"monitor":"timeline","message":"the sound is slow to start; playback uses the system clock until it comes"}),
                );
                self.tell(true);
            }
            Some(super::sound::Event::Ready)
                if self.sound_late && self.joining.is_none() && self.status.playing =>
            {
                self.rejoin_sound();
            }
            Some(super::sound::Event::Speed { at, speed }) => self.speed_heard(*at, *speed),
            _ => {}
        }
        let failed = matches!(event, Some(super::sound::Event::Failed(_)));
        if let Some(super::sound::Event::Failed(message)) = &event {
            self.status.sound_message = Some(message.clone());
            self.status.sound_reason = Some("graph");
        }
        if failed && (self.joining.is_some() || self.sound_late) {
            self.playback.stop();
            self.sound.stop();
            self.joining = None;
            self.sound_late = false;
            self.status.sound = Sound::Unavailable;
            self.tell(true);
        }
        if self.status.sound == Sound::On && (self.sound.working().is_none() || failed) {
            if let Some(clock) = self.clock {
                let place = clock.place(self.heard.get());
                self.clock = Some(Clock::at(place, clock.speed(), clock.rate(), self.now()));
            }
            self.playback.stop();
            self.sound.stop();
            self.status.sound = Sound::Unavailable;
            self.status.sound_reason = Some(if failed { "graph" } else { "lost" });
            log(
                "transport_sound_lost",
                &json!({"monitor":"timeline","message":"the sound failed; playback uses the system clock"}),
            );
            self.tell(true);
        }
    }

    /// The sound plays at `speed` from its sample `at` out on (T18): the clock of the picture,
    /// which the sound is, changes its speed at the instant of the sound when that sample is
    /// heard, so that the place does not jump and the picture keeps to the sound.
    fn speed_heard(&mut self, at: i64, speed: i32) {
        let (Some(_), Some((from, rate))) = (self.clock, self.mixed_from) else {
            return;
        };
        if self.status.sound != Sound::On || self.joining.is_some() {
            return;
        }
        // The sound out is counted from `from` at the rate of the timeline, as the device's
        // instants are (`clock_now`).
        let since = i128::from(at - from) * clock::NANOS / i128::from(rate.max(1));
        self.speed_change = Some((since, speed, true));
        self.clock_due();
        self.tell(true);
    }

    /// The clock of the picture, its change of speed taken where the instant of it has come.
    fn clock_due(&mut self) -> Option<Clock> {
        if let (Some((since, speed, true)), Some(clock)) = (self.speed_change, self.clock) {
            if self.clock_now() >= since {
                self.clock = Some(clock.with_speed(speed, since));
                self.speed_change = Some((since, speed, false));
            }
        }
        self.clock
    }

    /// Plays the grain of scrubbing of `frame` (T18), where scrubbing plays sound: in the session
    /// of grains that plays, or a new one.
    fn scrub_sound(&mut self, frame: i64) {
        if !self.status.scrub_audio || !self.has_sound() {
            return;
        }
        let (Some(project), Some(index)) = (&self.project, self.timeline) else {
            return;
        };
        let timeline = &project.timelines[index];
        let from = resolve::samples_at(frame, timeline.rate, timeline.sample_rate);
        let project = Arc::clone(project);
        let Some(output) = self.sound.ready() else {
            return;
        };
        match self.playback.scrub(output, project, index, from) {
            Ok(()) => self.scrub_until = Some(Instant::now() + SCRUB_IDLE),
            Err(message) => log(
                "sound_unavailable",
                &json!({"monitor":"timeline","message":message}),
            ),
        }
    }

    /// Ends the session of grains of scrubbing, if one plays: at once, or, where it `fade`s,
    /// once what it plays has faded out over 5 ms and been heard (T18's review).
    fn end_scrub(&mut self, fade: bool) {
        if self.scrub_until.is_none() || !self.playback.scrubbing() {
            self.scrub_until = None;
            return;
        }
        if fade && self.playback.fade_out() {
            self.scrub_until = Some(Instant::now() + SCRUB_FADE_OUT);
            return;
        }
        self.scrub_until = None;
        self.playback.stop();
        self.sound.stop();
    }

    fn wait(&self) -> Option<Duration> {
        let wait = self.wait_for_picture();
        // A change of speed still to come: woken when its instant does.
        let wait = match self.speed_change {
            Some((since, _, true)) => {
                let nanos = u64::try_from((since - self.clock_now()).max(0)).unwrap_or(u64::MAX);
                let change = Duration::from_nanos(nanos);
                Some(wait.map_or(change, |wait| wait.min(change)))
            }
            _ => wait,
        };
        match self.scrub_until {
            Some(until) => {
                let scrub = until.saturating_duration_since(Instant::now());
                Some(wait.map_or(scrub, |wait| wait.min(scrub)))
            }
            None => wait,
        }
    }

    fn wait_for_picture(&self) -> Option<Duration> {
        if let Some(clock) = self.clock {
            let now = self.clock_now();
            let next = clock
                .picture_frame(now)
                .saturating_add(i64::from(clock.speed()));
            let nanos = (clock.when(next) - now).max(0);
            Some(Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX)).min(TOLD_EVERY))
        } else {
            let settle = self
                .settle
                .map(|at| at.saturating_duration_since(Instant::now()));
            let waited = if self.is_provisional()
                || self
                    .status
                    .multicam
                    .as_ref()
                    .is_some_and(|grid| grid.late > 0)
            {
                Some(settle.map_or(COMPILED_POLL, |settle| settle.min(COMPILED_POLL)))
            } else {
                settle
            };
            // A frame of a stand-in is looked at again once the derived cache may be written.
            match self.stand_in_wait() {
                Some(stand_in) => Some(waited.map_or(stand_in, |waited| waited.min(stand_in))),
                None => waited,
            }
        }
    }

    /// The hooks of the engine's video parts, given to the monitor (`Command::Video`, whose arm
    /// sets them on its readers, on its comparison and on its sound, video spec §7.8): its
    /// grades are given them too, for a preview (§11.5), and what tells of the writes of the
    /// derived cache is taken anew of them.
    fn use_video(&mut self, hooks: &crate::video_ai::Hooks) {
        self.grading
            .set_video(hooks.clone(), crate::video_ai::draw::Wanted::Preview);
        self.stand_ins.written = None;
    }

    /// After a frame was drawn: whether it has a stand-in for what a model makes
    /// (`provisional`), and is so to be drawn again once the derived cache is written; what
    /// tells of its writes is taken where the parts are attached and it is not yet.
    fn stand_ins_shown(&mut self, provisional: bool) {
        if !provisional {
            self.stand_ins.shown = false;
            self.stand_ins.looked = None;
            return;
        }
        if !self.stand_ins.shown {
            self.stand_ins.looked = Some(Instant::now());
        }
        self.stand_ins.shown = true;
        if self.stand_ins.written.is_none() {
            let parts = self.sources.video().0.parts();
            self.stand_ins.written = parts.map(|parts| parts.stores.written());
        }
    }

    /// How long until the frame shown, still and of a stand-in, is looked at again: none where
    /// it has none, or plays (each frame played is drawn anew).
    fn stand_in_wait(&self) -> Option<Duration> {
        if !self.stand_ins.shown || self.clock.is_some() {
            return None;
        }
        let since = self
            .stand_ins
            .looked
            .map_or(STAND_IN_EVERY, |at| at.elapsed());
        Some(STAND_IN_EVERY.saturating_sub(since))
    }

    /// Whether the frame shown, still and of a stand-in, is to be drawn again now: the derived
    /// cache was written since it was last looked at, or the engine's video parts were attached
    /// since it was drawn. It is looked at most every [`STAND_IN_EVERY`].
    fn stand_in_due(&mut self) -> bool {
        if self.stand_in_wait() != Some(Duration::ZERO) {
            return false;
        }
        self.stand_ins.looked = Some(Instant::now());
        if let Some(written) = self.stand_ins.written.as_mut() {
            let changed = written.has_changed().unwrap_or(false);
            if changed {
                written.mark_unchanged();
            }
            return changed;
        }
        let parts = self.sources.video().0.parts();
        self.stand_ins.written = parts.map(|parts| parts.stores.written());
        self.stand_ins.written.is_some()
    }

    /// Whether the frame shown was drawn while the pipelines of its grades were being made,
    /// with the grades of the frames before (see `Compositor::compile_in_background`).
    fn is_provisional(&self) -> bool {
        self.compositor
            .as_ref()
            .is_some_and(Compositor::is_provisional)
    }

    /// The frame shown drawn again once the pipelines of its grades are made, if it was drawn
    /// before they were and the monitor is still: what is measured is what the monitor settles
    /// on.
    fn finish_compiling(&mut self) {
        if !self.is_provisional() {
            return;
        }
        if let Some(compositor) = &mut self.compositor {
            compositor.finish_compiling();
        }
        if self.clock.is_none() {
            let _ = self.draw(true, false);
        }
    }

    fn run(mut self) {
        loop {
            let next = match self.wait() {
                Some(wait) => match self.inbox.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                },
                None => match self.inbox.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
            };
            let mut commands: Vec<Command> = next.into_iter().collect();
            commands.extend(self.inbox.try_iter());
            let mut merged = Vec::new();
            for command in commands {
                match (merged.last_mut(), command) {
                    (
                        Some(old @ Command::Act(Action::Seek { .. })),
                        new @ Command::Act(Action::Seek { .. }),
                    )
                    | (Some(old @ Command::Project(..)), new @ Command::Project(..)) => *old = new,
                    (
                        Some(Command::Act(Action::Step { frames })),
                        Command::Act(Action::Step { frames: more }),
                    ) => *frames = frames.saturating_add(more),
                    (_, command) => merged.push(command),
                }
            }
            for command in merged {
                if matches!(command, Command::Stop) {
                    self.unload();
                    return;
                }
                self.apply(command);
            }
            self.tick();
        }
    }

    fn tell(&mut self, force: bool) {
        if self.status.sound != Sound::Unavailable {
            self.status.sound_message = None;
            self.status.sound_reason = None;
        }
        lock(&self.shared).status = self.status.clone();
        if force || self.told.is_none_or(|at| at.elapsed() >= TOLD_EVERY) {
            (self.notify)(&json!(self.status));
            self.told = Some(Instant::now());
        }
    }

    /// Draw again where not playing; and tell the state where the LUTs that cannot be read are
    /// others, as a colour management made since may read LUTs that the one before could not,
    /// or not those it could.
    fn redraw(&mut self) {
        if !self.status.playing {
            let missing = self.status.missing_luts.clone();
            let offline = self.status.missing_media.clone();
            let colour = (self.status.color_pending, self.status.color_error.clone());
            let _ = self.draw(true, false);
            if self.status.missing_luts != missing
                || self.status.missing_media != offline
                || (self.status.color_pending, &self.status.color_error) != (colour.0, &colour.1)
            {
                self.tell(true);
            }
        }
    }

    /// The sample of the timeline heard now, while it plays at speed 1 (T16): by the device's
    /// clock where the sound is on, else by the clock of the system.
    fn heard_sample(&self) -> Option<i64> {
        self.heard_sample_at(None)
    }

    /// The sample of the timeline heard at `when` (now where none), while it plays at speed 1
    /// (T16): an `automation.touch` is placed where it was heard when the engine took it, not
    /// when this thread got to it (T16's review).
    fn heard_sample_at(&self, when: Option<Instant>) -> Option<i64> {
        let (Some(clock), Some(project), Some(index)) = (self.clock, &self.project, self.timeline)
        else {
            return None;
        };
        // A change of speed asked for and still to come counts as the speed asked for (T18).
        if !self.status.playing || clock.speed() != 1 || self.status.speed != 1 {
            return None;
        }
        let at = match when {
            None => self.clock_now(),
            Some(when) => {
                let device = (self.status.sound == Sound::On)
                    .then(|| self.sound.working())
                    .flatten()
                    .and_then(|output| {
                        let samples = output.played(when)?;
                        Some(i128::from(samples) * clock::NANOS / i128::from(output.format().rate))
                    });
                device.unwrap_or_else(|| {
                    let since = when.saturating_duration_since(self.epoch).as_nanos();
                    i128::try_from(since).unwrap_or(i128::MAX)
                })
            }
        };
        let place = clock.place(at);
        let nanos = Clock::at(place, 1, clock.rate(), 0).media_nanos(0);
        let rate = i128::from(project.timelines[index].sample_rate);
        i64::try_from(nanos * rate / clock::NANOS).ok()
    }

    /// Ends the pass of the recording of automation under way where the timeline is heard now,
    /// and writes it (T16): where it stops, or plays at another speed.
    fn end_pass(&mut self) {
        if let (Some(project), Some(index)) = (self.project.clone(), self.timeline) {
            let at = self.heard_sample();
            self.automation
                .end((&project, index), at, &mut self.playback);
        }
    }

    fn pause(&mut self) {
        // A pass of the recording of automation ends where the timeline stops (T16).
        self.end_pass();
        self.playback.stop();
        self.sound.stop();
        self.scrub_until = None;
        self.speed_change = None;
        self.joining = None;
        self.sound_late = false;
        self.status.sound_reason = None;
        self.underruns_before = self.playback.counts().0;
        self.status.audio_short_runs = 0;
        self.status.audio_underruns = 0;
        self.status.sound = if self.has_sound() {
            Sound::Off
        } else {
            Sound::None
        };
        self.clock = None;
        self.fine = None;
        // The frame where playback stops is written to the render cache (RC14).
        if self.status.playing {
            self.cache.stopped();
        }
        self.status.playing = false;
    }

    fn pause_at_picture(&mut self) {
        let redraw =
            self.status.playing && (!self.status.exact || self.status.frame != self.status.shown);
        self.pause();
        if redraw {
            let _ = self.draw(true, false);
        }
    }

    fn unload(&mut self) {
        self.pause();
        // A timeline loaded or unloaded lets go of the recording of automation (T16's review).
        self.automation.reset(&mut self.playback);
        self.playback.automation(true);
        self.status.all_read = false;
        self.settle = None;
        self.project = None;
        self.timeline = None;
        // The index lets go of the project that it held with it.
        *self.indexed.borrow_mut() = None;
        self.readers.clear();
        self.sources.demand(&BTreeMap::new());
        self.multicam.forget();
        self.previous.clear();
        self.grading.clear();
        self.scopes.cleared(Monitor::Timeline);
        self.compare.forget();
        self.current = None;
        self.refused = None;
        self.targets.clear();
        self.status = Status {
            proxies: self.status.proxies,
            scrub_audio: self.status.scrub_audio,
            looping: self.status.looping,
            viewer_lut: self.status.viewer_lut,
            ..Status::default()
        };
        let instance = {
            let slot = lock(&self.view);
            // A photo shown in place of the timeline stays shown.
            let held = self.held.load(Ordering::SeqCst);
            slot.as_ref().map(|view| {
                if !held {
                    view.clear();
                }
                view.instance
            })
        };
        if let Some(instance) = instance {
            self.frames.reset(Monitor::Timeline, instance);
        }
    }

    #[allow(clippy::too_many_lines, reason = "an arm for each command")]
    fn apply(&mut self, command: Command) {
        match command {
            Command::Load {
                revision,
                project,
                id,
                reply,
            } => {
                self.unload();
                self.status.timeline = Some(id);
                self.status.frame = Some(0);
                self.replace(revision, project);
                let drawn = self.draw(true, false);
                lock(&self.shared).loading -= 1;
                self.tell(true);
                // A frame whose grade the software adapter refused does not fail the load: the
                // timeline is loaded, black in its place, so that the grade can be shortened and
                // the other frames seen.
                let drawn = drawn.or_else(|fault| {
                    if self.refused.as_ref() == Some(&fault) {
                        Ok(())
                    } else {
                        Err(fault)
                    }
                });
                let _ = reply.send(drawn.map(|()| self.status.clone()));
            }
            Command::Project(revision, project) => {
                if self.status.timeline.is_none() {
                    return;
                }
                let changed = self.replace(revision, project);
                if (changed || self.window.selection.is_some()) && !self.status.playing {
                    let _ = self.draw(true, false);
                }
                self.tell(true);
            }
            Command::Proxy(media) => {
                self.sources.proxy_ready(&media);
                if self.status.timeline.is_none() || !self.status.proxies || !self.shows(&media) {
                    return;
                }
                self.invalidate();
                if !self.status.playing {
                    let _ = self.draw(true, false);
                }
                self.tell(true);
            }
            Command::Redraw => self.redraw(),
            Command::Window(update) => {
                if update.sequence > self.window.sequence {
                    self.window = update;
                    // A State-owned move sends its refreshed immutable selection before
                    // Project. Do not present an intermediate old-project/no-overlay frame.
                    if self
                        .window
                        .selection
                        .as_ref()
                        .is_none_or(|s| s.revision == self.revision)
                    {
                        self.redraw();
                    }
                }
            }
            Command::FreezeAt {
                timeline,
                revision,
                frame,
                capture,
                reply,
            } => {
                let result = if self.status.timeline.as_ref() != Some(&timeline)
                    || self.revision != revision
                {
                    Err(crate::window::refused("freeze_target"))
                } else {
                    self.pause();
                    self.settle = None;
                    self.status.frame = Some(frame);
                    self.frozen = capture;
                    let drawn = self.draw(true, false);
                    self.tell(true);
                    drawn
                };
                let _ = reply.send(result);
            }
            Command::Automation(order) => self.automate(order),
            Command::Cache(cache) => {
                self.cache.attach(cache);
                self.keys_anew();
                self.status.cache = None;
            }
            Command::Video(hooks) => {
                self.sources
                    .set_video(hooks.clone(), crate::video_ai::draw::Wanted::Preview);
                self.compare.use_video(hooks.clone());
                self.use_video(&hooks);
                self.playback.use_video(hooks);
            }
            Command::Pause(reply) => {
                self.pause_at_picture();
                if self.status.timeline.is_some() {
                    self.tell(true);
                }
                let _ = reply.send(());
            }
            Command::Digest(reply) => {
                self.finish_compiling();
                let sound = (self.status.sound == Sound::On)
                    .then(|| {
                        self.sound.working().and_then(|output| {
                            let samples = output.played(Instant::now())?;
                            // Where the mixer is in the timeline: the sample that it started
                            // at, and as many more as have been heard, at the timeline's rate.
                            // At a speed, where the timeline is at that sample out (T18).
                            let mixed = self.mixed_from.map(|(from, rate)| {
                                let out = from
                                    + i64::try_from(
                                        i128::from(samples) * i128::from(rate)
                                            / i128::from(output.format().rate),
                                    )
                                    .unwrap_or(i64::MAX);
                                self.playback.timeline_at(out).unwrap_or(out)
                            });
                            Some((
                                samples,
                                self.clock.map(|clock| clock.frame(self.clock_now())),
                                mixed,
                                (output.short_runs(), output.capture_dropped()),
                            ))
                        })
                    })
                    .flatten();
                let result = self
                    .current
                    .as_ref()
                    .ok_or_else(|| self.none_shown())
                    .and_then(|target| super::digest(target, self.status.shown, Monitor::Timeline))
                    .map(|mut digest| {
                        if let Some((samples, frame, mixed, (short, dropped))) = sound {
                            digest["audio_samples"] = json!(samples);
                            digest["audio_frame"] = json!(frame);
                            digest["audio_sample"] = json!(mixed);
                            // What the threads of the sound counted (T5): runs of the device short
                            // of sound, reads of clips not yet read ahead, graphs swapped in.
                            let (underruns, swaps) = self.playback.counts();
                            digest["audio_short_runs"] = json!(short);
                            digest["audio_underruns"] = json!(underruns);
                            digest["audio_swaps"] = json!(swaps);
                            let (late, priority) = self.playback.mix_thread();
                            digest["audio_late_swaps"] = json!(late);
                            digest["audio_mix_priority"] = json!(format!("{priority:?}"));
                            digest["audio_capture_dropped"] = json!(dropped);
                        }
                        digest
                    });
                let _ = reply.send(result);
            }
            Command::Shown(reply) => {
                self.finish_compiling();
                let shown = match (&self.current, &self.compositor, self.status.shown) {
                    (Some(target), Some(compositor), Some(frame)) => Ok(Shown::Target {
                        gpu: Arc::clone(compositor.gpu()),
                        target: Arc::clone(target),
                        frame,
                    }),
                    _ => Err(self.none_shown()),
                };
                let _ = reply.send(shown);
            }
            Command::Compare(change, reply) => {
                let _ = reply.send(self.compare_with(change));
            }
            Command::Original(reply) => {
                self.finish_compiling();
                let _ = reply.send(self.graded_original());
            }
            Command::Highlight(highlight, reply) => {
                if self.status.highlight != highlight {
                    self.status.highlight = highlight;
                    if !self.status.playing {
                        let _ = self.draw(true, false);
                    }
                    self.tell(true);
                }
                let _ = reply.send(Highlight::written(self.status.highlight.as_ref()));
            }
            Command::Fusion(view, reply) => {
                let _ = reply.send(self.fuse(view));
            }
            Command::Bypass(on, reply) => {
                if self.status.bypass != on {
                    self.status.bypass = on;
                    if !self.status.playing {
                        let _ = self.draw(true, false);
                    }
                    self.tell(true);
                }
                let _ = reply.send(json!({"monitor": "timeline", "on": self.status.bypass}));
            }
            Command::Preview(preview, reply) => {
                if self.status.preview != preview {
                    self.status.preview = preview;
                    if !self.status.playing {
                        let _ = self.draw(true, false);
                    }
                    self.tell(true);
                }
                let _ = reply.send(Preview::written(self.status.preview.as_ref()));
            }
            Command::ViewerLut(on, reply) => {
                if self.status.viewer_lut != on {
                    self.status.viewer_lut = on;
                    self.redraw();
                    self.tell(true);
                }
                let _ = reply.send(json!({"monitor": "timeline", "on": self.status.viewer_lut}));
            }
            Command::Multicam(asked, shown, reply) => {
                self.multicam.ask(asked, shown);
                self.redraw();
                self.status.multicam = self.multicam.told();
                self.tell(true);
                let _ = reply.send(json!(self.multicam.told()));
            }
            Command::Act(action) => self.action(action),
            Command::Stop => unreachable!("handled by run"),
        }
    }

    /// The frame shown, before it is compared with anything (`still.grab`).
    /// An order of the recording of automation (T16, `play::record`).
    #[allow(clippy::too_many_lines, reason = "an arm for each order")]
    fn automate(&mut self, order: super::record::Order) {
        use super::record::Order;
        let loaded = |worker: &Self, timeline: &str| {
            worker.status.timeline.as_deref() == Some(timeline) && worker.project.is_some()
        };
        match order {
            Order::Hook(hook) => self.automation.set_hook(hook),
            Order::Playback {
                timeline,
                on,
                by,
                reply,
            } => {
                let result = if loaded(self, &timeline) {
                    if !on {
                        let project = Arc::clone(self.project.as_ref().expect("loaded"));
                        let index = self.timeline.unwrap_or(0);
                        let at = self.heard_sample();
                        self.automation.record(
                            (false, None, by),
                            (&project, index),
                            at,
                            &mut self.playback,
                        );
                        self.status.recording = false;
                    }
                    self.playback.automation(on);
                    self.status.automation_playback = on;
                    self.tell(true);
                    Ok(json!({ "on": on }))
                } else {
                    Err(not_loaded())
                };
                let _ = reply.send(result);
            }
            Order::Record {
                timeline,
                on,
                glide,
                by,
                reply,
            } => {
                let result = if on && !self.playback.automation_on() {
                    Err(Fault::params("enable automation.playback before recording"))
                } else if loaded(self, &timeline) {
                    let project = Arc::clone(self.project.as_ref().expect("loaded"));
                    let index = self.timeline.unwrap_or(0);
                    let at = self.heard_sample();
                    let state = self.automation.record(
                        (on, glide, by),
                        (&project, index),
                        at,
                        &mut self.playback,
                    );
                    self.status.recording = self.automation.is_on();
                    self.tell(true);
                    Ok(state)
                } else {
                    Err(not_loaded())
                };
                let _ = reply.send(result);
            }
            Order::Touch {
                timeline,
                owner,
                path,
                value,
                touching,
                when,
            } => {
                if !loaded(self, &timeline) {
                    return;
                }
                let project = Arc::clone(self.project.as_ref().expect("loaded"));
                let index = self.timeline.unwrap_or(0);
                // Heard at any speed while it plays; placed, and recorded, at speed 1 alone.
                let at = self.heard_sample_at(Some(when));
                self.automation.touch(
                    (&project, index),
                    (self.status.playing, at),
                    (&owner, &path),
                    value,
                    touching,
                    &mut self.playback,
                );
            }
            Order::Punch {
                timeline,
                of,
                reply,
            } => {
                let result = if loaded(self, &timeline) {
                    let project = Arc::clone(self.project.as_ref().expect("loaded"));
                    let index = self.timeline.unwrap_or(0);
                    let at = self.heard_sample();
                    let settings = self.automation.punch(
                        (&project, index),
                        of.as_deref(),
                        at,
                        &mut self.playback,
                    );
                    let named: Vec<Value> = settings
                        .iter()
                        .map(|(owner, path)| super::record::setting_json(owner, path))
                        .collect();
                    Ok(json!({ "lanes": settings.len(), "settings": named }))
                } else {
                    Err(not_loaded())
                };
                let _ = reply.send(result);
            }
            Order::PunchOut {
                timeline,
                of,
                reply,
            } => {
                let result = if loaded(self, &timeline) {
                    let project = Arc::clone(self.project.as_ref().expect("loaded"));
                    let index = self.timeline.unwrap_or(0);
                    let at = self.heard_sample();
                    let lanes = self.automation.punch_out(
                        (&project, index),
                        of.as_deref(),
                        at,
                        &mut self.playback,
                    );
                    Ok(json!({ "lanes": lanes }))
                } else {
                    Err(not_loaded())
                };
                let _ = reply.send(result);
            }
            Order::GiveBack { timeline, lanes } => self.automation.give_back(&timeline, lanes),
            Order::AllRead { timeline, reply } => {
                let result = if loaded(self, &timeline) {
                    let project = Arc::clone(self.project.as_ref().expect("loaded"));
                    let rate = project.timelines[self.timeline.unwrap_or(0)].sample_rate;
                    let at = self.heard_sample();
                    let read = self.automation.all_read(at, rate, &mut self.playback);
                    Ok(json!({ "read": read }))
                } else {
                    Err(not_loaded())
                };
                let _ = reply.send(result);
            }
            Order::Join { timeline, reply } => {
                let result = if loaded(self, &timeline) {
                    let project = Arc::clone(self.project.as_ref().expect("loaded"));
                    let rate = project.timelines[self.timeline.unwrap_or(0)].sample_rate;
                    let (lanes, at) = self.automation.join(&timeline);
                    let at = at.map(|ticks| clavilux_model::Time { ticks, scale: rate });
                    Ok(json!({ "lanes": lanes, "at": at }))
                } else {
                    Err(not_loaded())
                };
                let _ = reply.send(result);
            }
            Order::Fill {
                timeline,
                from,
                to,
                glide,
                reply,
            } => {
                let result = if loaded(self, &timeline) {
                    let project = Arc::clone(self.project.as_ref().expect("loaded"));
                    let index = self.timeline.unwrap_or(0);
                    let at = self.heard_sample();
                    let lanes = self.automation.fill(
                        (&project, index),
                        ((from, to), glide),
                        at,
                        &mut self.playback,
                    );
                    Ok(json!({ "lanes": lanes }))
                } else {
                    Err(not_loaded())
                };
                let _ = reply.send(result);
            }
        }
        // All Read shows in the state as it changes (T16b's review).
        let read = self.automation.reads();
        if read != self.status.all_read {
            self.status.all_read = read;
            self.tell(true);
        }
    }

    fn original(&self) -> Result<crate::stills::Frame, Fault> {
        match (
            &self.current,
            self.status.shown,
            &self.project,
            self.timeline,
        ) {
            (Some(shown), Some(at), Some(project), Some(timeline)) => Ok(crate::stills::Frame {
                target: self.compare.original(shown),
                at,
                project: Arc::clone(project),
                timeline,
            }),
            _ => Err(self.none_shown()),
        }
    }

    /// The frame shown as [`Worker::original`] gives it, as it is graded: a still keeps the grade
    /// of its clip (p. 3256), so where Bypass Color or a Highlight mode shows the frame
    /// otherwise, it is drawn again aside with neither, for no view and no scope, and the frame
    /// shown is drawn again as it was shown.
    fn graded_original(&mut self) -> Result<crate::stills::Frame, Fault> {
        if !self.status.bypass
            && self.status.highlight.is_none()
            && self.status.preview.is_none()
            && self.status.fusion.is_none()
        {
            return self.original();
        }
        let bypass = std::mem::take(&mut self.status.bypass);
        let highlight = self.status.highlight.take();
        let preview = self.status.preview.take();
        // Nor is a still of the Fusion view: it is of the frame of the timeline.
        let fusion = self.status.fusion.take();
        self.aside = true;
        let mut drawn = self.draw_inner(true, false);
        if drawn.is_ok() && self.is_provisional() {
            if let Some(compositor) = &mut self.compositor {
                compositor.finish_compiling();
            }
            drawn = self.draw_inner(true, false);
        }
        self.aside = false;
        let grabbed = drawn.and_then(|_| self.original());
        self.status.bypass = bypass;
        self.status.highlight = highlight;
        self.status.preview = preview;
        self.status.fusion = fusion;
        if !self.status.playing {
            let _ = self.draw(true, false);
        }
        grabbed
    }

    /// Show the Fusion view `view`, or none (`viewer.fusion`), draw the frame again where it is
    /// not playing, and give the view shown now. A view that is refused changes nothing.
    fn fuse(&mut self, view: Option<FusionView>) -> Result<Value, Fault> {
        let told = match view {
            Some(view) => {
                let (Some(project), Some(index)) = (&self.project, self.timeline) else {
                    return Err(not_loaded());
                };
                let timeline = &project.timelines[index];
                view.check(timeline)?;
                Some(view.state(project, timeline, self.drawn_frame()))
            }
            None => None,
        };
        if self.status.fusion != told {
            self.status.fusion = told;
            if !self.status.playing {
                let _ = self.draw(true, false);
            }
            self.tell(true);
        }
        Ok(FusionView::written(self.status.fusion.as_ref()))
    }

    /// Change what the frame is compared with, and draw it again where it is not playing.
    fn compare_with(&mut self, change: Change) -> Result<Value, Fault> {
        let loaded = self
            .project
            .as_ref()
            .zip(self.timeline)
            .map(|(project, index)| (project.as_ref(), index, self.status.frame.unwrap_or(0)));
        let before = self.status.compared.clone();
        let result = self.compare.change(change, loaded);
        if result.is_ok() && !self.status.playing {
            let _ = self.draw(true, false);
        }
        if result.is_ok() {
            // Told at once, as the references change; while playing, as each frame is drawn.
            if self.compare.compared().is_none() {
                self.status.compared = None;
            }
            if self.status.compared != before {
                self.tell(true);
            }
        }
        result
    }

    fn invalidate(&mut self) {
        self.generation += 1;
        self.previous.clear();
        self.request(self.status.frame.unwrap_or(0), false);
    }

    /// Match the pool to the active video tracks, returning whether a reader changed.
    fn update_readers(&mut self, project: &Project, timeline: &clavilux_model::Timeline) -> bool {
        let tracks: Vec<_> = timeline
            .tracks
            .iter()
            .filter(|track| track.enabled && track.kind == TrackKind::Video)
            .map(|track| track.id.clone())
            .collect();
        self.readers.retain(|id, _| tracks.contains(id));
        let budget = usize::try_from(POOL_BYTES).unwrap_or(usize::MAX) / tracks.len().max(1);
        let mut fresh = false;
        if self.reader_budget != budget {
            // Track counts can change during an edit. Keeping the old per-track budgets
            // would multiply the total allowance when tracks are added.
            self.readers.clear();
            self.reader_budget = budget;
        }
        self.sources.demand(&demand(project, timeline));
        for track in tracks {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.readers.entry(track) {
                fresh = true;
                match TrackReader::new(self.sources.clone(), budget) {
                    Ok(reader) => {
                        entry.insert(reader);
                    }
                    Err(error) => Self::error(&error.to_string()),
                }
            }
        }
        fresh
    }

    /// Take a project in place of the one there was. What the change does not touch goes on as
    /// it was: a change of another timeline, of bins or of media that the timeline does not
    /// use keeps the pictures read ahead and the sound playing; one that changes only what is
    /// seen keeps the sound, and one that changes only what is heard keeps the pictures, as one
    /// that changes only grades, or the compositions of clips, does. Gives whether anything of
    /// the timeline loaded changed.
    fn replace(&mut self, revision: u64, project: Arc<Project>) -> bool {
        let Some(id) = self.status.timeline.as_ref() else {
            return false;
        };
        let Some(index) = project
            .timelines
            .iter()
            .position(|timeline| timeline.id == *id)
        else {
            self.unload();
            return true;
        };
        let timeline = &project.timelines[index];
        let before = self
            .project
            .as_ref()
            .zip(self.timeline)
            .map(|(before, at)| (Arc::clone(before), at));
        let (picture, sound, graded) =
            before
                .as_ref()
                .map_or((false, false, false), |(before, at)| {
                    let was = &before.timelines[*at];
                    let from = self.clock.map_or(0, |clock| {
                        let frame = clock.frame(self.clock_now()).saturating_sub(1).max(0);
                        resolve::samples_at(frame, was.rate, was.sample_rate)
                    });
                    // The settings of the render cache are taken with the grades: they decide
                    // whether a clip is drawn through an intermediate picture of its source
                    // (RC16), and so a change of them draws the frame anew, reading nothing anew.
                    (
                        same_picture(before, was, &project, timeline),
                        same_sound(before, was, &project, timeline, from),
                        same_grades(before, was, &project, timeline)
                            && same_colour(before, &project)
                            && before.cache == project.cache,
                    )
                });
        let last = (resolve::duration(timeline) - 1).max(0);
        let frame = clock::clamped(self.status.frame.unwrap_or(0), last);
        self.status.last = Some(last);
        self.status.frame = Some(frame);
        if let Some(clock) = self.clock {
            // A changed duration/rate cannot leave the clock outside the new project.
            if clock.rate() != timeline.rate || clock.frame(self.clock_now()) > last {
                self.clock = Some(Clock::starting(
                    frame,
                    self.status.speed,
                    timeline.rate,
                    self.clock_now(),
                ));
            }
        }
        let fresh = self.update_readers(&project, timeline);
        if !timeline.audio.record.preview
            && self
                .project
                .as_ref()
                .and_then(|project| self.timeline.and_then(|index| project.timelines.get(index)))
                .is_some_and(|old| old.audio.record.preview)
        {
            self.automation
                .preview_off(timeline.sample_rate, &mut self.playback);
        }
        self.revision = revision;
        self.status.unplayable_audio = resolve::unsupported_nested_audio(
            &project.timelines[index],
            &project,
            i64::MIN,
            i64::MAX,
        );
        self.project = Some(project);
        self.timeline = Some(index);
        self.keys_anew();
        if !picture || fresh {
            self.invalidate();
        }
        if !self.status.playing {
            self.status.sound = if self.has_sound() {
                Sound::Off
            } else {
                Sound::None
            };
        } else if (self.status.sound == Sound::On || self.joining.is_some() || self.sound_late)
            && self.playback.playing()
        {
            // The graph that plays takes the change as it plays, or another is swapped in: the
            // sound starts again only where the rates of the timeline changed (T5).
            let project = Arc::clone(self.project.as_ref().expect("taken above"));
            let heard = self.playback.changed(&project, index);
            if heard == super::sound::Heard::Again {
                self.restart_sound();
            }
        } else if !sound {
            // Sound that is not on (another speed, a device that failed) is started again as
            // before, by which it may come on.
            self.restart_sound();
        }
        !(picture && sound && graded) || fresh
    }

    /// Whether a new proxy of `media` changes what the timeline loaded shows.
    fn shows(&self, media: &str) -> bool {
        self.project
            .as_ref()
            .zip(self.timeline)
            .is_some_and(|(project, index)| {
                demand(project, &project.timelines[index]).contains_key(media)
            })
    }

    fn action(&mut self, action: Action) {
        let frame = self.status.frame.unwrap_or(0);
        let last = self.status.last.unwrap_or(0);
        // Any other way of moving the playhead ends Play In to Out.
        if matches!(
            action,
            Action::Play { .. } | Action::Pause | Action::Seek { .. } | Action::Step { .. }
        ) {
            self.status.range = None;
        }
        match action {
            Action::Loop { on } => self.status.looping = on,
            Action::PlayRange { from, to } => self.play_range(from, to, last),
            Action::Play { speed } => {
                if self.status.playing && self.status.speed == speed {
                    self.tell(true);
                    return;
                }
                let Some(project) = &self.project else {
                    return;
                };
                let Some(index) = self.timeline else {
                    return;
                };
                let rate = project.timelines[index].rate;
                self.settle = None;
                // A pass is recorded at speed 1 alone: another speed ends it here (T16).
                if self.clock.is_some() && speed != self.status.speed {
                    self.end_pass();
                }
                if self.clock.is_some()
                    && self.status.sound == Sound::On
                    && self.joining.is_none()
                    && self.playback.playing()
                    && self.playback.set_speed(speed)
                {
                    // The sound changes its speed a little ahead, in the same session, and the
                    // picture with it there (`speed_heard`, T18).
                    self.status.speed = speed;
                    self.request(frame, false);
                    self.tell(true);
                    return;
                }
                self.end_scrub(false);
                let clock = if let Some(clock) = self.clock {
                    clock.with_speed(speed, self.clock_now())
                } else {
                    self.status.speed = speed;
                    let _ = self.draw(true, false);
                    // Prime the next frame before the clock begins, then read ahead continues
                    // independently while each current frame is composed/presented.
                    self.prime(frame.saturating_add(i64::from(speed)));
                    self.status.late = 0;
                    self.fine = Some(crate::timer::Fine::new());
                    Clock::starting(frame, speed, rate, self.now())
                };
                self.status.speed = speed;
                self.begin_playback(clock);
                self.request(frame, false);
            }
            // A grain of scrubbing is faded out (T18's review).
            Action::Pause if self.playback.scrubbing() => self.end_scrub(true),
            Action::Pause => self.pause_at_picture(),
            Action::Seek { frame, scrubbing } => self.seek(frame, scrubbing, last),
            Action::Step { frames } => {
                self.pause();
                self.settle = None;
                self.status.frame = Some(clock::stepped(frame, frames, last));
                let _ = self.draw(true, false);
            }
            Action::ScrubAudio { on } => {
                self.status.scrub_audio = on;
                if !on {
                    self.end_scrub(true);
                }
            }
            Action::Proxies { on } => {
                self.status.proxies = on;
                self.invalidate();
                if !self.status.playing {
                    let _ = self.draw(true, false);
                }
            }
        }
        self.tell(true);
    }

    fn tick(&mut self) {
        self.check_sound();
        if let (Some(at), Some(project), Some(index)) =
            (self.heard_sample(), &self.project, self.timeline)
        {
            self.automation
                .tick((project, index), at, &mut self.playback);
        }
        if self
            .scrub_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.end_scrub(false);
        }
        if let Some(clock) = self.clock_due() {
            let now = self.clock_now();
            let target = clock.frame(now);
            let last = self.status.last.unwrap_or(0);
            // Playing stops, or goes round, at the ends of the timeline or of the range played.
            let (start, end) = self.status.range.map_or((0, last), |range| {
                (range.from.min(last), range.to.min(last))
            });
            let shown = if target >= end || target <= start {
                target
            } else {
                clock.picture_frame(now)
            };
            let frame = clock::clamped(shown, last).clamp(start, end.max(start));
            if self.status.frame != Some(frame) {
                self.status.frame = Some(frame);
                // Drawing asks the track readers for what follows this frame.
                let _ = self.draw(false, false);
                self.tell(false);
            }
            // Each end is a frame played whole: playing goes past it before it stops there, or
            // goes round.
            let forward = self.status.speed > 0;
            if (forward && target > end) || (!forward && target < start) {
                if self.status.looping && end > start {
                    self.go_round(if forward { start } else { end }, clock);
                } else {
                    self.pause();
                    self.status.range = None;
                    // The endpoint is exact even if read-ahead was late on the last tick.
                    let _ = self.draw(true, false);
                    self.tell(true);
                }
            }
        } else if self.settle.is_some_and(|at| Instant::now() >= at) {
            self.settle = None;
            if !self.status.missing_media.is_empty() {
                // Retry an offline file without reusing its cached failure.
                self.invalidate();
            }
            let _ = self.draw(true, false);
            self.tell(true);
        } else if self.is_provisional()
            && !self
                .compositor
                .as_ref()
                .is_some_and(Compositor::is_compiling)
        {
            // The pipelines of the grades of the frame shown are made: it is drawn again.
            let _ = self.draw(true, false);
        } else if self
            .status
            .multicam
            .as_ref()
            .is_some_and(|grid| grid.late > 0)
        {
            if let (Some(project), Some(timeline), Some(frame), Some(indexed)) = (
                &self.project,
                self.timeline,
                self.status.frame,
                self.snapshot(),
            ) {
                self.multicam.draw(
                    &self.graphics,
                    &super::multicam::Moment {
                        project,
                        timeline,
                        frame,
                        layers: indexed.video_at(frame),
                        generation: self.generation,
                        playing: false,
                        speed: self.status.speed,
                        scrubbing: false,
                    },
                );
                self.status.multicam = self.multicam.told();
                self.tell(false);
            }
        } else if self.stand_in_due() {
            // The derived cache was written since the frame shown, of a stand-in, was drawn:
            // it is drawn again, of what the cache holds now.
            let _ = self.draw(true, false);
            self.tell(true);
        }
    }

    /// The playhead put at `frame` (clamped to `last`), as it is dragged where `scrubbing`;
    /// playing goes on from there where it played and is not scrubbing.
    fn seek(&mut self, frame: i64, scrubbing: bool, last: i64) {
        let resume = self.clock.filter(|_| !scrubbing);
        // A session of grains of scrubbing plays on through a seek while still: the grain of the
        // last drag ends as it is (T18).
        if self.clock.is_some() {
            self.pause();
        }
        let frame = clock::clamped(frame, last);
        self.status.frame = Some(frame);
        if !scrubbing && !self.status.missing_media.is_empty() {
            // Reopening an offline source at the same playhead must retry the decoder.
            self.invalidate();
        }
        self.settle = scrubbing.then(|| Instant::now() + SETTLE);
        let _ = self.draw(true, scrubbing);
        if scrubbing {
            self.scrub_sound(frame);
        }
        if let Some(clock) = resume {
            self.prime(frame.saturating_add(i64::from(self.status.speed)));
            self.fine = Some(crate::timer::Fine::new());
            self.begin_playback(Clock::starting(
                frame,
                self.status.speed,
                clock.rate(),
                self.now(),
            ));
        }
    }

    /// Play In to Out: frames `from` to `to` played forward at speed 1, both clamped to `last`;
    /// nothing where they are then empty.
    fn play_range(&mut self, from: i64, to: i64, last: i64) {
        let from = clock::clamped(from, last);
        let to = clock::clamped(to, last);
        if to <= from {
            self.tell(true);
            return;
        }
        self.action(Action::Seek {
            frame: from,
            scrubbing: false,
        });
        self.action(Action::Play { speed: 1 });
        self.status.range = Some(PlayRange { from, to });
    }

    /// Loop: playing goes on from `frame`, the other end of what it plays, at the same speed;
    /// the range played stays.
    fn go_round(&mut self, frame: i64, clock: Clock) {
        let range = self.status.range;
        self.pause();
        self.status.frame = Some(frame);
        let _ = self.draw(true, false);
        self.prime(frame.saturating_add(i64::from(self.status.speed)));
        self.fine = Some(crate::timer::Fine::new());
        self.begin_playback(Clock::starting(
            frame,
            self.status.speed,
            clock.rate(),
            self.now(),
        ));
        self.status.range = range;
        self.tell(true);
    }

    fn request(&self, frame: i64, scrubbing: bool) {
        let (Some(project), Some(timeline)) = (&self.project, self.timeline) else {
            return;
        };
        let index = self.snapshot();
        // The monitor draws the timeline at its own size, and never larger: camera raw is
        // developed at the smallest tier that covers it.
        let shown = Some((
            project.timelines[timeline].width,
            project.timelines[timeline].height,
        ));
        // What is drawn from the render cache, which the readers do not read: of clips, and of
        // spans where the monitor shows the timeline as it is.
        let table = self.cache.table(self.revision, timeline);
        let cached = table.clone().and_then(|table| self.cache.skip(table));
        let spanned = table
            .filter(|_| self.spans_usable())
            .and_then(|table| self.cache.span_skip(table));
        for (track, row) in project.timelines[timeline].tracks.iter().enumerate() {
            if let Some(reader) = self.readers.get(&row.id) {
                reader.request(Request {
                    project: Arc::clone(project),
                    timeline,
                    index: index.clone(),
                    track,
                    frame,
                    speed: self.clock.map_or(self.status.speed, |clock| clock.speed()),
                    proxies: self.status.proxies,
                    scrubbing,
                    generation: self.generation,
                    shown,
                    cached: cached.clone(),
                    spanned: spanned.clone(),
                });
            }
        }
    }

    fn prime(&self, frame: i64) {
        self.request(frame, false);
        let Some(indexed) = self.snapshot() else {
            return;
        };
        // A frame drawn from the render cache of its span waits for none of its pictures.
        let spanned = self
            .timeline
            .and_then(|index| self.cache.table(self.revision, index))
            .filter(|_| self.spans_usable())
            .and_then(|table| self.cache.span_skip(table));
        if spanned.is_some_and(|spanned| spanned(frame)) {
            return;
        }
        let until = Instant::now() + SEEK_WAIT;
        let cached = self
            .timeline
            .and_then(|index| self.cache.table(self.revision, index))
            .and_then(|table| self.cache.skip(table));
        for layer in indexed.video_at(frame) {
            // What is drawn from the render cache is not read, nor waited for.
            let skipped = cached
                .as_ref()
                .is_some_and(|cached| cached(&layer.clip, frame, layer.transform.scale));
            if layer.fusion.is_some() && skipped {
                continue;
            }
            if let (resolve::Content::Media { media, tick }, Some(reader)) =
                (&layer.content, self.readers.get(&layer.track))
            {
                let want = Want {
                    clip: layer.clip,
                    media: media.clone(),
                    tick: *tick,
                    frame,
                };
                // And the second picture of a clip that mixes two, which is read after it.
                let second = layer.blend.map(|blend| want.second(blend.tick));
                for want in std::iter::once(want).chain(second) {
                    let _ = reader.wait(
                        self.generation,
                        &want,
                        true,
                        until.saturating_duration_since(Instant::now()),
                    );
                }
            }
        }
    }

    /// The frame of the timeline drawn: the playhead's, or, where it is still, the frame that a
    /// Live Preview asks for (Hover Scrub Preview, `viewer.preview`). The Fusion view, which
    /// shows no Live Preview, is of the playhead's.
    /// The keys of the timeline loaded made anew for the render cache, on its own thread, where
    /// a cache is given.
    fn keys_anew(&self) {
        if !self.cache.is_on() {
            return;
        }
        if let (Some(project), Some(index)) = (&self.project, self.timeline) {
            let gpu = self.graphics.gpu().ok();
            let roots = &self.grading.places().roots;
            self.cache
                .project(self.revision, project, index, gpu.as_deref(), roots);
        }
    }

    fn drawn_frame(&self) -> i64 {
        let frame = self.status.frame.unwrap_or(0);
        match self
            .status
            .preview
            .as_ref()
            .and_then(|preview| preview.frame)
        {
            Some(asked) if self.clock.is_none() && self.status.fusion.is_none() => {
                clock::clamped(asked, self.status.last.unwrap_or(0))
            }
            _ => frame,
        }
    }

    /// Whether the frame drawn may be drawn from the render cache of its span: where the monitor
    /// shows the timeline as it is (no Fusion view, Bypass Color, Highlight or Live Preview) and
    /// no colour management is being made (`super::cache::span`).
    fn spans_usable(&self) -> bool {
        self.status.fusion.is_none()
            && !self.status.bypass
            && self.status.highlight.is_none()
            && self.status.preview.is_none()
            && !self.status.color_pending
            && !self.grading.making()
            && !self.cache.spans_refused()
    }

    /// Draw the frame at the playhead and show it. One that cannot be drawn leaves it not
    /// `exact` and is logged (`transport_error`), the picture before staying shown; but one whose
    /// grade the software adapter refused is shown as black, `shown` none, so that no picture of
    /// another frame passes for it, and a still or a digest of it is refused as it was.
    fn draw(&mut self, wait: bool, scrubbing: bool) -> Result<(), Fault> {
        let result = self.draw_inner(wait, scrubbing).map(|_| ());
        match &result {
            Ok(()) => self.refused = None,
            Err(error) => {
                self.status.exact = false;
                Self::error(&error.message);
                if clavilux_compose::software::is_refusal(&error.message) {
                    self.show_refused(error.clone());
                }
            }
        }
        result
    }

    /// Show black in place of the frame at the playhead, whose grade the software adapter
    /// refused (`refusal`), and keep why.
    fn show_refused(&mut self, refusal: Fault) {
        self.refused = Some(refusal);
        self.current = None;
        self.status.shown = None;
        self.scopes.cleared(Monitor::Timeline);
        let instance = {
            let slot = lock(&self.view);
            let held = self.held.load(Ordering::SeqCst);
            slot.as_ref().map(|view| {
                if !held {
                    view.clear();
                }
                view.instance
            })
        };
        if let Some(instance) = instance {
            self.frames.reset(Monitor::Timeline, instance);
        }
    }

    /// What a still or a digest of the frame shown is refused with where there is none: why the
    /// frame at the playhead was refused, or that nothing is loaded.
    fn none_shown(&self) -> Fault {
        self.refused.clone().unwrap_or_else(not_loaded)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "each kind of layer, then the grades, in the order they are drawn"
    )]
    fn draw_inner(
        &mut self,
        blocking: bool,
        scrubbing: bool,
    ) -> Result<Option<Arc<FrameSnapshot>>, Fault> {
        let (Some(project), Some(index)) = (&self.project, self.timeline) else {
            return Ok(None);
        };
        let project = Arc::clone(project);
        let timeline = &project.timelines[index];
        // The same project and timeline, with the index of the timeline.
        let Some(indexed) = self.snapshot() else {
            return Ok(None);
        };
        let frame = self.drawn_frame();
        self.request(frame, scrubbing);
        // The subtitles of the tracks without a style, as they always were, and the captions of
        // those with one, at the frame (AI Animated Subtitles): of the very timeline indexed.
        let (subtitles, captions) = clavilux_compose::captions::shown(
            indexed.timeline(),
            &indexed.cues_at(frame),
            frame,
            (timeline.width, timeline.height),
        );
        let mut scene = Scene {
            width: timeline.width,
            height: timeline.height,
            subtitles,
            captions,
            ..Scene::default()
        };
        let until = Instant::now() + SEEK_WAIT;
        let mut exact = true;
        let mut late = false;
        let mut original = false;
        let mut proxy = false;
        let mut previous = BTreeMap::new();
        let mut missing = Vec::new();
        let mut omitted_source = false;
        let mut clips = Vec::new();
        let mut origins = Vec::new();
        // What models make of the pictures of the layers is drawn through one seam, by the
        // hooks of the engine's video parts that the readers were given (video spec §10.1); a
        // stand-in for it makes the frame provisional: not exact, and not late. With each layer,
        // the media and the source frame that it shows and its stabilize matrix, which its
        // grade is given (§11.5).
        let (hooks, made_for) = {
            let (hooks, wanted) = self.sources.video();
            (hooks.clone(), wanted)
        };
        let mut provisional = false;
        let mut shown = Vec::new();
        let mut stabilize = Vec::new();
        let layers = indexed.video_at(frame);
        // The Fusion view: of the layers of the frame, that of its clip alone, showing what
        // the composition of the clip gives for the node, as it is fitted; and it is told
        // whether that is drawn, and where it lies, as the frame is.
        let view = self.status.fusion.as_ref().map(FusionTold::view);
        let layers = match &view {
            Some(view) => {
                let layer = view.layer(&project, timeline, frame, layers);
                self.status.fusion = Some(view.told(&project, timeline, layer.is_some()));
                scene.subtitles.clear();
                scene.captions.clear();
                layer.into_iter().collect()
            }
            None => layers,
        };
        // The render cache: the keys of this very project, where they are made. Not of the
        // Fusion view, which shows the picture of another node than the one that is kept.
        let table = if view.is_none() {
            self.cache.table(self.revision, index)
        } else {
            None
        };
        let marks = self.cache.marks();
        let format = marks.map_or(clavilux_cache::Format::Lossless, |marks| {
            marks.format(&project)
        });
        let mut cache_hits = 0;
        let mut cache_misses = 0;
        let mut kept: Vec<(usize, clavilux_cache::Key, clavilux_cache::Kind)> = Vec::new();
        // The render cache of the span of the frame, where the monitor shows the timeline as it
        // is: the frame is drawn from its canvas, and none of its layers is read or drawn
        // (`super::cache::span`); the viewer is told of the layers as they lie.
        let spans = table.as_deref().filter(|_| self.spans_usable());
        let span = spans.and_then(|table| {
            let size = (timeline.width, timeline.height);
            match self
                .cache
                .span_hit(table, frame, size, !self.status.playing)
            {
                super::cache::Lookup::Made(canvas) => Some(canvas),
                super::cache::Lookup::Absent => None,
                // The readers may have been told not to read the frame: they are told again,
                // with the store as it is now.
                super::cache::Lookup::Busy => {
                    self.request(frame, scrubbing);
                    None
                }
            }
        });
        // A frame whose span is wanted, and not drawn from it, is told a miss.
        let wanted =
            |table: &super::cache::Table| self.cache.span_wanted(table, &project, frame).is_some();
        if span.is_none() && spans.is_some_and(wanted) {
            cache_misses += 1;
        }
        let shadow = span
            .as_ref()
            .map(|_| super::cache::span::shadow(&indexed, frame, &layers));
        let layers = if span.is_some() {
            original = true;
            cache_hits += 1;
            Vec::new()
        } else {
            layers
        };
        // A picture cut from another timeline is drawn without waiting for its pipelines, and
        // the compositor does not tell whether its inside was drawn with stand-ins: such a
        // frame gives back no canvas.
        let nested = layers
            .iter()
            .any(|layer| matches!(layer.content, resolve::Content::Nested(_)));
        for layer in layers {
            let clip = layer.clip.clone();
            let clock = indexed
                .clip(&clip)
                .map(|clip| KeyClock::of(clip, &project, timeline.rate));
            let mut origin = Origin {
                clip: clip.clone(),
                timeline_frame: frame,
                key_frame: clock.as_ref().map_or(0, |clock| clock.at(frame)),
                media: None,
            };
            let mut editable = clock.is_some();
            // What comes out of its composition, drawn from the render cache where it is kept
            // there: its source is then not read. Where it is not, and the mode of the cache
            // keeps it, the kind that it is written as when playback stops.
            let mut made = None;
            let mut keep = None;
            if let (Some(table), true) = (table.as_deref(), layer.fusion.is_some()) {
                let scale = layer.transform.scale;
                made = match self
                    .cache
                    .hit(table, &clip, frame, scale, !self.status.playing)
                {
                    super::cache::Lookup::Made(made) => Some(made),
                    super::cache::Lookup::Absent => None,
                    // The readers may have been told not to read it: they are told again,
                    // with the store as it is now, before its picture is waited for.
                    super::cache::Lookup::Busy => {
                        self.request(frame, scrubbing);
                        None
                    }
                };
                let wanted = indexed
                    .clip(&clip)
                    .and_then(|found| self.cache.wanted(table, &project, found));
                if made.is_some() {
                    cache_hits += 1;
                } else if let Some(kind) = wanted {
                    cache_misses += 1;
                    keep = super::cache::Side::key_of(table, &clip, frame, scale)
                        .map(|key| (key, kind));
                }
            }
            let from_cache = made.is_some();
            // The media and the source frame that the layer shows, by its places in its media
            // (of a layer drawn from the render cache, whose pictures are not read); of a
            // picture read, the frame decoded.
            let mut layer_shown = crate::render::shown_by(&project, &layer);
            let (source, color) = match (made, layer.content) {
                (Some(made), _) => {
                    original = true;
                    (LayerSource::Ready(made), LayerColor::default())
                }
                (None, resolve::Content::Color { rgba }) => {
                    (LayerSource::color(rgba), LayerColor::default())
                }
                (None, resolve::Content::Title { text, style }) => (
                    LayerSource::Title(Text { text, style }),
                    LayerColor::default(),
                ),
                (None, resolve::Content::Media { media, tick }) => {
                    let want = Want {
                        clip: layer.clip.clone(),
                        media,
                        tick,
                        frame,
                    };
                    let fetch = |want: &Want| {
                        self.readers.get(&layer.track).and_then(|reader| {
                            if blocking {
                                reader.wait(
                                    self.generation,
                                    want,
                                    !scrubbing,
                                    until.saturating_duration_since(Instant::now()),
                                )
                            } else {
                                reader.ready(self.generation, want, true)
                            }
                        })
                    };
                    let read = fetch(&want);
                    // The second picture of a clip that shows two (Frame Blend, Optical Flow),
                    // where the first is the one of this frame: read as the first is, and put
                    // together with it where it is the very picture asked for. While scrubbing,
                    // which shows what is quick to read, the first is shown alone; and so it is
                    // until the second is read, the frame then being late and not exact.
                    let mut second = None;
                    if let (Some(blend), Some(Ok(_)), false) = (layer.blend, &read, scrubbing) {
                        match fetch(&want.second(blend.tick)) {
                            Some(Ok(read)) if read.exact => second = Some((read, blend)),
                            // A picture that cannot be read, as where the media says that it
                            // lasts longer than its picture does, is not mixed in: the first
                            // is what there is to show, as Nearest shows it.
                            Some(Err(_)) => {}
                            _ => {
                                late = true;
                                exact = false;
                            }
                        }
                    }
                    // The other side's picture of a layer of a Smooth Cut, which the morph of
                    // the two is made of: the very picture of the other layer of the
                    // transition, read by the reader of this track as that layer's is. Until it
                    // is read, the frame is late, and this layer shows its own picture alone.
                    let mut partner = None;
                    if let (Some(morph), Some(Ok(_))) = (&layer.morph, &read) {
                        let other = Want {
                            clip: morph.clip.clone(),
                            media: morph.media.clone(),
                            tick: morph.tick,
                            frame,
                        };
                        match fetch(&other) {
                            Some(Ok(read)) if read.exact => partner = Some(read),
                            Some(Err(_)) => {}
                            _ => {
                                late = true;
                                exact = false;
                            }
                        }
                    }
                    // Whether the picture is the one read for this frame, and not one of a
                    // frame before shown while it is read.
                    let fresh = matches!(read, Some(Ok(_)));
                    let read = match read {
                        Some(Ok(read)) => {
                            origin.clip.clone_from(&read.provenance.clip);
                            if clock.is_some_and(|clock| clock.counts_source()) {
                                origin.key_frame = read.provenance.decoded_frame;
                            }
                            origin.media = Some(read.provenance.clone());
                            Some(Previous {
                                read,
                                origin: origin.clone(),
                            })
                        }
                        Some(Err(error)) => {
                            Self::error(&error);
                            exact = false;
                            if let Some(media) = media_of(&project, &want.media) {
                                missing
                                    .push(super::mix::MissingMedia::new(&want.clip, media, error));
                            }
                            None
                        }
                        None => {
                            editable = false;
                            late = true;
                            exact = false;
                            let recent = self
                                .readers
                                .get(&layer.track)
                                .filter(|_| !blocking && self.status.playing)
                                .and_then(|reader| reader.recent(self.generation, &want));
                            if let Some(read) = recent {
                                origin.media = Some(read.provenance.clone());
                                if clock.is_some_and(|clock| clock.counts_source()) {
                                    origin.key_frame = read.provenance.decoded_frame;
                                }
                                Some(Previous {
                                    read,
                                    origin: origin.clone(),
                                })
                            } else {
                                self.previous
                                    .get(&(layer.track.clone(), layer.clip.clone()))
                                    .cloned()
                            }
                        }
                    };
                    let Some(previous_read) = read else {
                        // No layer will carry an editable flag for this missing picture.
                        // Keep the incomplete frame out of timeline window edits too.
                        omitted_source = true;
                        continue;
                    };
                    origin = previous_read.origin.clone();
                    let read = previous_read.read.clone();
                    editable &= read.exact
                        && read.provenance.decoded_frame == read.provenance.requested_frame
                        && read.provenance.clip == clip
                        && project.media.iter().any(|media| {
                            media.id == read.provenance.media
                                && media.identity == read.provenance.identity
                        });
                    exact &= read.exact;
                    original |= read.source == Source::Original;
                    proxy |= read.source == Source::Proxy;
                    previous.insert((layer.track, layer.clip), previous_read);
                    if let Some((second, _)) = &second {
                        original |= second.source == Source::Original;
                        proxy |= second.source == Source::Proxy;
                    }
                    // Of two pictures mixed, the nearer one (the second from halfway on).
                    let nearer = match &second {
                        Some((second, blend)) if blend.weight >= 0.5 => {
                            second.provenance.decoded_frame
                        }
                        _ => read.provenance.decoded_frame,
                    };
                    let of = media_of(&project, &want.media);
                    let drawn = match (indexed.clip(&clip), of, fresh) {
                        (Some(found), Some(of), true) => crate::video_ai::draw::source(
                            &hooks,
                            &project,
                            found,
                            of,
                            &read,
                            second.as_ref().map(|(second, blend)| (second, *blend)),
                            partner.as_ref().zip(layer.morph.as_ref()),
                            made_for,
                        ),
                        // A picture of a frame before, shown while this one is read: as it
                        // always was.
                        _ => crate::video_ai::draw::Drawn {
                            color: crate::render::layer_color(&read.picture),
                            source: crate::render::picture_source(
                                Arc::clone(&read.picture),
                                second.map(|(second, blend)| {
                                    crate::render::Second::of(&read, second, blend)
                                }),
                                read.rotation,
                            ),
                            stand_in: false,
                        },
                    };
                    provisional |= drawn.stand_in;
                    layer_shown = Some((want.media.clone(), nearer));
                    (drawn.source, drawn.color)
                }
                // A picture made of what a track of another timeline shows: its layers read by
                // the reader of this track, by their own clips, as these are.
                (None, resolve::Content::Nested(nested)) => {
                    let asked = (frame, blocking, scrubbing, until);
                    let (inner, within) = self.nested_scene(&project, *nested, &layer.track, asked);
                    exact &= within.exact;
                    late |= !within.exact && within.missing.is_empty();
                    missing.extend(within.missing);
                    original |= within.sources.original;
                    proxy |= within.sources.proxy;
                    editable &= within.exact;
                    provisional |= within.stand_in;
                    (LayerSource::Scene(Box::new(inner)), LayerColor::default())
                }
            };
            // A clip that has a composition shows what comes out of it, made of its source;
            // what was drawn from the render cache came out of it already. The planes of its
            // nodes of models are of its source at the frame that the layer shows (video spec
            // §14.5), and one that is pending makes the frame provisional, as a stand-in does.
            let source = match layer.fusion.filter(|_| !from_cache) {
                Some(composition) => {
                    let at = layer_shown.as_ref().map_or(0, |(_, at)| *at);
                    let (source, pending) = crate::render::composed(
                        &project,
                        timeline,
                        &clip,
                        source,
                        composition,
                        at,
                        &hooks,
                        made_for,
                    );
                    provisional |= pending;
                    source
                }
                None => source,
            };
            scene.dissolve_after(clips.last(), layer.dissolve);
            scene.layers.push(SceneLayer {
                source,
                transform: layer.transform.into(),
                opacity: layer.opacity,
                color,
                crop: layer.crop.into(),
                composite: layer.composite,
            });
            if let Some((key, kind)) = keep {
                kept.push((scene.layers.len() - 1, key, kind));
            }
            origins.push((clip.clone(), origin, editable));
            clips.push(clip);
            shown.push(layer_shown);
            stabilize.push(layer.stabilize);
        }
        // The pictures that models made of the frames about to be played, read from the
        // derived cache into its memory on its own thread, as the render cache's are below.
        if self.status.playing {
            let speed = i64::from(self.status.speed);
            let next: Vec<i64> = (1..=super::cache::AHEAD)
                .map(|step| frame.saturating_add(speed.saturating_mul(step)))
                .collect();
            crate::video_ai::draw::ahead(&hooks, &project, timeline, &next);
        }
        // The entries of the frames about to be played, read ahead of them.
        if let Some(table) = table.as_deref().filter(|_| self.status.playing) {
            let speed = i64::from(self.status.speed);
            let mut ahead = Vec::new();
            for step in 1..=super::cache::AHEAD {
                let next = frame.saturating_add(speed.saturating_mul(step));
                for layer in indexed.video_at(next) {
                    let scale = layer.transform.scale;
                    let key = layer
                        .fusion
                        .as_ref()
                        .and_then(|_| super::cache::Side::key_of(table, &layer.clip, next, scale));
                    ahead.extend(key);
                }
            }
            self.cache.read_ahead(&ahead);
            if self.spans_usable() {
                let next = (1..=super::cache::AHEAD)
                    .map(|step| frame.saturating_add(speed.saturating_mul(step)));
                self.cache.read_spans_ahead(table, next);
            }
        }
        // Keep only the layers being shown (at most two per track), not a full-resolution
        // picture of every clip ever visited. A late picture can only stand in for its own
        // clip. A frame drawn from its span read none, and keeps those before it.
        if span.is_none() {
            self.previous = previous;
        }
        let layered = (clips.as_slice(), shown.as_slice(), stabilize.as_slice());
        provisional |= self.grade(&mut scene, layered, frame)?;
        // A colour management began to be made as the frame was graded: the colour in force,
        // which its span was not drawn with, is shown meanwhile. It is drawn from its layers.
        if span.is_some() && self.status.color_pending {
            self.cache.refuse_spans(true);
            let again = self.draw_inner(blocking, scrubbing);
            self.cache.refuse_spans(false);
            return again;
        }
        // The Fusion view shows the picture of a node as it is: through the input transform of
        // its clip and the output transform of the timeline, and through no grade.
        let fused = view.is_some();
        // Bypass Color: the picture without its grades, its colour management kept; nothing of
        // a key to highlight.
        let bypass = self.status.bypass;
        if bypass || fused {
            crate::grading::bypass(&mut scene);
        }
        let highlight = self
            .status
            .highlight
            .as_ref()
            .filter(|highlight| {
                !bypass
                    && !fused
                    && highlight.show(
                        &project,
                        index,
                        frame,
                        &self.grading,
                        &mut scene,
                        &mut clips,
                    )
            })
            .cloned();
        // Highlight BW shows the key as it is, without the subtitles that it takes away, and
        // without captions.
        if highlight
            .as_ref()
            .is_some_and(|on| on.mode == crate::highlight::Mode::Bw)
        {
            scene.captions.clear();
        }
        // Nothing is compared with the Fusion view: the references are not made for it.
        if fused {
            self.status.compared = None;
        } else {
            let gpu = self
                .graphics
                .gpu()
                .map_err(|error| drawing(&error.to_string()))?;
            self.compare
                .prepare(&project, index, frame, &self.grading, &gpu);
            self.status.compared = self.compare.compared();
            // A reference of a stand-in is drawn again with the frame, once the derived cache
            // is written.
            provisional |= self.compare.provisional();
        }
        // The frame where playback stopped, drawn exactly, of originals alone, as the timeline
        // shows it, gives back what the render cache keeps of its layers (RC14); never a frame
        // of a stand-in for what a model makes (video spec §0.12).
        let whole = exact
            && !provisional
            && !late
            && !proxy
            && !fused
            && highlight.is_none()
            && self.status.preview.is_none()
            && !self.status.color_pending;
        if self.cache.writes() && blocking && !self.status.playing && whole {
            // And its canvas, where its span is wanted: the timeline as it shows it, its grades
            // and all (RC11).
            let wanted = table
                .as_deref()
                .filter(|_| !bypass && !nested)
                .and_then(|table| self.cache.span_wanted(table, &project, frame));
            self.cache.ask(kept, wanted, format);
        }
        let snapshot = FrameSnapshot {
            revision: self.revision,
            project: Arc::clone(&project),
            timeline: index,
            timeline_frame: frame,
            canvas: (scene.width, scene.height),
            layers: match &shadow {
                Some(shadow) => presentation::layers(&shadow.scene, &shadow.clips, &shadow.origins),
                None => presentation::layers(&scene, &clips, &origins),
            },
            comparison: json!({"mode":"off"}),
            ready: !omitted_source,
            selection: None,
            overlay: None,
            frozen: self.frozen,
            highlight,
            fusion: fused,
            photo: None,
        };
        if let Some(canvas) = span {
            self.cache.put_span(canvas);
        }
        let snapshot = self.present(&scene, frame, Some(snapshot))?;
        self.status.shown = Some(frame);
        // A frame of a stand-in is not exact, and it is not late either: a stand-in is no sign
        // that the clip is slow (video spec §2).
        self.status.exact = exact && !provisional;
        if !self.aside {
            if !self.status.playing && !scrubbing {
                if late {
                    self.settle = Some(Instant::now() + SETTLE);
                } else if !missing.is_empty() {
                    self.settle = Some(Instant::now() + Duration::from_secs(2));
                }
            }
            self.playback.include_missing(&project, &mut missing);
            self.status.missing_media = missing;
            self.stand_ins_shown(provisional);
        }
        self.status.late += u64::from(late && self.status.playing);
        if late && self.status.playing && self.status.speed == 1 {
            self.cache.late(table.as_deref(), &clips);
            self.cache.late_span(table.as_deref(), frame);
        }
        self.status.cache = super::cache::told(cache_hits, cache_misses);
        self.status.source = Some(match (original, proxy) {
            (true, true) => Source::Mixed,
            (_, true) => Source::Proxy,
            _ => Source::Original,
        });
        // The Multicam Viewer, after the frame is shown: it waits for nothing while playing.
        if self.multicam.on() && !self.aside {
            let moment = super::multicam::Moment {
                project: &project,
                timeline: index,
                frame,
                layers: indexed.video_at(frame),
                generation: self.generation,
                playing: self.status.playing,
                speed: self.status.speed,
                scrubbing,
            };
            self.multicam.draw(&self.graphics, &moment);
            self.status.multicam = self.multicam.told();
        }
        Ok(snapshot)
    }

    /// The picture made of what a track of another timeline shows ([`resolve::Nested`]), for a
    /// layer of track `track` of this timeline at `frame`: the scene of its layers, not yet
    /// graded, of the size of that timeline, and the clip of each, by its own id. Each picture
    /// is read by the reader of `track`, which was asked for it by the clip of that timeline
    /// whose layer it is (`ahead::want_all`), as [`Worker::draw_inner`] reads those of its own
    /// layers, waiting until `until` where `blocking`; with the second picture of a clip that
    /// mixes two, where it is read and not `scrubbing`. A picture that is not read in time is
    /// left out, and the scene is then not exact: nothing of a frame before is shown inside it.
    #[allow(
        clippy::too_many_lines,
        reason = "each kind of layer, as draw_inner reads them"
    )]
    fn nested_scene(
        &self,
        project: &Project,
        nested: resolve::Nested,
        track: &str,
        (frame, blocking, scrubbing, until): (i64, bool, bool, Instant),
    ) -> (SceneInner, Within) {
        let mut scene = Scene {
            width: nested.size.0,
            height: nested.size.1,
            ..Scene::default()
        };
        let mut clips = Vec::new();
        let mut shown = Vec::new();
        let mut stabilized = Vec::new();
        let mut within = Within {
            missing: Vec::new(),
            exact: true,
            sources: SourcesRead::default(),
            stand_in: false,
        };
        let timeline = project.timelines.iter().find(|t| t.id == nested.timeline);
        // What models make of the pictures inside is drawn through the seam too (video spec
        // §10.1), by the clips of that timeline.
        let (hooks, wanted) = self.sources.video();
        let fetch = |want: &Want| {
            self.readers.get(track).and_then(|reader| {
                if blocking {
                    reader.wait(
                        self.generation,
                        want,
                        !scrubbing,
                        until.saturating_duration_since(Instant::now()),
                    )
                } else {
                    reader.ready(self.generation, want, true)
                }
            })
        };
        for layer in nested.layers {
            // The source frame that the layer shows, which the planes of the nodes of models of
            // its composition are of (video spec §14.5).
            let mut source_shown = crate::render::shown_by(project, &layer);
            let (source, color) = match layer.content {
                resolve::Content::Color { rgba } => {
                    (LayerSource::color(rgba), LayerColor::default())
                }
                resolve::Content::Title { text, style } => (
                    LayerSource::Title(Text { text, style }),
                    LayerColor::default(),
                ),
                resolve::Content::Media { media, tick } => {
                    let want = Want {
                        clip: layer.clip.clone(),
                        media,
                        tick,
                        frame,
                    };
                    let read = match fetch(&want) {
                        Some(Ok(read)) => read,
                        Some(Err(error)) => {
                            if let Some(media) = media_of(project, &want.media) {
                                within
                                    .missing
                                    .push(super::mix::MissingMedia::new(&want.clip, media, error));
                            }
                            within.exact = false;
                            continue;
                        }
                        None => {
                            within.exact = false;
                            continue;
                        }
                    };
                    let second = match (layer.blend, scrubbing) {
                        (Some(blend), false) => match fetch(&want.second(blend.tick)) {
                            Some(Ok(second)) if second.exact => Some((second, blend)),
                            Some(Err(_)) => None,
                            _ => {
                                within.exact = false;
                                None
                            }
                        },
                        _ => None,
                    };
                    // The other side's picture of a layer of a Smooth Cut inside, read as the
                    // other layer of that transition is.
                    let partner = match &layer.morph {
                        Some(morph) => {
                            let other = Want {
                                clip: morph.clip.clone(),
                                media: morph.media.clone(),
                                tick: morph.tick,
                                frame,
                            };
                            match fetch(&other) {
                                Some(Ok(partner)) if partner.exact => Some(partner),
                                Some(Err(_)) => None,
                                _ => {
                                    within.exact = false;
                                    None
                                }
                            }
                        }
                        None => None,
                    };
                    within.exact &= read.exact;
                    within.sources.original |= read.source == Source::Original;
                    within.sources.proxy |= read.source == Source::Proxy;
                    if let Some((second, _)) = &second {
                        within.sources.original |= second.source == Source::Original;
                        within.sources.proxy |= second.source == Source::Proxy;
                    }
                    let found =
                        timeline.and_then(|timeline| crate::render::clip_in(timeline, &layer.clip));
                    let nearer = match &second {
                        Some((second, blend)) if blend.weight >= 0.5 => {
                            second.provenance.decoded_frame
                        }
                        _ => read.provenance.decoded_frame,
                    };
                    source_shown = Some((want.media.clone(), nearer));
                    let drawn = match (found, media_of(project, &want.media)) {
                        (Some(found), Some(of)) => crate::video_ai::draw::source(
                            hooks,
                            project,
                            found,
                            of,
                            &read,
                            second.as_ref().map(|(second, blend)| (second, *blend)),
                            partner.as_ref().zip(layer.morph.as_ref()),
                            wanted,
                        ),
                        _ => crate::video_ai::draw::Drawn {
                            color: crate::render::layer_color(&read.picture),
                            source: crate::render::picture_source(
                                Arc::clone(&read.picture),
                                second.map(|(second, blend)| {
                                    crate::render::Second::of(&read, second, blend)
                                }),
                                read.rotation,
                            ),
                            stand_in: false,
                        },
                    };
                    within.stand_in |= drawn.stand_in;
                    (drawn.source, drawn.color)
                }
                resolve::Content::Nested(deeper) => {
                    let asked = (frame, blocking, scrubbing, until);
                    let (inner, below) = self.nested_scene(project, *deeper, track, asked);
                    within.exact &= below.exact;
                    within.missing.extend(below.missing);
                    within.sources.original |= below.sources.original;
                    within.sources.proxy |= below.sources.proxy;
                    within.stand_in |= below.stand_in;
                    (LayerSource::Scene(Box::new(inner)), LayerColor::default())
                }
            };
            // A clip that has a composition shows what comes out of it, made of its source,
            // its pictures of the size that the clip has on its own timeline, and the planes of
            // its nodes of models of the source at the frame that the layer shows: one that is
            // pending makes the picture a stand-in (video spec §14.5).
            let source = match (layer.fusion, timeline) {
                (Some(composition), Some(timeline)) => {
                    let (source, pending) = crate::render::composed(
                        project,
                        timeline,
                        &layer.clip,
                        source,
                        composition,
                        source_shown.as_ref().map_or(0, |(_, at)| *at),
                        hooks,
                        wanted,
                    );
                    within.stand_in |= pending;
                    source
                }
                _ => source,
            };
            scene.dissolve_after(clips.last(), layer.dissolve);
            scene.layers.push(SceneLayer {
                source,
                transform: layer.transform.into(),
                opacity: layer.opacity,
                color,
                crop: layer.crop.into(),
                composite: layer.composite,
            });
            clips.push(layer.clip);
            shown.push(source_shown);
            stabilized.push(layer.stabilize);
        }
        (
            SceneInner {
                scene,
                clips,
                sources: shown,
                stabilize: stabilized,
                frame: nested.frame,
            },
            within,
        )
    }

    /// Grade the layers of `scene`, of the clips `clips`, and its timeline, as they are at
    /// `frame`, their grades made ready on the card first where the project or the card is
    /// another; and tell the LUTs that cannot be read. Each layer is given the planes of its
    /// nodes at the source frame that it shows (`shown`: its media and that frame), moved by its
    /// stabilize matrix (`stabilize`), as `Grading::grade_layers` asks them (video spec §11.5).
    /// Whether a plane was pending: the frame is then provisional.
    fn grade(
        &mut self,
        scene: &mut Scene,
        (clips, shown, stabilize): Layered<'_>,
        frame: i64,
    ) -> Result<bool, Fault> {
        let (Some(project), Some(index)) = (&self.project, self.timeline) else {
            return Ok(false);
        };
        let gpu = self
            .graphics
            .gpu()
            .map_err(|error| drawing(&error.to_string()))?;
        let project = self
            .grading
            .previewed(project, self.status.preview.as_ref());
        self.grading.update(&gpu, &project, index);
        let layers: Vec<crate::grading::GradedLayer<'_>> = clips
            .iter()
            .zip(shown)
            .zip(stabilize)
            .map(|((clip, shown), stabilize)| crate::grading::GradedLayer {
                clip: clip.as_str(),
                media: shown
                    .as_ref()
                    .and_then(|(media, at)| media_of(&project, media).map(|media| (media, *at))),
                stabilize: *stabilize,
            })
            .collect();
        let pending = self.grading.grade_layers(scene, &layers, frame);
        self.grading
            .make_ahead(&project, index, (scene, clips, frame));
        if self.status.missing_luts != self.grading.missing() {
            self.status.missing_luts = self.grading.missing().to_vec();
        }
        self.status.color_pending = self.grading.making();
        if self.status.color_error.as_deref() != self.grading.colour_error() {
            self.status.color_error = self.grading.colour_error().map(str::to_owned);
        }
        // The scopes measure the frame as its output space has it, and the view shows HDR as
        // HDR (each frame, so that a view attached since is told too; it changes nothing where
        // it is told the same).
        let output = self.grading.output();
        self.output = Some(output);
        if !self.held.load(Ordering::SeqCst) {
            self.scopes
                .signal_for_output(Monitor::Timeline, output.signal, output.primaries);
            if let Some(view) = lock(&self.view).as_ref() {
                view.set_content(crate::managed::content(&output));
            }
        }
        Ok(pending)
    }

    /// Compose `scene`, the frame `frame`, hand it to the view, and tell the scopes.
    #[allow(
        clippy::too_many_lines,
        reason = "the frame composed, compared, made ready for the view and told, in order"
    )]
    fn present(
        &mut self,
        scene: &Scene,
        frame: i64,
        snapshot: Option<FrameSnapshot>,
    ) -> Result<Option<Arc<FrameSnapshot>>, Fault> {
        // What the frame where playback stopped is asked to give back to the render cache: of
        // this frame alone.
        let asking = self.cache.take_asking();
        // And the canvas that it is drawn from, where it is drawn from its span.
        let canvas = self.cache.take_span();
        let gpu = self
            .graphics
            .gpu()
            .map_err(|error| drawing(&error.to_string()))?;
        if self
            .compositor
            .as_ref()
            .is_none_or(|compositor| !Arc::ptr_eq(compositor.gpu(), &gpu))
        {
            self.current = None;
            self.targets.clear();
            let mut compositor = Compositor::new(Arc::clone(&gpu));
            // A frame is not held up by the shaders of a grade whose shape changed: it is drawn
            // with the grade as it was until they are made (the monitor looks, COMPILED_POLL).
            compositor.compile_in_background(|| {});
            self.compositor = Some(compositor);
        }
        self.targets
            .retain(|target| target.size() == (scene.width, scene.height));
        let free = self
            .targets
            .iter()
            .find(|target| {
                Arc::strong_count(target) == 1 && Arc::strong_count(target.texture()) == 1
            })
            .cloned();
        let target = if let Some(target) = free {
            target
        } else {
            let target = Arc::new(
                Target::preview(&gpu, scene.width, scene.height)
                    .map_err(|error| drawing(&error.to_string()))?,
            );
            self.targets.push(Arc::clone(&target));
            target
        };
        let _turn = self.graphics.draw_turn(true);
        let compositor = self.compositor.as_mut().expect("made above");
        if let Some(asking) = &asking {
            compositor.read_back(clavilux_compose::ReadBack {
                layers: asking.layers(),
                canvas: asking.canvas(),
            });
        }
        if let Some(canvas) = canvas {
            compositor.put_canvas(canvas);
        }
        compositor
            .render(scene, &target)
            .map_err(|error| drawing(&error.to_string()))?;
        let flow_error = compositor.flow_failure().map(str::to_owned);
        if self.status.flow_error != flow_error {
            if let Some(error) = &flow_error {
                crate::log::log("preview_flow_failure", &json!({"message":error}));
            }
            self.status.flow_error = flow_error;
        }
        // Copied off the card by the writer of the cache, which this thread does not wait for.
        if let Some(asking) = &asking {
            let provisional = compositor.is_provisional();
            self.cache.give(asking, compositor.readings(), provisional);
        }
        // What the viewer shows: the frame, or the frame compared with a reference. The Fusion
        // view is shown as it is, compared with nothing.
        let fused = snapshot.as_ref().is_some_and(|snapshot| snapshot.fusion);
        let shown = if fused {
            Arc::clone(&target)
        } else {
            self.compare
                .show(&gpu, compositor, &target)
                .map_err(|error| drawing(&error))?
                .unwrap_or_else(|| Arc::clone(&target))
        };
        // A frame drawn aside is handed to no view.
        let attached = if self.aside {
            None
        } else {
            let slot = lock(&self.view);
            slot.as_ref()
                .map(|view| (view.instance, view.presentation()))
        };
        // Viewer LUT is composed before the final readiness is frozen. No ViewSlot is held
        // during this GPU work, and no registry guard spans any view operation.
        let viewed = if attached.is_some() && self.status.viewer_lut {
            Some(
                self.grading
                    .viewed(compositor, &shown)
                    .map_err(|error| drawing(&error))?,
            )
        } else {
            attached.as_ref().map(|_| Arc::clone(&shown))
        };
        // The words of a LUT that cannot be read, over the picture of the view alone (p. 3413).
        let viewed = match (viewed, crate::notice::words(&self.status.missing_luts)) {
            (Some(viewed), Some(words)) => Some(self.grading.noticed(
                &viewed,
                &words,
                crate::notice::white(self.output.as_ref()),
            )),
            (viewed, _) => viewed,
        };
        let snapshot = snapshot.map(|mut snapshot| {
            snapshot.ready &=
                !compositor.is_provisional() && self.grading.colour_matches(&snapshot.project);
            snapshot.comparison = self
                .compare
                .snapshot(&shown, Some((&snapshot.project, snapshot.timeline, frame)));
            if let Some(selection) = &self.window.selection {
                let coverage = self.compare.coverage(&shown);
                snapshot.overlay = selection.overlay(&snapshot, coverage);
                if snapshot.overlay.is_some() {
                    snapshot.selection = Some(Arc::clone(selection));
                }
            }
            Arc::new(snapshot)
        });
        if let (Some((instance, _)), Some(viewed)) = (attached, viewed) {
            self.submit_frame(instance, &viewed, &gpu, snapshot.as_ref())?;
        }
        let measured = if crate::compare::SCOPES_SEE_COMPARISON {
            &shown
        } else {
            &target
        };
        if !self.aside && !self.held.load(Ordering::SeqCst) {
            self.scopes.shown(
                Monitor::Timeline,
                Shown::Target {
                    gpu,
                    target: Arc::clone(measured),
                    frame,
                },
            );
        }
        self.current = Some(shown);
        Ok(snapshot)
    }

    /// Register before submitting, releasing each short guard before taking another. A view
    /// replacement during composition/submission cannot receive another instance's tag.
    fn submit_frame(
        &self,
        instance: u64,
        target: &Target,
        gpu: &Arc<clavilux_compose::Gpu>,
        snapshot: Option<&Arc<FrameSnapshot>>,
    ) -> Result<(), Fault> {
        let presentation = {
            let slot = lock(&self.view);
            let Some(view) = slot.as_ref().filter(|view| view.instance == instance) else {
                return Ok(());
            };
            view.presentation()
        };
        self.frames
            .observe(Monitor::Timeline, instance, presentation);
        let tag = snapshot.and_then(|snapshot| {
            self.frames
                .register(Monitor::Timeline, instance, Arc::clone(snapshot))
        });
        let result = {
            let slot = lock(&self.view);
            // Nothing is handed to a view that shows a photo in place of the timeline.
            let held = self.held.load(Ordering::SeqCst);
            slot.as_ref()
                .filter(|view| view.instance == instance && !held)
                .map(|view| match tag {
                    Some(tag) => view.present_texture_overlay(
                        Arc::clone(target.texture()),
                        Arc::clone(gpu),
                        tag,
                        snapshot.and_then(|s| s.overlay.clone()),
                    ),
                    None => view.present_texture(Arc::clone(target.texture()), Arc::clone(gpu)),
                })
        };
        if !matches!(result, Some(Ok(()))) {
            if let Some(tag) = tag {
                self.frames.discard(Monitor::Timeline, instance, tag);
            }
        }
        if let Some(Err(error)) = result {
            if error == clavilux_view::ViewError::Gone {
                self.frames.gone(Monitor::Timeline, instance);
            }
            return Err(drawing(&error.to_string()));
        }
        Ok(())
    }

    fn error(message: &str) {
        log(
            "transport_error",
            &json!({"monitor":"timeline", "message":message}),
        );
    }
}

/// What of the facts of media playback depends on: all but the layout and the streams of its
/// sound, which tell the channels of the file to whoever shows them (Clip Attributes), and which
/// the engine reads later of an older project (T3c) without changing what is seen or heard.
type Played<'m> = (
    &'m Time,
    Option<&'m VideoFacts>,
    Option<(u32, u16, &'m str)>,
);

fn played(facts: &Facts) -> Played<'_> {
    (
        &facts.duration,
        facts.video.as_ref(),
        facts
            .audio
            .as_ref()
            .map(|audio| (audio.rate, audio.channels, audio.codec.as_str())),
    )
}

/// The layers of a frame as their grades are given them ([`Worker::grade`]): the clip of each,
/// the media and the source frame that it shows, and its stabilize matrix.
type Layered<'a> = (
    &'a [String],
    &'a [Option<(clavilux_model::Id, i64)>],
    &'a [Option<clavilux_model::stabilize::Matrix>],
);

/// What of media its picture depends on: its file, what it is and holds, its proxy, and its
/// Super Scale with the file that Super Scale made of it (video spec §10.4).
type Seen<'m> = (
    &'m str,
    &'m Identity,
    Played<'m>,
    Option<&'m Proxy>,
    Option<&'m clavilux_model::super_scale::SuperScale>,
    Option<&'m clavilux_model::super_scale::Scaled>,
    Option<&'m clavilux_model::raw::CameraRaw>,
);

/// What of media the picture of a timeline depends on: its file, what it is and holds, and its
/// proxy; and its Super Scale and the file that it made, read in place of its own where it is
/// current (video spec §10.4), so that a file recorded by the job is read at once.
fn seen(media: &Media) -> Seen<'_> {
    (
        &media.path,
        &media.identity,
        played(&media.facts),
        media.proxy.as_ref(),
        media.ai.super_scale.as_ref(),
        media.ai.scaled.as_ref(),
        media.raw.as_ref(),
    )
}

/// What of media the sound depends on, which is always read from the file itself.
fn heard(media: &Media) -> (&str, &Identity, Played<'_>) {
    (&media.path, &media.identity, played(&media.facts))
}

fn media_of<'p>(project: &'p Project, id: &str) -> Option<&'p Media> {
    project
        .media
        .iter()
        .find(|media| media.id == id)
        .map(|media| &**media)
}

/// How many tracks of picture of a timeline use each media: how many decoders of it the
/// track readers may want at once.
pub(crate) fn demand(
    project: &Project,
    timeline: &clavilux_model::Timeline,
) -> BTreeMap<String, usize> {
    let mut demand = BTreeMap::new();
    for track in &timeline.tracks {
        if track.kind != TrackKind::Video || !track.enabled {
            continue;
        }
        let mut used: BTreeSet<&str> = track
            .clips
            .iter()
            .filter(|clip| clip.enabled)
            .filter_map(|clip| clip.media().map(String::as_str))
            .filter(|media| media_of(project, media).is_some())
            .collect();
        // And the media under its clips cut from a track of another timeline, which the
        // reader of this track reads too (`ahead::want_all`).
        for clip in track.clips.iter().filter(|clip| clip.enabled) {
            media_inside(project, clip, 0, &mut used);
        }
        for media in used {
            *demand.entry(media.to_owned()).or_insert(0) += 1;
        }
    }
    demand
}

/// The media of the clips that `clip` shows, where it is cut from a track of another timeline
/// of `project` ([`resolve::Nested`]), and of those that such clips show in their turn, as deep
/// as they are drawn ([`clavilux_model::footage::DEEPEST`]), into `into`.
fn media_inside<'p>(project: &'p Project, clip: &Clip, depth: u8, into: &mut BTreeSet<&'p str>) {
    let Some((timeline, track)) = clip.nested() else {
        return;
    };
    if depth >= clavilux_model::footage::DEEPEST {
        return;
    }
    let tracks = project
        .timelines
        .iter()
        .filter(|t| t.id == *timeline)
        .flat_map(|t| &t.tracks);
    let named = tracks.filter(|r| r.id == *track && r.kind == TrackKind::Video && r.enabled);
    for inner in named.flat_map(|r| &r.clips).filter(|c| c.enabled) {
        match inner.media() {
            Some(media) if media_of(project, media).is_some() => {
                into.insert(media.as_str());
            }
            _ => media_inside(project, inner, depth + 1, into),
        }
    }
}

/// Whether a timeline shows the same pictures in `after` as it did in `before`: the same
/// size and rate, tracks of picture (but for the grades and the compositions of their clips),
/// and media (with its proxies) under them, and the same Super Scale of output of the project,
/// which decides which file of media is read (video spec §10.4). Subtitles, sound, grades and
/// compositions are not pictures that are read ahead: a composition is drawn of the pictures of
/// its clip, and changes no place in the media that is read.
fn same_picture(
    before: &Project,
    was: &clavilux_model::Timeline,
    after: &Project,
    now: &clavilux_model::Timeline,
) -> bool {
    // A track of `was` and the track of `now` that it is compared with, or a clip of each,
    // that are one allocation shared by the two projects (`Shared::ptr_eq`, P7) are the same
    // and are not looked into: `same_tracks_of_picture` and `same_track_of_picture` say so.
    (was.width, was.height, was.rate) == (now.width, now.height, now.rate)
        && before.raw == after.raw
        && before.ai.output_super_scale == after.ai.output_super_scale
        && same_tracks_of_picture(was, now)
        && demand(after, now)
            .keys()
            .all(|id| media_of(before, id).map(seen) == media_of(after, id).map(seen))
        && same_auto_scale(before, after, now)
        && same_inside(before, after, now)
}

/// Auto depends on every timeline that uses the media, including ones outside this timeline's
/// nested sources. A changed effective factor must redraw a paused monitor and discard its
/// old source frames, just as a changed setting on the media does.
fn same_auto_scale(before: &Project, after: &Project, now: &clavilux_model::Timeline) -> bool {
    if !after
        .ai
        .output_super_scale
        .as_ref()
        .is_some_and(|output| output.mode == clavilux_model::super_scale::OutputScale::Auto)
    {
        return true;
    }
    let was = clavilux_model::super_scale::in_force_all(before);
    let is = clavilux_model::super_scale::in_force_all(after);
    demand(after, now)
        .keys()
        .all(|id| was.get(id) == is.get(id))
}

/// Whether each timeline that a clip of `now` is cut from a track of ([`resolve::Nested`]),
/// and each that a clip of those is cut from in its turn, as deep as such a clip is drawn
/// ([`clavilux_model::footage::DEEPEST`]), is in `after` as it was in `before`, the whole of
/// it, with the media of its clips: a change of any is drawn anew, its grades too, and is heard
/// anew (`same_sound`), the channels of its clips too.
fn same_inside(before: &Project, after: &Project, now: &clavilux_model::Timeline) -> bool {
    fn cut_from(timeline: &clavilux_model::Timeline) -> Vec<String> {
        let clips = timeline.tracks.iter().flat_map(|track| &track.clips);
        clips
            .filter_map(|clip| clip.nested().map(|(other, _)| other.clone()))
            .collect()
    }
    let mut ahead = cut_from(now);
    let mut visited: BTreeSet<String> = BTreeSet::new();
    for _ in 0..clavilux_model::footage::DEEPEST {
        let mut next = Vec::new();
        for id in ahead {
            if !visited.insert(id.clone()) {
                continue;
            }
            let was = before.timelines.iter().find(|t| t.id == id);
            let is = after.timelines.iter().find(|t| t.id == id);
            let (Some(was), Some(is)) = (was, is) else {
                if was.is_some() != is.is_some() {
                    return false;
                }
                continue;
            };
            let media = is.tracks.iter().flat_map(|track| &track.clips);
            let same_media = media
                .filter_map(|clip| clip.media())
                .all(|id| media_of(before, id).map(seen) == media_of(after, id).map(seen));
            if was != is || !same_media {
                return false;
            }
            next.extend(cut_from(is));
        }
        if next.is_empty() {
            break;
        }
        ahead = next;
    }
    true
}

/// Whether the tracks of picture of `was` are those of `now`, but for the grades, the groups
/// and the compositions of their clips. They are compared where they lie, a track at a time and
/// on it a clip at a time, to the first that differs: nothing is copied but a clip that has
/// changed ([`same_clip_of_picture`]).
fn same_tracks_of_picture(was: &clavilux_model::Timeline, now: &clavilux_model::Timeline) -> bool {
    fn of_picture(timeline: &clavilux_model::Timeline) -> Vec<&clavilux_model::Shared<Track>> {
        timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
            .collect()
    }
    let (were, are) = (of_picture(was), of_picture(now));
    // A track that the two projects share is the same, and is not looked into.
    were.len() == are.len()
        && were.iter().zip(&are).all(|(was, now)| {
            clavilux_model::Shared::ptr_eq(was, now) || same_track_of_picture(was, now)
        })
}

/// Whether two tracks are the same but for the grades, the groups and the compositions of their
/// clips.
fn same_track_of_picture(was: &Track, now: &Track) -> bool {
    // Every field of a track is named here, so that one added to the model is not left out
    // unseen: it is compared with the others, or it is said why not.
    let Track {
        id,
        kind,
        name,
        color,
        enabled,
        locked,
        clips,
        transitions,
        language,
        cues,
        audio,
        // The style of the subtitles of a track of subtitles changes how they are drawn.
        caption_style,
        // The category of a track of sound is of its sound.
        category: _,
    } = was;
    let rest = (
        id,
        kind,
        name,
        color,
        enabled,
        locked,
        transitions,
        language,
        cues,
        audio,
        caption_style,
    );
    let other = (
        &now.id,
        &now.kind,
        &now.name,
        &now.color,
        &now.enabled,
        &now.locked,
        &now.transitions,
        &now.language,
        &now.cues,
        &now.audio,
        &now.caption_style,
    );
    rest == other
        && clips.len() == now.clips.len()
        && clips.iter().zip(&now.clips).all(|(was, now)| {
            clavilux_model::Shared::ptr_eq(was, now) || same_clip_of_picture(was, now)
        })
}

/// Whether two clips are the same but for their grade, their group and their composition.
fn same_clip_of_picture(was: &Clip, now: &Clip) -> bool {
    // A clip that has not changed at all, as nearly every clip of a track has not, is seen to
    // be the same where it lies.
    if was == now {
        return true;
    }
    // One that has changed is compared as every clip was: a copy of each without the three.
    let bare = |clip: &Clip| {
        let mut clip = clip.clone();
        clip.grade = Grade::default();
        clip.group = None;
        clip.fusion = None;
        clip
    };
    bare(was) == bare(now)
}

/// Whether colour management makes of `after` what it made of `before`
/// ([`crate::managed::Key`]). It is made of the settings of colour and of the media of a
/// project alone: where those are the same it is the same, and nothing is made to tell so.
fn same_colour(before: &Project, after: &Project) -> bool {
    (before.color == after.color && before.media == after.media)
        || crate::managed::Key::of(before) == crate::managed::Key::of(after)
}

/// Whether a timeline is graded the same in `after` as in `before`: its grade, and the grades
/// of each clip of its tracks of picture and of the group that the clip is in. And whether
/// each clip has the same composition, which is drawn, as a grade is, of the pictures that
/// are read for the clip whatever it is: the frame is drawn again, and nothing is read anew.
fn same_grades(
    before: &Project,
    was: &clavilux_model::Timeline,
    after: &Project,
    now: &clavilux_model::Timeline,
) -> bool {
    fn grades<'p>(project: &'p Project, timeline: &'p clavilux_model::Timeline) -> GradesOf<'p> {
        let clips = timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
            .flat_map(|track| &track.clips)
            .map(|clip| {
                let group = clip
                    .group
                    .as_ref()
                    .and_then(|id| project.groups.iter().find(|group| group.id == *id))
                    .map(|group| (&group.pre, &group.post));
                (clip.id.as_str(), &clip.grade, group, clip.fusion.as_ref())
            })
            .collect();
        (&timeline.grade, clips)
    }
    // Where the groups are the same and each track of picture is one that the two projects
    // share, every clip is, and so its grade, its group and its composition: nothing is looked
    // into but the grade of the timeline.
    let of_picture = |timeline: &clavilux_model::Timeline| {
        timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Video)
            .map(clavilux_model::Shared::as_ptr)
            .collect::<Vec<_>>()
    };
    if before.groups == after.groups && of_picture(was) == of_picture(now) {
        return was.grade == now.grade;
    }
    grades(before, was) == grades(after, now)
}

/// The grade of a timeline, and of each clip of its tracks of picture with the pre-clip and
/// post-clip grades of its group, and its composition.
type GradesOf<'p> = (
    &'p Grade,
    Vec<(
        &'p str,
        &'p Grade,
        Option<(&'p Grade, &'p Grade)>,
        Option<&'p clavilux_model::fusion::Composition>,
    )>,
);

/// Whether a timeline sounds the same in `after` as in `before` from sample `from` to its end:
/// the same pieces of the same clips, of the same media, at the same rates and length, mixed the
/// same ([`same_clips`], [`same_mixing`]).
fn same_sound(
    before: &Project,
    was: &clavilux_model::Timeline,
    after: &Project,
    now: &clavilux_model::Timeline,
    from: i64,
) -> bool {
    same_mixing(was, now) && same_clips(before, was, after, now, from)
}

/// Whether the clips of a timeline sound the same in `after` as in `before` from sample `from`
/// to its end: the same pieces of the same clips, of the same media, at the same rates and
/// length, through the same equalizers, effects and pitch. Only then may a graph of the old
/// project play on, its settings changed (T5, `sound.rs`).
pub(super) fn same_clips(
    before: &Project,
    was: &clavilux_model::Timeline,
    after: &Project,
    now: &clavilux_model::Timeline,
    from: i64,
) -> bool {
    if (was.rate, was.sample_rate) != (now.rate, now.sample_rate)
        || resolve::duration(was) != resolve::duration(now)
        || !same_chains(was, now)
        || !same_inside(before, after, now)
    {
        return false;
    }
    let end = resolve::samples_at(resolve::duration(now), now.rate, now.sample_rate);
    // Every track that is on: a muted one is not heard, but it may drive a sidechain.
    let pieces = resolve::sources_between(now, after, from, end);
    if pieces != resolve::sources_between(was, before, from, end) {
        return false;
    }
    // The clips and the media of the pieces, found in one pass over those of each timeline and
    // of each project, and not in one pass for each piece.
    let clips: BTreeSet<&str> = pieces.iter().map(|piece| piece.clip.as_str()).collect();
    let media: BTreeSet<&str> = pieces.iter().map(|piece| piece.media.as_str()).collect();
    let (clips_were, clips_are) = (clips_among(was, &clips), clips_among(now, &clips));
    let (media_was, media_is) = (media_among(before, &media), media_among(after, &media));
    pieces.iter().all(|piece| {
        let (clip, media) = (piece.clip.as_str(), piece.media.as_str());
        media_was.get(media).copied().map(heard) == media_is.get(media).copied().map(heard)
            && clips_were.get(clip).map(|each| &each.channels)
                == clips_are.get(clip).map(|each| &each.channels)
    })
}

/// The clip of each id of `wanted` on a timeline: the first clip of that id in the order of the
/// tracks, as a search of the timeline for the id finds it.
fn clips_among<'t>(
    timeline: &'t clavilux_model::Timeline,
    wanted: &BTreeSet<&str>,
) -> BTreeMap<&'t str, &'t Clip> {
    let mut found = BTreeMap::new();
    for clip in timeline.tracks.iter().flat_map(|track| &track.clips) {
        if wanted.contains(clip.id.as_str()) {
            found.entry(clip.id.as_str()).or_insert(&**clip);
        }
    }
    found
}

/// The media of each id of `wanted` in a project: the first of that id, as [`media_of`] finds
/// it.
fn media_among<'p>(project: &'p Project, wanted: &BTreeSet<&str>) -> BTreeMap<&'p str, &'p Media> {
    let mut found = BTreeMap::new();
    for media in &project.media {
        if wanted.contains(media.id.as_str()) {
            found.entry(media.id.as_str()).or_insert(&**media);
        }
    }
    found
}

/// Whether the graph of the sound (T4b) mixes the clips of `was` as those of `now`: the same
/// tracks of sound with the same strips, formats, mutes, solos and lanes, the same buses and
/// VCAs, and the same bus monitored. While the sound plays, the graph takes a change of them as
/// it plays, or another graph is swapped in (T5, `sound.rs`); this tells whether there is any.
fn same_mixing(was: &clavilux_model::Timeline, now: &clavilux_model::Timeline) -> bool {
    fn mixing(
        timeline: &clavilux_model::Timeline,
    ) -> impl Iterator<Item = (&str, bool, &clavilux_model::TrackAudio)> {
        timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Audio)
            .map(|track| (track.id.as_str(), track.enabled, &track.audio))
    }
    mixing(was).eq(mixing(now))
        && was.buses == now.buses
        && was.vcas == now.vcas
        && was.audio.monitor == now.audio.monitor
}

/// The chain of a clip of sound besides its gain, pan and fades ([`same_chains`]): its id,
/// equalizer, effects and pitch, and its sound by models (video spec §15.1).
type Chain<'t> = (
    &'t str,
    &'t clavilux_model::Equalizer,
    &'t [clavilux_model::Insert],
    bool,
    &'t clavilux_model::ClipPitch,
    Option<&'t clavilux_model::audio::sound_ai::SoundAi>,
);

/// Whether the chain of each clip of sound does the same besides its gain, pan and fades: its
/// equalizer, effects and pitch, and its sound by models, whose stems the mixer reads (video
/// spec §15.1): a change of it plays a new graph.
fn same_chains(was: &clavilux_model::Timeline, now: &clavilux_model::Timeline) -> bool {
    fn chains(timeline: &clavilux_model::Timeline) -> impl Iterator<Item = Chain<'_>> {
        timeline
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Audio)
            .flat_map(|track| &track.clips)
            .map(|clip| {
                (
                    clip.id.as_str(),
                    &clip.eq,
                    clip.effects.as_slice(),
                    clip.pitch_correction,
                    &clip.pitch,
                    clip.ai.sound.as_ref(),
                )
            })
    }
    chains(was).eq(chains(now))
}

fn drawing(message: &str) -> Fault {
    Fault::new(rpc::TRANSPORT_FAILED, message).with_data(json!({"reason":"draw"}))
}

#[cfg(test)]
mod cached;
#[cfg(test)]
mod captioned;
#[cfg(test)]
mod colour;
#[cfg(test)]
mod fused;
#[cfg(test)]
mod grades;
#[cfg(test)]
mod made;
#[cfg(test)]
mod rendered;
#[cfg(test)]
mod spanned;

#[cfg(test)]
mod tests {
    use super::*;
    use clavilux_compose::Transform;
    use clavilux_model::Rgba;

    #[test]
    fn an_older_selection_or_clear_cannot_replace_a_newer_worker_selection() {
        let mut worker = worker();
        worker.apply(Command::Window(crate::window::Update {
            sequence: 10,
            selection: None,
        }));
        let selection = Arc::new(crate::window::Selection {
            monitor: Monitor::Timeline,
            revision: 0,
            timeline: "t1".into(),
            photo: None,
            target: clavilux_model::grade::Target::Timeline {
                timeline: "t1".into(),
            },
            clip: None,
            node: "n1".into(),
            selected: None,
            visible: true,
            outline: true,
            tool: crate::window::Tool::Window,
            binding: 9,
            chosen: None,
            band: None,
        });
        worker.apply(Command::Window(crate::window::Update {
            sequence: 9,
            selection: Some(selection.clone()),
        }));
        assert!(worker.window.selection.is_none());
        worker.apply(Command::Window(crate::window::Update {
            sequence: 11,
            selection: Some(selection),
        }));
        worker.apply(Command::Window(crate::window::Update {
            sequence: 10,
            selection: None,
        }));
        assert_eq!(worker.window.selection.as_ref().unwrap().binding, 9);
        assert_eq!(worker.window.sequence, 11);
    }

    fn worker() -> Worker {
        let (_, inbox) = mpsc::channel();
        Worker {
            inbox,
            shared: Arc::default(),
            notify: Arc::new(|_| {}),
            view: Arc::default(),
            frames: Registry::default(),
            revision: 0,
            window: crate::window::Update::default(),
            frozen: 0,
            graphics: Graphics::new(),
            sources: Sources::new(Hardware::Off, Arc::new(|_, _| {})),
            grading: Grading::new(LutPlaces::with_library(std::path::Path::new("."), vec![])),
            scopes: Scopes::new(true, Graphics::new()),
            output: None,
            compare: Comparison::new(),
            status: Status::default(),
            project: None,
            timeline: None,
            indexed: RefCell::new(None),
            generation: 0,
            readers: BTreeMap::new(),
            reader_budget: 0,
            previous: BTreeMap::new(),
            compositor: None,
            targets: Vec::new(),
            current: None,
            refused: None,
            aside: false,
            held: Arc::default(),
            clock: None,
            sound: SoundSlot::new(crate::audio::Kind::Null),
            playback: super::super::sound::Playback::new(),
            automation: super::super::record::Automation::default(),
            joining: None,
            sound_late: false,
            underruns_before: 0,
            mixed_from: None,
            scrub_until: None,
            speed_change: None,
            heard: Cell::new(0),
            fine: None,
            epoch: Instant::now(),
            settle: None,
            told: None,
            cache: super::super::cache::Side::default(),
            multicam: super::super::multicam::Grid::new(Arc::new(|_, _| {})),
            stand_ins: StandIns::default(),
        }
    }

    #[test]
    fn the_monitor_keeps_the_very_project_that_it_is_given_and_each_goes_on_as_it_was() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let first = Arc::new(Project::sample());
        worker.replace(0, Arc::clone(&first));
        // The pointer that it was given, and no copy of the project behind it.
        assert!(Arc::ptr_eq(worker.project.as_ref().unwrap(), &first));
        // The next revision is another project: the monitor goes on to it, and whoever holds
        // the one before still sees it as it was.
        let mut moved = Project::sample();
        moved.timelines[0].tracks[0].clips[0].start = 10;
        let second = Arc::new(moved);
        worker.replace(1, Arc::clone(&second));
        assert!(Arc::ptr_eq(worker.project.as_ref().unwrap(), &second));
        assert_eq!(*first, Project::sample());
        assert_eq!(second.timelines[0].tracks[0].clips[0].start, 10);
    }

    fn filled(rgba: [u8; 4]) -> Scene {
        Scene {
            width: 64,
            height: 36,
            layers: vec![SceneLayer {
                source: LayerSource::color(Rgba(rgba)),
                transform: Transform::NONE,
                opacity: 1.0,
                color: LayerColor::default(),
                crop: clavilux_compose::Crop::NONE,
                composite: clavilux_compose::Composite::Normal,
            }],
            ..Scene::default()
        }
    }

    fn proxied(mut project: Project) -> Project {
        project.media[0].proxy = Some(Proxy {
            path: "C:/project/cache/proxies/m1-000000000000.mov".into(),
            width: 960,
            height: 540,
            codec: "prores".into(),
            digest_of_source: "0".repeat(64),
        });
        project
    }

    #[test]
    fn a_change_of_a_composition_is_drawn_and_keeps_what_was_read_ahead() {
        use clavilux_model::fusion::{Composition, Kind, Node};
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        assert!(worker.replace(0, Arc::new(project.clone())));
        let read_ahead = worker.generation;
        // A clip is given a composition: the frame is to be drawn again, of the pictures that
        // were read, since a composition changes no place in the media.
        let mut composed = project.clone();
        composed.timelines[0].tracks[0].clips[0].fusion = Some(Composition::default());
        assert!(worker.replace(0, Arc::new(composed.clone())));
        assert_eq!(worker.generation, read_ahead);
        // And so for a node more in it.
        let mut another = composed.clone();
        let composition = another.timelines[0].tracks[0].clips[0].fusion.as_mut();
        composition
            .unwrap()
            .nodes
            .push(Node::new("bg", Kind::Background));
        assert!(worker.replace(0, Arc::new(another.clone())));
        assert_eq!(worker.generation, read_ahead);
        // The same composition again changes nothing.
        assert!(!worker.replace(0, Arc::new(another)));
        assert_eq!(worker.generation, read_ahead);
    }

    #[test]
    fn a_change_of_the_mode_of_the_render_cache_is_drawn_and_keeps_what_was_read_ahead() {
        // The mode decides whether a clip of Optical Flow is drawn through an intermediate
        // picture of its source (RC16): the frame is to be drawn again, of the pictures that
        // were read, since the route changes no place in the media.
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let mut project = Project::sample();
        project.timelines[0].tracks[0].clips[0].retime_process =
            clavilux_model::retime::RetimeProcess::OpticalFlow;
        assert!(worker.replace(0, Arc::new(project.clone())));
        let read_ahead = worker.generation;
        let mut off = project;
        off.cache.mode = clavilux_model::render_cache::CacheMode::Off;
        assert!(worker.replace(0, Arc::new(off.clone())));
        assert_eq!(worker.generation, read_ahead);
        // The same settings again change nothing.
        assert!(!worker.replace(0, Arc::new(off)));
        assert_eq!(worker.generation, read_ahead);
    }

    #[test]
    fn a_change_that_the_timeline_does_not_show_keeps_what_was_read_ahead() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        assert!(worker.replace(0, Arc::new(project.clone())));
        let read_ahead = worker.generation;
        // Another timeline and the name of media change nothing that t1 shows.
        let mut other = project.clone();
        let mut second = other.timelines[0].clone();
        second.id = "t2".into();
        other.timelines.push(second);
        other.media[0].name = "Renamed".into();
        assert!(!worker.replace(0, Arc::new(other.clone())));
        assert_eq!(worker.generation, read_ahead);
        // Nor do the streams of the sound of the media, read by the engine of an older project
        // (T3c): neither the picture nor the sound is read anew.
        let mut streams = other.clone();
        let audio = streams.media[0].facts.audio.as_mut().unwrap();
        audio.layout = Some("stereo".into());
        audio.streams = Some(vec![clavilux_model::AudioStream {
            index: 1,
            channels: 2,
            layout: Some("stereo".into()),
        }]);
        assert!(!worker.replace(0, Arc::new(streams)));
        assert_eq!(worker.generation, read_ahead);
        // What is heard only keeps the pictures that were read.
        let mut louder = other.clone();
        louder.timelines[0].tracks[1].clips[0].gain_db = (-3.0).into();
        assert!(worker.replace(0, Arc::new(louder.clone())));
        assert_eq!(worker.generation, read_ahead);
        // A proxy of the media under the picture changes what is read.
        assert!(worker.replace(0, Arc::new(proxied(louder.clone()))));
        assert_eq!(worker.generation, read_ahead + 1);
        let mut moved = proxied(louder);
        moved.timelines[0].tracks[0].clips[0].transform.x = 0.25.into();
        assert!(worker.replace(0, Arc::new(moved)));
        assert_eq!(worker.generation, read_ahead + 2);
    }

    #[test]
    fn sound_starts_again_for_a_change_of_how_it_is_mixed() {
        let before = Project::sample();
        let check = |after: &Project, from: i64| {
            same_sound(
                &before,
                &before.timelines[0],
                after,
                &after.timelines[0],
                from,
            )
        };
        // The graph (T4b) mixes by the strips, the buses and the VCAs: a fader moved, a bus
        // added or the monitor changed is heard, until T5 hears them without starting again.
        let mut moved = before.clone();
        moved.timelines[0].tracks[1].audio.strip.fader_db = -6.0;
        assert!(!check(&moved, 0));
        let mut bus = before.clone();
        bus.timelines[0].buses[0].strip.fader_db = -6.0;
        assert!(!check(&bus, 0));
        let mut monitor = before.clone();
        monitor.timelines[0].audio.monitor = None;
        assert!(!check(&monitor, 0));
        // The streams of the sound of media read later (T3c) are not heard: they are the same.
        let mut streams = before.clone();
        let audio = streams.media[0].facts.audio.as_mut().unwrap();
        audio.layout = Some("stereo".into());
        audio.streams = Some(vec![]);
        assert!(check(&streams, 0));
        // But other facts of the sound are.
        let mut rate = before.clone();
        rate.media[0].facts.audio.as_mut().unwrap().rate = 44100;
        assert!(!check(&rate, 0));
        // The equalizer and the effects of a clip are heard too.
        let mut equalized = before.clone();
        equalized.timelines[0].tracks[1].clips[0].eq.on = true;
        assert!(!check(&equalized, 0));
        let mut affected = before.clone();
        affected.timelines[0].tracks[1].clips[0]
            .effects
            .push(clavilux_model::Insert {
                id: String::new(),
                on: true,
                effect: clavilux_model::Effect::Gain(clavilux_model::audio::fx::GainFx {
                    gain_db: 3.0,
                }),
            });
        assert!(!check(&affected, 0));
        // A muted track is not heard, but it may drive a sidechain: its clips count.
        let mut muted = before.clone();
        muted.timelines[0].tracks[1].audio.mute = true;
        let mut quieter_muted = muted.clone();
        quieter_muted.timelines[0].tracks[1].clips[0].gain_db = (-6.0).into();
        assert!(!same_sound(
            &muted,
            &muted.timelines[0],
            &quieter_muted,
            &quieter_muted.timelines[0],
            0,
        ));
    }

    #[test]
    fn playback_starts_at_the_requested_sample_even_after_a_setup_delay() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        let rate = project.timelines[0].rate;
        worker.replace(0, Arc::new(project));
        // Frame 50 at 25 fps is sample 96,000. A 125 µs delay used to skip six samples.
        let clock = Clock::starting(50, 1, rate, worker.now() - 125_000);
        worker.begin_playback(clock);
        assert_eq!(worker.status.sound, Sound::On);
        assert_eq!(worker.mixed_from, Some((96_000, 48_000)));
        worker.pause();
    }

    #[test]
    fn a_change_of_what_is_heard_while_it_plays_never_starts_the_sound_again() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        worker.replace(0, Arc::new(project.clone()));
        let rate = project.timelines[0].rate;
        worker.clock = Some(Clock::starting(0, 1, rate, worker.now()));
        worker.status.playing = true;
        worker.restart_sound();
        assert_eq!(worker.status.sound, Sound::On);
        let session = worker.sound.working().unwrap().session();
        let mut changed = project.clone();
        let edits: [fn(&mut Project); 5] = [
            |p| p.timelines[0].tracks[1].audio.strip.fader_db = -6.0,
            |p| p.timelines[0].tracks[1].clips[0].gain_db = (-3.0).into(),
            |p| p.timelines[0].tracks[1].audio.strip.eq.on = true,
            |p| p.timelines[0].tracks[1].clips[0].fade_in = 10,
            |p| p.timelines[0].tracks[1].audio.mute = true,
        ];
        for edit in edits {
            edit(&mut changed);
            worker.replace(0, Arc::new(changed.clone()));
            worker.check_sound();
            assert_eq!(worker.status.sound, Sound::On);
            assert_eq!(worker.sound.working().unwrap().session(), session);
        }
        // Only another rate of the sound of the timeline starts it again.
        changed.timelines[0].sample_rate = 44_100;
        worker.replace(0, Arc::new(changed));
        assert_eq!(worker.status.sound, Sound::On);
        assert_eq!(worker.sound.working().unwrap().session(), session + 1);
        worker.pause();
        assert!(!worker.playback.playing());
    }

    #[test]
    fn a_pass_recorded_at_speed_1_ends_where_the_speed_changes() {
        use super::super::record::Order;
        use clavilux_audio::graph::Owner;
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let mut project = Project::sample();
        project.timelines[0].audio.record.touch = clavilux_model::audio::Touch::Latch;
        worker.replace(0, Arc::new(project.clone()));
        let written: Arc<Mutex<Vec<clavilux_model::Edit>>> = Arc::default();
        worker.automate(Order::Hook(Arc::new({
            let written = Arc::clone(&written);
            move |commit: super::super::record::Commit| lock(&written).push(commit.edit)
        })));
        let (reply, _answer) = oneshot::channel();
        worker.automate(Order::Record {
            timeline: "t1".into(),
            on: true,
            glide: None,
            by: crate::session::Kind::Desktop,
            reply,
        });
        let rate = project.timelines[0].rate;
        worker.clock = Some(Clock::starting(0, 1, rate, worker.now()));
        worker.status.playing = true;
        worker.restart_sound();
        assert_eq!(worker.status.sound, Sound::On);
        let deadline = Instant::now() + Duration::from_secs(60);
        while worker.heard_sample().unwrap_or(0) < 4_800 {
            worker.check_sound();
            assert!(Instant::now() < deadline, "nothing heard");
            std::thread::sleep(Duration::from_millis(5));
        }
        worker.automate(Order::Touch {
            timeline: "t1".into(),
            owner: Owner::Track("A1".into()),
            path: "fader_db".into(),
            value: -6.0,
            touching: true,
            when: Instant::now(),
        });
        std::thread::sleep(Duration::from_millis(100));
        let before = worker.heard_sample().unwrap();
        worker.action(Action::Play { speed: 2 });
        let after = before + 48_000 / 10;
        // At speed 2 a touch is heard and not recorded.
        worker.automate(Order::Touch {
            timeline: "t1".into(),
            owner: Owner::Track("A1".into()),
            path: "fader_db".into(),
            value: -12.0,
            touching: true,
            when: Instant::now(),
        });
        assert!(
            worker
                .playback
                .holds(&Owner::Track("A1".into()), "fader_db"),
            "heard at speed 2"
        );
        let edits = lock(&written).clone();
        let [clavilux_model::Edit::RecordPass { lanes, .. }] = &edits[..] else {
            panic!("one pass written at the change: {edits:?}");
        };
        let to = lanes[0].runs[0].to.ticks;
        assert!(to >= before && to < after, "{before} <= {to} < {after}");
        // At speed 2 nothing more is recorded; the pause writes nothing more.
        worker.pause();
        assert_eq!(lock(&written).len(), 1);
        // A timeline loaded or unloaded lets go of recording.
        assert!(worker.automation.is_on());
        worker.unload();
        assert!(!worker.automation.is_on());
        assert!(!worker
            .playback
            .holds(&Owner::Track("A1".into()), "fader_db"));
    }

    #[test]
    fn a_punch_in_of_a_track_answers_its_settings_and_its_pass_is_one_step_of_undo() {
        use super::super::record::Order;
        use clavilux_audio::graph::Owner;
        use clavilux_model::{Lane, LaneKind, LanePoint, Time};
        let a1 = || Owner::Track("A1".into());
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let mut project = Project::sample();
        // A1's fader on a lane, so that what the Punch In writes changes it.
        let track = project.timelines[0]
            .tracks
            .iter_mut()
            .find(|track| track.id == "A1")
            .unwrap();
        let point = |ticks: i64, value: f64| LanePoint {
            at: Time {
                ticks,
                scale: 48_000,
            },
            value,
        };
        track.audio.lanes.insert(
            "fader_db".into(),
            Lane {
                points: vec![point(0, -10.0), point(480_000, 0.0)],
                kind: LaneKind::Continuous,
                scale: None,
            },
        );
        worker.replace(0, Arc::new(project.clone()));
        let written: Arc<Mutex<Vec<clavilux_model::Edit>>> = Arc::default();
        worker.automate(Order::Hook(Arc::new({
            let written = Arc::clone(&written);
            move |commit: super::super::record::Commit| lock(&written).push(commit.edit)
        })));
        let (reply, _answer) = oneshot::channel();
        worker.automate(Order::Record {
            timeline: "t1".into(),
            on: true,
            glide: None,
            by: crate::session::Kind::Desktop,
            reply,
        });
        let rate = project.timelines[0].rate;
        worker.clock = Some(Clock::starting(0, 1, rate, worker.now()));
        worker.status.playing = true;
        worker.restart_sound();
        let deadline = Instant::now() + Duration::from_secs(60);
        while worker.heard_sample().unwrap_or(0) < 4_800 {
            worker.check_sound();
            assert!(Instant::now() < deadline, "nothing heard");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (reply, mut answer) = oneshot::channel();
        worker.automate(Order::Punch {
            timeline: "t1".into(),
            of: Some(vec![a1()]),
            reply,
        });
        let answered = answer.try_recv().unwrap().unwrap();
        let settings = answered["settings"]
            .as_array()
            .expect("the settings in Write");
        assert_eq!(answered["lanes"].as_u64(), Some(settings.len() as u64));
        assert!(
            settings
                .iter()
                .any(|setting| setting["track"] == "A1" && setting["path"] == "fader_db"),
            "{answered}"
        );
        assert!(worker.playback.holds(&a1(), "fader_db"), "held as written");
        std::thread::sleep(Duration::from_millis(100));
        let (reply, mut answer) = oneshot::channel();
        worker.automate(Order::PunchOut {
            timeline: "t1".into(),
            of: Some(vec![a1()]),
            reply,
        });
        let answered = answer.try_recv().unwrap().unwrap();
        assert!(answered["lanes"].as_u64().unwrap() >= 1, "{answered}");
        assert!(!worker.playback.holds(&a1(), "fader_db"), "let go");
        worker.pause();
        let edits = lock(&written).clone();
        let [clavilux_model::Edit::RecordPass { lanes, .. }] = &edits[..] else {
            panic!("one pass, one step of undo: {edits:?}");
        };
        assert_eq!(
            lanes
                .iter()
                .map(|lane| lane.path.as_str())
                .collect::<Vec<_>>(),
            ["fader_db"],
            "only what changes"
        );
    }

    /// How long the next feed that [`stalls_once`] opens waits first.
    static STALL_ONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn stalls_once(
        project: &Arc<Project>,
        timeline: usize,
        sources: &[clavilux_audio::feed::ClipSource],
        pool: &Arc<super::super::mix::Readers>,
    ) -> Box<dyn clavilux_audio::feed::ClipFeed + Send> {
        let wait = STALL_ONCE.swap(0, std::sync::atomic::Ordering::AcqRel);
        std::thread::sleep(Duration::from_millis(wait));
        super::super::sound::media_feed(project, timeline, sources, pool)
    }

    #[test]
    fn a_session_slow_to_start_lets_the_picture_go_on_and_its_sound_joins_it_later() {
        let mut worker = worker();
        worker.playback = super::super::sound::Playback::with_opener(stalls_once);
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        worker.replace(0, Arc::new(project.clone()));
        let rate = project.timelines[0].rate;
        worker.clock = Some(Clock::starting(0, 1, rate, worker.now()));
        worker.status.playing = true;
        STALL_ONCE.store(3_000, std::sync::atomic::Ordering::Release);
        let started = Instant::now();
        worker.restart_sound();
        let session = worker.sound.working().unwrap().session();
        let frame = |worker: &Worker| worker.clock.unwrap().frame(worker.clock_now());
        // The picture waits for the sound for two seconds, then goes on by the clock of the
        // system.
        while worker.status.sound == Sound::On {
            assert!(started.elapsed() < Duration::from_secs(4));
            worker.check_sound();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(worker.status.sound, Sound::Unavailable);
        assert!(started.elapsed() >= super::super::sound::SLOW);
        let late = frame(&worker);
        std::thread::sleep(Duration::from_millis(400));
        assert!(frame(&worker) >= late + 9, "{late} then {}", frame(&worker));
        // Once the graph is ready, a session starts where the picture will be, and its sound,
        // once heard, is the clock again.
        while worker.status.sound != Sound::On {
            assert!(started.elapsed() < Duration::from_secs(20));
            worker.check_sound();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(worker.sound.working().unwrap().session() > session);
        assert!(worker.joining.is_none());
        // Where the picture was going by the clock of the system since it waited, and the
        // half second ahead that the sound was started at, at the most.
        let joined = frame(&worker);
        let since = i64::try_from(
            started
                .elapsed()
                .saturating_sub(super::super::sound::SLOW)
                .as_millis(),
        )
        .unwrap()
            / 40;
        assert!(
            (since - 3..=since + 15).contains(&joined),
            "the picture at {joined}, frame {since} by the clock since it waited"
        );
        worker.pause();
    }

    #[test]
    fn sound_plays_on_through_a_change_that_it_does_not_hear() {
        let before = Project::sample();
        let check = |after: &Project, from: i64| {
            same_sound(
                &before,
                &before.timelines[0],
                after,
                &after.timelines[0],
                from,
            )
        };
        assert!(check(&before, 0));
        let mut seen = before.clone();
        seen.timelines[0].tracks[0].clips[0].transform.scale = 0.5.into();
        assert!(check(&seen, 0), "only the picture changed");
        assert!(
            check(&proxied(before.clone()), 0),
            "sound is never read from a proxy"
        );
        let mut louder = before.clone();
        louder.timelines[0].tracks[1].clips[0].gain_db = (-3.0).into();
        assert!(!check(&louder, 0));
        let mut faded = before.clone();
        faded.timelines[0].tracks[1].clips[0].fade_in = 10;
        assert!(!check(&faded, 0));
        // Its channels mapped otherwise, the clip is read otherwise.
        let mut mapped = before.clone();
        mapped.timelines[0].tracks[1].clips[0].channels = Some(vec![
            clavilux_model::ChannelMap {
                remix: None,
                source: clavilux_model::ChannelSources(vec![]),
                enabled: true,
                mute: false,
                level_db: 0.0,
            };
            2
        ]);
        assert!(!check(&mapped, 0));
        // What was heard before the playhead does not matter: a clip of sound that has ended.
        let mut earlier = before.clone();
        let sound = &mut earlier.timelines[0].tracks[1].clips;
        sound[0].length = 40;
        let mut later = sound[0].clone();
        (later.id, later.start) = ("c9".into(), 40);
        sound.push(later);
        let mut quieter = earlier.clone();
        quieter.timelines[0].tracks[1].clips[0].gain_db = (-6.0).into();
        let check_from = |from: i64| {
            same_sound(
                &earlier,
                &earlier.timelines[0],
                &quieter,
                &quieter.timelines[0],
                from,
            )
        };
        assert!(!check_from(0));
        assert!(check_from(48000 * 2));
        // A timeline that ends elsewhere would end the old mixer elsewhere too.
        let mut longer = before.clone();
        longer.timelines[0].tracks[0].clips[0].length = 120;
        assert!(!check(&longer, 48000));
        assert!(same_picture(
            &before,
            &before.timelines[0],
            &louder,
            &louder.timelines[0]
        ));
        assert!(!same_picture(
            &before,
            &before.timelines[0],
            &seen,
            &seen.timelines[0]
        ));
    }

    #[test]
    fn a_picture_that_a_view_still_shows_is_never_drawn_over() {
        if clavilux_compose::gpu_for_tests().is_none() {
            return;
        }
        let mut worker = worker();
        worker.present(&filled([255, 0, 0, 255]), 0, None).unwrap();
        let shown = Arc::downgrade(worker.current.as_ref().unwrap());
        // A view holds the texture that it shows, as present_texture keeps it, until it shows
        // another; the monitor no longer holds the target once it draws the next frame.
        let held = Arc::clone(worker.current.as_ref().unwrap().texture());
        worker.present(&filled([0, 255, 0, 255]), 0, None).unwrap();
        worker.present(&filled([0, 0, 255, 255]), 0, None).unwrap();
        let red = shown.upgrade().expect("the monitor keeps its targets");
        assert_eq!(red.read_rgba().unwrap()[..4], [255, 0, 0, 255]);
        assert_eq!(worker.targets.len(), 3);
        // Once the view lets it go, the target is drawn on again.
        drop((held, red));
        worker
            .present(&filled([255, 255, 255, 255]), 0, None)
            .unwrap();
        assert_eq!(worker.targets.len(), 3);
    }

    /// Waits for `until`, taking what the sound did meanwhile, for at most 30 s.
    fn sound_until(worker: &mut Worker, what: &str, mut until: impl FnMut(&Worker) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !until(worker) {
            assert!(Instant::now() < deadline, "{what}");
            worker.check_sound();
            worker.clock_due();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The clock of the system drives the picture, and it began `seconds` ago at `frame`.
    fn played_for(worker: &mut Worker, frame: i64, seconds: i128) {
        worker.playback.stop();
        worker.sound.stop();
        worker.status.sound = Sound::Off;
        let rate = worker.clock.expect("playing").rate();
        worker.clock = Some(Clock::starting(
            frame,
            1,
            rate,
            worker.now() - seconds * clock::NANOS,
        ));
    }

    /// Playing at speed 1 from `frame`, started `frames` frames and a half ago.
    fn played_frames(worker: &mut Worker, frame: i64, frames: i128) {
        worker.playback.stop();
        worker.sound.stop();
        worker.status.sound = Sound::Off;
        let rate = worker.clock.expect("playing").rate();
        let nanos =
            (2 * frames + 1) * clock::NANOS * i128::from(rate.den) / (2 * i128::from(rate.num));
        worker.clock = Some(Clock::starting(frame, 1, rate, worker.now() - nanos));
    }

    #[test]
    fn the_out_frame_of_a_range_is_played_for_as_long_as_the_others() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        worker.replace(0, Arc::new(Project::sample()));
        worker.readers.clear();
        worker.action(Action::PlayRange { from: 10, to: 20 });
        // Half way through the Out frame: it is shown, and playing goes on.
        played_frames(&mut worker, 10, 10);
        worker.tick();
        assert!(worker.status.playing, "the Out frame is played");
        assert_eq!(worker.status.frame, Some(20));
        // Past it: playing stops on it.
        played_frames(&mut worker, 10, 11);
        worker.tick();
        assert!(!worker.status.playing);
        assert_eq!(worker.status.frame, Some(20));
        // Looped, each round is as long as the range: 11 frames.
        worker.action(Action::Loop { on: true });
        worker.action(Action::PlayRange { from: 10, to: 20 });
        played_frames(&mut worker, 10, 10);
        worker.tick();
        assert_eq!(worker.status.frame, Some(20), "not gone round yet");
        played_frames(&mut worker, 10, 11);
        worker.tick();
        assert!(worker.status.playing);
        assert_eq!(worker.status.frame, Some(10));
    }

    #[test]
    fn play_in_to_out_stops_at_the_out_point_and_loop_goes_round_to_the_in_point() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        worker.replace(0, Arc::new(Project::sample()));
        // No picture is waited for: the test is of the playhead alone.
        worker.readers.clear();
        assert!(worker.status.last.unwrap() > 20);
        worker.action(Action::PlayRange { from: 10, to: 20 });
        assert!(worker.status.playing);
        assert_eq!(worker.status.frame, Some(10));
        assert_eq!(worker.status.range, Some(PlayRange { from: 10, to: 20 }));
        // A second later the clock is past the Out point: playing stops there, exactly.
        played_for(&mut worker, 10, 1);
        worker.tick();
        assert!(!worker.status.playing);
        assert_eq!(worker.status.frame, Some(20));
        assert_eq!(worker.status.range, None);
        // With Loop on it goes back to the In point and plays on, the range kept.
        worker.action(Action::Loop { on: true });
        worker.action(Action::PlayRange { from: 10, to: 20 });
        played_for(&mut worker, 10, 1);
        worker.tick();
        assert!(worker.status.playing);
        assert_eq!(worker.status.frame, Some(10));
        assert_eq!(worker.status.range, Some(PlayRange { from: 10, to: 20 }));
        // Pausing ends the range; Loop stays on, as the state tells it.
        worker.action(Action::Pause);
        assert_eq!(worker.status.range, None);
        let told = serde_json::to_value(&worker.status).unwrap();
        assert_eq!(told["loop"], true);
        assert!(told.get("range").is_none());
        // Without a range, Loop goes round at the end of the timeline.
        let last = worker.status.last.unwrap();
        worker.action(Action::Seek {
            frame: last - 2,
            scrubbing: false,
        });
        worker.action(Action::Play { speed: 1 });
        played_for(&mut worker, last - 2, 1);
        worker.tick();
        assert!(worker.status.playing);
        assert_eq!(worker.status.frame, Some(0));
        // A range that ends where it begins plays nothing.
        worker.action(Action::Pause);
        worker.action(Action::PlayRange { from: 5, to: 5 });
        assert!(!worker.status.playing);
        worker.action(Action::Loop { on: false });
        assert!(serde_json::to_value(&worker.status)
            .unwrap()
            .get("loop")
            .is_none());
    }

    #[test]
    fn at_another_speed_the_sound_plays_is_the_clock_and_changes_its_speed_in_the_same_session() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        worker.replace(0, Arc::new(project.clone()));
        let rate = project.timelines[0].rate;
        worker.clock = Some(Clock::starting(50, -2, rate, worker.now()));
        worker.status.playing = true;
        worker.status.speed = -2;
        worker.restart_sound();
        assert_eq!(worker.status.sound, Sound::On, "sound at −2 (T18)");
        assert_eq!(worker.clock.unwrap().speed(), -2);
        let session = worker.sound.working().unwrap().session();
        sound_until(&mut worker, "its first sound", |worker| {
            worker
                .sound
                .working()
                .and_then(|output| output.played(Instant::now()))
                .is_some()
        });
        // Another speed while it plays: the sound changes in the same session, and the clock of
        // the picture with it where it does.
        worker.action(Action::Play { speed: 4 });
        assert_eq!(worker.status.speed, 4);
        assert_eq!(worker.status.sound, Sound::On);
        assert_eq!(
            worker.clock.unwrap().speed(),
            -2,
            "the picture keeps its speed until the sound changes it"
        );
        sound_until(&mut worker, "the clock at 4", |worker| {
            worker.clock.is_some_and(|clock| clock.speed() == 4)
        });
        assert_eq!(worker.sound.working().unwrap().session(), session);
        assert_eq!(worker.playback.counts().1, 1, "one graph swapped in");
        worker.pause();
        assert!(!worker.playback.playing());
    }

    #[test]
    fn scrubbing_plays_grains_in_one_session_until_audio_scrubbing_is_turned_off() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        worker.replace(0, Arc::new(project));
        assert!(worker.status.scrub_audio, "on at first (p. 731)");
        worker.action(Action::Seek {
            frame: 10,
            scrubbing: true,
        });
        assert!(worker.playback.scrubbing());
        let session = worker.sound.working().unwrap().session();
        worker.action(Action::Seek {
            frame: 20,
            scrubbing: true,
        });
        // The seek that ends the drag lets the last grain sound on.
        worker.action(Action::Seek {
            frame: 20,
            scrubbing: false,
        });
        assert!(worker.playback.scrubbing());
        assert_eq!(worker.sound.working().unwrap().session(), session);
        assert!(worker.wait().is_some_and(|wait| wait <= SCRUB_IDLE));
        // Off: the grain fades out and the session ends after, and none plays.
        worker.action(Action::ScrubAudio { on: false });
        assert!(!worker.status.scrub_audio);
        std::thread::sleep(SCRUB_FADE_OUT);
        worker.tick();
        assert!(!worker.playback.playing());
        worker.action(Action::Seek {
            frame: 30,
            scrubbing: true,
        });
        assert!(!worker.playback.playing());
        // On again: a grain, which ends once no other is asked for within a second.
        worker.action(Action::ScrubAudio { on: true });
        worker.action(Action::Seek {
            frame: 40,
            scrubbing: true,
        });
        assert!(worker.playback.scrubbing());
        worker.scrub_until = Some(Instant::now());
        worker.tick();
        assert!(!worker.playback.playing());
    }

    #[test]
    fn the_picture_turns_back_at_the_instant_the_sound_does_never_ahead_of_it() {
        // Forward at 2, then backward at 2: the place of the picture rises to where the sound
        // turns, and never past it (T18's review: the clock took the new speed for the instants
        // before the change and jumped ahead, then back).
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        let project = Project::sample();
        worker.replace(0, Arc::new(project.clone()));
        let rate = project.timelines[0].rate;
        worker.clock = Some(Clock::starting(20, 2, rate, worker.now()));
        worker.status.playing = true;
        worker.status.speed = 2;
        worker.restart_sound();
        sound_until(&mut worker, "its first sound", |worker| {
            worker
                .sound
                .working()
                .and_then(|output| output.played(Instant::now()))
                .is_some()
        });
        let forward = worker.clock.unwrap();
        worker.action(Action::Play { speed: -2 });
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut highest = i128::MIN;
        let mut turned = None;
        loop {
            assert!(Instant::now() < deadline, "the turn");
            worker.check_sound();
            let clock = worker.clock_due().unwrap();
            let now = worker.clock_now();
            highest = highest.max(clock.place(now));
            if clock.speed() == -2 && turned.is_none() {
                turned = Some(now);
            }
            if turned.is_some_and(|at| now > at + 100_000_000) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let (since, speed, pending) = worker.speed_change.unwrap();
        assert_eq!((speed, pending), (-2, false));
        let turn = forward.place(since);
        // A millisecond of the place at 2, for the instants between two looks.
        let slack = 2 * 1_000_000 * i128::from(rate.num);
        assert!(highest <= turn + slack, "{highest} > {turn}");
        assert!(worker.clock.unwrap().place(worker.clock_now()) < turn);
        worker.pause();
    }

    #[test]
    fn a_grain_paused_or_turned_off_fades_out_and_its_session_ends_after() {
        let mut worker = worker();
        worker.status.timeline = Some("t1".into());
        worker.replace(0, Arc::new(Project::sample()));
        for stop in [Action::Pause, Action::ScrubAudio { on: false }] {
            worker.action(Action::ScrubAudio { on: true });
            worker.action(Action::Seek {
                frame: 10,
                scrubbing: true,
            });
            assert!(worker.playback.scrubbing());
            worker.action(stop);
            // Fading: the session plays on a little, silent, and ends.
            assert!(worker.playback.scrubbing(), "{stop:?}");
            assert!(worker
                .scrub_until
                .is_some_and(|until| until <= Instant::now() + SCRUB_FADE_OUT));
            std::thread::sleep(SCRUB_FADE_OUT);
            worker.tick();
            assert!(!worker.playback.playing(), "{stop:?}");
        }
    }

    /// Whether the tracks of picture of two timelines are the same but for the grades, the
    /// groups and the compositions of their clips, told as it was before they were compared
    /// where they lie: by a copy of every such track of each, without those three.
    fn same_tracks_by_copies(
        was: &clavilux_model::Timeline,
        now: &clavilux_model::Timeline,
    ) -> bool {
        let video = |timeline: &clavilux_model::Timeline| {
            timeline
                .tracks
                .iter()
                .filter(|track| track.kind == TrackKind::Video)
                .map(|track| {
                    let mut track = track.clone();
                    for clip in &mut track.clips {
                        clip.grade = Grade::default();
                        clip.group = None;
                        clip.fusion = None;
                    }
                    track
                })
                .collect::<Vec<_>>()
        };
        video(was) == video(now)
    }

    /// What is done to a timeline, and whether it shows the same pictures after it.
    type Change = (fn(&mut clavilux_model::Timeline), bool);

    #[test]
    fn tracks_of_picture_compared_where_they_lie_are_the_same_or_not_as_copies_of_them_are() {
        use clavilux_model::fusion::Composition;
        // The sample with a second clip, c8, after c1 on V1, and above its tracks a second
        // track of picture, V2, with two clips as those: V1, A1, V2.
        let mut before = Project::sample();
        let tracks = &mut before.timelines[0].tracks;
        let mut second = tracks[0].clips[0].clone();
        (second.id, second.start) = ("c8".into(), 100);
        tracks[0].clips.push(second);
        let mut above = tracks[0].clone();
        above.id = "V2".into();
        for (k, clip) in above.clips.iter_mut().enumerate() {
            clip.id = format!("d{k}");
        }
        tracks.push(above);
        // What is done to the timeline, and whether it shows the same pictures after it.
        let changes: [Change; 16] = [
            (|_| {}, true),
            // A composition and a group are not pictures that are read, nor is the sound.
            (
                |t| t.tracks[0].clips[1].fusion = Some(Composition::default()),
                true,
            ),
            (|t| t.tracks[2].clips[0].group = Some("g9".into()), true),
            (|t| t.tracks[1].clips[0].gain_db = (-3.0).into(), true),
            (|t| t.tracks[1].name = "Sound".into(), true),
            // A clip of picture that is another, the last of its track or the first.
            (|t| t.tracks[0].clips[1].start = 101, false),
            (|t| t.tracks[0].clips[0].enabled = false, false),
            (|t| t.tracks[2].clips[1].transform.scale = 0.5.into(), false),
            (
                |t| {
                    let clip = &mut t.tracks[2].clips[0];
                    clip.fusion = Some(Composition::default());
                    clip.length = 90;
                },
                false,
            ),
            // A clip more or fewer, a track that is another, and tracks more, fewer or in
            // another order.
            (
                |t| {
                    t.tracks[0].clips.pop();
                },
                false,
            ),
            (|t| t.tracks[0].name = "Other".into(), false),
            (|t| t.tracks[2].enabled = false, false),
            (|t| t.tracks[0].locked = true, false),
            (
                |t| {
                    t.tracks.remove(2);
                },
                false,
            ),
            (|t| t.tracks.swap(0, 2), false),
            (
                |t| {
                    let again = t.tracks[2].clone();
                    t.tracks.push(again);
                },
                false,
            ),
        ];
        let was = &before.timelines[0];
        for (which, (change, same)) in changes.into_iter().enumerate() {
            let mut after = before.clone();
            change(&mut after.timelines[0]);
            let now = &after.timelines[0];
            assert_eq!(same_tracks_of_picture(was, now), same, "change {which}");
            assert_eq!(same_tracks_by_copies(was, now), same, "change {which}");
            // And the other way about.
            assert_eq!(same_tracks_of_picture(now, was), same, "change {which}");
            assert_eq!(
                same_picture(&before, was, &after, now),
                same,
                "change {which}"
            );
        }
    }

    #[test]
    fn the_clips_and_the_media_of_the_pieces_are_the_first_of_their_ids_as_a_search_finds_them() {
        // A second clip of the id of c2, on a track after its own, and a second media of the
        // id of m1.
        let mut project = Project::sample();
        let mut below = project.timelines[0].tracks[1].clone();
        below.id = "A2".into();
        below.clips[0].start = 7;
        project.timelines[0].tracks.push(below);
        let mut twin = project.media[0].clone();
        twin.path = "C:/media/other.mp4".into();
        project.media.push(twin);
        let wanted = BTreeSet::from(["c2", "m1", "gone"]);
        let clips = clips_among(&project.timelines[0], &wanted);
        assert_eq!(clips.keys().copied().collect::<Vec<_>>(), ["c2"]);
        assert_eq!(clips["c2"].start, 0);
        let media = media_among(&project, &wanted);
        assert_eq!(media.keys().copied().collect::<Vec<_>>(), ["m1"]);
        assert_eq!(media["m1"].path, project.media[0].path);
        assert_eq!(
            media_of(&project, "m1").map(|found| &found.path),
            Some(&media["m1"].path)
        );
    }

    #[test]
    fn colour_management_is_seen_to_be_the_same_where_the_settings_and_the_media_are() {
        let before = Project::sample();
        assert!(same_colour(&before, &before.clone()));
        // A change of the timeline alone is none of colour management.
        let mut cut = before.clone();
        cut.timelines[0].tracks[0].clips[0].length = 40;
        assert!(same_colour(&before, &cut));
        // Media that is another and makes the same of it: its name.
        let mut named = before.clone();
        named.media[0].name = "Other".into();
        assert_eq!(
            same_colour(&before, &named),
            crate::managed::Key::of(&before) == crate::managed::Key::of(&named)
        );
        assert!(same_colour(&before, &named));
        // Its levels, of which colour management makes another.
        let mut levelled = before.clone();
        levelled.media[0].color_override.inverse_drt = !before.media[0].color_override.inverse_drt;
        assert!(!same_colour(&before, &levelled));
    }

    #[test]
    fn the_index_of_the_timeline_is_made_once_of_a_project_and_again_of_the_next() {
        let mut worker = worker();
        assert!(worker.snapshot().is_none());
        worker.status.timeline = Some("t1".into());
        let project = Arc::new(Project::sample());
        worker.replace(0, Arc::clone(&project));
        let first = worker.snapshot().unwrap();
        assert!(first.is_of(&project, 0));
        // Asked again of the same project, it is the one that was made.
        assert!(Arc::ptr_eq(&first, &worker.snapshot().unwrap()));
        // Of the project that takes its place it is another, which is of that one.
        let mut moved = Project::sample();
        moved.timelines[0].tracks[0].clips[0].start = 5;
        let moved = Arc::new(moved);
        worker.replace(1, Arc::clone(&moved));
        let second = worker.snapshot().unwrap();
        assert!(second.is_of(&moved, 0));
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.timeline().tracks[0].clips[0].start, 5);
        assert_eq!(first.timeline().tracks[0].clips[0].start, 0);
        // And with nothing loaded there is none.
        (worker.project, worker.timeline) = (None, None);
        assert!(worker.snapshot().is_none());
        assert!(worker.indexed.borrow().is_none());
    }
}
