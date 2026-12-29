//! Keeping a project after it changes: on a thread of its own, no more often than once in a
//! while, a change by its record in the journal, and the whole project only now and then.

use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use clavilux_model::{Op, Project};

use crate::journal::{self, Appender};
use crate::store::{Store, StoreError};

/// How often, at most, a [`Saver`] writes to the disk.
pub const SAVE_PERIOD: Duration = Duration::from_millis(500);

/// How long after the last change the project is written whole, where the journal holds
/// records.
pub const SNAPSHOT_IDLE: Duration = Duration::from_mins(5);
/// Cheap snapshots are refreshed after thirty seconds without a change.
pub const QUICK_SNAPSHOT_IDLE: Duration = Duration::from_secs(30);

/// How many bytes the journal may hold before the project is written whole: 64 MiB.
pub const JOURNAL_MOST_BYTES: u64 = 64 << 20;

/// How many records the journal may hold before the project is written whole. They are done
/// again each time the project is opened.
pub const JOURNAL_MOST_RECORDS: u64 = 50_000;

/// How many times the period is doubled, at most, while saving keeps failing: so a project that
/// cannot be saved is tried again no less often than every 64 periods (32 seconds).
const MOST_DOUBLINGS: u32 = 6;

/// When a [`Saver`] writes the project whole though its journal holds every change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How long after the last change, where the journal holds records.
    pub idle: Duration,
    /// How many bytes the journal may hold.
    pub bytes: u64,
    /// How many records the journal may hold.
    pub records: u64,
}

impl Default for Limits {
    /// [`SNAPSHOT_IDLE`], [`JOURNAL_MOST_BYTES`] and [`JOURNAL_MOST_RECORDS`].
    fn default() -> Self {
        Limits {
            idle: SNAPSHOT_IDLE,
            bytes: JOURNAL_MOST_BYTES,
            records: JOURNAL_MOST_RECORDS,
        }
    }
}

/// What keeps the project of a [`Store`] on the disk after it changes.
///
/// The engine tells it of each change, giving it the project as it now is: the pointer that
/// the engine shares the project by, so that telling it copies nothing, and what is written is
/// that project whatever the engine does to its own meanwhile.
///
/// - [`Saver::committed`] tells it of a revision with the operations that made it. They are
///   kept as a record at the end of the journal of the project (see `journal`), which costs
///   what the change holds and not what the project does.
/// - [`Saver::changed`] tells it of a change with nothing that tells what it did. The project
///   is then written whole, as [`Store::save`] writes it.
///
/// It writes on a thread of its own, at most once a period ([`SAVE_PERIOD`] unless another is
/// given): a change after a quiet while is kept at once, and the changes that come within a
/// period of a write are kept together a period after it, the records of all of them in one
/// write that is flushed, or the latest project whole. So it never keeps a project that is
/// older than one it has already kept.
///
/// The project is written whole, and the journal begun again with no records:
///
/// - by [`Saver::flush`], which is what the engine does when it is asked to save and as it
///   ends, and when the saver is dropped;
/// - when the journal has come to hold more than [`Limits::bytes`] or [`Limits::records`];
/// - when [`Limits::idle`] has gone by since the last change and the journal holds records;
/// - at the first change of a project that has no file yet, was of an earlier schema, or has
///   no journal beside it, as one that an earlier engine wrote;
/// - whenever a record could not be written, in its place.
///
/// An error of a save on its thread is given to the function that it was made with, on that
/// thread, and the project is kept to be saved again, whole: at the next period, or later
/// where saving keeps failing, or at once by [`Saver::flush`]. [`Saver::flush`] saves at once
/// and waits, and gives its error to the caller. When the saver is dropped, it saves the
/// project that it has not yet saved whole and waits for it, and gives an error to the
/// function as well. A panic of the function, or of a save, is caught on the thread, so that
/// the saver goes on. A record that cannot be written is no error of its own: the project is
/// written whole in its place, and what comes of that is.
///
/// The journal is of the digest of the file of the project, which was taken as the project was
/// opened, from the bytes that were read, on a thread of its own: the file is not read again
/// for the first record.
///
/// While a saver of a store exists, the project of the store is saved only through it.
pub struct Saver {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    /// Originals retained before the project was opened, for clients joining this engine.
    #[must_use]
    pub fn recovered_journals(&self) -> &[crate::JournalBackup] {
        self.shared.store.recovered_journals()
    }

