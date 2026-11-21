//! Saving a project after it changes: on a thread of its own, no more often than once in a
//! while, and always the latest project.

use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use columbina_model::Project;

use crate::store::{Store, StoreError};

/// How often, at most, a [`Saver`] saves the project.
pub const SAVE_PERIOD: Duration = Duration::from_millis(500);

/// How many times the period is doubled, at most, while saving keeps failing: so a project that
/// cannot be saved is tried again no less often than every 64 periods (32 seconds).
const MOST_DOUBLINGS: u32 = 6;

/// What saves the project of a [`Store`] after it changes.
///
/// The engine tells it of each change with [`Saver::changed`], giving it the project as it now
/// is: the pointer that the engine shares the project by, so that telling it copies nothing,
/// and what is written is that project whatever the engine does to its own meanwhile. It saves
/// on a thread of its own, at most once a period ([`SAVE_PERIOD`] unless another is
/// given): a change after a quiet while is saved at once, and the changes that come within a
/// period of a save are saved together a period after it, as the latest of them. So it never
/// saves a project that is older than one it has already saved.
///
/// An error of a save on its thread is given to the function that it was made with, on that
/// thread, and the project is kept to be saved again: at the next period, or later where saving
/// keeps failing, or at once by [`Saver::flush`]. [`Saver::flush`] saves at once and waits, and
/// gives its error to the caller. When the saver is dropped, it saves the project that it has
/// not yet saved and waits for it, and gives an error to the function as well. A panic of the
/// function, or of a save, is caught on the thread, so that the saver goes on.
///
/// While a saver of a store exists, the project of the store is saved only through it.
pub struct Saver {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// What a saver and its thread share.
struct Shared {
    store: Store,
    /// What saves a project: [`Store::save`], or what a test puts in its place.
    write: Box<Writer>,
    state: Mutex<State>,
    /// Told whenever the state changes.
    changed: Condvar,
}

/// What saves a project of a store.
type Writer = dyn Fn(&Store, &Project) -> Result<(), StoreError> + Send + Sync;

struct State {
    /// The latest project that has not yet been saved, shared with whoever gave it.
    pending: Option<Arc<Project>>,
    /// Whether a project is being saved now, by the thread or by [`Saver::flush`]. Only one is
    /// saved at a time.
    saving: bool,
    /// When the last save began.
    last: Option<Instant>,
    /// How many saves in a row have failed.
    failures: u32,
    /// How many saves have succeeded.
    saves: u64,
    /// Whether the saver is being dropped.
    stop: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Save `project`, which was taken from `pending` with `saving` set, and set the state by
    /// what came of it (see [`Saving`]). A panic of the save is caught and made an error, so
    /// that it is reported as any other.
    fn save(&self, project: Arc<Project>) -> Result<(), StoreError> {
        let mut saving = Saving {
            shared: self,
            project,
            saved: false,
        };
        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            (self.write)(&self.store, &saving.project)
        }))
        .unwrap_or_else(|payload| {
            Err(StoreError::Panicked {
                path: self.store.project_path(),
                message: panic_message(payload.as_ref()),
            })
        });
        saving.saved = result.is_ok();
        drop(saving);
        result
    }
}

/// A save that is being made, with `saving` set.
///
/// When it ends, however it ends, even by a panic, `saving` is cleared and whoever waits for it
/// is told, so that no flush waits for ever. A project that was not saved is kept to be saved
/// again, unless a later one has come since or the saver is being dropped.
struct Saving<'a> {
    shared: &'a Shared,
    project: Arc<Project>,
    saved: bool,
}

impl Drop for Saving<'_> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.saving = false;
        if self.saved {
            state.saves += 1;
            state.failures = 0;
        } else {
            state.failures = state.failures.saturating_add(1);
            if state.pending.is_none() && !state.stop {
                state.pending = Some(Arc::clone(&self.project));
            }
        }
        drop(state);
        self.shared.changed.notify_all();
    }
}

