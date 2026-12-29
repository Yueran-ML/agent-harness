//! The engine as its clients see it: the project and its history, the connections that said
//! hello, and what each method does.
//!
//! Every change to the project is made while [`State`] is locked, and so is everything that is
//! sent about it: the notification of a change is queued on every connection that said hello,
//! then the answer to whoever asked for it, all before the lock is let go. So each connection
//! is sent the changes in the order of their revisions, and a client sees its own change as a
//! notification before it sees the answer to its request. Nothing is awaited while the lock is
//! held, and nothing is logged: what is to be logged is kept and logged once it is let go.
//!
//! A transaction of a gesture (`transaction.apply` with `gesture`, a control dragged) is applied
//! and drawn at once, but told at most every [`TELL_EVERY`]: what is not told yet is held, and
//! told as one `project.changed` (with the revision it applies to in `base`), once the time has
//! come, as the gesture ends, and before anything else is told of the project. So a client that
//! sends a gesture may be answered before it is told; every client is still told every change, in
//! order, and one that asks for the project is told all that was held first.
//!
//! The project is shared, not copied. The history holds it behind a pointer and publishes each
//! revision behind another (`History::snapshot`). While [`State`] is locked, a change makes one
//! copy of the project, its candidate, applies itself to it and publishes it; the saver and the
//! monitors are then handed the pointer, the saver under its own lock, which is held for that
//! alone. What takes long is done with the pointer once [`State`] is let go, each on its own
//! thread: the saver writes the project that it was handed, the monitors compare and draw
//! theirs, and a method that only reads (a thumbnail, a sample, statistics, an export) locks
//! [`State`] for as long as taking the pointer takes. A revision is let go by whoever holds it
//! last.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_media::MediaError;
use clavilux_model::grade::Target as GradeTarget;
use clavilux_model::{Applied, Change, History, Media, Op, Project, Proxy};
use clavilux_store::Saver;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};
use tokio::sync::{watch, Mutex, MutexGuard, Notify, Semaphore};

use crate::analysis::{Analysis, ThumbnailRequest, WaveformRequest};
use crate::gpu::Graphics;
use crate::grading::LutPlaces;
use crate::log::log;
use crate::luts;
use crate::names;
use crate::play::Transport;
use crate::probe::{self, NodeAt, Place, Probe};
use crate::proxy::{self, Made, Note, Proxies};
use crate::queue::{self, Limits, Refused};
use crate::render::Renders;
use crate::rpc::{self, Fault, Line};
use crate::scopes::{Scopes, Shown, StatisticsRequest};
use crate::transport;
use crate::view::{Monitor, Viewer};

mod auto_align;
mod auto_sync;
mod clipboard;
#[cfg(test)]
mod counts;
mod facts;
mod gaps;
mod got;
mod hdr_preview;
pub(crate) mod interchange;
mod metadata;
mod multicam;
mod overview;
mod refresh;
#[cfg(test)]
mod sidecar_tests;
#[cfg(test)]
mod snapshot_tests;
mod sound;
mod sound_curves;
mod sync_bin;
mod sync_job;
#[cfg(test)]
mod tests;
mod tracker;
mod window;

// The loudness of a bus by the offline analysis of the sound, which the AI Audio Assistant sets
// the main bus by (video spec §15.6).
#[cfg(test)]
pub(crate) use sound::bus_loudness;
pub(crate) use sound::measured_bus;

/// The version of the engine that `hello` answers with.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The least time between two `project.changed` of the transactions of a gesture: 10 a second.
pub const TELL_EVERY: Duration = Duration::from_millis(100);

/// How long a gesture that is sent nothing more goes on: its next transaction after this begins
/// another, a step of its own. A client that ends its gestures never meets it.
pub const GESTURE_IDLE: Duration = Duration::from_secs(10);

/// The longest id of a gesture.
const LONGEST_GESTURE: usize = 64;

/// What kind of program a client is, as it says in `hello`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The desktop app.
    Desktop,
    /// The agent.
    Agent,
    /// A command of the command line.
    Cli,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Desktop => "desktop",
            Kind::Agent => "agent",
            Kind::Cli => "cli",
        }
    }
}

/// Who is connected, for an engine that ends once no one has been for a while.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Presence {
    /// How many connections are open.
    pub connected: usize,
    /// How many connections were ever made: it changes with each one, however soon it ends.
    pub arrivals: u64,
}

/// The engine: what all the connections share.
pub struct Engine {
    /// The project, its history, and who is told of its changes.
    pub state: Arc<Mutex<State>>,
    /// The directory of the project, as `hello` answers it.
    pub project: String,
    /// The id of the process of the engine.
    pub pid: u32,
    /// How much may wait to be sent on a connection before it is closed.
    pub limits: Limits,
    /// Who is connected.
    pub presence: watch::Sender<Presence>,
    /// Every open connection, so that all can be closed as the engine ends.
    connections: std::sync::Mutex<Connections>,
    next_connection: AtomicU64,
    /// The files that `media.import` may read at once, of all its calls together.
    reading: Arc<Semaphore>,
    /// For the tests: a file that `media.import` waits for before it reads each file.
    read_gate: Option<PathBuf>,
    /// The view that the picture is drawn in, if one is attached.
    viewer: Viewer,
    /// The transport of the source monitor.
    transport: Transport,
    passes_drained: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// The maker of proxies.
    proxies: Proxies,
    /// What reads the streams of sound of media of a project written before they were read
    /// (T3c).
    streams: facts::Reader,
    /// Background thumbnails and waveforms; they never write the project history.
    analysis: Analysis,
    /// One background export, independent of playback and project edits.
    renders: Arc<Renders>,
    /// The render queue of the project, whose jobs that export renders one at a time.
    queue: Arc<crate::render_queue::Queue>,
    /// The scopes of the monitors.
    scopes: Scopes,
    /// The connection that turned the Live Preview on last (`viewer.preview`), held while one
    /// is turned on or off: it is ended as that connection ends, as no client is left to end it.
    preview_owner: Mutex<Option<u64>>,
    /// Where the LUTs that grades name are looked for, for `luts.list`.
    luts: LutPlaces,
    /// What draws frames apart from the monitors, to be measured.
    probe: Arc<Probe>,
    /// What draws photos apart from the monitors: their thumbnails, and what is measured of
    /// them (`crate::photo`).
    photos: Arc<crate::photo::Prober>,
    /// Whether the engine is headless, as `hello` answers it.
    headless: bool,
    /// Edits that recovery could not apply, delivered to every client after hello.
    recovered_journals: Vec<clavilux_store::JournalBackup>,
    /// Told when the engine is to end, having yielded the project to the desktop
    /// (`engine.yield`).
    pub yielded: Arc<Notify>,
    /// Whether work done unasked may be done now, as the desktop tells of the user
    /// (`app.presence`, `crate::background`): the proxies and the render cache ask it.
    background: crate::background::Permit,
    /// The cache folder of the project: the store of the render cache and its room
    /// (`crate::cache_room`).
    cache_folder: crate::cache_room::Shared,
    /// What fills the render cache apart from the monitor, tells which frames are cached, and
    /// makes the renders of the cache asked for (`crate::cache_render`).
    cache_render: crate::cache_render::Renderer,
    /// The project as `project.get` answers it, written once for a revision (`got`).
    got: got::Shared,
    /// The pixel store of the project: the bitmaps of the layers of its photos (photo spec §5).
    pixels: Arc<clavilux_pixels::Store>,
    /// What runs the models of the Photo page (photo spec §12).
    ai: Arc<clavilux_infer::Runtime>,
    /// The jobs on photos, run one at a time (photo spec §11).
    photo_jobs: Arc<crate::photo::jobs::Jobs>,
    /// What of the engine the jobs and the tools of photos hold: made the first time that it is
    /// wanted within the runtime ([`Engine::parts`]).
    parts: std::sync::OnceLock<Arc<crate::photo::jobs::EngineParts>>,
    /// The video jobs, in their two lanes (video spec §7).
    video_jobs: Arc<crate::video_ai::jobs::VideoJobs>,
    /// The handle through which every path that draws or mixes reaches the parts of video AI:
    /// off until they are made ([`Engine::video_parts`], video spec §7.8).
    video_hooks: crate::video_ai::Hooks,
    /// What of the engine the video jobs, the draw paths and the mixer hold: made the first
    /// time that it is wanted within the runtime ([`Engine::video_parts`]).
    video_parts: std::sync::OnceLock<Arc<crate::video_ai::VideoParts>>,
    /// The graphics card of the engine, which the viewer, the exports, the probe and the
    /// monitors draw on, and the video parts hold.
    graphics: Arc<Graphics>,
}

#[derive(Default)]
struct Connections {
    /// Whether the engine is ending, and takes no more.
    closing: bool,
    /// What stops each.
    stops: HashMap<u64, watch::Sender<bool>>,
}

/// What is changed only while it is locked.
pub struct State {
    history: History,
    window: window::WindowState,
    /// The window track going on, if one is (T24).
    tracks: tracker::Tracks,
    /// What saves the project after each change. It is taken when the engine ends.
    pub saver: Option<Saver>,
    /// The connections that said hello, each of which is sent every notification.
    peers: HashMap<u64, Peer>,
    /// The connections that were closed because they did not read, to be logged once the
    /// lock is let go.
    kicked: Vec<(u64, Kind)>,
    /// The transport, told when the project changes, so that it lets go of media that was
    /// removed.
    transport: Option<Transport>,
    proxy_notes: std::collections::BTreeMap<String, Note>,
    /// The maker of proxies, told when the project changes, so that it makes none of media that
    /// was removed.
    proxies: Proxies,
    /// The writer of the sidecars of camera raw, told when the settings of media change: none
    /// where its thread could not be started, and in tests that do not give one.
    sidecars: Option<crate::sidecars::Sidecars>,
    /// When the gesture that is going on was last sent a transaction.
    gesture_last: Option<Instant>,
    /// Sequence for native gestures; their keys cannot be supplied by a wire client.
    next_owned_gesture: u64,
    /// What the transactions of a gesture changed that is not told yet.
    held: Option<Held>,
    /// When a change was last told.
    told_at: Option<Instant>,
    /// When what is held is to be told, once a task waits for it.
    tell_at: Option<Instant>,
    /// What every revision tells the modules of photos (`crate::photo::analysis::after`): none
    /// in the tests that give none.
    photo: Option<crate::photo::Hooks>,
    /// What every revision tells the fill of the video jobs (`crate::video_ai::fill::after`):
    /// none in the tests that give none.
    video: Option<crate::video_ai::Hooks>,
}

/// What a gesture changed that is not told yet: the revision that it applies to, and what was
/// done since, as the last of it was done.
struct Held {
    base: u64,
    revision: u64,
    done: Vec<Op>,
    by: String,
    made_by: String,
    next_id: u64,
}

/// A connection that said hello.
struct Peer {
    kind: Kind,
    queue: queue::Sender,
    stop: watch::Sender<bool>,
}

/// A connection, as its reader holds it.
pub struct Connection {
    /// The number of the connection, for the log.
    pub id: u64,
    /// What the client said it is, once it said hello.
    kind: Option<Kind>,
    /// The messages to be sent on it.
    queue: queue::Sender,
    /// Set to stop it.
    stop: watch::Sender<bool>,
    background: BTreeMap<String, watch::Sender<bool>>,
    pub(crate) still_cancel: Option<watch::Receiver<bool>>,
}

impl Connection {
    pub fn new(id: u64, queue: queue::Sender, stop: watch::Sender<bool>) -> Self {
        Self {
            id,
            kind: None,
            queue,
            stop,
            background: BTreeMap::new(),
            still_cancel: None,
        }
    }

    /// What the client said it is, once it said hello.
    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    /// Queue a message to be sent, without waiting.
    pub fn queue(&self, line: Line) -> Result<(), Refused> {
        self.queue.push(line)
    }

    /// Where messages are queued on it, for what sends to it later.
    pub fn sender(&self) -> &queue::Sender {
        &self.queue
    }
}

/// Log that a connection was closed because its client does not read what it is sent.
pub fn log_kicked(id: u64, kind: Option<Kind>, limits: Limits) {
    log(
        "kicked",
        &json!({
            "connection": id,
            "client": kind,
            "reason": format!(
                "the client does not read what it is sent: {} messages or {} bytes wait for it",
                limits.messages, limits.bytes,
            ),
        }),
    );
}

