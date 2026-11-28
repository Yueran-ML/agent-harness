//! What of the engine the video jobs, the draw paths and the mixer hold (video spec §7.7), and
//! the handle through which every path that draws or mixes reaches it ([`Hooks`]).
//!
//! The parts are made once, within the runtime of the engine (`Engine::video_parts`), after the
//! monitors, the exports, the render cache's renderer and the probe were made: each of those is
//! given a [`Hooks`] as it is made, which the parts are attached to later. Until then, and once
//! the engine is gone, every lookup through it answers that the hooks are off, which a path that
//! draws takes for "not cached yet" (it draws a stand-in), never for "no model is in force"
//! (video spec §2). Nothing reaches the parts through a global: the server's tests run several
//! engines in one process.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};

/// What of the engine the video jobs, the draw paths and the mixer hold, so that they hold no
/// `&Engine`: made once by `Engine::video_parts`, within the runtime of the engine.
#[allow(
    dead_code,
    reason = "each kind of job, each draw path and the mixer read the parts that they need of it, \
              from wave 2 on"
)]
pub struct VideoParts {
    /// The project, its history and who is told of its changes: `state.blocking_lock()` from a
    /// thread that is none of the runtime's (a job's).
    pub state: Arc<tokio::sync::Mutex<crate::session::State>>,
    /// The project's pixel store, where the analyses of video are kept (transcripts, voice
    /// prints, faces, beats).
    pub pixels: Arc<columbina_pixels::Store>,
    /// What runs the models.
    pub ai: Arc<columbina_infer::Runtime>,
    /// The derived cache of the project: the series and the pictures that models made.
    pub stores: Arc<crate::video_ai::store::Stores>,
    /// The video jobs of the engine, which a draw path asks the engine's own of.
    pub jobs: Arc<crate::video_ai::jobs::VideoJobs>,
    /// The folder of the project.
    pub project: PathBuf,
    /// The runtime of the engine, which a thread that is none of its own hands work to.
    pub runtime: tokio::runtime::Handle,
    /// Whether work done unasked may be done now (`crate::background`): the engine's own jobs
    /// start, and go on, only while it says so.
    pub permit: crate::background::Permit,
    /// Whether a monitor plays now.
    pub playing: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The graphics card of the engine (`Graphics::gpu()`): the flows that Object Removal reads
    /// back.
    pub graphics: Arc<crate::gpu::Graphics>,
    /// The off-screen probe: the keys that Object Removal fills and the frames that Audio
    /// Panning to Video tracks.
    pub probe: Arc<crate::probe::Probe>,
}

/// A handle to the parts, given to whoever draws or mixes before they exist: every lookup
/// through it answers that the hooks are off (none) until [`Hooks::attach`], and again once the
/// engine is gone. Its clones share what it is attached to.
#[derive(Clone, Default)]
pub struct Hooks(Arc<OnceLock<Weak<VideoParts>>>);

impl Hooks {
    /// Attach the parts: every clone of the hooks reaches them from now on. Once; later it does
    /// nothing.
    pub fn attach(&self, parts: &Arc<VideoParts>) {
        let _ = self.0.set(Arc::downgrade(parts));
    }

    /// The parts, where they are attached and the engine is still there; none while the hooks
    /// are off.
    #[must_use]
    pub fn parts(&self) -> Option<Arc<VideoParts>> {
        self.0.get().and_then(Weak::upgrade)
    }
}

#[cfg(test)]
impl VideoParts {
    /// The parts of an engine of the sample project in `dir`, for the tests (of the queue here,
    /// and of each kind of job later): its video jobs `jobs`, not attached; the handle of
    /// `runtime`; a permit that allows nothing until it is told so (`permit.told`); a monitor
    /// that plays while `playing` holds; a store of pixels and a derived cache in memory; and a
    /// runtime of models that loads nothing.
    pub(crate) fn for_tests(
        dir: &std::path::Path,
        jobs: Arc<crate::video_ai::jobs::VideoJobs>,
        runtime: &tokio::runtime::Runtime,
        playing: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Arc<VideoParts> {
        let graphics = crate::gpu::Graphics::new();
        let plays = Arc::clone(playing);
        Arc::new(VideoParts {
            state: Arc::new(tokio::sync::Mutex::new(
                crate::session::State::for_tests(),
            )),
            pixels: Arc::new(columbina_pixels::Store::in_memory()),
            ai: Arc::new(columbina_infer::Runtime::new(
                columbina_infer::Paths::from_env(),
            )),
            stores: Arc::new(crate::video_ai::store::Stores::in_memory()),
            jobs,
            project: dir.to_path_buf(),
            runtime: runtime.handle().clone(),
            permit: crate::background::Permit::new(),
            playing: Arc::new(move || plays.load(std::sync::atomic::Ordering::SeqCst)),
            probe: Arc::new(crate::probe::Probe::new(
                Arc::clone(&graphics),
                crate::grading::LutPlaces::with_library(dir, vec![]),
            )),
            graphics,
        })
    }
}