    /// Whether `project.json` was there, and was read, when the store was opened.
    #[must_use]
    pub fn read_a_file(&self) -> bool {
        self.shared.store.read_a_file()
    }
}

/// What a saver and its thread share.
struct Shared {
    store: Store,
    /// What saves a project whole: [`Store::save`], or what a test puts in its place.
    write: Box<Writer>,
    limits: Limits,
    /// How long after the last change a cheap snapshot is written: [`QUICK_SNAPSHOT_IDLE`].
    quick: Duration,
    state: Mutex<State>,
    /// Told whenever the state changes.
    changed: Condvar,
    /// The journal as it is added to, once it has been; none again after the project is
    /// written whole or a record could not be written. Only whoever has set `saving` takes it,
    /// so it is never waited for.
    journal: Mutex<Option<Appender>>,
    /// How many times records were added to the journal.
    appends: AtomicU64,
    /// How many bytes were added to the journal.
    appended: AtomicU64,
}

/// What saves a project of a store whole.
type Writer = dyn Fn(&Store, &Project) -> Result<(), StoreError> + Send + Sync;

#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent flags of one saver, read and set under one lock"
)]
struct State {
    /// The latest project that has not yet been kept, shared with whoever gave it.
    pending: Option<Arc<Project>>,
    /// What the records of the changes hold that made `pending` of the project that the disk
    /// holds, in order: they wait to be added to the journal. None of them counts where
    /// `whole` is set.
    entries: Vec<Vec<u8>>,
    /// Whether `pending` is to be written whole: it was changed by what no record tells, or a
    /// write failed, so that the records that wait no longer lead to it from what the disk
    /// holds.
    whole: bool,
    /// The latest project that the disk holds by its journal only, until it is written whole.
    journaled: Option<Arc<Project>>,
    /// When the saver was last told of a change.
    told: Option<Instant>,
    /// Whether a project is being saved now, by the thread or by [`Saver::flush`]. Only one is
    /// saved at a time.
    saving: bool,
    /// When the last save began.
    last: Option<Instant>,
    /// How many saves in a row have failed.
    failures: u32,
    /// Snapshot retries back off independently of the journal's regular writes.
    failed_at: Option<Instant>,
    /// How many times the project was written whole.
    saves: u64,
    /// Cost of the last successful whole write; unknown until this saver has made one.
    whole_took: Option<Duration>,
    /// Whether a whole write was asked for when the window left the front, and has not been
    /// made yet.
    snapshot_due: bool,
    /// Whether the window was in front when it last said: only leaving the front asks for a
    /// snapshot, not each time that it says again that it is behind.
    front: bool,
    /// Whether the saver is being dropped.
    stop: bool,
}

/// What is to be kept in one save.
struct Work {
    /// The project.
    project: Arc<Project>,
    /// What the records hold that lead to it from what the disk holds.
    entries: Vec<Vec<u8>>,
    /// Whether it is to be written whole.
    whole: bool,
    /// A snapshot may be of a revision that is already safe in the journal.
    journaled: bool,
}

/// What came of a save, as far as it went.
#[derive(Clone, Copy, Debug, Default)]
struct Outcome {
    /// The records were added to the journal, so that the disk holds the project by it.
    journaled: bool,
    /// The project was written whole, and the journal begun again.
    whole: bool,
    whole_took: Option<Duration>,
}

/// What came of adding records to the journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Appended {
    /// They were not added: the project is to be written whole in their place.
    Not,
    /// They were added, and keep the project.
    Kept,
    /// They were added, and the journal now holds more than it may: the project is to be
    /// written whole.
    Full,
}