impl Engine {
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "what the engine is made of, each from the command line or `main`"
    )]
    pub fn new(
        history: History,
        saver: Saver,
        project: String,
        limits: Limits,
        read_gate: Option<PathBuf>,
        headless: bool,
        setup: transport::Setup,
        proxy_setup: &proxy::Setup,
    ) -> Engine {
        let recovered_journals: Vec<clavilux_store::JournalBackup> = saver
            .recovered_journals()
            .iter()
            .filter(|backup| backup.missing)
            .cloned()
            .collect();
        // What the garbage of the pixel store must not trust to name all that the folder needs.
        let garbage_skipped = match (saver.read_a_file(), recovered_journals.is_empty()) {
            (false, _) => Some("there was no project.json when the project was opened"),
            (true, false) => Some("the journal held edits that the project lacks, kept beside it"),
            (true, true) => None,
        };
        let proxies = Proxies::new(proxy_setup, Path::new(&project));
        // The pixel store of the project, what runs the models and the jobs on photos (photo spec
        // §5, §11, §12); and when the engine started: the garbage of the store, where it is asked
        // for, deletes nothing written since.
        let started = std::time::SystemTime::now();
        let pixels = Arc::new(crate::photo::store::open(Path::new(&project)));
        let paths = clavilux_infer::Paths::from_env();
        // The data root of an older version, renamed here where the desktop had not.
        if let Some(renamed) = paths.renamed() {
            log(
                if renamed.error.is_none() {
                    "ai_folder_renamed"
                } else {
                    "ai_folder_not_renamed"
                },
                &json!({
                    "from": renamed.from,
                    "to": renamed.to,
                    "message": renamed.error,
                }),
            );
        }
        let ai = Arc::new(clavilux_infer::Runtime::new(paths));
        let photo_jobs = Arc::new(crate::photo::jobs::Jobs::new());
        // The video jobs, and the handle of the parts of video AI, made before anything that
        // draws or mixes, which each is given: the parts are attached to it once they are made
        // (video spec §7.8).
        let video_jobs = Arc::new(crate::video_ai::jobs::VideoJobs::new());
        let video_hooks = crate::video_ai::Hooks::default();
        let state = Arc::new(Mutex::new(State {
            history,
            window: window::WindowState::default(),
            tracks: tracker::Tracks::default(),
            saver: Some(saver),
            peers: HashMap::new(),
            kicked: Vec::new(),
            transport: None,
            proxies: proxies.clone(),
            proxy_notes: BTreeMap::new(),
            sidecars: None,
            gesture_last: None,
            next_owned_gesture: 0,
            held: None,
            told_at: None,
            tell_at: None,
            photo: Some(crate::photo::Hooks {
                jobs: Arc::clone(&photo_jobs),
                pixels: Arc::clone(&pixels),
            }),
            video: Some(video_hooks.clone()),
        }));
        let graphics = Graphics::new();
        // A grade too long for the software adapter is told to every client, once of each.
        graphics.tell_refusals(refusal_teller(&state, limits));
        let viewer = Viewer::new(headless, Arc::clone(&graphics));
        let analysis = Analysis::new(
            Path::new(&project),
            Box::new({
                let state = Arc::clone(&state);
                move |media: &Media, stream: Option<usize>, mix, remix, bins| {
                    tell_waveform(&state, media, stream, mix, remix, bins, limits);
                }
            }),
        );
        let notify = {
            let state = Arc::clone(&state);
            Arc::new(move |status: &serde_json::Value| tell(&state, status, limits))
        };
        let again = {
            let state = Arc::clone(&state);
            let dir = proxy::proxy_dir(Path::new(&project));
            Arc::new(move |media: &str, damaged: Option<&Path>| {
                if let Some(damaged) = damaged {
                    proxy::delete(&dir, damaged);
                }
                make_again(&state, media, false);
            })
        };
        let repair = {
            let state = Arc::clone(&state);
            Arc::new(move |media: &str, _: Option<&Path>| make_again(&state, media, true))
        };
        let luts = LutPlaces::new(Path::new(&project));
        let queue = crate::render_queue::Queue::open(
            Path::new(&project),
            {
                let state = Arc::clone(&state);
                Arc::new(move |method: &str, params: &serde_json::Value| {
                    tell_named(&state, method, params, limits);
                })
            },
            {
                let state = Arc::clone(&state);
                Arc::new(move || {
                    let state = state.blocking_lock();
                    (state.history.snapshot(), state.history.revision())
                })
            },
        );
        let renders = Arc::new(Renders::new(
            Path::new(&project),
            Arc::clone(&graphics),
            luts.clone(),
            {
                let state = Arc::clone(&state);
                // What an export of a job of the queue tells, the queue tells itself.
                let queue = Arc::downgrade(&queue);
                Arc::new(move |note: &serde_json::Value| {
                    if !queue.upgrade().is_some_and(|queue| queue.observe(note)) {
                        tell_render(&state, note, limits);
                    }
                })
            },
        ));
        let scopes = Scopes::new(headless, Arc::clone(&graphics));
        let probe = Arc::new(Probe::new(Arc::clone(&graphics), luts.clone()));
        probe.use_video(video_hooks.clone());
        // The pictures of photos, read once for the photo monitor and for what draws them apart;
        // every drawer made with it reads the layers of photos from the project's pixel store.
        let library = crate::photo::Library::default();
        library.use_pixels(Arc::clone(&pixels));
        let photos = Arc::new(crate::photo::Prober::new(
            Arc::clone(&graphics),
            library.clone(),
            luts.clone(),
        ));
        queue.attach(Arc::new(crate::render_queue::Exports::new(
            Arc::clone(&renders),
            library.clone(),
        )));
        let cache_graphics = Arc::clone(&graphics);
        let video_graphics = Arc::clone(&graphics);
        let transport = Transport::new(
            headless,
            setup,
            &viewer,
            graphics,
            luts.clone(),
            notify,
            again,
            repair,
            &scopes,
            library,
        );
        // The photo monitor reads the ants of a selection from the project's pixel store, whether
        // a tool is bound or not (photo spec §7.5).
        transport.use_pixels(&pixels);
        // The timeline monitor draws and mixes what models make through the hooks of video AI.
        transport.use_video(&video_hooks);
        // A pass of the recording of automation (T16) is written as one transaction.
        let (drained, passes_drained) = std::sync::mpsc::channel();
        transport.on_record(passes_written(&state, limits, drained));
        let project_now = {
            // Waited for, not only tried: what was made above tells of itself from threads of its
            // own (the queue of renders, the plugins, the refusals of the card), each of which
            // takes the state for a moment, and one may have it now. Tried again until it is let
            // go, since this may run where the runtime is (the tests), which no lock is waited in.
            let mut locked = loop {
                if let Ok(locked) = state.try_lock() {
                    break locked;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            };
            locked.transport = Some(transport.clone());
            locked.sidecars = sidecars_of(&state, limits);
            locked.history.snapshot()
        };
        // Proxies are made of themselves only while the user is there (plan of phase 6, Q34).
        let background = crate::background::Permit::new();
        if !proxy_setup.unasked {
            proxies.gate(background.clone());
        }
        let cache_folder = Arc::new(std::sync::Mutex::new(crate::cache_room::Folder::open(
            Path::new(&project),
            clavilux_cache::Budget::default(),
        )));
        // The timeline monitor draws from the render cache of the project and writes into it
        // what the settings of the project keep (plan of phase 6, RC8 and RC14).
        let store = cache_folder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .store();
        // An export reads it where it asks to (Use render cached images, RC15).
        renders.use_cache(store.clone());
        // An export makes what models make of its clips through the hooks of video AI.
        renders.use_video(video_hooks.clone());
        // What fills it apart from the monitor while the user is there, and tells the desktop
        // which frames are cached (plan of phase 6, RC7, RC9, RC12, RC19).
        let cache_hub = crate::cache_render::Hub::new(Arc::new(crate::cache_room::ProjectMarks), {
            let state = Arc::clone(&state);
            Arc::new(move |method: &str, params: &serde_json::Value| {
                tell_named(&state, method, params, limits);
            })
        });
        cache_folder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_live({
                let hub = Arc::clone(&cache_hub);
                Arc::new(move |project: &Project| hub.live(project))
            });
        let cache_render = match &store {
            Some(store) => crate::cache_render::Renderer::start(crate::cache_render::Setup {
                hub: Arc::clone(&cache_hub),
                store: Arc::clone(store),
                volume: Arc::new(crate::volume::SystemVolume),
                permit: background.clone(),
                graphics: cache_graphics,
                luts: luts.clone(),
                video: video_hooks.clone(),
                looks: crate::cache_render::Looks {
                    playhead: Box::new({
                        let transport = transport.clone();
                        move || transport.timeline_frame()
                    }),
                    busy: Box::new({
                        let transport = transport.clone();
                        let queue = Arc::clone(&queue);
                        move || transport.monitors_playing() || queue.running()
                    }),
                },
            }),
            None => crate::cache_render::Renderer::idle(Arc::clone(&cache_hub)),
        };
        if let Some(store) = store {
            transport.use_cache(Some(crate::play::cache::Cache {
                store,
                marks: Arc::new(crate::cache_room::ProjectMarks),
                volume: Arc::new(crate::volume::SystemVolume),
                hub: Some(cache_hub),
            }));
        }
        // Abandoned temporary files of Super Scale are swept before any video job can start.
        // Finished files stay for recovery, undo, or a later project sync.
        crate::video_ai::made::super_scale::sweep(Path::new(&project), &project_now);
        proxies.start(
            &project_now,
            proxy::Hooks {
                notify: Box::new({
                    let state = Arc::clone(&state);
                    move |note: &Note| tell_proxy(&state, note, limits)
                }),
                made: Box::new({
                    let state = Arc::clone(&state);
                    let dir = proxy::proxy_dir(Path::new(&project));
                    move |media: &str, proxy: &Proxy| proxy_made(&state, &dir, media, proxy, limits)
                }),
                twin: Box::new({
                    let state = Arc::clone(&state);
                    move |media: &str| {
                        proxy::twin_of(state.blocking_lock().history.project(), media)
                    }
                }),
            },
        );
        let streams = facts::Reader::start(&state, limits);
        // Delete the files of the pixel store that nothing of this session names and that have
        // been unnamed for 30 days, a minute after the project is opened (photo spec §5.6): only
        // where `CLAVILUX_PIXELS_GARBAGE` is `1`, and never in a session that names too little.
        crate::photo::store::start_garbage(crate::photo::store::Garbage {
            store: Arc::downgrade(&pixels),
            jobs: Arc::downgrade(&photo_jobs),
            opened: Arc::clone(&project_now),
            started,
            now: Box::new({
                let state = Arc::downgrade(&state);
                move || {
                    let state = state.upgrade()?;
                    let locked = state.blocking_lock();
                    Some((locked.history.snapshot(), steps_json(&locked.history)))
                }
            }),
            skipped: garbage_skipped,
        });
        let engine = Engine {
            passes_drained: std::sync::Mutex::new(Some(passes_drained)),
            state,
            project,
            pid: std::process::id(),
            limits,
            presence: watch::Sender::new(Presence::default()),
            connections: std::sync::Mutex::default(),
            next_connection: AtomicU64::new(1),
            reading: Arc::new(Semaphore::new(READ_AT_ONCE)),
            read_gate,
            viewer,
            transport,
            proxies,
            streams,
            analysis,
            renders,
            queue,
            scopes,
            preview_owner: Mutex::new(None),
            luts,
            probe,
            photos,
            headless,
            recovered_journals,
            yielded: Arc::new(Notify::new()),
            background,
            cache_folder,
            cache_render,
            got: got::Shared::default(),
            pixels,
            ai,
            photo_jobs,
            parts: std::sync::OnceLock::new(),
            video_jobs,
            video_hooks,
            video_parts: std::sync::OnceLock::new(),
            graphics: video_graphics,
        };
        // Within the runtime (as in the tests) the jobs on photos and the video jobs are made
        // ready at once; else at the first connection (`Engine::arrive`).
        if tokio::runtime::Handle::try_current().is_ok() {
            engine.parts();
            engine.video_parts();
        }
        engine
    }

    /// Whether work done unasked may be done now (`crate::background`).
    pub(crate) fn background(&self) -> &crate::background::Permit {
        &self.background
    }

    /// The cache folder of the project (`crate::cache_room`).
    pub(crate) fn cache_folder(&self) -> &crate::cache_room::Shared {
        &self.cache_folder
    }

    /// What fills the render cache apart from the monitor (`crate::cache_render`).
    pub(crate) fn cache_render(&self) -> &crate::cache_render::Renderer {
        &self.cache_render
    }

    /// What is told when the engine is to end, having yielded the project.
    fn ending(&self) -> Arc<Notify> {
        Arc::clone(&self.yielded)
    }

    /// What draws photos apart from the monitors (a still of a photo is grabbed with it).
    pub(crate) fn photos(&self) -> &Arc<crate::photo::Prober> {
        &self.photos
    }

    /// The render queue of the project.
    pub(crate) fn render_queue(&self) -> &Arc<crate::render_queue::Queue> {
        &self.queue
    }

    /// The transport of both monitors, whose photo monitor the tools of photos are bound
    /// through (photo spec §11.1).
    pub(crate) fn transport(&self) -> &crate::play::Transport {
        &self.transport
    }

    /// The view that the picture is drawn in, and its pointers.
    pub(crate) fn viewer(&self) -> &crate::view::Viewer {
        &self.viewer
    }

    /// What draws photos apart from the monitors (the jobs, the selections and the tools draw
    /// with it).
    pub(crate) fn prober(&self) -> &Arc<crate::photo::Prober> {
        &self.photos
    }

    /// The pixel store of the project (photo spec §5).
    pub(crate) fn pixels(&self) -> &Arc<clavilux_pixels::Store> {
        &self.pixels
    }

    /// What runs the models of the Photo page (photo spec §12).
    pub(crate) fn ai(&self) -> &Arc<clavilux_infer::Runtime> {
        &self.ai
    }

    /// The jobs on photos (photo spec §11).
    pub(crate) fn photo_jobs(&self) -> &Arc<crate::photo::jobs::Jobs> {
        &self.photo_jobs
    }

    /// What of the engine the jobs and the tools of photos hold: made the first time that it is
    /// wanted, which starts the threads of the jobs. It is made within the runtime of the engine
    /// (its handle is one of the parts): at the first connection at the latest.
    pub(crate) fn parts(&self) -> Arc<crate::photo::jobs::EngineParts> {
        let parts = self.parts.get_or_init(|| {
            let parts = Arc::new(crate::photo::jobs::EngineParts {
                state: Arc::clone(&self.state),
                pixels: Arc::clone(self.pixels()),
                ai: Arc::clone(self.ai()),
                prober: Arc::clone(self.prober()),
                jobs: Arc::clone(self.photo_jobs()),
                project: PathBuf::from(&self.project),
                runtime: tokio::runtime::Handle::current(),
            });
            crate::photo::jobs::Jobs::attach(&parts.jobs, &parts);
            parts
        });
        Arc::clone(parts)
    }

    /// What of the engine the video jobs, the draw paths and the mixer hold (video spec §7.7):
    /// made the first time that it is wanted, which starts the threads of the video jobs and
    /// attaches the hooks that every path that draws or mixes was given. It is made within the
    /// runtime of the engine (its handle is one of the parts): at the first connection at the
    /// latest.
    pub(crate) fn video_parts(&self) -> Arc<crate::video_ai::VideoParts> {
        let parts = self.video_parts.get_or_init(|| {
            let transport = self.transport.clone();
            let parts = Arc::new(crate::video_ai::VideoParts {
                state: Arc::clone(&self.state),
                pixels: Arc::clone(self.pixels()),
                ai: Arc::clone(self.ai()),
                // It keeps free on the disk what the render cache keeps free (Kept free on
                // the disk, `cache.budget`), as that is set at the time.
                stores: Arc::new(crate::video_ai::store::Stores::open_keeping(
                    Path::new(&self.project),
                    self.cache_folder
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .kept_free(),
                )),
                jobs: Arc::clone(&self.video_jobs),
                project: PathBuf::from(&self.project),
                runtime: tokio::runtime::Handle::current(),
                permit: self.background.clone(),
                playing: Arc::new(move || transport.monitors_playing()),
                graphics: Arc::clone(&self.graphics),
                probe: Arc::clone(&self.probe),
            });
            crate::video_ai::jobs::VideoJobs::attach(&parts.jobs, &parts);
            self.video_hooks().attach(&parts);
            // The fill looks at the project as it is opened, as after each revision: the queue is
            // not kept, and the engine asks its own jobs again by itself (video spec §7.4). Never
            // waited for: where the state is held, the next revision hands it.
            if let Ok(state) = self.state.try_lock() {
                parts.jobs.fill(&state.snapshot());
            }
            parts
        });
        Arc::clone(parts)
    }

    /// The handle through which every path that draws or mixes reaches the parts of video AI
    /// (video spec §7.8): off until [`Engine::video_parts`] made them.
    pub(crate) fn video_hooks(&self) -> &crate::video_ai::Hooks {
        &self.video_hooks
    }

    /// Cancel analysis and stop the proxy being made, deleting its partial output. This
    /// blocks for a few seconds at most; the state must not be locked meanwhile.
    pub fn stop_background(&self) {
        // The video jobs that run are cancelled, and no other is taken (video spec §7.1).
        self.video_jobs.stop();
        // The job on a photo that runs is cancelled, and no other is taken.
        self.photo_jobs.stop();
        self.scopes.stop();
        // Before the exports: the job of the queue that they cancel is kept as interrupted.
        self.queue.stop();
        self.renders.stop();
        self.cache_render.stop();
        self.transport.stop();
        // The monitor closes its only copy of the recording hook after ending the last pass.
        // Wait without holding State so the commit thread can apply it before the final save.
        if let Some(done) = self
            .passes_drained
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            if let Err(error) = done.recv_timeout(std::time::Duration::from_secs(5)) {
                log(
                    "automation_record_failed",
                    &json!({"message": error.to_string()}),
                );
            }
        }
        self.analysis.stop();
        self.proxies.stop();
        self.streams.stop();
        // What is due of the sidecars is written while their plugins run, and a failure told
        // while the state is not locked.
        let sidecars = self
            .state
            .try_lock()
            .ok()
            .and_then(|mut state| state.sidecars.take());
        drop(sidecars);
        crate::plugins::stop();
    }

    fn connections(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Count a new connection as connected, and give it a number; none if the engine is
    /// ending, and the connection is to be closed at once.
    pub fn arrive(&self, stop: watch::Sender<bool>) -> Option<u64> {
        // The jobs on photos and the video jobs are made ready within the runtime, by the first
        // connection at the latest: the engine's own jobs asked before then run once they are.
        self.parts();
        self.video_parts();
        let mut connections = self.connections();
        if connections.closing {
            return None;
        }
        let id = self.next_connection.fetch_add(1, Ordering::Relaxed);
        connections.stops.insert(id, stop);
        self.presence.send_modify(|presence| {
            presence.connected += 1;
            presence.arrivals += 1;
        });
        Some(id)
    }

    /// Forget a connection that has ended. A gesture that it was sending ends.
    pub async fn leave(&self, id: u64) {
        self.transport.audition.cancel(Some(id));
        self.scopes.forget(id);
        // Retire the capture before native cleanup can wait behind another view operation.
        // The remaining sink cannot write through an ended capture while busy is held.
        let kicked =
            {
                let mut state = self.state.lock().await;
                if state.window.owner == Some(id) {
                    state.window_unbind("disconnect");
                }
                state.peers.remove(&id);
                let prefix = format!("{id}:");
                let native_prefix = format!("native:{id}:");
                if state.history.gesture().is_some_and(|(key, _)| {
                    key.starts_with(&prefix) || key.starts_with(&native_prefix)
                }) {
                    state.finish_gesture();
                }
                std::mem::take(&mut state.kicked)
            };
        self.log_kicked(kicked);
        self.connections().stops.remove(&id);
        self.presence
            .send_modify(|presence| presence.connected -= 1);
        self.end_preview_of(id).await;
        self.viewer.forget(id).await;
        // The tool of photos that it bound, and the jobs on photos that it asked (photo spec
        // §11.1).
        crate::photo::tools::session::left(self, id).await;
        crate::photo::jobs::left(self, id);
    }

    /// End the Live Preview that the connection `id` turned on last, as it ends.
    async fn end_preview_of(&self, id: u64) {
        let mut owner = self.preview_owner.lock().await;
        if *owner != Some(id) {
            return;
        }
        *owner = None;
        let off = RawValue::from_string(r#"{"on": false}"#.to_owned()).expect("it is JSON");
        let _ = self
            .transport
            .viewer_preview("viewer.preview", Some(&off))
            .await;
    }

    /// Stop every connection, and take no more.
    pub fn close_all(&self) {
        let mut connections = self.connections();
        connections.closing = true;
        for stop in connections.stops.values() {
            let _ = stop.send(true);
        }
    }

    /// Tell clients of a save failure and when the project can be saved again.
    pub async fn report_save_status(&self, message: Option<&str>) {
        let line = if let Some(message) = message {
            log("save_failed", &json!({ "message": message }));
            rpc::notification_line(
                "engine.error",
                &json!({ "message": message, "kind": "save" }),
            )
        } else {
            rpc::notification_line("engine.saved", &json!({}))
        };
        let mut state = self.state.lock().await;
        state.broadcast(&line);
        let kicked = std::mem::take(&mut state.kicked);
        drop(state);
        self.log_kicked(kicked);
    }

    fn log_kicked(&self, kicked: Vec<(u64, Kind)>) {
        for (id, kind) in kicked {
            log_kicked(id, Some(kind), self.limits);
        }
    }

    /// Queue the answer to a request, let the state go, and then log what is to be logged. A
    /// connection that was closed by the notification that went before it is not answered.
    fn finish(
        &self,
        mut state: MutexGuard<'_, State>,
        connection: &Connection,
        line: Line,
    ) -> Reply {
        let reply = if state.peers.contains_key(&connection.id) {
            match connection.queue(line) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            }
        } else {
            Reply::Refused(Refused::Closed)
        };
        let kicked = std::mem::take(&mut state.kicked);
        drop(state);
        self.log_kicked(kicked);
        reply
    }
}

