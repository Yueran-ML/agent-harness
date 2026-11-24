//! The sidecars of camera raw, written beside the files of media when its settings change.
//!
//! # What a sidecar holds
//!
//! A sidecar lies beside a file and speaks for the file, to every program that reads it. So it
//! holds what the **media** sets of its developing (`raw` of media, set by `set_media_raw`),
//! and nothing else: what a clip of a timeline sets is of that clip alone (two clips of one
//! file may set two things), and what the project sets is of every file of a source; both stay
//! in the project. A change of the settings of media is written, a taking away of them too (the
//! sidecar then says none), and a step back or forth that changes them, which is the same
//! operation.
//!
//! # How it is written
//!
//! Never by whoever holds the project: [`Sidecars::changed`] notes what is to be written, of
//! the project as it is then, and comes back at once. A thread of its own writes it, as the
//! saver keeps the project (the `Saver` of `columbina_store`: a state, a condition, a thread): once
//! no change of settings was noted for [`QUIET`], each media whose settings changed since is
//! written once, with its settings as they were last. So a control that is dragged writes one
//! sidecar, after it is let go.
//!
//! The file is written by the source that reads the media ([`through`]): the engine knows no
//! format of a sidecar. Only the settings that the source describes for the file, with values
//! that it takes, are given to it (as they are sent to it when a frame is developed).
//!
//! # What keeps it from being written
//!
//! - The switch ([`Sidecars::configure`]): off, nothing is noted, and what was noted is let go.
//! - Who changed the settings ([`Writer`]): a change of the agent is written only where the
//!   folder of the file lies within what the agent may write; [`Sidecars::changed`] answers the
//!   media that were kept in the project alone for that, so that the agent is told.
//! - A source that writes no sidecars: that is nothing to tell of.
//!
//! A sidecar that cannot be written (the volume is read-only, the file is gone, its plugin
//! failed) never fails the change that asked for it, which was done before. It is told once of
//! each media, until a sidecar of that media is written again, and is not tried again: the next
//! change of the settings of that media is the next time that it is written.
//!
//! # Who calls it
//!
//! The session holds one (`State::sidecars`), and tells it of each revision as the revision is
//! told (`State::took_media`, from `State::publish` and as what a gesture held is told), with
//! who asked: the desktop's changes as [`Writer::User`]'s, any other as the agent's with no
//! folders, which writes none, since the engine has no notion yet of where the agent may
//! write. The switch is `raw.configure`, and a failure is told to every client as
//! `engine.error` of the kind `sidecar`, as a save that fails is.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use columbina_media::raw::{Registry, Route};
use columbina_media::MediaError;
use columbina_model::raw::CameraRaw;
use columbina_model::{Op, Project};

use crate::play::camera_raw::sent;

/// How long no change of settings must have been noted before the sidecars are written.
pub const QUIET: Duration = Duration::from_millis(500);

/// Who changed the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writer {
    /// The person at the desktop: every sidecar may be written.
    User,
    /// The agent: only the sidecars of files whose folders lie within `roots`, the folders
    /// that it may write to.
    Agent {
        /// The folders that the agent may write to, each an absolute path.
        roots: Vec<PathBuf>,
    },
}

impl Writer {
    /// Whether the sidecar of the file at `file` may be written for a change of this writer.
    /// Paths are compared part by part, as they are written: neither is resolved.
    #[must_use]
    pub fn may_write(&self, file: &Path) -> bool {
        match self {
            Self::User => true,
            Self::Agent { roots } => file
                .parent()
                .is_some_and(|folder| roots.iter().any(|root| folder.starts_with(root))),
        }
    }
}

/// The media whose own settings the operations `done` set, each once, in the order that they
/// were first set in: the media whose sidecars a change is written into. The settings of a
/// clip and of the project are not of a sidecar.
#[must_use]
pub fn media_set(done: &[Op]) -> Vec<&str> {
    let mut set: Vec<&str> = Vec::new();
    let named = done.iter().filter_map(|op| match op {
        Op::SetMediaRaw { id, .. } => Some(id.as_str()),
        _ => None,
    });
    for id in named {
        if !set.contains(&id) {
            set.push(id);
        }
    }
    set
}