impl State {
    /// Take what is to be kept now: the project that has not been kept, with the records that
    /// lead to it; or, where there is none, the project that only the journal holds, to be
    /// written whole.
    fn take(&mut self) -> Option<Work> {
        let entries = std::mem::take(&mut self.entries);
        let whole = std::mem::take(&mut self.whole);
        if let Some(project) = self.pending.take() {
            let whole = whole || entries.is_empty();
            return Some(Work {
                project,
                entries,
                whole,
                journaled: false,
            });
        }
        Some(Work {
            project: self.journaled.take()?,
            entries: Vec::new(),
            whole: true,
            journaled: true,
        })
    }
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

    /// Keep `work`, which was taken from the state with `saving` set, and set the state by
    /// what came of it (see [`Saving`]). A panic of the save is caught and made an error, so
    /// that it is reported as any other.
    fn save(&self, work: Work) -> Result<(), StoreError> {
        let Work {
            project,
            entries,
            whole,
            journaled,
        } = work;
        let mut saving = Saving {
            shared: self,
            project,
            outcome: Outcome::default(),
            failed: true,
        };
        let mut outcome = Outcome {
            journaled,
            ..Outcome::default()
        };
        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            self.keep(&saving.project, &entries, whole, &mut outcome)
        }))
        .unwrap_or_else(|payload| {
            Err(StoreError::Panicked {
                path: self.store.project_path(),
                message: panic_message(payload.as_ref()),
            })
        });
        saving.outcome = outcome;
        saving.failed = result.is_err();
        drop(saving);
        result
    }

    /// Keep a project: by the records that lead to it, where they can be added to the journal
    /// and it is not to be written whole; else whole, which begins the journal again. What was
    /// done of it is written down in `outcome` as it is done, so that it is known where the
    /// rest fails.
    fn keep(
        &self,
        project: &Project,
        entries: &[Vec<u8>],
        whole: bool,
        outcome: &mut Outcome,
    ) -> Result<(), StoreError> {
        // Even a forced snapshot may fail to replace the project file. Keep any pending
        // operations first, so that a failure there does not lose this revision.
        if !entries.is_empty() {
            let appended = self.append(entries);
            outcome.journaled = appended != Appended::Not;
            if !whole
                && (appended == Appended::Kept
                    || (appended == Appended::Full && self.lock().snapshot_due))
            {
                return Ok(());
            }
        }
        // Whatever comes of it, the journal is looked at again before it is next added to.
        *self.journal() = None;
        let began = Instant::now();
        (self.write)(&self.store, project)?;
        outcome.whole_took = Some(began.elapsed());
        outcome.whole = true;
        Ok(())
    }

    /// Add the records to the journal, and flush them. They are not added where there is no
    /// snapshot that records may be added for, or where the journal cannot be written.
    fn append(&self, entries: &[Vec<u8>]) -> Appended {
        let Some(base) = self.store.base() else {
            return Appended::Not;
        };
        let mut journal = self.journal();
        if journal.as_ref().is_none_or(|open| open.base() != base) {
            *journal = Appender::open(self.store.dir(), base).ok();
        }
        let Some(open) = journal.as_mut() else {
            return Appended::Not;
        };
        let Ok(written) = open.append(entries) else {
            // Some of the records may be in it and some not: what it holds is of no use.
            *journal = None;
            return Appended::Not;
        };
        self.appends.fetch_add(1, Ordering::Relaxed);
        self.appended.fetch_add(written, Ordering::Relaxed);
        if open.bytes() <= self.limits.bytes && open.records() <= self.limits.records {
            Appended::Kept
        } else {
            Appended::Full
        }
    }

    fn journal(&self) -> MutexGuard<'_, Option<Appender>> {
        self.journal.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A save that is being made, with `saving` set.