/// Tell every connection that said hello what a proxy is at. This is called by the thread of the
/// maker of proxies, never by a task of the runtime.
fn tell_proxy(state: &Mutex<State>, note: &Note, limits: Limits) {
    let line = rpc::notification_line("media.proxy", note);
    let mut state = state.blocking_lock();
    if matches!(note.state, "queued" | "running" | "failed") {
        state.proxy_notes.insert(note.media.clone(), note.clone());
    } else {
        state.proxy_notes.remove(&note.media);
    }
    state.broadcast(&line);
    let kicked = std::mem::take(&mut state.kicked);
    drop(state);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

/// Analysis finishes on a blocking worker. A source removed or replaced meanwhile is not
/// announced as ready for a different media snapshot.
fn tell_waveform(
    state: &Mutex<State>,
    media: &Media,
    stream: Option<usize>,
    mix: Option<&[clavilux_model::ChannelSource]>,
    remix: Option<u16>,
    bins: Option<(u64, u64)>,
    limits: Limits,
) {
    let mut state = state.blocking_lock();
    if !state
        .history
        .project()
        .media
        .iter()
        .any(|found| found.id == media.id && found.identity == media.identity)
    {
        return;
    }
    let mut params = match stream {
        None => json!({"media":media.id}),
        Some(stream) => json!({"media":media.id, "stream":stream}),
    };
    if let Some(mix) = mix {
        params["mix"] = json!(mix);
    }
    if let Some(remix) = remix {
        params["remix"] = json!(remix);
    }
    // A chunk of the waveform (see `analysis::chunks`): the bins that it holds.
    if let Some((from, to)) = bins {
        params["from"] = json!(from);
        params["to"] = json!(to);
    }
    state.broadcast(&rpc::notification_line("media.waveform", &params));
    let kicked = std::mem::take(&mut state.kicked);
    drop(state);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

/// Set a proxy that was made on its media, by a change of the engine that is no step to undo,
/// unless the media is gone or is of another file. A proxy that the media has already (made
/// again after its file could not be opened or decoded) is not set again. Either way the
/// transport is given it, to read it again if it had given it up. The file of the proxy that
/// the media had before, if it was another one beside it that no other media has, is deleted.
/// This is called by the thread of the maker of proxies.
fn proxy_made(
    state: &Mutex<State>,
    dir: &Path,
    media: &str,
    proxy: &Proxy,
    limits: Limits,
) -> Made {
    let mut locked = state.blocking_lock();
    let Some(found) = locked
        .history
        .project()
        .media
        .iter()
        .find(|found| found.id == media)
    else {
        return Made::Gone;
    };
    if found.identity.digest != proxy.digest_of_source {
        return Made::Gone;
    }
    let before = found.proxy.clone();
    if before.as_ref() == Some(proxy) {
        if let Some(transport) = &locked.transport {
            transport.proxy_ready(media, PathBuf::from(&proxy.path));
        }
        return Made::Set;
    }
    let other_has = |path: &str| {
        locked.history.project().media.iter().any(|other| {
            other.id != media && other.proxy.as_ref().is_some_and(|proxy| proxy.path == path)
        })
    };
    let before = before.filter(|before| {
        before.path != proxy.path
            && Path::new(&before.path).parent() == Path::new(&proxy.path).parent()
            && !other_has(&before.path)
    });
    let set = Op::SetProxy {
        media: media.to_owned(),
        proxy: Some(proxy.clone()),
    };
    let made = match locked.history.apply_unrecorded(vec![set], "engine") {
        Ok(applied) => {
            locked.publish(&applied);
            if let Some(transport) = &locked.transport {
                transport.proxy_ready(media, PathBuf::from(&proxy.path));
            }
            Made::Set
        }
        Err(error) => {
            log(
                "proxy_failed",
                &json!({ "media": media, "message": error.to_string() }),
            );
            Made::Gone
        }
    };
    let kicked = std::mem::take(&mut locked.kicked);
    drop(locked);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
    if let (Some(before), Made::Set) = (before, made) {
        proxy::delete(dir, Path::new(&before.path));
    }
    made
}

/// What writes the passes of the recording of automation (T16, `play::record`): one thread that
/// takes them in the order the timeline monitor gives them and writes each as one transaction
/// ([`write_pass`]). The state is taken there, not on the thread of the monitor, which a request
/// that holds the state may be waiting on.
fn passes_written(
    state: &Arc<Mutex<State>>,
    limits: Limits,
    drained: std::sync::mpsc::Sender<()>,
) -> crate::play::record::Hook {
    let (passes, written) = std::sync::mpsc::channel::<crate::play::record::Commit>();
    let state = Arc::clone(state);
    let spawned = std::thread::Builder::new()
        .name("clavilux-record".into())
        .spawn(move || {
            while let Ok(commit) = written.recv() {
                write_pass(&state, commit, limits);
            }
            let _ = drained.send(());
        });
    if let Err(error) = spawned {
        log(
            "automation_record_failed",
            &json!({"message": format!("passes cannot be written: {error}")}),
        );
    }
    let passes = std::sync::Mutex::new(passes);
    Arc::new(move |commit| {
        let sent = passes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send(commit);
        if sent.is_err() {
            log(
                "automation_record_failed",
                &json!({"message": "the thread that writes passes has ended"}),
            );
        }
    })
}

/// Write a pass (T16): of its lanes, those that the project takes as one transaction made by
/// the kind of client that recorded it; a lane whose track, bus, VCA or setting is gone, or that
/// the project refuses, is left out and told of, so that the rest is not lost; one that would
/// change nothing is left out. Everyone is told `automation.written`. What a Punch In could not
/// write of a setting still there is given back to the monitor to be punched in again.
fn write_pass(state: &Mutex<State>, commit: crate::play::record::Commit, limits: Limits) {
    let crate::play::record::Commit { edit, by, punch } = commit;
    let lanes = match edit {
        clavilux_model::Edit::RecordPass { timeline, lanes } => (timeline, lanes),
        // Fill Range and Glide Range (T16b): one edit, written whole.
        clavilux_model::Edit::LaneFill { .. } => {
            write_whole(state, edit, by, limits);
            return;
        }
        _ => return,
    };
    let (timeline, lanes) = lanes;
    let mut locked = state.blocking_lock();
    // A project of its own, which each lane is tried on and which is then let go: a copy.
    let mut trial = Project::clone(locked.history.project());
    let (mut kept, mut failed, mut back) = (Vec::new(), Vec::new(), Vec::new());
    for lane in lanes {
        let one = clavilux_model::Edit::RecordPass {
            timeline: timeline.clone(),
            lanes: vec![lane.clone()],
        };
        match clavilux_model::expand(&mut trial, one) {
            Ok(_) => kept.push(lane),
            Err(clavilux_model::EditError::EmptyRange) => {}
            Err(error) => {
                let reason = serde_json::to_value(&error).unwrap_or_default()["reason"].clone();
                let mut told = serde_json::to_value(&lane.of).unwrap_or_default();
                told["path"] = json!(lane.path);
                told["reason"] = reason;
                failed.push(told);
                if punch
                    && crate::play::record::still_there(locked.history.project(), &timeline, &lane)
                {
                    back.push(lane);
                }
            }
        }
    }
    let written = kept.len();
    let revision = if kept.is_empty() {
        None
    } else {
        let edit = clavilux_model::Edit::RecordPass {
            timeline: timeline.clone(),
            lanes: kept,
        };
        match locked.apply_changes_locked(by, None, None, Instant::now(), |_| {
            Ok(vec![Change::Edit(edit)])
        }) {
            Ok(result) => Some(result.revision),
            Err(WorkedOutError::Input(fault) | WorkedOutError::Apply(fault)) => {
                log(
                    "automation_record_failed",
                    &json!({"message": fault.message, "data": fault.data}),
                );
                failed.push(json!({"reason": fault.data.as_ref()
                    .and_then(|data| data.get("reason")).cloned().unwrap_or(json!("refused"))}));
                None
            }
        }
    };
    if !failed.is_empty() {
        log(
            "automation_record_failed",
            &json!({"timeline": timeline, "failed": failed}),
        );
    }
    let told = json!({
        "timeline": timeline,
        "punch": punch,
        "lanes": if revision.is_some() { written } else { 0 },
        "revision": revision,
        "failed": failed,
    });
    locked.broadcast(&rpc::notification_line("automation.written", &told));
    if !back.is_empty() {
        if let Some(transport) = &locked.transport {
            let _ = transport.automation(crate::play::record::Order::GiveBack {
                timeline: timeline.clone(),
                lanes: back,
            });
        }
    }
    let kicked = std::mem::take(&mut locked.kicked);
    drop(locked);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

/// Write an edit of the recording of automation that is not a pass (Fill Range, Glide Range;
/// T16b) as one transaction, and tell everyone `automation.written`, as a pass is told.
fn write_whole(state: &Mutex<State>, edit: clavilux_model::Edit, by: Kind, limits: Limits) {
    let clavilux_model::Edit::LaneFill {
        timeline,
        lanes,
        from,
        to,
        glide,
    } = edit
    else {
        return;
    };
    let mut locked = state.blocking_lock();
    // Each lane tried on a copy, so that one that cannot be written (its track locked or gone
    // since) leaves the rest to be written, and is told of (T16b's review).
    let mut trial = Project::clone(locked.history.project());
    let (mut kept, mut failed) = (Vec::new(), Vec::new());
    for lane in lanes {
        let one = clavilux_model::Edit::LaneFill {
            timeline: timeline.clone(),
            lanes: vec![lane.clone()],
            from,
            to,
            glide,
        };
        match clavilux_model::expand(&mut trial, one) {
            Ok(_) => kept.push(lane),
            Err(clavilux_model::EditError::EmptyRange) => {}
            Err(error) => {
                let reason = serde_json::to_value(&error).unwrap_or_default()["reason"].clone();
                let mut told = serde_json::to_value(&lane.of).unwrap_or_default();
                told["path"] = json!(lane.path);
                told["reason"] = reason;
                failed.push(told);
            }
        }
    }
    let written = kept.len();
    let revision = if kept.is_empty() {
        None
    } else {
        let edit = clavilux_model::Edit::LaneFill {
            timeline: timeline.clone(),
            lanes: kept,
            from,
            to,
            glide,
        };
        match locked.apply_changes_locked(by, None, None, Instant::now(), |_| {
            Ok(vec![Change::Edit(edit)])
        }) {
            Ok(result) => Some(result.revision),
            Err(WorkedOutError::Input(fault) | WorkedOutError::Apply(fault)) => {
                log(
                    "automation_record_failed",
                    &json!({"message": fault.message, "data": fault.data}),
                );
                failed.push(json!({"reason": fault.data.as_ref()
                    .and_then(|data| data.get("reason")).cloned().unwrap_or(json!("refused"))}));
                None
            }
        }
    };
    if !failed.is_empty() {
        log(
            "automation_record_failed",
            &json!({"timeline": timeline, "failed": failed}),
        );
    }
    let told = json!({
        "timeline": timeline,
        "punch": false,
        "lanes": if revision.is_some() { written } else { 0 },
        "revision": revision,
        "failed": failed,
    });
    locked.broadcast(&rpc::notification_line("automation.written", &told));
    let kicked = std::mem::take(&mut locked.kicked);
    drop(locked);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

/// `automation.record`, `automation.touch`, `automation.punch`: the recording of automation of
/// the timeline monitor (T16, `play::record`). A touch is answered at once, once it is checked
/// against the project and recording is on.
async fn automation_call(
    engine: &Engine,
    kind: Kind,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Value, Fault> {
    let (order, answer) = crate::play::record::read(method, params, kind)?;
    if answer.is_none() {
        read_project(engine, |project| {
            crate::play::record::check(project, &order)
        })
        .await?;
        if !engine.transport.recording() {
            return Err(Fault::new(
                rpc::TRANSPORT_FAILED,
                "automation is not being recorded: automation.record turns it on",
            )
            .with_data(json!({"reason": "not_recording"})));
        }
    }
    engine.transport.automation(order)?;
    match answer {
        Some(answer) => answer.await.map_err(|_| {
            Fault::new(rpc::TRANSPORT_FAILED, "the timeline monitor has stopped")
                .with_data(json!({"reason": "stopped"}))
        })?,
        None => Ok(json!({})),
    }
}

/// Read-only parameter catalogue, derived from the exact model used by lane validation.
async fn automation_parameters(engine: &Engine, params: Option<&RawValue>) -> Result<Value, Fault> {
    use clavilux_model::audio::{automation as a, param::LaneScale};
    use clavilux_model::{LanesOf, TrackKind};
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Asked {
        timeline: String,
        of: LanesOf,
    }
    let asked: Asked = rpc::params(
        "automation.parameters",
        r#"{"timeline":"t1","of":{"track":"A1"}}"#,
        params,
    )?;
    let state = engine.state.lock().await;
    let timeline = state
        .history
        .project()
        .timelines
        .iter()
        .find(|t| t.id == asked.timeline)
        .ok_or_else(|| Fault::params("timeline is missing"))?;
    let owner = match &asked.of {
        LanesOf::Track(id) => timeline
            .tracks
            .iter()
            .find(|t| t.id == *id && t.kind == TrackKind::Audio)
            .map(|t| a::Owner::Strip {
                strip: &t.audio.strip,
                mute: t.audio.mute,
                bus: false,
            }),
        LanesOf::Bus(id) => timeline
            .buses
            .iter()
            .find(|b| b.id == *id)
            .map(|b| a::Owner::Strip {
                strip: &b.strip,
                mute: b.mute,
                bus: true,
            }),
        LanesOf::Vca(id) => timeline
            .vcas
            .iter()
            .find(|v| v.id == *id)
            .map(a::Owner::Vca),
    }
    .ok_or_else(|| Fault::params("automation owner is missing"))?;
    let view = a::view(owner);
    let parameters: Vec<_> = a::paths(owner).into_iter().filter_map(|path| {
        let value = a::fixed_value(&view, &path)?;
        let kind = a::kind_of(&view, &path)?;
        let (min, max) = a::range_of(owner, &path, value);
        // Legal negative levels are unbounded; the UI shares the mixer's silence stop.
        #[allow(clippy::float_cmp, reason = "exact sentinel supplied by the parameter schema")]
        let display_min = if min == -f64::MAX { f64::from(clavilux_audio::constants::SILENCE_DB) } else { min };
        Some(json!({ "path": path, "kind": kind, "scale": LaneScale::of_path(&path), "value": value, "min": min, "max": max, "display_min": display_min, "display_max": max }))
    }).collect();
    Ok(json!({ "revision": state.history.revision(), "of": asked.of, "parameters": parameters }))
}

/// The params of `automation.copy`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyParams {
    timeline: String,
    of: Vec<clavilux_model::LanesOf>,
    #[serde(default)]
    from: Option<clavilux_model::Time>,
    #[serde(default)]
    to: Option<clavilux_model::Time>,
    #[serde(default)]
    at: Option<clavilux_model::Time>,
}

/// `automation.copy` (T16b, p. 3913): of the tracks, buses and VCAs named, the lanes of the
/// categories of recording that are on, over a range (`from`, `to`) or at a time (`at`, a
/// snapshot), for a client to keep and paste with the edit `automation_paste`.
async fn automation_copy(engine: &Engine, params: Option<&RawValue>) -> Result<Value, Fault> {
    let asked: CopyParams = rpc::params(
        "automation.copy",
        r#"{"timeline": "t1", "of": [{"track": "A1"}], "from"?: {"ticks": 0, "scale": 48000}, "to"?: {"ticks": 48000, "scale": 48000}, "at"?: {"ticks": 0, "scale": 48000}}"#,
        params,
    )?;
    let range = match (asked.from, asked.to) {
        (Some(from), Some(to)) => Some((from, to)),
        (None, None) => None,
        _ => {
            return Err(Fault::params("give both from and to, or neither")
                .with_data(json!({"reason": "range"})))
        }
    };
    read_project(engine, |project| {
        let timeline = project
            .timelines
            .iter()
            .find(|t| t.id == asked.timeline)
            .ok_or_else(|| {
                Fault::params(format!("there is no timeline {}", asked.timeline)).with_data(
                    json!({"reason": "missing", "what": "timeline", "id": asked.timeline}),
                )
            })?;
        let lanes = clavilux_model::edit::copy_lanes(timeline, &asked.of, range, asked.at)
            .map_err(|error| {
                let data = serde_json::to_value(&error).unwrap_or_default();
                Fault::params(error.to_string()).with_data(data)
            })?;
        Ok(json!({ "lanes": lanes }))
    })
    .await
}

/// Make the proxy of media again, as the transport asks when its file cannot be opened or
/// decoded. This is called by the transport's own thread.
fn make_again(state: &Mutex<State>, media: &str, repair: bool) {
    let state = state.blocking_lock();
    let project = state.history.project();
    if let Some(found) = project.media.iter().find(|found| found.id == media) {
        if repair {
            state.proxies.repair(found);
        } else {
            state.proxies.again(found);
        }
    }
}

/// Tell every connection that said hello the state of the transport. This is called by the
/// transport's own thread, never by a task of the runtime: it waits for the state of the
/// engine, which is held only for moments.
fn tell(state: &Mutex<State>, status: &serde_json::Value, limits: Limits) {
    let line = rpc::notification_line("transport.state", status);
    let mut state = state.blocking_lock();
    state.broadcast(&line);
    let kicked = std::mem::take(&mut state.kicked);
    drop(state);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

fn tell_render(state: &Mutex<State>, note: &serde_json::Value, limits: Limits) {
    let mut state = state.blocking_lock();
    state.broadcast(&rpc::notification_line("render.progress", note));
    let kicked = std::mem::take(&mut state.kicked);
    drop(state);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

/// Tell every connection that said hello `method` with `params`, from a thread that is no task
/// of the runtime: the render queue's (`render.queue.changed`, `render.queue.progress`).
fn tell_named(state: &Mutex<State>, method: &str, params: &serde_json::Value, limits: Limits) {
    let mut state = state.blocking_lock();
    state.broadcast(&rpc::notification_line(method, params));
    let kicked = std::mem::take(&mut state.kicked);
    drop(state);
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

/// What tells every connection that said hello of a grade that the software adapter does not draw
/// (`engine.error` of the kind `software_grade`), as [`Graphics::tell_refusals`] calls it. That
/// is on the thread that draws, which may be one of the runtime, where the state is not to be
/// waited for: so it is told from a thread of its own.
fn refusal_teller(state: &Arc<Mutex<State>>, limits: Limits) -> crate::gpu::Teller {
    let state = Arc::downgrade(state);
    Arc::new(move |refusal: &clavilux_compose::Refusal| {
        let params = json!({
            "message": refusal.message,
            "kind": "software_grade",
            "drawn": refusal.drawn.name(),
            "correctors": refusal.correctors,
            "most": refusal.most,
        });
        let state = state.clone();
        let spawned = std::thread::Builder::new()
            .name("clavilux-tell-refusal".into())
            .spawn(move || {
                if let Some(state) = state.upgrade() {
                    tell_named(&state, "engine.error", &params, limits);
                }
            });
        if let Err(error) = spawned {
            log(
                "grade_refusal_not_told",
                &json!({ "message": error.to_string() }),
            );
        }
    })
}

/// The writer of the sidecars of camera raw of an engine, through the sources of the process,
/// which tells every connection of a sidecar that could not be written; none where its thread
/// cannot be started (which is logged).
fn sidecars_of(state: &Arc<Mutex<State>>, limits: Limits) -> Option<crate::sidecars::Sidecars> {
    let report = sidecar_report(state, limits);
    let started = crate::sidecars::Sidecars::of(clavilux_media::raw::shared(), report);
    if let Err(error) = &started {
        log(
            "sidecars_not_started",
            &json!({ "message": error.to_string() }),
        );
    }
    started.ok()
}

/// What tells every connection that said hello of a sidecar that could not be written: what the
/// writer of sidecars calls, once of each media (see [`tell_sidecar`]).
fn sidecar_report(state: &Arc<Mutex<State>>, limits: Limits) -> Box<crate::sidecars::Report> {
    let state = Arc::downgrade(state);
    Box::new(move |failed: crate::sidecars::Failed| {
        if let Some(state) = state.upgrade() {
            tell_sidecar(&state, &failed, limits);
        }
    })
}

/// Tell every connection that said hello that the sidecar of media could not be written, as a
/// save that fails is told (`engine.error`, of the kind `sidecar`), and log it. This is called by
/// the thread of the sidecars, holding nothing.
fn tell_sidecar(state: &Mutex<State>, failed: &crate::sidecars::Failed, limits: Limits) {
    let message = format!(
        "the sidecar of {} cannot be written: {}",
        failed.path, failed.message
    );
    let line = rpc::notification_line(
        "engine.error",
        &json!({
            "message": message,
            "kind": "sidecar",
            "media": failed.media,
            "path": failed.path,
        }),
    );
    let mut state = state.blocking_lock();
    state.broadcast(&line);
    let kicked = std::mem::take(&mut state.kicked);
    drop(state);
    log(
        "sidecar_failed",
        &json!({ "media": failed.media, "path": failed.path, "message": failed.message }),
    );
    for (id, kind) in kicked {
        log_kicked(id, Some(kind), limits);
    }
}

impl State {
    pub(crate) fn connection_queue(&self, connection: u64) -> Option<queue::Sender> {
        self.peers.get(&connection).map(|peer| peer.queue.clone())
    }

    /// Queue a line on every connection that said hello. A connection whose queue is full is
    /// closed, so that it never misses a single message and then goes on.
    fn broadcast(&mut self, line: &Line) {
        let mut gone = Vec::new();
        for (id, peer) in &self.peers {
            if let Err(refused) = peer.queue.push(line.clone()) {
                gone.push((*id, refused));
            }
        }
        for (id, refused) in gone {
            if let Some(peer) = self.peers.remove(&id) {
                let _ = peer.stop.send(true);
                if refused == Refused::Full {
                    self.kicked.push((id, peer.kind));
                }
            }
        }
    }

    /// Save the project as it is now, and tell everyone what changed, after what a gesture
    /// changed that was held. Gives what was done, as it is written.
    fn publish(&mut self, applied: &Applied) -> Box<RawValue> {
        self.publish_with_sidecars(applied).0
    }

    fn publish_with_sidecars(&mut self, applied: &Applied) -> (Box<RawValue>, Vec<String>) {
        self.flush();
        // The streams of media that the engine read (T3c), and what the AI features find of the
        // project that nothing draws (video spec §7.5), change neither picture nor sound: a
        // Window that is being dragged goes on.
        if applied
            .done
            .iter()
            .all(|op| matches!(op, Op::SetMediaStreams { .. }) || crate::video_ai::unseen(op))
        {
            self.save_and_draw_unseen(applied);
        } else {
            self.save_and_draw(applied);
        }
        let done = serde_json::value::to_raw_value(&applied.done)
            .expect("an operation is written as JSON");
        self.tell(
            None,
            applied.revision,
            &applied.by,
            &applied.made_by,
            &done,
            applied.next_id,
        );
        let kept = self.took_media(&applied.done, &applied.by);
        self.photos_changed(&applied.done);
        self.video_changed();
        (done, kept)
    }

    /// Save the project as it is now and draw it, as a transaction of a gesture changed it, and
    /// tell everyone what changed if [`TELL_EVERY`] has gone by since a change was last told,
    /// or the gesture ended (`ends`); else hold it, to be told with what follows of the gesture,
    /// which is the one it `begins` or the one whose changes are held. Gives what was
    /// done, as it is written, and when what is held is to be told, where a task is to wait for
    /// it.
    fn publish_in_gesture(
        &mut self,
        applied: &Applied,
        begins: bool,
        ends: bool,
        now: Instant,
    ) -> (Box<RawValue>, Option<Instant>) {
        // What is held is of one gesture: that of another is told before this one begins.
        if begins {
            self.flush();
        }
        self.save_and_draw(applied);
        self.photos_changed(&applied.done);
        // What the project asks of models is looked at as the gesture ends, not within it.
        if ends {
            self.video_changed();
        }
        let done = serde_json::value::to_raw_value(&applied.done)
            .expect("an operation is written as JSON");
        let held = self.held.get_or_insert_with(|| Held {
            base: applied.revision - 1,
            revision: applied.revision,
            done: Vec::new(),
            by: applied.by.clone(),
            made_by: applied.made_by.clone(),
            next_id: applied.next_id,
        });
        held.revision = applied.revision;
        held.next_id = applied.next_id;
        held.done.extend(applied.done.iter().cloned());
        let due = self.told_at.map(|told| told + TELL_EVERY);
        if ends || due.is_none_or(|due| due <= now) {
            self.flush();
            return (done, None);
        }
        if self.tell_at.is_some() {
            return (done, None);
        }
        self.tell_at = due;
        (done, due)
    }

    /// Tell everyone what a gesture changed that was held, if anything was.
    fn flush(&mut self) {
        self.tell_at = None;
        let Some(held) = self.held.take() else {
            return;
        };
        let done =
            serde_json::value::to_raw_value(&held.done).expect("an operation is written as JSON");
        let base = (held.base + 1 != held.revision).then_some(held.base);
        self.tell(
            base,
            held.revision,
            &held.by,
            &held.made_by,
            &done,
            held.next_id,
        );
        let kept = self.took_media(&held.done, &held.by);
        if !kept.is_empty() {
            self.notify_all(
                "media.sidecarsKept",
                &json!({
                    "revision": held.revision,
                    "sidecars_kept": kept,
                    "by": held.by,
                }),
            );
        }
    }

    /// Keep the project as it is now, which `applied` made of the one before, and have the
    /// transport draw it.
    fn save_and_draw(&mut self, applied: &Applied) {
        self.window_project_changed();
        self.save_and_draw_unseen(applied);
    }

    /// As [`State::save_and_draw`], for a change that nothing shown depends on: what the Window
    /// controls hold of the project is not checked again.
    ///
    /// The saver and the monitors are each given the pointer that the project is shared by
    /// (`History::snapshot`), and none a copy of it: telling them costs the same for a large
    /// project as for a small one. The saver writes on its own thread and the monitors draw on
    /// theirs, each the project that it was given, whatever is done to the history after.
    ///
    /// The saver is told what was done as well, and keeps the revision by a record of it in
    /// the journal of the project, not by writing the project again (`Saver::committed`): so
    /// every revision of the history comes through here, in order, with what made it.
    fn save_and_draw_unseen(&mut self, applied: &Applied) {
        let project = self.history.snapshot();
        if let Some(saver) = &self.saver {
            saver.committed(Arc::clone(&project), applied.next_id, &applied.done);
        }
        if let Some(transport) = &self.transport {
            transport.project_changed(&project, self.history.revision());
        }
    }

    /// Tell everyone of a change, and the maker of proxies.
    fn tell(
        &mut self,
        base: Option<u64>,
        revision: u64,
        by: &str,
        made_by: &str,
        done: &RawValue,
        next_id: u64,
    ) {
        let changed = Changed {
            revision,
            base,
            by,
            made_by,
            done,
            next_id,
        };
        self.broadcast(&rpc::notification_line("project.changed", &changed));
        self.told_at = Some(Instant::now());
        for note in self.proxies.project_changed(self.history.project()) {
            self.broadcast(&rpc::notification_line("media.proxy", &note));
        }
    }

    /// Have the maker of proxies make those of media that `done` added, and the writer of
    /// sidecars write those of media whose settings of camera raw `done` set (`set_media_raw`,
    /// of a transaction, a gesture or a step back or forth).
    ///
    /// `by` is the kind of client that asked. Only the desktop's changes are written beside
    /// their files: the engine has no notion yet of the folders that the agent may write to,
    /// so a change of the agent, and of the command line that it runs, is given as the agent's
    /// with no folders, and is kept in the project alone.
    fn took_media(&self, done: &[Op], by: &str) -> Vec<String> {
        let added = done
            .iter()
            .filter_map(|op| match op {
                Op::AddMedia { media, .. } => Some(media.id.clone()),
                Op::RelinkMedia { id, .. } | Op::ReplaceMedia { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if !added.is_empty() {
            self.proxies.imported(self.history.project(), &added);
        }
        if let Some(sidecars) = &self.sidecars {
            let writer = if by == Kind::Desktop.as_str() {
                crate::sidecars::Writer::User
            } else {
                crate::sidecars::Writer::Agent { roots: Vec::new() }
            };
            return sidecars.changed(self.history.project(), done, &writer);
        }
        Vec::new()
    }

    /// Switch the writing of sidecars on or off where `on` says (`raw.configure`), and say
    /// whether they are written now: never by an engine that has no writer of them.
    pub(crate) fn configure_sidecars(&self, on: Option<bool>) -> bool {
        let Some(sidecars) = &self.sidecars else {
            return false;
        };
        if let Some(on) = on {
            sidecars.configure(on);
        }
        sidecars.on()
    }

    /// Tell the modules of photos of a revision, with the project that it is at (photo spec
    /// §11.1): the analyses that its beauty and reshape layers need are asked of the jobs. That
    /// never waits, and never takes the state.
    fn photos_changed(&self, done: &[Op]) {
        if let Some(hooks) = &self.photo {
            crate::photo::analysis::after(hooks, &self.history.snapshot(), done);
        }
    }

    /// Tell the fill of the video jobs of a revision, with the project that it is at (video spec
    /// §7.6): what the project asks of models that is not made yet is asked of the video jobs as
    /// the engine's own, on the fill's thread. That never waits, and never takes the state.
    fn video_changed(&self) {
        if let Some(hooks) = &self.video {
            crate::video_ai::fill::after(hooks, &self.history.snapshot());
        }
    }

    /// The project as it is now, by the pointer that it is shared by.
    pub(crate) fn snapshot(&self) -> Arc<Project> {
        self.history.snapshot()
    }

    /// The revision that the project is at.
    pub(crate) fn revision(&self) -> u64 {
        self.history.revision()
    }

    /// Changes (operations and edits, as the wire writes them) applied as one transaction of a
    /// client of `kind`: one step, saved, published and told, as `transaction.apply` applies one
    /// given no revision (photo spec §11.1). Its revision.
    ///
    /// # Errors
    /// A change is none, or the transaction is refused.
    pub(crate) fn apply_for(&mut self, kind: Kind, changes: Vec<Value>) -> Result<u64, Fault> {
        self.apply_for_named(kind, changes)
            .map(|(revision, _)| revision)
    }

    /// [`State::apply_for`], with the ids that the names of the transaction (`$layer`) were
    /// given, as `transaction.apply` answers them.
    ///
    /// # Errors
    /// As [`State::apply_for`].
    pub(crate) fn apply_for_named(
        &mut self,
        kind: Kind,
        changes: Vec<Value>,
    ) -> Result<(u64, BTreeMap<String, String>), Fault> {
        match self.apply_changes_locked(kind, None, None, Instant::now(), |_| Ok(changes)) {
            Ok(result) => Ok((result.revision, result.names)),
            Err(WorkedOutError::Input(fault) | WorkedOutError::Apply(fault)) => Err(fault),
        }
    }

    /// Operations of the engine's own that are no step (`History::apply_unrecorded`, as the
    /// streams of media that the engine read are set), saved, published and told. Its revision.
    ///
    /// # Errors
    /// The operations are refused.
    pub(crate) fn apply_engine_own(&mut self, ops: Vec<Op>) -> Result<u64, Fault> {
        let applied = self
            .history
            .apply_unrecorded(ops, "engine")
            .map_err(|error| Fault::refused(&error))?;
        self.publish(&applied);
        Ok(applied.revision)
    }

    /// A notification to the connection `connection` alone, as the Window controls tell the
    /// connection that bound them: dropped where it is gone, and the connection closed where it
    /// cannot take it. Not `tell`, which tells every connection of a change.
    pub(crate) fn tell_connection(&self, connection: u64, method: &str, params: &Value) {
        if let Some(peer) = self.peers.get(&connection) {
            if peer
                .queue
                .push(rpc::notification_line(method, params))
                .is_err()
            {
                let _ = peer.stop.send(true);
            }
        }
    }

    /// A notification to every connection that said hello, as the video jobs tell how they go
    /// (video spec §7.1): a connection that cannot take it is closed, as
    /// [`State::tell_connection`] closes one.
    pub(crate) fn notify_all(&self, method: &str, params: &Value) {
        let line = rpc::notification_line(method, params);
        for peer in self.peers.values() {
            if peer.queue.push(line.clone()).is_err() {
                let _ = peer.stop.send(true);
            }
        }
    }

    /// End the gesture that is going on where it was sent nothing for [`GESTURE_IDLE`].
    fn end_idle_gesture(&mut self, now: Instant) {
        if self.window_keeps_gesture() {
            return;
        }
        if self.history.gesture().is_some()
            && self
                .gesture_last
                .is_none_or(|last| last + GESTURE_IDLE <= now)
        {
            self.finish_gesture();
        }
    }

    /// The shared tail of disconnect, idle, and an explicitly finished native gesture.
    fn finish_gesture(&mut self) {
        self.history.end_gesture();
        self.gesture_last = None;
        self.flush();
        // A gesture that ends with no transaction of its own (idle, a connection gone, a native
        // gesture finished) hands the project as it left it to the fill (video spec §7.6).
        self.video_changed();
    }

    /// Reserve an owned token without writing the project or ending any current gesture.
    fn begin_owned_gesture(&mut self, owner: u64, base: u64) -> Result<OwnedGesture, Fault> {
        if base != self.history.revision() {
            return Err(stale_revision(base, self.history.revision()));
        }
        self.next_owned_gesture += 1;
        Ok(OwnedGesture {
            owner,
            key: format!("native:{owner}:{}", self.next_owned_gesture),
            base,
            last_own: None,
        })
    }

    /// Finish without inventing a final operation. An unwritten token changes no history.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "finishing consumes the token so an unwritten token cannot subsequently write"
    )]
    fn finish_owned_gesture(&mut self, owner: u64, gesture: OwnedGesture) -> Result<(), Fault> {
        self.check_owned_gesture(owner, &gesture)?;
        if gesture.last_own.is_some() {
            self.finish_gesture();
        }
        Ok(())
    }

    fn check_owned_gesture(&self, owner: u64, gesture: &OwnedGesture) -> Result<(), Fault> {
        if owner != gesture.owner {
            return Err(
                Fault::new(rpc::REFUSED, "the gesture belongs to another connection")
                    .with_data(json!({"reason":"gesture_owner"})),
            );
        }
        let expected = gesture.last_own.unwrap_or(gesture.base);
        let actual = self.history.revision();
        if !self.history.takes_revision(expected, None) {
            return Err(stale_revision(expected, actual));
        }
        if gesture.last_own.is_some() && !gesture.matches_open(self.history.gesture()) {
            return Err(Fault::new(
                rpc::REFUSED,
                "the gesture has ended or another gesture replaced it",
            )
            .with_data(json!({"reason":"stale_gesture"})));
        }
        Ok(())
    }

    /// Commit prepared changes, finish their names, and publish through the same path for
    /// both wire and worked-out transactions. The caller holds State throughout.
    fn apply_prepared(
        &mut self,
        requested: Vec<Change>,
        mut names: names::Names,
        kind: Kind,
        gesture: Option<(&str, bool)>,
        now: Instant,
    ) -> Result<PreparedResult, Fault> {
        let changed = match gesture {
            Some((key, end)) => {
                self.history
                    .change_in_gesture(requested, kind.as_str(), &mut names, key, end)
            }
            None => self
                .history
                .change_with(requested, kind.as_str(), &mut names),
        }
        .map_err(|error| {
            if matches!(error, clavilux_model::TransactionError::Empty)
                && gesture.is_some_and(|(key, end)| {
                    !end && self.history.gesture().is_some_and(|(open, _)| open == key)
                })
            {
                self.gesture_last = Some(now);
            }
            // Wire end=true also ends a matching gesture when applying it fails.
            if gesture.is_some() && self.history.gesture().is_none() {
                self.gesture_last = None;
                self.flush();
            }
            Fault::refused(&error)
        })?;
        let applied = &changed.applied;
        let names = names.finish();
        let mut sidecars_kept = Vec::new();
        let (done, due) = if gesture.is_some() {
            let going_on = self.history.gesture().is_some();
            self.gesture_last = going_on.then_some(now);
            self.publish_in_gesture(applied, !changed.merged, !going_on, now)
        } else {
            let (done, kept) = self.publish_with_sidecars(applied);
            sidecars_kept = kept;
            (done, None)
        };
        Ok(PreparedResult {
            revision: applied.revision,
            done,
            next_id: applied.next_id,
            names,
            clamped: changed.clamped,
            sidecars_kept,
            due,
        })
    }

    /// Calculate against the locked project, then parse, prepare, and commit under that lock.
    fn apply_worked_out_locked(
        &mut self,
        kind: Kind,
        revision: Option<u64>,
        owned: Option<(u64, &mut OwnedGesture)>,
        now: Instant,
        work: impl FnOnce(&Project) -> Result<Vec<Value>, Fault>,
    ) -> Result<PreparedResult, WorkedOutError> {
        self.apply_changes_locked(kind, revision, owned, now, work)
    }

    /// [`State::apply_worked_out_locked`] of operations and edits written as JSON, or of changes
    /// that the engine made (see [`WorkedOut`]).
    fn apply_changes_locked<W: WorkedOut>(
        &mut self,
        kind: Kind,
        revision: Option<u64>,
        owned: Option<(u64, &mut OwnedGesture)>,
        now: Instant,
        work: impl FnOnce(&Project) -> Result<Vec<W>, Fault>,
    ) -> Result<PreparedResult, WorkedOutError> {
        if let Some((owner, gesture)) = &owned {
            self.check_owned_gesture(*owner, gesture)
                .map_err(WorkedOutError::Apply)?;
        }
        self.end_idle_gesture(now);
        if let Some((owner, gesture)) = &owned {
            // Idle may have ended an otherwise current token. Native input must not reopen it.
            self.check_owned_gesture(*owner, gesture)
                .map_err(WorkedOutError::Apply)?;
        }
        let key = owned.as_ref().map(|(_, gesture)| gesture.key.as_str());
        if let Some(revision) =
            revision.filter(|revision| !self.history.takes_revision(*revision, key))
        {
            return Err(WorkedOutError::Apply(stale_revision(
                revision,
                self.history.revision(),
            )));
        }
        let mut ops = Vec::new();
        for (index, op) in work(self.history.project())
            .map_err(WorkedOutError::Input)?
            .into_iter()
            .enumerate()
        {
            ops.push(op.input(index).map_err(WorkedOutError::Input)?);
        }
        let names = names::prepare(&mut ops).map_err(|error| {
            WorkedOutError::Input(
                Fault::params(error.to_string()).with_data(json!({"reason":error.reason})),
            )
        })?;
        // Native endings are explicit and only follow a successful commit. Never use the
        // wire end=true semantics, which end even when applying the changes fails.
        let result = self
            .apply_prepared(
                ops.into_iter().map(|input| input.change).collect(),
                names,
                kind,
                key.map(|key| (key, false)),
                now,
            )
            .map_err(WorkedOutError::Apply)?;
        if let Some((_, gesture)) = owned {
            gesture.last_own = Some(result.revision);
        }
        Ok(result)
    }
}

/// Tell what a gesture changed that is held once it is due, as [`State::publish_in_gesture`]
/// asks: unless it was told before, with something else.
fn tell_when_due(engine: &Engine, due: Instant) {
    let state = Arc::clone(&engine.state);
    let limits = engine.limits;
    tokio::spawn(async move {
        let mut due = due;
        loop {
            tokio::time::sleep_until(due.into()).await;
            let mut locked = state.lock().await;
            match locked.tell_at {
                Some(at) if at > Instant::now() => due = at,
                Some(_) => {
                    locked.flush();
                    let kicked = std::mem::take(&mut locked.kicked);
                    drop(locked);
                    for (id, kind) in kicked {
                        log_kicked(id, Some(kind), limits);
                    }
                    return;
                }
                None => return,
            }
        }
    });
}

/// The params of `project.changed`.
#[derive(Serialize)]
struct Changed<'a> {
    revision: u64,
    /// The revision that `done` applies to, where it is not the one before `revision`: what a
    /// gesture changed, held and told at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<u64>,
    by: &'a str,
    made_by: &'a str,
    done: &'a RawValue,
    next_id: u64,
}

/// How a request was answered.
pub enum Reply {
    /// With an error, which is queued once the request is done with.
    Error(Fault),
    /// Its answer was queued already, in its order among the notifications.
    Queued,
    /// Its answer could not be queued, and the connection is to be closed.
    Refused(Refused),
}

impl From<Fault> for Reply {
    fn from(fault: Fault) -> Self {
        Reply::Error(fault)
    }
}

fn job_lane(kind: Option<Kind>, method: &str) -> Option<&'static str> {
    match method {
        "still.import" | "still.import.cancel" if kind == Some(Kind::Desktop) => {
            Some("still.import")
        }
        "media.import" | "media.import.cancel" if kind == Some(Kind::Desktop) => {
            Some("media.import")
        }
        "timeline.import" | "timeline.import.cancel" => Some("timeline.import"),
        "ai.import" | "ai.import.cancel" => Some("ai.import"),
        "ai.verify" => Some("ai.verify"),
        "render.hdr.preview" | "render.hdr.preview.cancel" => Some("render.hdr.preview"),
        "sound.match_dialogue" | "sound.dialogue_profile" | "sound.measure.cancel" => {
            Some("sound.measure")
        }
        _ => None,
    }
}

/// Answer one line that a client sent. Gives why the connection is to be closed, if it is.
pub async fn handle(
    engine: &Arc<Engine>,
    connection: &mut Connection,
    request_bytes: &[u8],
) -> Result<(), Refused> {
    let request_bytes = request_bytes.strip_suffix(b"\r").unwrap_or(request_bytes);
    if request_bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(());
    }
    let request = match rpc::parse(request_bytes) {
        Ok(request) => request,
        Err((id, fault)) => return connection.queue(rpc::error_line(id, &fault)),
    };
    // The engine takes no notifications from clients.
    let Some(id) = request.id else {
        return Ok(());
    };
    if connection.kind.is_some() {
        let lane = job_lane(connection.kind, &request.method);
        if let Some(lane) = lane {
            connection
                .background
                .retain(|_, sender| !sender.is_closed());
            if request.method.ends_with(".cancel") {
                if let Err(fault) = rpc::no_params(&request.method, request.params) {
                    return connection.queue(rpc::error_line(Some(id), &fault));
                }
                let cancelled = connection
                    .background
                    .get(lane)
                    .is_some_and(|sender| sender.send(true).is_ok());
                return connection.queue(rpc::result_line(id, &json!({"cancelled": cancelled})));
            }
            if connection.background.contains_key(lane) {
                let fault = Fault::params(format!("{lane} is already running on this connection"))
                    .with_data(json!({"reason":"busy"}));
                return connection.queue(rpc::error_line(Some(id), &fault));
            }
            let (cancel, mut cancelled) = watch::channel(false);
            connection.background.insert(lane.to_owned(), cancel);
            let mut caller = Connection::new(
                connection.id,
                connection.queue.clone(),
                connection.stop.clone(),
            );
            caller.kind = connection.kind;
            let engine = Arc::clone(engine);
            let id = id.to_owned();
            let params = request.params.map(ToOwned::to_owned);
            let method = request.method;
            // A still may already be committed. Wait for the worker to stop at a file boundary
            // so that the gallery is refreshed and all committed IDs are returned.
            if method == "still.import" {
                caller.still_cancel = Some(cancelled.clone());
            }
            let stop = caller.stop.clone();
            let task = tokio::spawn(async move {
                let answer = tokio::select! {
                    biased;
                    _ = cancelled.changed(), if method != "still.import" => {
                        Reply::Error(Fault::params(format!("{method} cancelled"))
                            .with_data(json!({"reason":"cancelled"})))
                    }
                    answer = dispatch(&engine, &mut caller, &id, &method, params.as_deref()) => {
                        match answer { Ok(reply) | Err(reply) => reply }
                    }
                };
                drop(cancelled);
                let refused = match answer {
                    Reply::Error(fault) => {
                        caller.queue(rpc::error_line(Some(&id), &fault)).is_err()
                    }
                    Reply::Queued => false,
                    Reply::Refused(_) => true,
                };
                if refused {
                    let _ = caller.stop.send(true);
                }
            });
            tokio::spawn(async move {
                if task.await.is_err() {
                    let _ = stop.send(true);
                }
            });
            return Ok(());
        }
    }
    let reply = match dispatch(engine, connection, id, &request.method, request.params).await {
        Ok(reply) | Err(reply) => reply,
    };
    match reply {
        Reply::Error(fault) => connection.queue(rpc::error_line(Some(id), &fault)),
        Reply::Queued => Ok(()),
        Reply::Refused(refused) => Err(refused),
    }
}

/// Call a method. The methods of later tasks are added here.
#[allow(
    clippy::too_many_lines,
    reason = "one explicit branch for each RPC route"
)]
async fn dispatch(
    engine: &Engine,
    connection: &mut Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if method == "hello" {
        return hello(engine, connection, id, params).await;
    }
    let Some(kind) = connection.kind else {
        let fault = Fault::new(rpc::INVALID_REQUEST, format!("say hello before {method}"));
        return Err(fault.into());
    };
    match method {
        "project.get" => project_get(engine, connection, id, params).await,
        "timeline.duration" => timeline_duration(engine, connection, id, params).await,
        "timeline.export" | "timeline.import" => {
            interchange::call(engine, connection, kind, id, method, params).await
        }
        "multicam.create" => multicam::create(engine, connection, kind, id, params).await,
        // The Multicam Viewer of the timeline monitor, drawn in the view of the source monitor.
        "multicam.viewer" => {
            let result = engine.transport.multicam(params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "timeline.auto_align" => auto_align::align(engine, connection, kind, id, params).await,
        "media.auto_sync_audio" => {
            auto_sync::sync_audio(engine, connection, kind, id, params).await
        }
        "sync.cancel" => {
            let result = sync_job::cancel(params)?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "transaction.apply" => transaction_apply(engine, connection, kind, id, params).await,
        "history.undo" | "history.redo" => {
            history_step(engine, connection, kind, id, method, params).await
        }
        "media.import" => media_import(engine, connection, kind, id, params).await,
        "media.inspect" => media_inspect(engine, connection, id, params).await,
        "media.refresh" => refresh::media_refresh(engine, connection, kind, id, params).await,
        "media.metadata" => metadata::media_metadata(engine, connection, id, params).await,
        "render.start" => render_start(engine, connection, id, method, params).await,
        "render.files" => render_files(engine, connection, id, method, params).await,
        "render.hdr.preview" => hdr_preview::hdr_preview(engine, connection, id, params).await,
        "render.cancel" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Cancel {
                job: String,
            }
            let request: Cancel = rpc::params(method, r#"{"job":"render-1"}"#, params)?;
            engine.renders.cancel(&request.job)?;
            Ok(match connection.queue(rpc::result_line(id, &json!({}))) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "media.make_proxy" => make_proxy(engine, connection, id, params).await,
        "media.thumbnail" | "media.waveform" => {
            media_analysis(engine, connection, id, method, params).await
        }
        "engine.yield" => engine_yield(engine, connection, kind, id, params).await,
        "scopes.statistics" if measured_apart(params) => {
            statistics_apart(engine, connection, id, params).await
        }
        "scopes.subscribe" | "scopes.set" | "scopes.unsubscribe" | "scopes.statistics" => {
            scopes_call(engine, connection, id, method, params).await
        }
        "view.sample" => view_sample(engine, connection, id, params).await,
        "timeline.thumbnail" => timeline_thumbnail(engine, connection, id, params).await,
        "photo.thumbnail" => photo_thumbnail(engine, connection, id, params).await,
        "photo.preset_thumbnails" => photo_preset_thumbnails(engine, connection, id, params).await,
        "photo.lens" => photo_lens(engine, connection, id, params).await,
        "photo.export" => photo_export(engine, connection, id, method, params).await,
        "viewer.photo" => {
            let (project, revision) = {
                let state = engine.state.lock().await;
                (state.history.snapshot(), state.revision())
            };
            let before = engine.transport.photo_shown();
            let result = engine.transport.photo(&project, revision, params).await?;
            // A photo shown in place of the timeline ends a drag of a window on its frame; one
            // that was shown already (asked what is shown, as the Color page asks at each
            // revision of a drag of a window on the photo) ends nothing.
            if !result["photo"].is_null() && result["photo"].as_str() != before.as_deref() {
                engine.state.lock().await.window_end("viewer_mode");
            }
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "view.pointer" => view_pointer(engine, connection, kind, id, params).await,
        "view.overlay" => {
            let result = engine.viewer.overlay(kind, connection.id, params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "window.bind" | "window.input" | "window.unbind" => {
            window::call(engine, connection, kind, id, method, params).await
        }
        "audio.audition" => {
            let result = audition_call(engine, connection.id, params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "audio.eq_response" | "audio.dynamics_curve" | "audio.soft_clip_curve" => {
            sound_curves::call(engine, connection, id, method, params).await
        }
        "audio.standards"
        | "audio.meters"
        | "audio.fx_meters"
        | "audio.loudness"
        | "audio.monitor"
        | "audio.analyze"
        | "audio.normalize"
        | "audio.level_match"
        | "audio.level_profile"
        | "audio.noise_learn"
        | "audio.cancel" => sound::call(engine, connection, kind, id, method, params).await,
        "track.start" | "track.stop" | "track.edit" | "track.stabilize" => {
            tracker::call(engine, connection, kind, id, method, params).await
        }
        "luts.list" | "grade.export_lut" | "luts.preview" => {
            luts_call(engine, connection, id, method, params).await
        }
        // Video AI (video spec §19): its jobs, its derived cache and the methods of its features.
        _ if crate::video_ai::is_method(method) => {
            crate::video_ai::call(engine, connection, kind, id, method, params).await
        }
        // The layers of photos (photo spec §18): their tools, selections, jobs, analyses and
        // thumbnails, the agent's look at photos and its list of them, and inference.
        _ if crate::photo::tools::is_method(method) => {
            crate::photo::tools::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::photo::select::is_method(method) => {
            crate::photo::select::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::photo::jobs::is_method(method) => {
            crate::photo::jobs::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::photo::analysis::is_method(method) => {
            crate::photo::analysis::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::photo::layer_thumbnails::is_method(method) => {
            crate::photo::layer_thumbnails::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::photo::look::is_method(method) => {
            crate::photo::look::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::photo::listing::is_method(method) => {
            crate::photo::listing::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::ai::is_method(method) => {
            crate::ai::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::photo_presets::is_method(method) => {
            crate::photo_presets::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::window_presets::is_method(method) => {
            crate::window_presets::call(engine, connection, kind, id, method, params).await
        }
        _ if crate::audio_presets::is_method(method) => {
            crate::audio_presets::call(engine, connection, id, method, params).await
        }
        _ if crate::render_queue::is_method(method) => {
            crate::render_queue::call(engine, connection, id, method, params).await
        }
        _ if crate::render_presets::is_method(method) => {
            crate::render_presets::call(engine, connection, id, method, params).await
        }
        _ if crate::plugins::is_method(method) => {
            crate::plugins::call(connection, id, method, params).await
        }
        _ if crate::raw_state::is_method(method) => {
            crate::raw_state::call(engine, connection, id, method, params).await
        }
        _ if crate::cache_room::is_method(method) => {
            crate::cache_room::call(engine, connection, id, method, params).await
        }
        _ if crate::cache_render::is_method(method) => {
            crate::cache_render::call(engine, connection, id, method, params)
        }
        _ if overview::is_method(method) => {
            overview::call(engine, connection, id, method, params).await
        }
        _ if sync_bin::is_method(method) => {
            sync_bin::call(engine, connection, id, method, params).await
        }
        "viewer.wipe" | "viewer.split" | "viewer.highlight" | "viewer.fusion" | "viewer.bypass"
        | "viewer.preview" | "viewer.lut" => {
            let result = if method == "viewer.preview" {
                let mut owner = engine.preview_owner.lock().await;
                let result = viewer(engine, method, params).await?;
                *owner = (!result["preview"].is_null()).then_some(connection.id);
                result
            } else {
                viewer(engine, method, params).await?
            };
            // A mode that shows another picture ends a drag of a window on the one before.
            let another = matches!(method, "viewer.highlight" | "viewer.fusion");
            if another || result["mode"] == "split" {
                engine.state.lock().await.window_end("viewer_mode");
            }
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        // What the pointer did over a view, told by the page where no event of the system
        // reaches the view (macOS): it changes nothing of the view or of a gesture.
        "view.input" => {
            let result = engine.viewer.call(kind, method, params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "view.attach" | "view.place" | "view.show" | "view.detach" | "view.display"
        | "view.screen" | "view.viewport" => {
            let result = if method == "view.attach" {
                engine
                    .viewer
                    .attach_for(kind, params, connection.sender())
                    .await?
            } else {
                engine.viewer.call(kind, method, params).await?
            };
            let written: Value = params
                .and_then(|p| serde_json::from_str(p.get()).ok())
                .unwrap_or(Value::Null);
            if written["monitor"] == "timeline"
                && (matches!(method, "view.attach" | "view.place" | "view.detach")
                    || method == "view.viewport"
                        && (written.get("mode").is_some()
                            || matches!(
                                written["operation"].as_str(),
                                Some("zoom" | "pan" | "scale" | "fit")
                            ))
                    || method == "view.show" && written["shown"] == false)
            {
                engine.viewer.frames.stop_input(Monitor::Timeline);
                engine.state.lock().await.window_end("view_changed");
            }
            // A view made, or made in place of another (as for a page loaded again), is given at
            // once the frame that its monitor shows: nothing else asks for one while the monitor
            // is paused. A monitor with nothing loaded draws nothing, and its view stays black.
            if method == "view.attach" {
                let (monitor, _) = crate::play::monitor_params(method, params)?;
                engine.transport.redraw(monitor);
            }
            // A photo shown on the monitor is drawn again as the view now shows it: zoomed,
            // panned or placed (a frame of a timeline is laid out by the view alone).
            if written["monitor"] == "timeline"
                && (method == "view.place"
                    || method == "view.viewport"
                        && (written.get("mode").is_some()
                            || matches!(
                                written["operation"].as_str(),
                                Some("zoom" | "pan" | "scale" | "fit")
                            )))
            {
                engine.transport.view_changed(Monitor::Timeline);
            }
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "automation.playback"
        | "automation.record"
        | "automation.touch"
        | "automation.punch"
        | "automation.punch_out"
        | "automation.all_read"
        | "automation.join"
        | "automation.fill" => {
            let result = automation_call(engine, kind, method, params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "automation.parameters" => {
            let result = automation_parameters(engine, params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "clips.copy" => {
            let result = clipboard::copy(engine, params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "automation.copy" => {
            let result = automation_copy(engine, params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        "transport.load" => {
            let loading = transport_load(engine, params).await?;
            let id = id.to_owned();
            let queue = connection.sender().clone();
            let stop = connection.stop.clone();
            tokio::spawn(async move {
                let line = match loading.done().await {
                    Ok(result) => rpc::result_line(&id, &result),
                    Err(error) => rpc::error_line(Some(&id), &error),
                };
                if queue.push(line).is_err() {
                    let _ = stop.send(true);
                }
            });
            Ok(Reply::Queued)
        }
        "transport.frame_digest" => {
            let result = engine.transport.frame_digest(params).await?;
            Ok(match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            })
        }
        _ if method.starts_with("transport.") => {
            // The answer is queued before the command is sent, so that the state that it makes
            // is told after the answer.
            let (result, order) = engine.transport.prepare(method, params)?;
            if method != "transport.state" {
                engine.viewer.frames.stop_input(Monitor::Timeline);
                engine.state.lock().await.window_end("transport");
            }
            let reply = match connection.queue(rpc::result_line(id, &result)) {
                Ok(()) => Reply::Queued,
                Err(refused) => Reply::Refused(refused),
            };
            order.send().await;
            Ok(reply)
        }
        // `still.*`, `gallery.*`, `grade.append_node`, or no method of that name.
        _ => {
            crate::stills::call(
                engine,
                &engine.transport,
                connection,
                kind,
                id,
                method,
                params,
            )
            .await
        }
    }
}

/// `scopes.*`: the scopes of the monitors, and the statistics of what a monitor shows.
async fn scopes_call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let redraw = |view: Monitor| engine.transport.redraw(view);
    let (number, sender) = (connection.id, connection.sender());
    let answered = match method {
        "scopes.subscribe" => engine
            .scopes
            .subscribe(number, sender, id, params, &redraw)?,
        "scopes.set" => engine.scopes.set(number, sender, id, params, &redraw)?,
        "scopes.unsubscribe" => engine.scopes.unsubscribe(number, sender, id, params)?,
        _ => {
            engine.scopes.check(method)?;
            let asked = StatisticsRequest::read(params)?;
            let shown = engine.transport.shown(asked.view).await?;
            let scopes = engine.scopes.clone();
            let result = tokio::task::spawn_blocking(move || {
                scopes.statistics(asked.view, &shown, asked.bins)
            })
            .await
            .map_err(|error| Fault::new(rpc::TRANSPORT_FAILED, error.to_string()))??;
            connection.queue(rpc::result_line(id, &result))
        }
    };
    Ok(match answered {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `view.pointer`: have the view of a monitor take the pointer for this connection, or let it go.
async fn view_pointer(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let change = engine
        .viewer
        .prepare_pointer(kind, connection.id, connection.sender(), params)
        .await?;
    change.apply().await?;
    let mut state = engine.state.lock().await;
    let result = change.commit();
    if result["monitor"] == "timeline" {
        state.window_pointer_changed();
    }
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// Whether `scopes.statistics` asks for a frame drawn apart from what a monitor shows: of a
/// timeline at a frame, at a node of a grade, or of a node of a composition.
fn measured_apart(params: Option<&RawValue>) -> bool {
    params
        .and_then(|params| {
            serde_json::from_str::<serde_json::Map<String, Value>>(params.get()).ok()
        })
        .is_some_and(|params| {
            [
                "timeline", "frame", "grade", "node", "at", "clip", "fusion", "photo",
            ]
            .iter()
            .any(|name| params.contains_key(*name))
        })
}

/// The refusal of a `fusion` that is not given as it may be: with a timeline and a frame
/// alone, to be drawn off screen, and with no node of a grade.
fn fusion_misplaced() -> Fault {
    Fault::params(
        "fusion names a node of a composition to draw off screen: give it with timeline and \
         frame, and with no node of a grade",
    )
    .with_data(json!({ "reason": "fusion" }))
}

/// The params of `scopes.statistics` measured apart from what a monitor shows.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatisticsApart {
    #[serde(default)]
    view: Option<Monitor>,
    #[serde(default)]
    timeline: Option<String>,
    #[serde(default)]
    frame: Option<i64>,
    #[serde(default = "bins")]
    bins: u32,
    #[serde(default)]
    grade: Option<GradeTarget>,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    at: Option<Place>,
    #[serde(default)]
    clip: Option<String>,
    /// The node of the composition of a clip whose picture is measured, as the Fusion view
    /// shows it (`crate::fusion_view`).
    #[serde(default)]
    fusion: Option<crate::fusion_view::View>,
    /// The photo measured, drawn apart (`crate::photo`).
    #[serde(default)]
    photo: Option<String>,
}

fn bins() -> u32 {
    256
}

/// `viewer.wipe` and `viewer.split` (what the timeline monitor compares with),
/// `viewer.highlight` (what it shows of the key of a node), `viewer.fusion` (the picture of a
/// node of the composition of a clip, in place of the frame), and `viewer.bypass` (its picture
/// without its grades).
async fn viewer(engine: &Engine, method: &str, params: Option<&RawValue>) -> Result<Value, Fault> {
    if method == "viewer.highlight" {
        return engine.transport.highlight(params).await;
    }
    if method == "viewer.fusion" {
        return engine.transport.fusion(params).await;
    }
    if method == "viewer.bypass" {
        return engine.transport.bypass(params).await;
    }
    if method == "viewer.preview" || method == "viewer.lut" {
        return engine.transport.viewer_preview(method, params).await;
    }
    crate::stills::compare(engine, &engine.transport, method, params).await
}

/// The params of `view.sample`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    #[serde(default)]
    monitor: Option<Monitor>,
    #[serde(default)]
    timeline: Option<String>,
    #[serde(default)]
    frame: Option<i64>,
    x: f64,
    y: f64,
    #[serde(default = "one")]
    size: u32,
    #[serde(default)]
    grade: Option<GradeTarget>,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    clip: Option<String>,
    /// The node of the composition of a clip whose picture is sampled, as the Fusion view
    /// shows it (`crate::fusion_view`).
    #[serde(default)]
    fusion: Option<crate::fusion_view::View>,
    /// The photo sampled, in its pixels (`crate::photo`).
    #[serde(default)]
    photo: Option<String>,
}

fn one() -> u32 {
    1
}

/// The node that params name, at `place`: none where they name none.
fn node_at(
    grade: Option<GradeTarget>,
    node: Option<String>,
    place: Place,
    clip: Option<String>,
) -> Result<Option<NodeAt>, Fault> {
    match (grade, node) {
        (Some(grade), Some(node)) => Ok(Some(NodeAt {
            grade,
            node,
            place,
            clip,
        })),
        (None, None) if clip.is_none() => Ok(None),
        _ => Err(Fault::params(
            "a node is named by both its grade and its node, and a clip only with them",
        )
        .with_data(json!({ "reason": "node" }))),
    }
}

/// Where a frame to measure is: of the timeline that the timeline monitor shows, at the frame
/// it shows (a monitor's), or of a timeline at a frame (`timeline` and `frame`). Gives the
/// timeline, the frame and the monitor.
async fn frame_named(
    engine: &Engine,
    monitor: Option<Monitor>,
    timeline: Option<String>,
    frame: Option<i64>,
    names: (&str, &str),
) -> Result<(Option<Shown>, Option<(String, i64)>), Fault> {
    match (monitor, timeline, frame) {
        (Some(monitor), None, None) => {
            let shown = engine.transport.shown(monitor).await?;
            let at = match (&shown, engine.transport.timeline_loaded()) {
                (Shown::Target { frame, .. }, Some(timeline)) => Some((timeline, *frame)),
                _ => None,
            };
            Ok((Some(shown), at))
        }
        (None, Some(timeline), Some(frame)) => Ok((None, Some((timeline, frame)))),
        _ => Err(Fault::params(format!(
            "a frame is named by {} alone, or by timeline and frame",
            names.0
        ))
        .with_data(json!({ "reason": names.1 }))),
    }
}

/// The refusal of a node of a grade on the source monitor, which shows media ungraded.
fn no_grades_there() -> Fault {
    Fault::params("the source monitor shows media, which is graded on a timeline only")
        .with_data(json!({ "reason": "node" }))
}

/// `scopes.statistics` of a frame drawn apart from what a monitor shows: of a timeline at a frame
/// (in a headless engine too), or at a node of a grade, of the frame that the timeline monitor
/// shows or of a timeline at a frame.
#[allow(
    clippy::too_many_lines,
    reason = "a photo, then a frame of a timeline, each read, drawn and measured"
)]
async fn statistics_apart(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: StatisticsApart = rpc::params(
        "scopes.statistics",
        r#"{"view": "timeline" | "source"} or {"timeline": "t1", "frame": 0} or {"photo": "p1"}, "bins"?: 256, "grade"?: {"level": "clip", ...}, "node"?: "n1", "at"?: "input" | "output", "clip"?: "c1", "fusion"?: {"clip": "c1", "node"?: "n4"}"#,
        params,
    )?;
    if !(16..=1024).contains(&asked.bins) {
        return Err(Fault::params(format!(
            "the bins of the histogram are {}, not from 16 to 1024",
            asked.bins
        ))
        .with_data(json!({"reason": "bins"}))
        .into());
    }
    // A photo: named, or the one whose grade the node is of, or the one that the timeline
    // monitor shows.
    let photo = photo_named(
        engine,
        asked.photo.clone(),
        asked.grade.as_ref(),
        asked.view,
    );
    if let Some(photo) = photo {
        if asked.timeline.is_some() || asked.frame.is_some() {
            return Err(Fault::photo_not_drawn().into());
        }
        if asked.clip.is_some() || asked.fusion.is_some() || asked.view == Some(Monitor::Source) {
            return Err(photo_misplaced().into());
        }
        let node = node_at(asked.grade, asked.node, asked.at.unwrap_or_default(), None)?;
        if node.is_none() && asked.at.is_some() {
            return Err(Fault::params("at is given only with a node")
                .with_data(json!({ "reason": "node" }))
                .into());
        }
        let project = engine.state.lock().await.history.snapshot();
        let (prober, scopes, bins, view) = (
            Arc::clone(&engine.photos),
            engine.scopes.clone(),
            asked.bins,
            asked.view,
        );
        let mut result = tokio::task::spawn_blocking(move || {
            crate::photo::calls::statistics(&prober, &scopes, &project, &photo, bins, node.as_ref())
        })
        .await
        .map_err(|error| probe::drawing(&error.to_string()))??;
        if let Some(view) = view {
            result["view"] = json!(view);
        }
        return Ok(match connection.queue(rpc::result_line(id, &result)) {
            Ok(()) => Reply::Queued,
            Err(refused) => Reply::Refused(refused),
        });
    }
    let node = node_at(
        asked.grade,
        asked.node,
        asked.at.unwrap_or_default(),
        asked.clip,
    )?;
    if node.is_none() && asked.at.is_some() {
        return Err(Fault::params("at is given only with a node")
            .with_data(json!({ "reason": "node" }))
            .into());
    }
    // The picture of a node of a composition is drawn off screen, of a timeline and a frame.
    let fusion = asked.fusion;
    if fusion.is_some() && (node.is_some() || asked.view.is_some()) {
        return Err(fusion_misplaced().into());
    }
    if asked.view == Some(Monitor::Source) {
        return Err(no_grades_there().into());
    }
    let monitor = asked.view;
    let (_, at) = frame_named(
        engine,
        monitor,
        asked.timeline,
        asked.frame,
        ("view", "view"),
    )
    .await?;
    let (timeline, frame) = at.ok_or_else(|| {
        Fault::new(
            rpc::TRANSPORT_FAILED,
            "the timeline monitor shows no timeline",
        )
        .with_data(json!({ "reason": "not_loaded" }))
    })?;
    let project = engine.state.lock().await.history.snapshot();
    let (probe, scopes, bins) = (Arc::clone(&engine.probe), engine.scopes.clone(), asked.bins);
    let result = tokio::task::spawn_blocking(move || {
        let (drawn, told) = match &fusion {
            Some(view) => {
                let (drawn, told) = probe.draw_fusion(&project, &timeline, frame, view)?;
                (drawn, Some(told))
            }
            None => (probe.draw(&project, &timeline, frame, node.as_ref())?, None),
        };
        let signal = drawn.signal;
        let shown = Shown::Target {
            gpu: drawn.gpu,
            target: drawn.target,
            frame,
        };
        let mut value = scopes.statistics_by(Monitor::Timeline, &shown, bins, Some(signal))?;
        if drawn.provisional {
            value["provisional"] = json!(true);
        }
        if let Some(object) = value.as_object_mut() {
            object.remove("view");
            if let Some(monitor) = monitor {
                object.insert("view".into(), json!(monitor));
            }
            object.insert("timeline".into(), json!(timeline));
            if let Some(node) = &node {
                object.insert("node".into(), node.written());
            }
            if let Some(told) = &told {
                object.insert("fusion".into(), json!(told));
            }
        }
        Ok::<_, Fault>(value)
    })
    .await
    .map_err(|error| probe::drawing(&error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `timeline.thumbnail`: a small picture of a frame of a timeline as it is graded, drawn off
/// screen (`crate::thumbnail`).
async fn timeline_thumbnail(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let request = crate::thumbnail::Request::read(params)?;
    let project = engine.state.lock().await.history.snapshot();
    let probe = Arc::clone(&engine.probe);
    let result = tokio::task::spawn_blocking(move || {
        crate::thumbnail::thumbnail(&probe, &project, &request)
    })
    .await
    .map_err(|_| {
        Fault::new(rpc::CANNOT_READ, "could not read the thumbnail")
            .with_data(json!({"reason": "failed"}))
    })??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `photo.thumbnail`: small pictures of photos as they are graded and framed, drawn off screen
/// (`crate::photo::calls::thumbnails`).
async fn photo_thumbnail(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked = crate::photo::calls::Thumbnails::read(params)?;
    let project = engine.state.lock().await.history.snapshot();
    let prober = Arc::clone(&engine.photos);
    let result = tokio::task::spawn_blocking(move || {
        crate::photo::calls::thumbnails(&prober, &project, &asked)
    })
    .await
    .map_err(|_| {
        Fault::new(rpc::CANNOT_READ, "could not draw photo thumbnails")
            .with_data(json!({"reason": "failed"}))
    })?;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `photo.preset_thumbnails`: small pictures of a photo with presets of the Photo page on it,
/// drawn off screen (`crate::photo::calls::preset_thumbnails`); the presets read from the library
/// first (`crate::photo_presets::get`).
async fn photo_preset_thumbnails(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked = crate::photo::calls::PresetThumbnails::read(params)?;
    let root = crate::photo_presets::root()?;
    let names = asked.presets.clone();
    let presets = tokio::task::spawn_blocking(move || {
        names
            .iter()
            .map(|name| crate::photo_presets::get(&root, name))
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|_| {
        Fault::new(rpc::CANNOT_READ, "could not read the photo presets")
            .with_data(json!({"reason": "failed"}))
    })?;
    let project = engine.state.lock().await.history.snapshot();
    let prober = Arc::clone(&engine.photos);
    let result = tokio::task::spawn_blocking(move || {
        crate::photo::calls::preset_thumbnails(&prober, &project, &asked, &presets)
    })
    .await
    .map_err(|_| {
        Fault::new(rpc::CANNOT_READ, "could not draw preset thumbnails")
            .with_data(json!({"reason": "failed"}))
    })??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `photo.lens`: what is known of the lens of a photo, for its Lens section
/// (`crate::photo::lens::info`): its file read off the lock.
async fn photo_lens(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked = crate::photo::lens::Asked::read(params)?;
    let project = engine.state.lock().await.history.snapshot();
    let result = tokio::task::spawn_blocking(move || crate::photo::lens::info(&project, &asked))
        .await
        .map_err(|_| {
            Fault::new(rpc::CANNOT_READ, "could not look up the lens profile")
                .with_data(json!({"reason": "failed"}))
        })??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// The photo that `view.sample` or `scopes.statistics` measure, if they measure one: the one
/// named; else the one whose grade the node named is of (of its version, or of an adjustment
/// layer of it); else, of the timeline monitor, the photo that it shows in place of its timeline.
fn photo_named(
    engine: &Engine,
    named: Option<String>,
    grade: Option<&GradeTarget>,
    monitor: Option<Monitor>,
) -> Option<String> {
    named
        .or_else(|| match grade {
            Some(GradeTarget::Photo { photo } | GradeTarget::Layer { photo, .. }) => {
                Some(photo.clone())
            }
            _ => None,
        })
        .or_else(|| {
            (monitor == Some(Monitor::Timeline))
                .then(|| engine.transport.photo_shown())
                .flatten()
        })
}

/// The refusal of what does not go with a photo: a clip, a node of a composition, the source
/// monitor.
fn photo_misplaced() -> Fault {
    Fault::params(
        "a photo is measured alone, or as the timeline monitor shows it: not with a clip, a \
         composition or the source monitor",
    )
    .with_data(json!({ "reason": "photo" }))
}

/// The frame that `view.sample` reads: what a monitor shows (`shown`), or the frame of a
/// timeline named by `at`, drawn off screen: as an export draws it, or, where `fusion` names a
/// node of the composition of a clip, as the Fusion view shows it, with that view as it is
/// told.
fn sampled(
    probe: &Probe,
    project: &Arc<Project>,
    shown: Option<Shown>,
    at: Option<&(String, i64)>,
    fusion: Option<&crate::fusion_view::View>,
) -> Result<(probe::Drawn, Option<crate::fusion_view::Told>), Fault> {
    Ok(match shown {
        Some(Shown::Target { gpu, target, .. }) => (
            probe::Drawn {
                provisional: false,
                gpu,
                target,
                signal: clavilux_compose::scopes::Signal::default(),
            },
            None,
        ),
        Some(Shown::Picture { picture, rotation }) => {
            (probe.draw_picture(picture, rotation)?, None)
        }
        None => {
            let (timeline, frame) = at.expect("named with the frame");
            match fusion {
                Some(view) => {
                    let (drawn, told) = probe.draw_fusion(project, timeline, *frame, view)?;
                    (drawn, Some(told))
                }
                None => (probe.draw(project, timeline, *frame, None)?, None),
            }
        }
    })
}

/// `view.sample`: the mean of a few pixels of what a monitor shows, or of a frame of a timeline
/// drawn off screen, about a point of the picture; and, for a node of a grade, of the picture
/// that goes into it and comes out of it there; or, with `fusion`, of the picture of a node of
/// the composition of a clip.
#[allow(
    clippy::too_many_lines,
    reason = "a photo, then a frame of a timeline, each read, drawn and sampled"
)]
async fn view_sample(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Sample = rpc::params(
        "view.sample",
        r#"{"monitor": "timeline" | "source"} or {"timeline": "t1", "frame": 0} or {"photo": "p1"}, "x": 960.5, "y": 540.5, "size"?: 1, "grade"?: {"level": "clip", ...}, "node"?: "n1", "clip"?: "c1", "fusion"?: {"clip": "c1", "node"?: "n4"}"#,
        params,
    )?;
    // A photo: named, or the one whose grade the node is of, or the one that the timeline
    // monitor shows; sampled in its pixels.
    let photo = photo_named(
        engine,
        asked.photo.clone(),
        asked.grade.as_ref(),
        asked.monitor,
    );
    if let Some(photo) = photo {
        if asked.timeline.is_some() || asked.frame.is_some() {
            return Err(Fault::photo_not_drawn().into());
        }
        if asked.clip.is_some() || asked.fusion.is_some() || asked.monitor == Some(Monitor::Source)
        {
            return Err(photo_misplaced().into());
        }
        let node = node_at(asked.grade, asked.node, Place::Output, None)?;
        let project = engine.state.lock().await.history.snapshot();
        let prober = Arc::clone(&engine.photos);
        let (x, y, size, monitor) = (asked.x, asked.y, asked.size, asked.monitor);
        let mut result = tokio::task::spawn_blocking(move || {
            crate::photo::calls::sample(&prober, &project, &photo, (x, y, size), node.as_ref())
        })
        .await
        .map_err(|error| probe::drawing(&error.to_string()))??;
        if let Some(monitor) = monitor {
            result["monitor"] = json!(monitor);
        }
        return Ok(match connection.queue(rpc::result_line(id, &result)) {
            Ok(()) => Reply::Queued,
            Err(refused) => Reply::Refused(refused),
        });
    }
    let node = node_at(asked.grade, asked.node, Place::Output, asked.clip)?;
    if node.is_some() && asked.monitor == Some(Monitor::Source) {
        return Err(no_grades_there().into());
    }
    // The picture of a node of a composition is drawn off screen, of a timeline and a frame.
    let fusion = asked.fusion;
    if fusion.is_some() && (node.is_some() || asked.monitor.is_some()) {
        return Err(fusion_misplaced().into());
    }
    let monitor = asked.monitor;
    let (shown, at) = frame_named(
        engine,
        monitor,
        asked.timeline,
        asked.frame,
        ("monitor", "monitor"),
    )
    .await?;
    if node.is_some() && at.is_none() {
        return Err(Fault::new(
            rpc::TRANSPORT_FAILED,
            "the timeline monitor shows no timeline",
        )
        .with_data(json!({ "reason": "not_loaded" }))
        .into());
    }
    let shown_frame = shown.as_ref().map(|shown| match shown {
        Shown::Target { frame, .. } => *frame,
        Shown::Picture { picture, .. } => picture.frame,
    });
    let project = engine.state.lock().await.history.snapshot();
    let probe = Arc::clone(&engine.probe);
    let (x, y, size) = (asked.x, asked.y, asked.size);
    let result = tokio::task::spawn_blocking(move || {
        let mean = |drawn: &probe::Drawn| {
            let (width, height) = drawn.target.size();
            let region = probe::square(x, y, size, width, height)?;
            probe::mean_of(drawn, region).map(|rgb| (rgb, region, (width, height)))
        };
        let (drawn, told) = sampled(&probe, &project, shown, at.as_ref(), fusion.as_ref())?;
        let (rgb, region, (width, height)) = mean(&drawn)?;
        let mut value = json!({
            "frame": at.as_ref().map(|(_, frame)| *frame).or(shown_frame),
            "x": x,
            "y": y,
            "size": size,
            "width": width,
            "height": height,
            "region": { "x": region.x, "y": region.y, "width": region.width, "height": region.height },
            "rgb": rgb,
        });
        if drawn.provisional { value["provisional"] = json!(true); }
        match monitor {
            Some(monitor) => value["monitor"] = json!(monitor),
            None => value["timeline"] = json!(at.as_ref().map(|(timeline, _)| timeline)),
        }
        if let Some(told) = &told {
            value["fusion"] = json!(told);
        }
        if let (Some(node), Some((timeline, frame))) = (node, &at) {
            let mut values = Vec::new();
            for place in [Place::Input, Place::Output, Place::Key] {
                let at_node = NodeAt {
                    place,
                    ..node.clone()
                };
                let drawn = probe.draw(&project, timeline, *frame, Some(&at_node))?;
                if drawn.provisional { value["provisional"] = json!(true); }
                values.push(mean(&drawn)?.0);
            }
            let mut written = node.written();
            written.as_object_mut().map(|object| object.remove("at"));
            written["input"] = json!(values[0]);
            written["output"] = json!(values[1]);
            written["key"] = json!(values[2][0]);
            value["node"] = written;
        }
        Ok::<_, Fault>(value)
    })
    .await
    .map_err(|error| probe::drawing(&error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `luts.list`, or `grade.export_lut`.
async fn luts_call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let result = match method {
        "luts.preview" => return luts_preview(engine, connection, id, params).await,
        "grade.export_lut" => export_lut(engine, connection, id, params).await,
        _ => luts_list(engine, connection, id, params).await,
    };
    if result.is_ok() {
        engine.luts.cache.refresh();
        engine.transport.redraw(Monitor::Timeline);
        engine.transport.redraw(Monitor::Source);
    }
    result
}

/// `grade.export_lut`: a grade baked into a cube and written (`crate::lut_export`).
async fn export_lut(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let request = crate::lut_export::Request::read(params)?;
    let project = engine.state.lock().await.history.snapshot();
    let places = engine.luts.clone();
    let dir = PathBuf::from(&engine.project);
    let result = tokio::task::spawn_blocking(move || {
        crate::lut_export::export(&project, &dir, &places, &request)
    })
    .await
    .map_err(|_| {
        Fault::new(rpc::CANNOT_READ, "could not export the LUT")
            .with_data(json!({"reason": "failed"}))
    })??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `luts.preview`: what LUTs of the library do, on the test image or on a frame of a timeline
/// (`crate::lut_preview`).
async fn luts_preview(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let request = crate::lut_preview::Request::read(params)?;
    let project = engine.state.lock().await.history.snapshot();
    let probe = Arc::clone(&engine.probe);
    let photos = Arc::clone(&engine.photos);
    let places = engine.luts.clone();
    let result = tokio::task::spawn_blocking(move || {
        crate::lut_preview::preview(&probe, &photos, &places, &project, &request)
    })
    .await
    .map_err(|_| {
        Fault::new(rpc::CANNOT_READ, "could not preview the LUT")
            .with_data(json!({"reason": "failed"}))
    })??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `luts.list`: the folders that LUTs are looked for in, and the LUTs in them.
async fn luts_list(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked = luts::Request::read(params)?;
    let places = engine.luts.clone();
    let result = tokio::task::spawn_blocking(move || luts::list(&places, &asked))
        .await
        .map_err(|_| {
            Fault::new(rpc::CANNOT_READ, "could not list LUT files")
                .with_data(json!({"reason": "failed"}))
        })?;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

async fn media_analysis(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let (media_id, thumbnail, stream, mix, remix, bins) = if method == "media.thumbnail" {
        let request: ThumbnailRequest =
            rpc::params(method, r#"{"media":"m1","height":90}"#, params)?;
        (request.media.clone(), Some(request), None, None, None, None)
    } else {
        let request: WaveformRequest = rpc::params(method, r#"{"media":"m1"}"#, params)?;
        let bins = crate::analysis::Bins::asked(request.from, request.to)?;
        (
            request.media,
            None,
            request.stream,
            request.mix,
            request.remix,
            bins,
        )
    };
    let media = {
        let state = engine.state.lock().await;
        state
            .history
            .project()
            .media
            .iter()
            .find(|media| media.id == media_id)
            .map(|media| Media::clone(media))
            .ok_or_else(|| {
                Fault::params(format!("there is no media {media_id} in the project"))
                    .with_data(json!({"reason":"missing", "media":media_id}))
            })?
    };
    let (result, job) = match thumbnail {
        Some(request) => (engine.analysis.thumbnail(media, request).await?, None),
        None => {
            engine
                .analysis
                .waveform(media, stream, mix, remix, bins)
                .await?
        }
    };
    let reply = match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    };
    if let Some(job) = job {
        job.start();
    }
    Ok(reply)
}

/// `transport.load`, of any client: the media is found in the project, and its load is sent
/// while the state is locked, so that a change that removes it, made after, unloads it after it
/// is loaded; then the load is waited for, with the state let go.
async fn transport_load(
    engine: &Engine,
    params: Option<&RawValue>,
) -> Result<crate::play::Loading, Fault> {
    let _turn = engine.transport.window_turn().await;
    engine.transport.audition.stopped().await?;
    let loading = {
        let mut state = engine.state.lock().await;
        let loading = engine.transport.begin_load(
            &state.history.snapshot(),
            state.history.revision(),
            params,
        )?;
        state.window_end("load");
        engine.viewer.frames.stop_input(Monitor::Timeline);
        loading
    };
    Ok(loading)
}

/// File audition is serialized with monitor playback, but never changes either loaded view.
async fn audition_call(
    engine: &Engine,
    owner: u64,
    params: Option<&RawValue>,
) -> Result<Value, Fault> {
    use crate::play::audition::Request;
    let request = Request::read(params)?;
    if matches!(request, Request::State {}) {
        return Ok(engine.transport.audition.state());
    }
    let _turn = engine.transport.window_turn().await;
    match request {
        Request::State {} => unreachable!(),
        Request::Stop { audition } => engine.transport.audition.stop(owner, audition).await,
        Request::Play {
            target,
            at,
            channel,
            skim,
        } => {
            engine.transport.check("transport.play")?;
            if skim && engine.transport.monitors_playing() {
                // Hovering the File waveforms never interrupts a playing monitor.
                return Ok(engine.transport.audition.state());
            }
            let (plan, revision) = {
                let state = engine.state.lock().await;
                (
                    crate::play::audition::plan(
                        state.history.project(),
                        &target,
                        at,
                        channel,
                        skim,
                    )?,
                    state.history.revision(),
                )
            };
            engine.transport.pause_for_audition().await?;
            let done = {
                let state = engine.state.lock().await;
                if state.history.revision() != revision {
                    return Err(stale_revision(revision, state.history.revision()));
                }
                engine.transport.audition.begin(owner, plan)?
            };
            done.await
                .map_err(|error| Fault::new(rpc::TRANSPORT_FAILED, error.to_string()))?;
            Ok(engine.transport.audition.state())
        }
    }
}

/// The params of `hello`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    client: Kind,
    protocol: u32,
}

/// The answer to `hello`.
#[derive(Serialize)]
struct HelloResult<'a> {
    engine: &'a str,
    protocol: u32,
    features: u32,
    revision: u64,
    project: &'a str,
    pid: u32,
    headless: bool,
}

/// `hello`: say what the client is. From then on the connection is sent every notification.
async fn hello(
    engine: &Engine,
    connection: &mut Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if connection.kind.is_some() {
        let fault = Fault::new(
            rpc::INVALID_REQUEST,
            "hello was said on this connection already",
        );
        return Err(fault.into());
    }
    let hello: Hello = rpc::params(
        "hello",
        r#"{"client": "desktop" | "agent" | "cli", "protocol": 2}"#,
        params,
    )?;
    if hello.protocol != rpc::PROTOCOL {
        let fault = Fault::new(
            rpc::INVALID_REQUEST,
            format!(
                "this engine speaks protocol {}, not {}",
                rpc::PROTOCOL,
                hello.protocol
            ),
        )
        .with_data(json!({ "reason": "protocol", "supported": [rpc::PROTOCOL] }));
        return Err(fault.into());
    }
    let mut state = engine.state.lock().await;
    // What was held is told before the revision of the answer, to those who said hello before.
    state.flush();
    state.peers.insert(
        connection.id,
        Peer {
            kind: hello.client,
            queue: connection.queue.clone(),
            stop: connection.stop.clone(),
        },
    );
    connection.kind = Some(hello.client);
    let line = rpc::result_line(
        id,
        &HelloResult {
            engine: ENGINE_VERSION,
            protocol: rpc::PROTOCOL,
            features: rpc::FEATURES,
            revision: state.history.revision(),
            project: &engine.project,
            pid: engine.pid,
            headless: engine.headless,
        },
    );
    let reply = engine.finish(state, connection, line);
    if matches!(reply, Reply::Queued) {
        let state = engine.state.lock().await;
        for note in state.proxy_notes.values() {
            if state
                .history
                .project()
                .media
                .iter()
                .any(|m| m.id == note.media)
            {
                state.tell_connection(connection.id, "media.proxy", &json!(note));
            }
        }
        for backup in &engine.recovered_journals {
            state.tell_connection(connection.id, "engine.error", &json!({
                "kind": "journal", "reason": backup.reason, "path": backup.path.to_string_lossy(),
                "message": format!(
                    "Some journal edits could not be restored. The original journal is kept at {}.",
                    backup.path.display()
                ),
            }));
        }
    }
    Ok(reply)
}

/// The answer to `project.get`.
#[derive(Serialize)]
struct Got<'a> {
    revision: u64,
    next_id: u64,
    project: &'a Project,
}

/// `project.get`: the whole project, at the revision that it is at.
///
/// It is written off the lock, once for every connection that asks for that revision meanwhile
/// (`got`), and the answer is queued under the lock again where the revision is still the same:
/// what was told before it is of no later revision, and what is told after it is. Where the
/// project changed meanwhile, the project of now is written under the lock, as it always was.
async fn project_get(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    rpc::no_params("project.get", params)?;
    let mut state = engine.state.lock().await;
    // What was held is told first: the project answered is never behind what is told after it.
    state.flush();
    let revision = state.history.revision();
    let snapshot = state.history.snapshot();
    drop(state);
    let writing = engine.got.of(revision, &snapshot);
    let made = {
        let (writing, snapshot) = (Arc::clone(&writing), Arc::clone(&snapshot));
        let id = id.get().to_owned();
        tokio::task::spawn_blocking(move || {
            got::line(
                &id,
                revision,
                snapshot.next_id,
                got::written(&writing, &snapshot),
            )
        })
        .await
    };
    let mut state = engine.state.lock().await;
    state.flush();
    if let Some(line) = made.ok().filter(|_| state.history.revision() == revision) {
        drop(writing);
        return Ok(engine.finish(state, connection, line));
    }
    drop(writing);
    let project = state.history.project();
    let line = rpc::result_line(
        id,
        &Got {
            revision: state.history.revision(),
            next_id: project.next_id,
            project,
        },
    );
    Ok(engine.finish(state, connection, line))
}

/// `timeline.duration`: the end of the last clip or subtitle, in timeline frames.
async fn timeline_duration(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Duration {
        timeline: String,
    }
    let request: Duration = rpc::params("timeline.duration", r#"{"timeline": "t1"}"#, params)?;
    let state = engine.state.lock().await;
    let timeline = state
        .history
        .project()
        .timelines
        .iter()
        .find(|t| t.id == request.timeline)
        .ok_or_else(|| {
            Fault::params(format!(
                "there is no timeline {} in the project",
                request.timeline
            ))
            .with_data(json!({"reason": "missing", "timeline": request.timeline}))
        })?;
    let line = rpc::result_line(
        id,
        &json!({"frames": clavilux_model::resolve::duration(timeline)}),
    );
    Ok(engine.finish(state, connection, line))
}

/// The params of `transaction.apply`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Transaction<'a> {
    #[serde(borrow)]
    ops: Vec<&'a RawValue>,
    revision: Option<u64>,
    #[serde(default)]
    gesture: Option<GestureParams>,
}

#[cfg(test)]
pub(crate) mod desktop_requests;

/// The gesture that a transaction is part of: its id, which the client chooses, and whether it
/// ends with this transaction.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GestureParams {
    id: String,
    #[serde(default)]
    end: bool,
}

/// A committed transaction and the time its held notification needs to be flushed.
/// Its serialized fields are the unchanged answer to `transaction.apply`.
#[derive(Debug, Serialize)]
struct PreparedResult {
    revision: u64,
    done: Box<RawValue>,
    next_id: u64,
    names: BTreeMap<String, String>,
    clamped: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sidecars_kept: Vec<String>,
    #[serde(skip)]
    due: Option<Instant>,
}

/// Kept by the native gesture's caller. The base never advances, even across retries.
#[derive(Debug)]
struct OwnedGesture {
    owner: u64,
    key: String,
    base: u64,
    last_own: Option<u64>,
}

impl OwnedGesture {
    /// The history step opens at the first write, potentially after a proxy update.
    /// The reservation stays fixed and the unique native key cannot be reused.
    fn matches_open(&self, open: Option<(&str, u64)>) -> bool {
        open.is_some_and(|(key, opened)| {
            key == self.key
                && self
                    .last_own
                    .is_some_and(|last| (self.base..last).contains(&opened))
        })
    }
}

/// Preserve the existing wrapper's early-input error and locked-commit reply paths.
#[derive(Debug)]
enum WorkedOutError {
    Input(Fault),
    Apply(Fault),
}

/// `render.start`: check an export against a snapshot of the project, at the revision that the
/// client gives if it gives one, and start it.
async fn render_start(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let request: crate::render::Request = rpc::params(
        method,
        r#"{"timeline":"t1","path":"...","codec":"h264","quality":"high"}"#,
        params,
    )?;
    engine.queue.refuse_while_running()?;
    let project = {
        let state = engine.state.lock().await;
        let actual = state.history.revision();
        if let Some(expected) = request.revision.filter(|expected| *expected != actual) {
            return Err(stale_revision(expected, actual).into());
        }
        state.history.snapshot()
    };
    let renders = Arc::clone(&engine.renders);
    let launch = tokio::task::spawn_blocking(move || renders.prepare(project, request))
        .await
        .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()))??;
    let reply = match connection.queue(rpc::result_line(id, &json!({"job":launch.job}))) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    };
    launch.start();
    Ok(reply)
}

/// `render.files`: the files that `render.start` with the same parameters would write, were
/// it started, by a snapshot of the project, with its revision; nothing is written or started.
async fn render_files(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let request: crate::render::Request = rpc::params(
        method,
        r#"{"timeline":"t1","path":"...","codec":"h264","quality":"high"}"#,
        params,
    )?;
    let (project, revision) = {
        let state = engine.state.lock().await;
        let actual = state.history.revision();
        if let Some(expected) = request.revision.filter(|expected| *expected != actual) {
            return Err(stale_revision(expected, actual).into());
        }
        (state.history.snapshot(), actual)
    };
    let renders = Arc::clone(&engine.renders);
    let (files, estimated, available) =
        tokio::task::spawn_blocking(move || renders.preview(project, request))
            .await
            .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()))??;
    let said = json!({"files": files, "revision": revision, "estimated_bytes": estimated,
        "available_bytes": available});
    Ok(match connection.queue(rpc::result_line(id, &said)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// `photo.export`: check an export of photos against a snapshot of the project, at the
/// revision that the client gives if it gives one, and start it as a job of the queue of
/// exports (PROTOCOL.md, Exporting photos).
async fn photo_export(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let request: crate::photo::export::Request = rpc::params(
        method,
        r#"{"photos":["p1"],"folder":"...","format":"jpeg"}"#,
        params,
    )?;
    engine.queue.refuse_while_running()?;
    let project = {
        let state = engine.state.lock().await;
        let actual = state.history.revision();
        if let Some(expected) = request.revision.filter(|expected| *expected != actual) {
            return Err(stale_revision(expected, actual).into());
        }
        state.history.snapshot()
    };
    let renders = Arc::clone(&engine.renders);
    let library = engine.photos.library().clone();
    let launch =
        tokio::task::spawn_blocking(move || renders.prepare_photos(project, &request, library))
            .await
            .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()))??;
    let reply = match connection.queue(rpc::result_line(id, &json!({"job":launch.job}))) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    };
    launch.start();
    Ok(reply)
}

/// The refusal of a request prepared by the project at revision `expected`, which is now at
/// `actual`: `transaction.apply`, `render.start` and `photo.job` given a `revision`.
pub(crate) fn stale_revision(expected: u64, actual: u64) -> Fault {
    Fault::new(
        rpc::REFUSED,
        "the project changed since this request was prepared",
    )
    .with_data(json!({"reason":"stale_revision", "expected":expected, "actual":actual}))
}

/// `transaction.apply`: apply operations, all of them or none.
async fn transaction_apply(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let transaction: Transaction = rpc::params(
        "transaction.apply",
        r#"{"ops": [...], "revision"?: 12, "gesture"?: {"id": "g1", "end"?: false}}"#,
        params,
    )?;
    if let Some(gesture) = &transaction.gesture {
        if gesture.id.is_empty() || gesture.id.chars().count() > LONGEST_GESTURE {
            return Err(Fault::params(format!(
                "the id of a gesture is from 1 to {LONGEST_GESTURE} characters"
            ))
            .with_data(json!({ "reason": "gesture" }))
            .into());
        }
    }
    // The gestures of a connection are its own: another's of the same id is another gesture.
    let key = transaction
        .gesture
        .as_ref()
        .map(|gesture| (format!("{}:{}", connection.id, gesture.id), gesture.end));
    let mut ops = Vec::with_capacity(transaction.ops.len());
    for (index, op) in transaction.ops.iter().enumerate() {
        let op: names::Input = serde_json::from_str(op.get()).map_err(|error| {
            Fault::params(format!("operation {index} is not an operation: {error}"))
                .with_data(json!({ "index": index, "reason": "invalid_op" }))
        })?;
        ops.push(op);
    }
    check_proxies(&ops, &proxy::proxy_dir(Path::new(&engine.project)))?;
    // The files of Super Scale that the operations name are files that its job made, in the
    // project's `generated/` (video spec §7.8).
    crate::video_ai::check_transaction(engine, &ops)?;
    // What the operations name of the pixel store is there, of the kind and the size that its
    // places take (photo spec §5.5).
    crate::photo::store::check_transaction(engine, &ops).await?;
    let names = names::prepare(&mut ops).map_err(|error| {
        Fault::params(error.to_string()).with_data(json!({
            "index": error.index,
            "name": error.name,
            "reason": error.reason,
        }))
    })?;

    let mut state = engine.state.lock().await;
    let now = Instant::now();
    state.end_idle_gesture(now);
    let gesture = key.as_ref().map(|(key, _)| key.as_str());
    if let Some(revision) = transaction
        .revision
        .filter(|revision| !state.history.takes_revision(*revision, gesture))
    {
        let fault = stale_revision(revision, state.history.revision());
        return Ok(engine.finish(state, connection, rpc::error_line(Some(id), &fault)));
    }
    let result = match state.apply_prepared(
        ops.into_iter().map(|input| input.change).collect(),
        names,
        kind,
        key.as_ref().map(|(key, end)| (key.as_str(), *end)),
        now,
    ) {
        Ok(result) => result,
        Err(fault) => {
            return Ok(engine.finish(state, connection, rpc::error_line(Some(id), &fault)));
        }
    };
    if let Some(due) = result.due {
        tell_when_due(engine, due);
    }
    let line = rpc::result_line(id, &result);
    Ok(engine.finish(state, connection, line))
}

/// Tell every connection that said hello `method` with `params` (`gallery.changed`).
pub(crate) async fn tell_everyone(engine: &Engine, method: &str, params: &serde_json::Value) {
    let mut state = engine.state.lock().await;
    state.broadcast(&rpc::notification_line(method, params));
    let kicked = std::mem::take(&mut state.kicked);
    drop(state);
    engine.log_kicked(kicked);
}

/// Read the project as it is now, while the state is locked.
pub(crate) async fn read_project<T>(engine: &Engine, read: impl FnOnce(&Project) -> T) -> T {
    read(engine.state.lock().await.history.project())
}

/// The project as it is now, by the pointer that it is shared by: for what goes on reading it
/// once the state is let go, on a thread of its own. Nothing of the project is copied.
pub(crate) async fn snapshot(engine: &Engine) -> Arc<Project> {
    engine.state.lock().await.history.snapshot()
}

/// The operations of every step of `history` that can be undone or redone, done and inverse,
/// each written as JSON on a line of its own: what the garbage of the pixel store keeps the
/// hashes of (photo spec §5.6).
fn steps_json(history: &History) -> Vec<u8> {
    let mut written = Vec::new();
    for op in history.steps() {
        if serde_json::to_writer(&mut written, op).is_ok() {
            written.push(b'\n');
        }
    }
    written
}

#[cfg(test)]
impl State {
    /// A state of the sample project with no saver, transport, peer or hooks of photos, for the
    /// tests of what the session gives the modules of photos (`crate::photo::jobs`).
    pub(crate) fn for_tests() -> State {
        tests::state()
    }

    /// A state without background services, with the project used by a photo tool test.
    pub(crate) fn with_project_for_tests(project: Project) -> State {
        State {
            history: History::new(project),
            ..tests::state()
        }
    }

    /// Its history, for those tests.
    pub(crate) fn history_for_tests(&self) -> &History {
        &self.history
    }

    /// Undo a photo tool's applied step in tests that exercise the monitor without a session.
    pub(crate) fn undo_for_tests(&mut self) {
        self.history
            .undo("desktop")
            .expect("a step to undo")
            .unwrap();
    }

    /// A connection of the agent that said hello as `id`, for the tests of what is told to
    /// every connection (`crate::video_ai::jobs`): where what it is sent is read.
    pub(crate) fn listen_for_tests(&mut self, id: u64) -> queue::Receiver {
        let (queue, receiver) = queue::queue(Limits {
            messages: 1000,
            bytes: 10_000_000,
        });
        self.peers.insert(
            id,
            Peer {
                kind: Kind::Agent,
                queue,
                stop: watch::channel(false).0,
            },
        );
        receiver
    }
}

/// What a transaction worked out by the engine is made of: operations and edits written as the
/// wire writes them, or changes made by the engine itself (the edits of a grade given whole, which
/// the wire does not name).
pub(crate) trait WorkedOut {
    /// The change, the `index`th of its transaction.
    fn input(self, index: usize) -> Result<names::Input, Fault>;
}

impl WorkedOut for Value {
    fn input(self, index: usize) -> Result<names::Input, Fault> {
        serde_json::from_value(self).map_err(|error| {
            Fault::params(format!("operation {index} is not an operation: {error}"))
                .with_data(json!({"index":index, "reason":"invalid_op"}))
        })
    }
}

impl WorkedOut for Change {
    fn input(self, _index: usize) -> Result<names::Input, Fault> {
        Ok(self.into())
    }
}

/// Apply, as one transaction made by `kind`, the operations and edits that `work` makes of the
/// project as it is (`still.apply`, `grade.append_node`), worked out while the project is locked
/// so that it does not change in between; and answer as `transaction.apply` does. `revision`,
/// where given, binds the request as it binds `transaction.apply`.
pub(crate) async fn apply_worked_out<W: WorkedOut>(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    revision: Option<u64>,
    work: impl FnOnce(&Project) -> Result<Vec<W>, Fault>,
) -> Result<Reply, Reply> {
    apply_with_skipped(engine, connection, kind, id, revision, Vec::new(), work).await
}

/// Apply once and report any ineligible targets in the same ordered reply.
pub(crate) async fn apply_with_skipped<W: WorkedOut>(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    revision: Option<u64>,
    skipped: Vec<String>,
    work: impl FnOnce(&Project) -> Result<Vec<W>, Fault>,
) -> Result<Reply, Reply> {
    let mut state = engine.state.lock().await;
    let result = match state.apply_changes_locked(kind, revision, None, Instant::now(), work) {
        Ok(result) => result,
        Err(WorkedOutError::Input(fault)) => return Err(fault.into()),
        Err(WorkedOutError::Apply(fault)) => {
            return Ok(engine.finish(state, connection, rpc::error_line(Some(id), &fault)));
        }
    };
    if let Some(due) = result.due {
        tell_when_due(engine, due);
    }
    let line = if skipped.is_empty() {
        rpc::result_line(id, &result)
    } else {
        let mut response = json!(result);
        response["skipped"] = json!(skipped);
        rpc::result_line(id, &response)
    };
    Ok(engine.finish(state, connection, line))
}

/// Refuse a transaction that sets a proxy (by `set_proxy`, or on media that it adds) that is not
/// one where the engine keeps proxies (`dir`): the engine reads the proxies of media, and deletes
/// those that are damaged or that it makes anew, so that a proxy elsewhere would have it read,
/// and delete, any file. Taking a proxy away is always taken.
fn check_proxies(ops: &[names::Input], dir: &Path) -> Result<(), Fault> {
    for (index, op) in ops.iter().enumerate() {
        let Change::Op(op) = &op.change else { continue };
        let proxy = match op {
            Op::ReplaceMedia { .. } => {
                return Err(
                    Fault::params("replace_media requires media.refresh with use_changed")
                        .with_data(json!({"index": index, "reason": "invalid_op"})),
                );
            }
            Op::SetProxy { proxy, .. } => proxy.as_ref(),
            Op::AddMedia { media, .. } => media.proxy.as_ref(),
            _ => None,
        };
        if let Some(proxy) = proxy.filter(|proxy| !proxy::owned(dir, Path::new(&proxy.path))) {
            let error = clavilux_model::OpError::NotAProxyPath {
                path: proxy.path.clone(),
            };
            return Err(Fault::refused(&clavilux_model::TransactionError::Refused {
                index,
                error,
            }));
        }
    }
    Ok(())
}

/// The answer to `history.undo` and `history.redo` that did something.
#[derive(Serialize)]
struct StepResult<'a> {
    made_by: &'a str,
    revision: u64,
    done: &'a RawValue,
    next_id: u64,
}

/// `history.undo` and `history.redo`: take back the latest step, or do again the step that
/// was taken back last, whoever made it.
async fn history_step(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    #[derive(Default, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Asked {
        revision: Option<u64>,
    }
    let asked: Asked = if params.is_some() {
        rpc::params(method, r#"{"revision"?: 12}"#, params)?
    } else {
        Asked::default()
    };
    let mut state = engine.state.lock().await;
    if let Some(expected) = asked
        .revision
        .filter(|expected| !state.history.takes_revision(*expected, None))
    {
        let fault = stale_revision(expected, state.history.revision());
        return Ok(engine.finish(state, connection, rpc::error_line(Some(id), &fault)));
    }
    let step = if method == "history.undo" {
        state.history.undo(kind.as_str())
    } else {
        state.history.redo(kind.as_str())
    };
    // An undo or a redo ends the gesture that was going on, and what it held is told first.
    state.gesture_last = None;
    state.flush();
    let Some(step) = step else {
        let result = json!({ "revision": state.history.revision(), "done": null });
        let line = rpc::result_line(id, &result);
        return Ok(engine.finish(state, connection, line));
    };
    let applied = step.map_err(|error| Fault::refused(&error))?;
    let done = state.publish(&applied);
    let line = rpc::result_line(
        id,
        &StepResult {
            made_by: &applied.made_by,
            revision: applied.revision,
            done: &done,
            next_id: applied.next_id,
        },
    );
    Ok(engine.finish(state, connection, line))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Yield {
    #[serde(default)]
    force: bool,
}

/// `engine.yield`, of the desktop, to a headless engine (an agent's) that holds the project it
/// opens: the engine tells every client that it yields (`engine.yielding`), answers, and once
/// these are written ends as it ends when it is stopped: it takes no more connections, closes
/// those it has, saves the project and lets the lock go, so that the desktop starts its own
/// engine on the project.
async fn engine_yield(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let method = "engine.yield";
    if kind != Kind::Desktop {
        let fault = Fault::new(
            rpc::INVALID_REQUEST,
            "only the desktop may ask an engine to yield its project",
        );
        return Err(fault.into());
    }
    if !engine.headless {
        let fault = Fault::new(
            rpc::METHOD_NOT_FOUND,
            format!(
                "there is no method {method} in an engine that is not headless: it is the \
                 desktop's own, and ends when its stdin is closed"
            ),
        );
        return Err(fault.into());
    }
    let request: Yield =
        crate::render_queue::params_or_default(method, r#"{"force"?: true}"#, params)?;
    if !request.force
        && (engine.parts().jobs.client_busy()
            || engine
                .video_parts()
                .jobs
                .list()
                .iter()
                .any(|job| job["own"] == false))
    {
        return Err(
            Fault::new(rpc::REFUSED, "a requested AI job is still running")
                .with_data(json!({"reason": "busy", "jobs": true}))
                .into(),
        );
    }
    if (!request.force && engine.queue.running()) || !engine.renders.yield_if_idle(request.force) {
        return Err(Fault::new(rpc::REFUSED, "an export is still running")
            .with_data(json!({"reason": "busy", "render": true}))
            .into());
    }
    let mut state = engine.state.lock().await;
    state.broadcast(&rpc::notification_line(
        "engine.yielding",
        &json!({ "to": "desktop" }),
    ));
    let senders: Vec<queue::Sender> = state
        .peers
        .values()
        .map(|peer| peer.queue.clone())
        .collect();
    let line = rpc::result_line(id, &json!({}));
    let reply = engine.finish(state, connection, line);
    let ending = engine.ending();
    tokio::spawn(async move {
        // What was told and answered is written before the connections are closed; a client
        // that does not read it is not waited for long.
        let written = futures_all(senders.iter().map(queue::Sender::written));
        let _ = tokio::time::timeout(YIELD_WRITTEN, written).await;
        ending.notify_one();
    });
    Ok(reply)
}

/// Wait for every one of some futures, one after another.
async fn futures_all<F: std::future::Future<Output = ()>>(futures: impl Iterator<Item = F>) {
    for future in futures {
        future.await;
    }
}

/// How long the answer to `engine.yield` is waited for to be written before the engine ends.
const YIELD_WRITTEN: std::time::Duration = std::time::Duration::from_secs(2);

/// The params of `media.make_proxy`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MakeProxy {
    media: String,
}

/// `media.make_proxy`: make the proxy of media again, if it needs one, though it could not be
/// made before.
async fn make_proxy(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let method = "media.make_proxy";
    let asked: MakeProxy = rpc::params(method, r#"{"media": "m1"}"#, params)?;
    let mut state = engine.state.lock().await;
    let project = state.history.project();
    let Some(media) = project.media.iter().find(|media| media.id == asked.media) else {
        let fault = Fault::params(format!("there is no media {} in the project", asked.media))
            .with_data(json!({ "reason": "missing", "media": asked.media }));
        return Err(fault.into());
    };
    if let Some(reason) = crate::proxy::not_applicable(media) {
        let line = rpc::result_line(id, &json!({"reason": reason}));
        return Ok(engine.finish(state, connection, line));
    }
    if !state.proxies.retry(media) {
        let fault = Fault::new(
            rpc::METHOD_NOT_FOUND,
            format!(
                "there is no method {method} in an engine that makes no proxies (a headless \
                 one, or one started with --no-proxies)"
            ),
        );
        return Err(fault.into());
    }
    if state
        .proxy_notes
        .get(&asked.media)
        .is_none_or(|note| note.state != "running")
    {
        let note = Note::new(&asked.media, "queued", 0.0);
        state.proxy_notes.insert(asked.media, note.clone());
        state.broadcast(&rpc::notification_line("media.proxy", &note));
    }
    let line = rpc::result_line(id, &json!({}));
    Ok(engine.finish(state, connection, line))
}

/// How many files `media.import` reads at once, of all its calls together.
const READ_AT_ONCE: usize = 8;

/// The params of `media.import`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    paths: Vec<String>,
    bin: Option<String>,
    /// The rate of a sequence of `CinemaDNG` whose frames say none (`needs_rate`).
    #[serde(default)]
    rate: Option<clavilux_model::Rate>,
    /// Whether the raw files of cameras, DNGs among them, are taken in as stills, never as
    /// frames of `CinemaDNG`: as the Photo page takes them in.
    #[serde(default)]
    stills: bool,
}

/// Media metadata prepared for a larger transaction, without importing it yet.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    paths: Vec<String>,
    /// As [`Import::rate`].
    #[serde(default)]
    rate: Option<clavilux_model::Rate>,
    /// As [`Import::stills`].
    #[serde(default)]
    stills: bool,
}

async fn media_inspect(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let inspect: Inspect = rpc::params("media.inspect", r#"{"paths": ["<file>", ...]}"#, params)?;
    check_paths("media.inspect", &inspect.paths)?;
    let (media, _) = read_all(
        &engine.reading,
        engine.read_gate.as_ref(),
        inspect.paths,
        inspect.rate,
        inspect.stills,
        None,
    )
    .await?;
    let line = rpc::result_line(id, &json!({"media":media}));
    Ok(engine.finish(engine.state.lock().await, connection, line))
}

fn check_paths(method: &str, paths: &[String]) -> Result<(), Fault> {
    if paths.is_empty() {
        return Err(Fault::params(format!("{method} takes at least one path")));
    }
    if let Some((index, path)) = paths
        .iter()
        .enumerate()
        .find(|(_, path)| !Path::new(path).is_absolute())
    {
        return Err(Fault::params(format!(
            "{method} takes absolute paths, and {path} is not one"
        ))
        .with_data(json!({"index":index,"path":path,"reason":"relative"})));
    }
    Ok(())
}

/// The answer to `media.import`.
#[derive(Serialize)]
struct Imported<'a> {
    revision: u64,
    added: &'a [String],
    next_id: u64,
    /// The sequences of `CinemaDNG` taken in with frames missing (`gaps.rs`); left out where
    /// there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gaps: Vec<gaps::Gaps>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<serde_json::Value>,
}

/// `media.import`: take files in as media, each as it is found to be, in one transaction; or,
/// if one of them cannot be read, none of them.
///
/// The files are read on threads of their own, a few at once, before the state is locked: so
/// that the engine goes on answering while they are read. A path must be absolute: the engine's
/// own directory means nothing to a client.
async fn media_import(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let import: Import = rpc::params("media.import", r#"{"paths": ["<file>", ...]}"#, params)?;
    check_paths("media.import", &import.paths)?;
    let (media, warnings) = read_all(
        &engine.reading,
        engine.read_gate.as_ref(),
        import.paths,
        import.rate,
        import.stills,
        (kind == Kind::Desktop).then_some(connection),
    )
    .await?;
    // The sequences among them with frames missing, told in the answer.
    let found = if gaps::any_sequence(&media) {
        let read = media.clone();
        tokio::task::spawn_blocking(move || gaps::found(&read))
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let ops = media
        .into_iter()
        .map(|mut media| {
            media.bin.clone_from(&import.bin);
            Op::AddMedia { media, index: None }
        })
        .collect();
    let mut state = engine.state.lock().await;
    let applied = state
        .history
        .apply(ops, kind.as_str())
        .map_err(|error| Fault::refused(&error))?;
    let added: Vec<String> = applied
        .done
        .iter()
        .filter_map(|op| match op {
            Op::AddMedia { media, .. } => Some(media.id.clone()),
            _ => None,
        })
        .collect();
    state.publish(&applied);
    let line = rpc::result_line(
        id,
        &Imported {
            revision: applied.revision,
            added: &added,
            next_id: applied.next_id,
            gaps: gaps::told(found, &added),
            warnings,
        },
    );
    Ok(engine.finish(state, connection, line))
}

/// Read each file as media, in the order given, at most [`READ_AT_ONCE`] at once of all the
/// calls; the error of the first in the order given that cannot be read. Once one cannot be
/// read, no other is begun. Of the frames of one sequence of `CinemaDNG`, only the first given
/// is read (unless they are `stills`), as the sequence; `rate` is that of a sequence whose
/// frames say none.
async fn read_all(
    reading: &Arc<Semaphore>,
    gate: Option<&PathBuf>,
    paths: Vec<String>,
    rate: Option<clavilux_model::Rate>,
    stills: bool,
    progress: Option<&Connection>,
) -> Result<(Vec<Media>, Vec<serde_json::Value>), Fault> {
    struct StopReads(Arc<AtomicBool>);
    impl Drop for StopReads {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let paths = if stills {
        paths
    } else {
        tokio::task::spawn_blocking(move || clavilux_media::cinema_dng::once_each(paths))
            .await
            .map_err(|error| Fault::params(format!("cannot inspect CinemaDNG paths: {error}")))?
    };
    let stop = Arc::new(AtomicBool::new(false));
    let _stop_on_cancel = StopReads(Arc::clone(&stop));
    let total = paths.len();
    let mut tasks = Vec::with_capacity(total);
    for path in paths {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let permit = Arc::clone(reading)
            .acquire_owned()
            .await
            .expect("the semaphore is never closed");
        if let Some(client) = progress {
            let current = tasks.len() + 1;
            if current == 1 || current == total || current % (total / 100 + 1) == 0 {
                let line = rpc::notification_line(
                    "media.import.progress",
                    &json!({"current":current, "total":total, "path":path}),
                );
                if client.queue(line).is_err() {
                    return Err(Fault::params("Import interrupted by a closed connection"));
                }
            }
        }
        let stopped = Arc::clone(&stop);
        let read_path = path.clone();
        let gate = gate.cloned();
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if let Some(gate) = gate {
                wait_for(&gate);
            }
            if stopped.load(Ordering::Relaxed) {
                return None;
            }
            let mut warnings = Vec::new();
            let read = read_reporting(&read_path, rate, stills, &mut warnings)
                .map(|item| (item, warnings));
            if read.is_err() {
                stopped.store(true, Ordering::Relaxed);
            }
            Some(read)
        });
        tasks.push((path, task));
    }
    let mut media = Vec::with_capacity(tasks.len());
    let mut warnings = Vec::new();
    let mut failed = None;
    for (path, task) in tasks {
        match task.await {
            Ok(Some(Ok((read, notes)))) => {
                for warning in notes {
                    warnings.push(json!({"path":path, "warning":warning}));
                }
                media.push(read);
            }
            // Not begun, since another could not be read.
            Ok(None) => {}
            Ok(Some(Err(error))) => {
                failed
                    .get_or_insert_with(|| cannot_read(&path, error.reason(), &error.to_string()));
            }
            Err(error) => {
                failed.get_or_insert_with(|| {
                    cannot_read(
                        &path,
                        "failed",
                        &format!("the engine failed to read it: {error}"),
                    )
                });
            }
        }
    }
    match failed {
        Some(fault) => Err(fault),
        None => Ok((media, warnings)),
    }
}

/// The error of a file that cannot be read.
pub fn cannot_read(path: &str, reason: &str, message: &str) -> Fault {
    Fault::new(
        rpc::CANNOT_READ,
        format!("a file cannot be read: {path}: {message}"),
    )
    .with_data(json!({ "path": path, "reason": reason, "message": message }))
}

/// Wait until a file is there, or a minute has passed: the gate of `--read-gate`, which only
/// the tests give.
fn wait_for(gate: &Path) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !gate.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A file as media, as [`read_as`] reads it without a rate or `stills`: as the files that an
/// exchanged timeline names are read. This blocks.
fn read(path: &str) -> Result<Media, MediaError> {
    read_as(path, None, false)
}

/// A file as media, with no id yet: its path, which is absolute, written as the system writes
/// it, its identity and what it holds. This blocks. A DNG, or a folder of them, is the sequence
/// of `CinemaDNG` that it is of, from its first frame, at `rate` where its frames say none, and
/// shown by the name of the sequence; with `stills`, the raw file of a camera (a DNG among them)
/// is a still.
pub(crate) fn read_as(
    path: &str,
    rate: Option<clavilux_model::Rate>,
    stills: bool,
) -> Result<Media, MediaError> {
    read_reporting(path, rate, stills, &mut Vec::new())
}

fn read_reporting(
    path: &str,
    rate: Option<clavilux_model::Rate>,
    stills: bool,
    warnings: &mut Vec<String>,
) -> Result<Media, MediaError> {
    use clavilux_media::{cinema_dng, raw_still};
    let full = std::path::absolute(Path::new(path))?;
    let sequence = if stills {
        None
    } else {
        cinema_dng::Sequence::of_path(&full)?
    };
    let (full, identity, facts, shown) = if let Some(sequence) = sequence {
        let first = sequence.first_path();
        let facts = cinema_dng::probe(&first, rate)?.facts;
        (first, sequence.identity()?, facts, Some(sequence.name()))
    } else if stills && raw_still::is_raw(&full, true) {
        let identity = clavilux_media::identity(&full)?;
        (full.clone(), identity, raw_still::probe(&full)?.facts, None)
    } else {
        let identity = clavilux_media::identity(&full)?;
        let facts =
            clavilux_media::probe_reporting(clavilux_media::raw::shared(), &full, warnings)?;
        (full.clone(), identity, facts, None)
    };
    let codec = facts.video.as_ref().map(|video| video.codec.as_str());
    let read_by = crate::raw_state::read_by(clavilux_media::raw::shared(), &full, codec);
    let name = match shown {
        Some(shown) => shown,
        None => full
            .file_name()
            .map(|name| name.to_str().ok_or(MediaError::NotUtf8))
            .transpose()?
            .unwrap_or_default()
            .to_owned(),
    };
    Ok(Media {
        id: String::new(),
        path: full.to_str().ok_or(MediaError::NotUtf8)?.to_owned(),
        identity,
        facts,
        proxy: None,
        name,
        bin: None,
        mark_in: None,
        mark_out: None,
        color_override: clavilux_model::ColorOverride::default(),
        audio_config: None,
        slate: clavilux_model::Slate::default(),
        raw: None,
        read_by,
        ai: clavilux_model::ai::MediaAi::default(),
    })
}