/// Write `settings` into the sidecar of the file at `path`, through the source of `registry`
/// that reads the file: those of them that the source describes for the file, with values that
/// it takes. Nothing is written of a file that no source reads, or by a source that writes no
/// sidecars. This blocks, for as long as the source takes.
///
/// # Errors
/// The plugin of the file cannot be used, or failed; or the sidecar cannot be written.
pub fn through(registry: &Registry, path: &Path, settings: &CameraRaw) -> Result<(), MediaError> {
    let source = match registry.route(path) {
        Route::Raw(source) => source,
        Route::Needs(known, problem) => {
            return Err(crate::play::camera_raw::needed(known, problem));
        }
        Route::Libav => return Ok(()),
    };
    // The sources of LibRaw (CinemaDNG, the raw files of cameras) write no sidecars, and their
    // files are not read for nothing.
    let id = source.id();
    if id == columbina_media::cinema_dng::ID || id == columbina_media::raw_still::ID {
        return Ok(());
    }
    let facts = source.probe(path)?;
    match source.write_sidecar(path, &sent(settings, &facts.settings)) {
        Err(MediaError::Unsupported(_)) => Ok(()),
        written => written,
    }
}

/// A sidecar that could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    /// The media.
    pub media: String,
    /// The file of the media, beside which the sidecar lies.
    pub path: String,
    /// What happened, in words.
    pub message: String,
}

/// What writes the sidecar of a file: [`through`], or what a test puts in its place.
pub type Write = dyn Fn(&Path, &CameraRaw) -> Result<(), MediaError> + Send + Sync;

/// What is told of a sidecar that could not be written. It is called on the thread that
/// writes, holding nothing.
pub type Report = dyn Fn(Failed) + Send + Sync;

/// A sidecar that is to be written.
struct Job {
    media: String,
    path: PathBuf,
    settings: CameraRaw,
}

struct State {
    /// Whether sidecars are written.
    on: bool,
    /// What is to be written, by media: the latest of each.
    due: BTreeMap<String, Job>,
    /// When a change was last noted.
    changed: Option<Instant>,
    /// Whether the thread is writing what it took of `due`.
    writing: bool,
    /// The media whose sidecars could not be written, and were told of.
    failed: BTreeSet<String>,
    /// The thread is to write what is due and end.
    stop: bool,
}

/// What the sidecars and their thread share.
struct Shared {
    state: Mutex<State>,
    /// Told whenever the state changes.
    wake: Condvar,
    quiet: Duration,
    write: Box<Write>,
    report: Box<Report>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.wake
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The writer of sidecars: see the module.
pub struct Sidecars {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Sidecars {
    /// A writer of sidecars through the sources of `registry`, switched on, which tells
    /// `report` of each that cannot be written.
    ///
    /// # Errors
    /// Its thread cannot be started.
    pub fn of(registry: &'static Registry, report: Box<Report>) -> std::io::Result<Sidecars> {
        let write = move |path: &Path, settings: &CameraRaw| through(registry, path, settings);
        Sidecars::new(QUIET, Box::new(write), report)
    }