impl Saver {
    /// A saver of the project of `store`, which saves at most once every [`SAVE_PERIOD`] and
    /// gives each error of a save on its thread to `report`.
    ///
    /// # Errors
    /// Its thread cannot be started.
    pub fn new(store: Store, report: impl FnMut(StoreError) + Send + 'static) -> io::Result<Saver> {
        Saver::with_period(store, SAVE_PERIOD, report)
    }

    /// A saver of the project of `store`, which saves at most once every `period` and gives
    /// each error of a save on its thread to `report`.
    ///
    /// # Errors
    /// Its thread cannot be started.
    pub fn with_period(
        store: Store,
        period: Duration,
        report: impl FnMut(StoreError) + Send + 'static,
    ) -> io::Result<Saver> {
        Saver::with_write(store, period, report, Box::new(Store::save))
    }

    /// [`Saver::with_period`], with what saves a project given, so that the tests can make it
    /// fail.
    fn with_write(
        store: Store,
        period: Duration,
        report: impl FnMut(StoreError) + Send + 'static,
        write: Box<Writer>,
    ) -> io::Result<Saver> {
        let shared = Arc::new(Shared {
            store,
            write,
            state: Mutex::new(State {
                pending: None,
                saving: false,
                last: None,
                failures: 0,
                saves: 0,
                stop: false,
            }),
            changed: Condvar::new(),
        });
        let thread = thread::Builder::new()
            .name("columbina-saver".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || run(&shared, period, report)
            })?;
        Ok(Saver {
            shared,
            thread: Some(thread),
        })
    }

    /// Tell the saver that the project has changed, and is now `project`: a project, or the
    /// pointer that one is shared by, which is kept as it is given and never copied. It is
    /// saved on the thread of the saver, in place of any earlier one that has not yet been
    /// saved, which is let go once the state of the saver is.
    pub fn changed(&self, project: impl Into<Arc<Project>>) {
        let before = self.shared.lock().pending.replace(project.into());
        self.shared.changed.notify_all();
        drop(before);
    }

    /// Save the latest project now, if there is one that has not been saved, and wait for it. A
    /// save that is being made on the thread of the saver is waited for first.
    ///
    /// # Errors
    /// The project cannot be saved. It is kept to be saved again.
    pub fn flush(&self) -> Result<(), StoreError> {
        let mut state = self.shared.lock();
        while state.saving {
            state = self.shared.wait(state);
        }
        let Some(project) = state.pending.take() else {
            return Ok(());
        };
        state.saving = true;
        state.last = Some(Instant::now());
        drop(state);
        self.shared.save(project)
    }

    /// How many times the saver has saved the project.
    #[must_use]
    pub fn saves(&self) -> u64 {
        self.shared.lock().saves
    }
}

impl Drop for Saver {
    /// Save the project that has not yet been saved, and wait for it and for the thread to end.
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread of a saver: wait for a change, and for the period since the last save to pass,
/// then save the latest project; until the saver is dropped and there is nothing left to save.
fn run(shared: &Shared, period: Duration, mut report: impl FnMut(StoreError)) {
    let mut state = shared.lock();
    loop {
        if state.saving || state.pending.is_none() {
            if state.stop && !state.saving {
                return;
            }
            state = shared.wait(state);
            continue;
        }
        if !state.stop {
            let wait = period.saturating_mul(1 << state.failures.min(MOST_DOUBLINGS));
            if let Some(due) = state.last.map(|last| last + wait) {
                let now = Instant::now();
                if now < due {
                    state = shared
                        .changed
                        .wait_timeout(state, due - now)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                    continue;
                }
            }
        }
        let Some(project) = state.pending.take() else {
            continue;
        };
        state.saving = true;
        state.last = Some(Instant::now());
        drop(state);
        // A panic of `report` must not end the thread, or what is left would not be saved when
        // the saver is dropped; the hook of panics has already written it out. A panic of the
        // save is made an error by `save`.
        if let Err(error) = shared.save(project) {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| report(error)));
        }
        state = shared.lock();
    }
}