///
/// When it ends, however it ends, even by a panic, `saving` is cleared and whoever waits for it
/// is told, so that no flush waits for ever. A project that was not kept is held to be saved
/// again, whole, unless a later one has come since or the saver is being dropped; a later one
/// is then written whole too, as the records that lead to it begin at one that the disk does
/// not hold.
struct Saving<'a> {
    shared: &'a Shared,
    project: Arc<Project>,
    /// How far the save went.
    outcome: Outcome,
    /// Whether the save failed: so until it is known that it did not.
    failed: bool,
}

impl Drop for Saving<'_> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.saving = false;
        if self.outcome.journaled {
            state.journaled = Some(Arc::clone(&self.project));
        }
        if self.outcome.whole {
            state.saves += 1;
            state.journaled = None;
            state.whole_took = self.outcome.whole_took;
            state.snapshot_due = false;
        }
        if self.failed {
            state.failures = state.failures.saturating_add(1);
            state.failed_at = Some(Instant::now());
            if self.outcome.journaled {
                // Subsequent records still start at the revision on disk. Keep any that
                // arrived while the snapshot was being written, in order.
                state.snapshot_due = true;
            } else {
                state.whole = true;
                state.entries.clear();
                if state.pending.is_none() && !state.stop {
                    state.pending = Some(Arc::clone(&self.project));
                }
            }
            if state.stop {
                state.journaled = None;
            }
        } else if self.outcome.whole {
            state.failures = 0;
            state.failed_at = None;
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
        Saver::with_limits(store, period, Limits::default(), report)
    }

    /// A saver of the project of `store`, which saves at most once every `period`, writes the
    /// project whole by `limits`, and gives each error of a save on its thread to `report`.
    ///
    /// # Errors
    /// Its thread cannot be started.
    pub fn with_limits(
        store: Store,
        period: Duration,
        limits: Limits,
        report: impl FnMut(StoreError) + Send + 'static,
    ) -> io::Result<Saver> {
        Saver::with_all(
            store,
            (period, QUICK_SNAPSHOT_IDLE),
            limits,
            report,
            Box::new(Store::save),
        )
    }

    /// [`Saver::with_period`], with what saves a project whole given, so that the tests can
    /// make it fail.
    #[cfg(test)]
    fn with_write(
        store: Store,
        period: Duration,
        report: impl FnMut(StoreError) + Send + 'static,
        write: Box<Writer>,
    ) -> io::Result<Saver> {
        Saver::with_all(
            store,
            (period, QUICK_SNAPSHOT_IDLE),
            Limits::default(),
            report,
            write,
        )
    }

    /// [`Saver::with_period`], with how long a cheap snapshot waits for no change given in the
    /// place of [`QUICK_SNAPSHOT_IDLE`], so that the tests need not wait for half a minute.
    #[cfg(test)]
    fn with_quick(store: Store, period: Duration, quick: Duration) -> io::Result<Saver> {
        Saver::with_all(
            store,
            (period, quick),
            Limits::default(),
            |_| {},
            Box::new(Store::save),
        )
    }

    /// [`Saver::with_limits`], with what saves a project whole given, and the period with how
    /// long a cheap snapshot waits for no change ([`QUICK_SNAPSHOT_IDLE`]).
    fn with_all(
        store: Store,
        (period, quick): (Duration, Duration),
        limits: Limits,
        report: impl FnMut(StoreError) + Send + 'static,
        write: Box<Writer>,
    ) -> io::Result<Saver> {
        let mut report = report;
        Self::with_events(
            store,
            (period, quick),
            limits,
            move |status| {
                if let Err(error) = status {
                    report(error);
                }
            },
            write,
        )
    }

    /// Report each background save failure, and a single success when a snapshot
    /// subsequently succeeds.
    ///
    /// # Errors
    /// The saving thread could not be started.
    pub fn reporting(
        store: Store,
        report: impl FnMut(Result<(), StoreError>) + Send + 'static,
    ) -> io::Result<Saver> {
        Self::with_events(
            store,
            (SAVE_PERIOD, QUICK_SNAPSHOT_IDLE),
            Limits::default(),
            report,
            Box::new(Store::save),
        )
    }

    fn with_events(
        store: Store,
        (period, quick): (Duration, Duration),
        limits: Limits,
        report: impl FnMut(Result<(), StoreError>) + Send + 'static,
        write: Box<Writer>,
    ) -> io::Result<Saver> {
        let shared = Arc::new(Shared {
            store,
            write,
            limits,
            quick,
            state: Mutex::new(State {
                pending: None,
                entries: Vec::new(),
                whole: false,
                journaled: None,
                told: None,
                saving: false,
                last: None,
                failures: 0,
                failed_at: None,
                saves: 0,
                whole_took: None,
                snapshot_due: false,
                front: true,
                stop: false,
            }),
            changed: Condvar::new(),
            journal: Mutex::new(None),
            appends: AtomicU64::new(0),
            appended: AtomicU64::new(0),
        });
        let thread = thread::Builder::new()
            .name("clavilux-saver".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || run(&shared, period, report)
            })?;
        Ok(Saver {
            shared,
            thread: Some(thread),
        })
    }

    /// Tell the saver that the project has changed, and is now `project`, by nothing that
    /// tells what was done to it: a project, or the pointer that one is shared by, which is
    /// kept as it is given and never copied. It is written whole on the thread of the saver,
    /// in place of any earlier one that has not yet been kept, which is let go once the state
    /// of the saver is.
    pub fn changed(&self, project: impl Into<Arc<Project>>) {
        let mut state = self.shared.lock();
        let before = state.pending.replace(project.into());
        state.whole = true;
        state.entries.clear();
        state.told = Some(Instant::now());
        drop(state);
        self.shared.changed.notify_all();
        drop(before);
    }

    /// Tell the saver of a revision of the project: `project` is the project after it, shared
    /// as for [`Saver::changed`], `done` the operations that made it of the project that the
    /// saver was told of last (or that the store was opened with), each as it was done, and
    /// `next_id` the `next_id` of the project after them: what `Applied` holds of a
    /// transaction, of a step back or forth, and of a change of the engine that is no step.
    ///
    /// The operations are kept as a record of the journal, on the thread of the saver, with
    /// those of the other revisions that it is told of meanwhile. Every revision must be told
    /// so, in order, or by [`Saver::changed`]: a revision that the saver is not told of is in
    /// no record, and the records after it would be done to another project than they were.
    pub fn committed(&self, project: impl Into<Arc<Project>>, next_id: u64, done: &[Op]) {
        let entry = journal::entry(next_id, done);
        let mut state = self.shared.lock();
        let before = state.pending.replace(project.into());
        match entry {
            Ok(entry) if !state.whole => state.entries.push(entry),
            // What cannot be written as a record is kept by the whole project.
            _ => {
                state.whole = true;
                state.entries.clear();
            }
        }
        state.told = Some(Instant::now());
        drop(state);
        self.shared.changed.notify_all();
        drop(before);
    }

    /// Write the latest project whole now, if there is one that the file of the project does
    /// not hold, and wait for it: one that has not been kept, or one that only the journal
    /// holds. A save that is being made on the thread of the saver is waited for first.
    ///
    /// # Errors
    /// The project cannot be saved. It is kept to be saved again.
    pub fn flush(&self) -> Result<(), StoreError> {
        let mut state = self.shared.lock();
        while state.saving {
            state = self.shared.wait(state);
        }
        let Some(mut work) = state.take() else {
            return Ok(());
        };
        work.whole = true;
        state.saving = true;
        state.last = Some(Instant::now());
        drop(state);
        self.shared.save(work)
    }

    /// Wait until all that the saver was told of is on the disk, by the journal or whole, and
    /// give whether it is: not where a save failed, which is tried again later. Nothing is
    /// written sooner for it; a saver of a long period is waited for as long.
    #[must_use]
    pub fn settle(&self) -> bool {
        let mut state = self.shared.lock();
        while state.saving || (state.pending.is_some() && state.failures == 0) {
            state = self.shared.wait(state);
        }
        state.pending.is_none()
    }

    /// Queue a cheap whole snapshot when the desktop leaves the front. This never blocks
    /// the RPC on disk work, and an unknown or costly snapshot keeps the normal idle policy.
    /// Only the change from the front asks for it: the desktop says that it is behind every
    /// two seconds, and the edits made while it is (by the agent) are kept by their records.
    pub fn backgrounded(&self) {
        let mut state = self.shared.lock();
        if !std::mem::replace(&mut state.front, false) {
            return;
        }
        if state
            .whole_took
            .is_some_and(|took| took < Duration::from_secs(1))
            && (state.pending.is_some() || state.journaled.is_some())
        {
            state.snapshot_due = true;
            drop(state);
            self.shared.changed.notify_all();
        }
    }

    /// The desktop is in front again: the next time that it leaves the front asks for a
    /// snapshot ([`Saver::backgrounded`]).
    pub fn foregrounded(&self) {
        self.shared.lock().front = true;
    }

    /// How many times the saver has written the project whole.
    #[must_use]
    pub fn saves(&self) -> u64 {
        self.shared.lock().saves
    }

    /// How many times the saver has added records to the journal: once for all the revisions
    /// that it kept together.
    #[must_use]
    pub fn appends(&self) -> u64 {
        self.shared.appends.load(Ordering::Relaxed)
    }

    /// How many bytes the saver has added to the journal.
    #[must_use]
    pub fn appended(&self) -> u64 {
        self.shared.appended.load(Ordering::Relaxed)
    }
}