    /// A writer of sidecars, switched on, that writes with `write` once nothing was noted for
    /// `quiet`.
    ///
    /// # Errors
    /// Its thread cannot be started.
    pub fn new(
        quiet: Duration,
        write: Box<Write>,
        report: Box<Report>,
    ) -> std::io::Result<Sidecars> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                on: true,
                due: BTreeMap::new(),
                changed: None,
                writing: false,
                failed: BTreeSet::new(),
                stop: false,
            }),
            wake: Condvar::new(),
            quiet,
            write,
            report,
        });
        let thread = std::thread::Builder::new()
            .name("columbina-sidecars".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || run(&shared)
            })?;
        Ok(Sidecars {
            shared,
            thread: Some(thread),
        })
    }

    /// Switch the writing of sidecars on or off. Switched off, what was noted and not yet
    /// written is let go.
    pub fn configure(&self, on: bool) {
        let mut state = self.shared.lock();
        state.on = on;
        if !on {
            state.due.clear();
        }
        drop(state);
        self.shared.wake.notify_all();
    }

    /// Whether sidecars are written.
    #[must_use]
    pub fn on(&self) -> bool {
        self.shared.lock().on
    }

    /// Note that `who` did the operations `done`, which made `project`: the sidecar of each
    /// media whose own settings they set is to be written, with the settings of that media in
    /// `project`. It comes back at once and never fails. It answers the media whose settings
    /// are kept in the project alone because `who` may not write beside their files.
    ///
    /// It is called where a revision is told (`State::took_media` of the session, beside the
    /// maker of proxies), with the operations of that revision: of a transaction, of a gesture
    /// as it is told, and of a step back or forth.
    pub fn changed(&self, project: &Project, done: &[Op], who: &Writer) -> Vec<String> {
        let mut kept = Vec::new();
        let set = media_set(done);
        if set.is_empty() {
            return kept;
        }
        let mut state = self.shared.lock();
        if !state.on {
            return kept;
        }
        for id in set {
            // Media that the same operations took away again has no sidecar to write.
            let Some(media) = project.media.iter().find(|media| media.id == id) else {
                continue;
            };
            let path = PathBuf::from(&media.path);
            if !who.may_write(&path) {
                kept.push(id.to_owned());
                continue;
            }
            let job = Job {
                media: id.to_owned(),
                path,
                settings: media.raw.clone().unwrap_or_default(),
            };
            state.due.insert(id.to_owned(), job);
            state.changed = Some(Instant::now());
        }
        drop(state);
        self.shared.wake.notify_all();
        kept
    }

    /// Wait until nothing is due and nothing is being written.
    #[cfg(test)]
    pub(crate) fn settle(&self) {
        let mut state = self.shared.lock();
        while state.writing || !state.due.is_empty() {
            state = self.shared.wait(state);
        }
    }
}

impl Drop for Sidecars {
    /// What is due is written now, and waited for.
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread of the sidecars: it writes what is due once nothing was noted for the quiet time
/// (at once, where it is to end), and tells of each media whose sidecar could not be written
/// and was not told of.
fn run(shared: &Shared) {
    let mut state = shared.lock();
    loop {
        if state.due.is_empty() {
            if state.stop {
                return;
            }
            state = shared.wait(state);
            continue;
        }
        let due = state.changed.map(|changed| changed + shared.quiet);
        let now = Instant::now();
        if let Some(due) = due.filter(|due| !state.stop && now < *due) {
            state = shared
                .wake
                .wait_timeout(state, due - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            continue;
        }
        let jobs: Vec<Job> = std::mem::take(&mut state.due).into_values().collect();
        state.writing = true;
        drop(state);
        // Written holding nothing: a change that is noted meanwhile waits for no file.
        let written: Vec<(Job, Result<(), MediaError>)> = jobs
            .into_iter()
            .map(|job| {
                let result = (shared.write)(&job.path, &job.settings);
                (job, result)
            })
            .collect();
        state = shared.lock();
        state.writing = false;
        let mut failed = Vec::new();
        for (job, result) in written {
            match result {
                Ok(()) => {
                    state.failed.remove(&job.media);
                }
                Err(error) => {
                    if state.failed.insert(job.media.clone()) {
                        failed.push(Failed {
                            media: job.media,
                            path: job.path.to_string_lossy().into_owned(),
                            message: error.to_string(),
                        });
                    }
                }
            }
        }
        drop(state);
        for failed in failed {
            (shared.report)(failed);
        }
        shared.wake.notify_all();
        state = shared.lock();
    }
}

#[cfg(test)]
#[path = "sidecars_tests.rs"]
mod tests;