/// What a panic said, where it said it as text.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "the panic said nothing that can be read".to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_panic_of_a_save_on_the_thread_is_reported_and_the_project_is_saved_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        let panicked = AtomicBool::new(false);
        let write = move |store: &Store, project: &Project| {
            // The first save panics, and the ones after it do not.
            assert!(panicked.swap(true, Ordering::SeqCst), "the disk is on fire");
            store.save(project)
        };
        let (errors, reported) = mpsc::channel();
        let saver = Saver::with_write(
            store,
            Duration::from_secs(3600),
            move |error| {
                let _ = errors.send(error);
            },
            Box::new(write),
        )
        .unwrap();

        saver.changed(Project::sample());

        let error = reported.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(error, StoreError::Panicked { .. }), "{error}");
        let message = error.to_string();
        assert!(message.contains("the disk is on fire"), "{message}");
        assert!(message.contains(crate::PROJECT_FILE), "{message}");
        drop(saver);
        assert_eq!(Store::open(dir.path()).unwrap().1, Project::sample());
    }

    /// The sample project with its timeline named `name`, shared.
    fn named(name: &str) -> Arc<Project> {
        let mut project = Project::sample();
        project.timelines[0].name = name.into();
        Arc::new(project)
    }

    /// The project that is saved in `dir`, read without opening its store.
    fn saved(dir: &std::path::Path) -> Project {
        let bytes = std::fs::read(dir.join(crate::PROJECT_FILE)).unwrap();
        Project::from_value(serde_json::from_slice(&bytes).unwrap()).unwrap()
    }

    #[test]
    fn the_saver_holds_the_very_project_that_it_was_given_and_saves_the_latest_as_it_was_given() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        let saver = Saver::with_period(store, Duration::from_secs(3600), |_| {}).unwrap();
        // The first save is made at once, by the thread or by the flush; none after it is made
        // by the thread within the hour, so each below is made here, by the flush.
        saver.changed(named("Before"));
        saver.flush().unwrap();
        let (first, second, third) = (named("First"), named("Second"), named("Third"));

        // What waits to be saved is the project that was given, by its pointer: no copy of it.
        saver.changed(Arc::clone(&first));
        assert_eq!(Arc::strong_count(&first), 2);
        // One that a later one takes the place of is let go, and never saved.
        saver.changed(Arc::clone(&second));
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(Arc::strong_count(&second), 2);
        saver.flush().unwrap();
        assert_eq!(saved(dir.path()), *second);
        // Once it is saved, the saver has let it go.
        assert_eq!(Arc::strong_count(&second), 1);

        // What is saved as the saver ends is what it was given last, as it was given.
        saver.changed(Arc::clone(&third));
        assert_eq!(Arc::strong_count(&third), 2);
        drop(saver);
        assert_eq!(Arc::strong_count(&third), 1);
        assert_eq!(saved(dir.path()), *third);
        assert_eq!(third.timelines[0].name, "Third");
    }

    #[test]
    fn a_project_that_could_not_be_saved_is_kept_by_its_pointer_to_be_saved_again() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        let fail = Arc::new(AtomicBool::new(false));
        let write = {
            let fail = Arc::clone(&fail);
            move |store: &Store, project: &Project| {
                if fail.load(Ordering::SeqCst) {
                    return Err(StoreError::Panicked {
                        path: store.project_path(),
                        message: "the disk is full".to_owned(),
                    });
                }
                store.save(project)
            }
        };
        let saver =
            Saver::with_write(store, Duration::from_secs(3600), |_| {}, Box::new(write)).unwrap();
        saver.changed(named("Before"));
        saver.flush().unwrap();

        let kept = named("Kept");
        fail.store(true, Ordering::SeqCst);
        saver.changed(Arc::clone(&kept));
        assert!(saver.flush().is_err());
        // Not saved: the saver still holds it, the very one, to save it again.
        assert_eq!(Arc::strong_count(&kept), 2);
        assert_eq!(saved(dir.path()).timelines[0].name, "Before");
        fail.store(false, Ordering::SeqCst);
        saver.flush().unwrap();
        assert_eq!(Arc::strong_count(&kept), 1);
        assert_eq!(saved(dir.path()), *kept);
    }
}