impl Drop for Saver {
    /// Write whole the project that the file of the project does not hold, and wait for it and
    /// for the thread to end.
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread of a saver: wait for a change, and for the period since the last save to pass,
/// then keep the latest project; write whole the project that only the journal holds once
/// nothing has changed for a while; until the saver is dropped and there is nothing left to
/// save.
fn run(shared: &Shared, period: Duration, mut report: impl FnMut(Result<(), StoreError>)) {
    let mut state = shared.lock();
    loop {
        if state.saving {
            state = shared.wait(state);
            continue;
        }
        let retry = state
            .failed_at
            .map(|last| last + period.saturating_mul(1 << state.failures.min(MOST_DOUBLINGS)));
        if !state.stop {
            // When what there is to keep is due: a project that has not been kept, a period
            // after the last save, or later where saving keeps failing; the one that only the
            // journal holds, a while after the last change.
            let due = if state.pending.is_some() {
                if state.whole && retry.is_some() {
                    retry
                } else {
                    state.last.map(|last| last + period)
                }
            } else if state.journaled.is_some() {
                let idle = if shared.limits == Limits::default()
                    && state
                        .whole_took
                        .is_some_and(|took| took < Duration::from_secs(1))
                {
                    shared.quick
                } else {
                    shared.limits.idle
                };
                if state.snapshot_due {
                    retry
                } else {
                    state.told.map(|told| told + idle)
                }
            } else {
                state = shared.wait(state);
                continue;
            };
            let now = Instant::now();
            if let Some(due) = due.filter(|due| now < *due) {
                state = shared
                    .changed
                    .wait_timeout(state, due - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                continue;
            }
        }
        let Some(mut work) = state.take() else {
            // The saver is being dropped, and there is nothing left to save.
            return;
        };
        // As the saver ends, what is left is written whole.
        let recovering = state.failures != 0;
        work.whole |=
            state.stop || (state.snapshot_due && retry.is_none_or(|time| time <= Instant::now()));
        state.saving = true;
        state.last = Some(Instant::now());
        drop(state);
        // A panic of `report` must not end the thread, or what is left would not be saved when
        // the saver is dropped; the hook of panics has already written it out. A panic of the
        // save is made an error by `save`.
        let result = shared.save(work);
        if result.is_err() || (recovering && shared.lock().failures == 0) {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| report(result)));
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

    #[test]
    fn leaving_the_front_snapshots_a_cheap_project_but_keeps_a_costly_one_in_its_journal() {
        for slow in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (store, _) = Store::open(dir.path()).unwrap();
            let saver = Saver::with_write(
                store,
                Duration::from_millis(1),
                |_| {},
                Box::new(move |store, project| {
                    if slow {
                        thread::sleep(Duration::from_millis(1010));
                    }
                    store.save(project)
                }),
            )
            .unwrap();
            let mut history = clavilux_model::History::new(Project::sample());
            saver.changed(history.snapshot());
            saver.flush().unwrap();
            let changed = history
                .apply(
                    vec![Op::RemoveClip {
                        timeline: "t1".into(),
                        id: "c1".into(),
                    }],
                    "desktop",
                )
                .unwrap();
            saver.committed(history.snapshot(), changed.next_id, &changed.done);
            assert!(saver.settle());
            saver.backgrounded();
            if slow {
                assert_eq!(saved(dir.path()), Project::sample());
                assert_eq!(Store::open(dir.path()).unwrap().1, *history.project());
            } else {
                let until = Instant::now() + Duration::from_secs(5);
                while saver.saves() < 2 && Instant::now() < until {
                    thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(saved(dir.path()), *history.project());
            }
        }
    }

    #[test]
    fn only_leaving_the_front_snapshots_and_saying_again_that_it_is_behind_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        let saver = Saver::with_period(store, Duration::from_millis(1), |_| {}).unwrap();
        let mut history = clavilux_model::History::new(Project::sample());
        saver.changed(history.snapshot());
        saver.flush().unwrap();
        let before = saver.saves();
        let reached = |count: u64| {
            let until = Instant::now() + Duration::from_secs(5);
            while saver.saves() < count && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
            saver.saves()
        };
        // Edits while the window is behind, as the agent makes them, and the desktop saying every
        // two seconds that it is behind: one snapshot, as it left the front.
        for turn in 0..6 {
            let applied = if turn % 2 == 0 {
                history
                    .apply(
                        vec![Op::RemoveClip {
                            timeline: "t1".into(),
                            id: "c1".into(),
                        }],
                        "agent",
                    )
                    .unwrap()
            } else {
                history.undo("agent").unwrap().unwrap()
            };
            saver.committed(history.snapshot(), applied.next_id, &applied.done);
            assert!(saver.settle());
            saver.backgrounded();
            if turn == 0 {
                assert_eq!(reached(before + 1), before + 1);
            }
        }
        thread::sleep(Duration::from_millis(200));
        assert_eq!(
            saver.saves(),
            before + 1,
            "the edits are kept by their records"
        );
        // In front again, and behind once more: one more.
        saver.foregrounded();
        saver.backgrounded();
        assert_eq!(reached(before + 2), before + 2);
        assert_eq!(saved(dir.path()), *history.project());
    }

    #[test]
    fn a_cheap_snapshot_is_written_after_thirty_seconds_without_an_edit() {
        // Thirty seconds in the engine; here a tenth of a second stands for them.
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        assert_eq!(QUICK_SNAPSHOT_IDLE, Duration::from_secs(30));
        let engines = Saver::new(store.clone(), |_| {}).unwrap();
        assert_eq!(engines.shared.quick, QUICK_SNAPSHOT_IDLE);
        drop(engines);
        let quick = Duration::from_millis(100);
        let saver = Saver::with_quick(store, Duration::from_millis(1), quick).unwrap();
        let mut history = clavilux_model::History::new(Project::sample());
        saver.changed(history.snapshot());
        saver.flush().unwrap();
        let changed = history
            .apply(
                vec![Op::RemoveClip {
                    timeline: "t1".into(),
                    id: "c1".into(),
                }],
                "desktop",
            )
            .unwrap();
        saver.committed(history.snapshot(), changed.next_id, &changed.done);
        assert!(saver.settle());
        assert_eq!(saved(dir.path()), Project::sample());
        let until = Instant::now() + quick + Duration::from_secs(5);
        while saver.saves() < 2 && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(saved(dir.path()), *history.project());
    }

    #[test]
    #[ignore = "two one-minute editing measurements; run explicitly with --ignored --nocapture"]
    fn a_minute_of_editing_reports_all_snapshot_and_journal_bytes_on_small_and_l() {
        use clavilux_model::samples::large::{Size, Spec};
        use clavilux_model::samples::session::{session, Step};
        for large in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (store, project) = if large {
                crate::samples::write_large(dir.path(), &Spec::of(Size::L), 6).unwrap()
            } else {
                let (store, _) = Store::open(dir.path()).unwrap();
                (store, Project::sample())
            };
            let mut history = clavilux_model::History::new(project);
            if large {
                let ripple = session(history.project())
                    .into_iter()
                    .find_map(|step| match step {
                        Step::Change {
                            name: "ripple",
                            change,
                        } => Some(change),
                        _ => None,
                    })
                    .unwrap();
                history
                    .change(
                        vec![serde_json::from_value(ripple).unwrap()],
                        "desktop",
                        |change, _| change,
                    )
                    .unwrap();
            } else {
                history
                    .apply(
                        vec![Op::RemoveClip {
                            timeline: "t1".into(),
                            id: "c1".into(),
                        }],
                        "desktop",
                    )
                    .unwrap();
            }
            history.undo("desktop").unwrap().unwrap();
            let bytes = Arc::new(AtomicU64::new(0));
            let written = Arc::clone(&bytes);
            let saver = Saver::with_write(
                store,
                SAVE_PERIOD,
                |_| {},
                Box::new(move |store, project| {
                    store.save(project)?;
                    written.fetch_add(
                        std::fs::metadata(store.project_path()).unwrap().len()
                            + std::fs::metadata(store.journal_path()).unwrap().len(),
                        Ordering::Relaxed,
                    );
                    Ok(())
                }),
            )
            .unwrap();
            saver.changed(history.snapshot());
            saver.flush().unwrap();
            bytes.store(0, Ordering::Relaxed);
            let began = Instant::now();
            let mut turns = 0;
            while began.elapsed() < Duration::from_secs(60) {
                let applied = if turns % 2 == 0 {
                    history.redo("desktop")
                } else {
                    history.undo("desktop")
                }
                .unwrap()
                .unwrap();
                saver.committed(history.snapshot(), applied.next_id, &applied.done);
                turns += 1;
                thread::sleep(Duration::from_millis(500));
            }
            assert!(saver.settle());
            let snapshot = bytes.load(Ordering::Relaxed);
            eprintln!("minute editing: large={large} turns={turns} snapshot_bytes={snapshot} journal_bytes={} whole_write_ms={:?}",
                saver.appended(), saver.shared.lock().whole_took.map(|took| took.as_millis()));
            assert_eq!(Store::open(dir.path()).unwrap().1, *history.project());
        }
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
    fn a_failed_snapshot_preserves_the_journal_and_following_edits() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        let mut history = clavilux_model::History::new(Project::sample());
        store.save(history.project()).unwrap();
        let saver = Saver::with_write(
            store,
            Duration::from_secs(3600),
            |_| {},
            Box::new(|store, _| {
                Err(StoreError::Panicked {
                    path: store.project_path(),
                    message: "snapshot locked".into(),
                })
            }),
        )
        .unwrap();
        for id in ["c1", "c2"] {
            let change = history
                .apply(
                    vec![Op::RemoveClip {
                        timeline: "t1".into(),
                        id: id.into(),
                    }],
                    "desktop",
                )
                .unwrap();
            saver.committed(history.snapshot(), change.next_id, &change.done);
            assert!(saver.flush().is_err());
            // Retry the same journaled snapshot without appending the same edit twice.
            assert!(saver.flush().is_err());
            assert_eq!(Store::open(dir.path()).unwrap().1, *history.project());
        }
        assert_eq!(saver.appends(), 2);
        drop(saver);
        assert_eq!(Store::open(dir.path()).unwrap().1, *history.project());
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
