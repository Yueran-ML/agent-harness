//! The queue of the jobs on photos (photo spec §11): the jobs asked, in their order, run one at a
//! time on a thread of its own (`clavilux-photo-jobs`), and what they tell, told to the
//! connections that asked them on another (`clavilux-photo-notes`), so that neither a job nor
//! whoever asks one waits for the state of the engine to tell anything.
//!
//! The queue has a lock of its own, which is never held while the state of the engine is taken:
//! a job is asked while the state may be held (the engine's own, from every revision), and the
//! state is taken only once a job is out of the queue (to apply what it changes) and on the thread
//! of the notes. The garbage of the pixel store holds the queue back while it collects
//! ([`Jobs::hold_for_garbage`]), so that no job runs meanwhile.

use std::collections::{BTreeMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use clavilux_infer::Cancel;
use clavilux_model::Op;
use serde_json::{json, Map, Value};

use super::{run_kind, EngineParts, JobContext, JobFailure, JobOutcome, KINDS};
use crate::log::log;
use crate::rpc::Fault;
use crate::session::Kind;

/// How long the threads of the queue wait for something to do before they look whether the
/// engine is still there.
const IDLE: Duration = Duration::from_millis(500);

/// The least time between two `photo.job.progress` of one stage of a job.
const TELL_EVERY: Duration = Duration::from_millis(100);

/// What runs a job: the module of its kind ([`run_kind`]); the tests give their own.
pub(crate) type Runner =
    Arc<dyn Fn(&mut JobContext<'_>, &str, &Value) -> Result<JobOutcome, JobFailure> + Send + Sync>;

/// What tells the connection that asked a job what is told of it, on the thread of the notes:
/// through the state of the engine ([`crate::session::State::tell_connection`]); the tests give
/// their own.
pub(crate) type Teller = Box<dyn Fn(&EngineParts, &Note) + Send>;

/// A notification of a job, to the connection that asked it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Note {
    pub(crate) connection: u64,
    pub(crate) method: &'static str,
    pub(crate) params: Value,
}

/// A job asked, as it waits and as it runs.
#[derive(Clone, Debug)]
struct Queued {
    id: String,
    photo: String,
    kind: String,
    /// Its fields as asked, its kind among them.
    params: Value,
    name: Option<String>,
    asker: Kind,
    /// The connection that asked it; none for the engine's own.
    connection: Option<u64>,
    cancel: Cancel,
}

/// How a job ended.
#[derive(Clone, Debug, PartialEq)]
enum Ended {
    /// What it changed was applied at `revision` (none where it changed nothing).
    Done {
        revision: Option<u64>,
        result: Value,
    },
    Cancelled,
    Failed(JobFailure),
}

/// The queue as its lock holds it.
#[derive(Default)]
struct Inner {
    /// The number of the last job asked.
    next: u64,
    queue: VecDeque<Queued>,
    /// The job that runs, if one does.
    running: Option<Queued>,
    /// Whether the garbage of the pixel store is being collected: no job starts meanwhile.
    collecting: bool,
    /// Whether the engine is ending: no job is taken any more.
    stopped: bool,
}

/// The jobs on photos of an engine (photo spec §11).
pub struct Jobs {
    inner: Mutex<Inner>,
    /// Told when a job is asked, ends or may start again.
    wake: Condvar,
    run: Runner,
    /// The parts of the engine that the jobs run with, once it made them ([`Jobs::attach`]).
    parts: OnceLock<Weak<EngineParts>>,
    /// What the jobs tell, to the thread of the notes.
    notes: Sender<Note>,
    /// Where the thread of the notes reads them, until it is started.
    told: Mutex<Option<Receiver<Note>>>,
}

impl Default for Jobs {
    fn default() -> Self {
        Jobs::new()
    }
}

impl Jobs {
    /// A queue of no job, whose jobs are run by the modules of their kinds once it is attached.
    #[must_use]
    pub fn new() -> Jobs {
        Jobs::with_runner(Arc::new(run_kind))
    }

    /// A queue whose jobs `run` runs.
    pub(crate) fn with_runner(run: Runner) -> Jobs {
        let (notes, told) = mpsc::channel();
        Jobs {
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
            run,
            parts: OnceLock::new(),
            notes,
            told: Mutex::new(Some(told)),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start the threads of `jobs`, which run its jobs with `parts` and tell the connections
    /// that asked them through the state of the engine; once (later it does nothing). Its jobs
    /// asked before wait until then. The threads end once the engine is gone.
    pub fn attach(jobs: &Arc<Jobs>, parts: &Arc<EngineParts>) {
        Jobs::attach_telling(jobs, parts, Box::new(tell_by_state));
    }

    /// [`Jobs::attach`], telling through `teller`.
    pub(crate) fn attach_telling(jobs: &Arc<Jobs>, parts: &Arc<EngineParts>, teller: Teller) {
        if jobs.parts.set(Arc::downgrade(parts)).is_err() {
            return;
        }
        let Some(told) = jobs
            .told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        else {
            return;
        };
        let queue = Arc::clone(jobs);
        let running = Arc::downgrade(parts);
        spawned("clavilux-photo-jobs", move || queue.serve(&running));
        let telling = Arc::downgrade(parts);
        spawned("clavilux-photo-notes", move || {
            tell_all(&told, &telling, &teller);
        });
    }

    /// Ask for a job of `kind` on photo `photo`, of the fields `params` (an object; its `kind`
    /// is set), as the client of kind `asker` on its connection `connection`, which is told of
    /// it (from `queued`); `name` is the name of a layer that it makes. Its id, `pj` and a
    /// number. It never waits: it may be asked while the state of the engine is held.
    ///
    /// # Errors
    /// There is no job of that kind, or its fields are not an object (`-32602`, `job_kind`).
    pub fn ask(
        &self,
        asker: Kind,
        connection: u64,
        photo: &str,
        kind: &str,
        params: Value,
        name: Option<String>,
    ) -> Result<String, Fault> {
        if !KINDS.contains(&kind) {
            return Err(Fault::params(format!(
                "there is no job of kind {kind}: a job is one of {}",
                KINDS.join(", ")
            ))
            .with_data(json!({"reason": "job_kind", "kind": kind})));
        }
        let Value::Object(fields) = params else {
            return Err(Fault::params("the fields of a job are an object")
                .with_data(json!({"reason": "job_kind", "kind": kind})));
        };
        let job = Queued {
            id: String::new(),
            photo: photo.to_owned(),
            kind: kind.to_owned(),
            params: with_kind(fields, kind),
            name,
            asker,
            connection: Some(connection),
            cancel: Cancel::new(),
        };
        let mut inner = self.inner();
        if let Some(other) = inner.running.iter().chain(&inner.queue).find(|other| {
            !other.cancel.is_cancelled()
                && other.connection == job.connection
                && other.photo == job.photo
                && other.params == job.params
                && other.name == job.name
        }) {
            return Ok(other.id.clone());
        }
        Ok(self.push(&mut inner, job))
    }

    /// Ask for a job of the engine's own (photo spec §13.2.5: the analyses that `after` asks
    /// for): asked by none and told to nobody, what it changes the engine's own. Where one of
    /// the same photo, kind and fields waits or runs already, that one's id, and no other.
    pub fn ask_internal(&self, photo: &str, kind: &str, params: Value) -> String {
        let fields = if let Value::Object(fields) = params {
            fields
        } else {
            Map::new()
        };
        let params = with_kind(fields, kind);
        let mut inner = self.inner();
        let same =
            |job: &&Queued| job.connection.is_none() && job.photo == photo && job.params == params;
        if let Some(job) = inner.running.iter().chain(&inner.queue).find(same) {
            return job.id.clone();
        }
        let job = Queued {
            id: String::new(),
            photo: photo.to_owned(),
            kind: kind.to_owned(),
            params,
            name: None,
            asker: Kind::Desktop,
            connection: None,
            cancel: Cancel::new(),
        };
        self.push(&mut inner, job)
    }

    /// `job` given its id and put at the end of the queue; told `queued` to the connection that
    /// asked it.
    fn push(&self, inner: &mut Inner, mut job: Queued) -> String {
        inner.next += 1;
        job.id = format!("pj{}", inner.next);
        if job.connection.is_some() {
            let ahead = inner
                .queue
                .iter()
                .filter(|q| q.connection.is_some())
                .count();
            self.tell_wait(&job, ahead, inner.running.as_ref());
        }
        let id = job.id.clone();
        if job.connection.is_some() {
            let at = inner
                .queue
                .iter()
                .position(|q| q.connection.is_none())
                .unwrap_or(inner.queue.len());
            inner.queue.insert(at, job);
        } else {
            inner.queue.push_back(job);
        }
        self.wake.notify_all();
        id
    }

    fn tell_wait(&self, job: &Queued, waiting: usize, running: Option<&Queued>) {
        let Some(connection) = job.connection else {
            return;
        };
        let mut params = json!({
            "job": job.id, "photo": job.photo, "kind": job.kind,
            "stage": "queued", "share": 0.0,
        });
        let ahead = waiting + usize::from(running.is_some());
        if ahead != 0 {
            params["ahead"] = json!(ahead);
        }
        if let Some(other) = running {
            params["running"] = json!({
                "kind": other.kind,
                "asker": if other.connection.is_some() { other.asker.as_str() } else { "engine" },
            });
        }
        let _ = self.notes.send(Note {
            connection,
            method: "photo.job.progress",
            params,
        });
    }

    fn refresh_waiting(&self, inner: &Inner) {
        for (ahead, job) in inner.queue.iter().enumerate() {
            self.tell_wait(job, ahead, inner.running.as_ref());
        }
    }

    /// Cancel the job `job`: the one that runs is cancelled (its `Cancel` set), and one that
    /// waits ends `cancelled` at once. One that ended already is left as it ended.
    ///
    /// # Errors
    /// No such job was ever asked (`-32602`, `missing`).
    pub fn cancel(&self, job: &str) -> Result<(), Fault> {
        let mut inner = self.inner();
        if let Some(running) = inner.running.as_ref().filter(|running| running.id == job) {
            running.cancel.cancel();
            return Ok(());
        }
        if let Some(at) = inner.queue.iter().position(|queued| queued.id == job) {
            let gone = inner.queue.remove(at);
            self.refresh_waiting(&inner);
            drop(inner);
            if let Some(gone) = gone {
                gone.cancel.cancel();
                self.tell_end(&gone, &Ended::Cancelled);
            }
            return Ok(());
        }
        let asked = job
            .strip_prefix("pj")
            .and_then(|number| number.parse::<u64>().ok())
            .is_some_and(|number| (1..=inner.next).contains(&number));
        if asked {
            Ok(())
        } else {
            Err(Fault::params(format!("there is no job {job}"))
                .with_data(json!({"reason": "missing", "job": job})))
        }
    }

    /// Cancel the jobs that the connection `connection` asked, as it ends: the one that runs is
    /// cancelled, and those that wait are let go, told to nobody.
    pub fn cancel_of(&self, connection: u64) {
        let mut inner = self.inner();
        inner.queue.retain(|job| job.connection != Some(connection));
        self.refresh_waiting(&inner);
        if let Some(running) = inner
            .running
            .as_ref()
            .filter(|running| running.connection == Some(connection))
        {
            running.cancel.cancel();
        }
    }

    pub(crate) fn client_busy(&self) -> bool {
        let inner = self.inner();
        inner
            .running
            .iter()
            .chain(&inner.queue)
            .any(|job| job.connection.is_some())
    }

    /// Hold every job back while the garbage of the pixel store is collected (photo spec §5.6):
    /// false, and nothing held, where a job runs.
    pub fn hold_for_garbage(&self) -> bool {
        let mut inner = self.inner();
        if inner.running.is_some() {
            return false;
        }
        inner.collecting = true;
        true
    }

    /// Let the jobs run again once the garbage is collected.
    pub fn release_for_garbage(&self) {
        self.inner().collecting = false;
        self.wake.notify_all();
    }

    /// End the queue as the engine ends: the job that runs is cancelled, those that wait are let
    /// go, and no job is taken any more.
    pub fn stop(&self) {
        let mut inner = self.inner();
        inner.stopped = true;
        inner.queue.clear();
        if let Some(running) = &inner.running {
            running.cancel.cancel();
        }
        drop(inner);
        self.wake.notify_all();
    }

    /// The thread of the queue: each job in its turn, run and ended, while the engine is there.
    fn serve(&self, parts: &Weak<EngineParts>) {
        while let Some(job) = self.next(parts) {
            let Some(held) = parts.upgrade() else {
                return;
            };
            let ended = run_one(&self.run, &held, &job, &self.notes);
            drop(held);
            self.ran(&job.id);
            self.tell_end(&job, &ended);
        }
    }

    /// The next job, once one waits and may start; none once the engine is ending or gone.
    fn next(&self, parts: &Weak<EngineParts>) -> Option<Queued> {
        let mut inner = self.inner();
        loop {
            if inner.stopped || parts.strong_count() == 0 {
                return None;
            }
            if !inner.collecting {
                if let Some(job) = inner.queue.pop_front() {
                    inner.running = Some(job.clone());
                    self.refresh_waiting(&inner);
                    return Some(job);
                }
            }
            inner = self
                .wake
                .wait_timeout(inner, IDLE)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// The job `job` no longer runs.
    fn ran(&self, job: &str) {
        let mut inner = self.inner();
        if inner
            .running
            .as_ref()
            .is_some_and(|running| running.id == job)
        {
            inner.running = None;
        }
        drop(inner);
        self.wake.notify_all();
    }

    /// Tell how `job` ended to the connection that asked it; of the engine's own, log a failure.
    fn tell_end(&self, job: &Queued, ended: &Ended) {
        if let Some(connection) = job.connection {
            let _ = self.notes.send(Note {
                connection,
                method: "photo.job.finished",
                params: finished(job, ended),
            });
        } else if let Ended::Failed(failure) = ended {
            log(
                "photo_job_failed",
                &json!({
                    "job": job.id,
                    "photo": job.photo,
                    "kind": job.kind,
                    "reason": failure.reason,
                    "message": failure.message,
                }),
            );
        }
    }
}

/// `fields` with their `kind` set to `kind`.
fn with_kind(mut fields: Map<String, Value>, kind: &str) -> Value {
    fields.insert("kind".to_owned(), Value::String(kind.to_owned()));
    Value::Object(fields)
}

/// `work` on a thread of its own named `name`; logged where it cannot be started.
fn spawned(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
    {
        log(
            "photo_jobs_failed",
            &json!({"thread": name, "message": error.to_string()}),
        );
    }
}

/// How far a job has come, told to the connection that asked it: each stage as it begins, and
/// within a stage at most every [`TELL_EVERY`].
struct Progress<'a> {
    job: &'a Queued,
    notes: &'a Sender<Note>,
    stage: String,
    told: Option<Instant>,
}

impl Progress<'_> {
    fn tell(&mut self, stage: &str, share: f64) {
        let Some(connection) = self.job.connection else {
            return;
        };
        let now = Instant::now();
        if stage == self.stage
            && self
                .told
                .is_some_and(|told| now.duration_since(told) < TELL_EVERY)
        {
            return;
        }
        stage.clone_into(&mut self.stage);
        self.told = Some(now);
        let share = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let params = json!({
            "job": self.job.id,
            "photo": self.job.photo,
            "kind": self.job.kind,
            "stage": stage,
            "share": share,
        });
        let _ = self.notes.send(Note {
            connection,
            method: "photo.job.progress",
            params,
        });
    }
}

/// What a panic of a job said.
fn panicked(panic: &(dyn std::any::Any + Send)) -> String {
    if let Some(said) = panic.downcast_ref::<&str>() {
        return (*said).to_owned();
    }
    panic
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_else(|| "it panicked".to_owned())
}

/// Run `job` with `parts`, telling how far it comes through `notes`, and apply what it changes.
fn run_one(run: &Runner, parts: &Arc<EngineParts>, job: &Queued, notes: &Sender<Note>) -> Ended {
    if job.cancel.is_cancelled() {
        return Ended::Cancelled;
    }
    let mut progress = Progress {
        job,
        notes,
        stage: String::new(),
        told: None,
    };
    let mut tell = |stage: &str, share: f64| progress.tell(stage, share);
    let mut context = JobContext {
        job: &job.id,
        parts: Arc::clone(parts),
        asker: job.asker,
        connection: job.connection,
        name: job.name.clone(),
        progress: &mut tell,
        cancel: job.cancel.clone(),
    };
    let returned = std::panic::catch_unwind(AssertUnwindSafe(|| {
        parts.ai.retry_crowded();
        job.cancel
            .during(|| run(&mut context, &job.photo, &job.params))
    }));
    let cancelled = context.cancelled();
    drop(context);
    if cancelled {
        return Ended::Cancelled;
    }
    match returned {
        Err(panic) => Ended::Failed(JobFailure::new(
            "failed",
            format!("the job {} failed: {}", job.kind, panicked(panic.as_ref())),
        )),
        Ok(Err(failure)) if failure.reason == "cancelled" => Ended::Cancelled,
        Ok(Err(failure)) => Ended::Failed(failure),
        Ok(Ok(outcome)) => commit(parts, job, outcome),
    }
}

/// The reason in the data of `fault`, where it has one.
fn reason_of(fault: &Fault) -> Option<&str> {
    fault.data.as_ref()?.get("reason")?.as_str()
}

/// `changes` read as operations.
fn ops_of(changes: Vec<Value>) -> Result<Vec<Op>, Fault> {
    changes
        .into_iter()
        .enumerate()
        .map(|(index, change)| {
            serde_json::from_value(change).map_err(|error| {
                Fault::params(format!("change {index} of a job is no operation: {error}"))
            })
        })
        .collect()
}

/// `result` with each string that is a name that the transaction gave (`$layer`) made the id
/// that it was given.
fn named(result: Value, names: &BTreeMap<String, String>) -> Value {
    if names.is_empty() {
        return result;
    }
    match result {
        Value::String(text) => Value::String(names.get(&text).cloned().unwrap_or(text)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|item| named(item, names)).collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key, named(value, names)))
                .collect(),
        ),
        other => other,
    }
}

/// Apply what `job` changes, where what it read is as it was: as one transaction of the client
/// that asked it, or as the engine's own change, which is no step.
fn commit(parts: &EngineParts, job: &Queued, outcome: JobOutcome) -> Ended {
    let JobOutcome {
        changes,
        check,
        result,
        unrecorded,
    } = outcome;
    let mut state = parts.state.blocking_lock();
    let project = state.snapshot();
    if !check(project.as_ref()) {
        return Ended::Failed(JobFailure::new(
            "stale",
            "the photo changed while the job ran, and nothing of it was applied",
        ));
    }
    if changes.is_empty() {
        return Ended::Done {
            revision: None,
            result,
        };
    }
    let applied = if unrecorded {
        ops_of(changes)
            .and_then(|ops| state.apply_engine_own(ops))
            .map(|revision| (revision, BTreeMap::new()))
    } else {
        state.apply_for_named(job.asker, changes)
    };
    drop(state);
    match applied {
        Ok((revision, names)) => Ended::Done {
            revision: Some(revision),
            result: named(result, &names),
        },
        // What changes nothing makes no step.
        Err(fault) if reason_of(&fault) == Some("empty") => Ended::Done {
            revision: None,
            result,
        },
        Err(fault) => Ended::Failed(JobFailure {
            reason: "refused",
            message: fault.message,
            result: fault.data,
        }),
    }
}

/// `photo.job.finished` of `job`, which ended so.
fn finished(job: &Queued, ended: &Ended) -> Value {
    let mut told = Map::new();
    told.insert("job".to_owned(), json!(job.id));
    told.insert("photo".to_owned(), json!(job.photo));
    told.insert("kind".to_owned(), json!(job.kind));
    match ended {
        Ended::Done { revision, result } => {
            told.insert("outcome".to_owned(), json!("done"));
            if let Some(revision) = revision {
                told.insert("revision".to_owned(), json!(revision));
            }
            if !result.is_null() {
                told.insert("result".to_owned(), result.clone());
            }
        }
        Ended::Cancelled => {
            told.insert("outcome".to_owned(), json!("cancelled"));
            told.insert("reason".to_owned(), json!("cancelled"));
        }
        Ended::Failed(failure) => {
            told.insert("outcome".to_owned(), json!("failed"));
            told.insert("reason".to_owned(), json!(failure.reason));
            told.insert("message".to_owned(), json!(failure.message));
            if let Some(result) = &failure.result {
                told.insert("result".to_owned(), result.clone());
            }
        }
    }
    Value::Object(told)
}

/// Tell `note` through the state of the engine, to its connection only (dropped where it is gone).
fn tell_by_state(parts: &EngineParts, note: &Note) {
    parts
        .state
        .blocking_lock()
        .tell_connection(note.connection, note.method, &note.params);
}

/// The thread of the notes: each note told by `teller` in its order, while the engine is there.
fn tell_all(told: &Receiver<Note>, parts: &Weak<EngineParts>, teller: &Teller) {
    loop {
        match told.recv_timeout(IDLE) {
            Ok(note) => {
                let Some(parts) = parts.upgrade() else {
                    return;
                };
                teller(&parts, &note);
            }
            Err(RecvTimeoutError::Timeout) => {
                if parts.strong_count() == 0 {
                    return;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    //! The queue of jobs held to photo spec §11, with kinds of the tests' own. The waits are
    //! bounds, not measures: [`WAIT`] is a guess of the most that a job of a few milliseconds
    //! takes to be told on a busy machine.

    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use clavilux_model::Project;
    use serde_json::{json, Value};

    use super::{Jobs, Note, Runner};
    use crate::photo::jobs::{EngineParts, JobContext, JobFailure, JobOutcome};
    use crate::session::{Kind, State};

    /// The most that a test waits for what it waits for (a guess).
    const WAIT: Duration = Duration::from_secs(20);

    /// The notes that the tests' teller was told, in their order.
    #[derive(Default)]
    struct Told {
        notes: Mutex<Vec<Note>>,
        more: Condvar,
    }

    impl Told {
        /// Every note told so far.
        fn all(&self) -> Vec<Note> {
            self.notes.lock().unwrap().clone()
        }

        /// The params of the first `count` notes `photo.job.finished`, once they are told.
        fn finished(&self, count: usize) -> Vec<Value> {
            let deadline = Instant::now() + WAIT;
            let mut notes = self.notes.lock().unwrap();
            loop {
                let ended: Vec<Value> = notes
                    .iter()
                    .filter(|note| note.method == "photo.job.finished")
                    .map(|note| note.params.clone())
                    .collect();
                if ended.len() >= count {
                    return ended;
                }
                let left = deadline.saturating_duration_since(Instant::now());
                assert_ne!(
                    left,
                    Duration::ZERO,
                    "{} jobs ended: {:?}",
                    ended.len(),
                    *notes
                );
                notes = self.more.wait_timeout(notes, left).unwrap().0;
            }
        }
    }

    /// A kind of the tests' own.
    fn runner(
        run: impl Fn(&mut JobContext<'_>, &str, &Value) -> Result<JobOutcome, JobFailure>
            + Send
            + Sync
            + 'static,
    ) -> Runner {
        Arc::new(run)
    }

    /// What changes nothing and reads nothing.
    fn nothing() -> JobOutcome {
        JobOutcome {
            changes: vec![],
            check: Box::new(|_: &Project| true),
            result: Value::Null,
            unrecorded: false,
        }
    }

    /// The renaming of track `V1` of the sample project to `name`.
    fn renamed(name: &str) -> Value {
        json!({"op": "set_track", "timeline": "t1", "id": "V1", "name": name})
    }

    /// The parts of an engine of the sample project in `dir`, whose jobs `run` runs and whose
    /// notes `told` keeps; and the runtime whose handle they hold.
    fn parts(
        dir: &std::path::Path,
        run: Runner,
        told: &Arc<Told>,
    ) -> (Arc<EngineParts>, tokio::runtime::Runtime) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let jobs = Arc::new(Jobs::with_runner(run));
        let parts = Arc::new(EngineParts {
            state: Arc::new(tokio::sync::Mutex::new(State::for_tests())),
            pixels: Arc::new(clavilux_pixels::Store::in_memory()),
            ai: Arc::new(clavilux_infer::Runtime::new(
                clavilux_infer::Paths::from_env(),
            )),
            prober: Arc::new(crate::photo::Prober::new(
                crate::gpu::Graphics::new(),
                crate::photo::Library::default(),
                crate::grading::LutPlaces::with_library(dir, vec![]),
            )),
            jobs: Arc::clone(&jobs),
            project: dir.to_path_buf(),
            runtime: runtime.handle().clone(),
        });
        let keeping = Arc::clone(told);
        Jobs::attach_telling(
            &jobs,
            &parts,
            Box::new(move |_: &EngineParts, note: &Note| {
                keeping.notes.lock().unwrap().push(note.clone());
                keeping.more.notify_all();
            }),
        );
        (parts, runtime)
    }

    /// Wait until `done` holds.
    fn until(done: impl Fn() -> bool) {
        let deadline = Instant::now() + WAIT;
        while !done() {
            assert!(Instant::now() < deadline, "it did not come");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn ask(parts: &EngineParts, connection: u64, params: Value) -> String {
        parts
            .jobs
            .ask(Kind::Desktop, connection, "p1", "merge", params, None)
            .unwrap()
    }

    #[test]
    fn jobs_run_one_at_a_time_in_the_order_they_were_asked() {
        let dir = tempfile::tempdir().unwrap();
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let run = runner({
            let (running, most) = (Arc::clone(&running), Arc::clone(&most));
            move |_: &mut JobContext<'_>, _: &str, _: &Value| {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(20));
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(nothing())
            }
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let asked: Vec<Value> = ["y1", "y2", "y3"]
            .into_iter()
            .map(|layer| json!(ask(&parts, 1, json!({"layer": layer}))))
            .collect();
        let ended: Vec<Value> = told
            .finished(3)
            .iter()
            .map(|end| end["job"].clone())
            .collect();
        assert_eq!(ended, asked);
        assert_eq!(most.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_repeat_of_a_running_or_waiting_request_reuses_only_its_own_connections_job() {
        let dir = tempfile::tempdir().unwrap();
        let started = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let run = runner({
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            move |_, _, _| {
                started.store(true, Ordering::SeqCst);
                until(|| release.load(Ordering::SeqCst));
                Ok(nothing())
            }
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let request = |connection, layer: &str| ask(&parts, connection, json!({"layer": layer}));
        let first = request(1, "y1");
        until(|| started.load(Ordering::SeqCst));
        let second = request(1, "y2");
        assert_eq!(request(1, "y1"), first);
        assert_eq!(request(1, "y2"), second);
        let other = request(2, "y1");
        assert_ne!(other, first);
        release.store(true, Ordering::SeqCst);
        let ended: Vec<Value> = told
            .finished(3)
            .into_iter()
            .map(|note| note["job"].clone())
            .collect();
        assert_eq!(ended, [json!(first), json!(second), json!(other)]);
    }

    #[test]
    fn a_job_is_told_queued_first_and_finished_with_its_photo_kind_outcome_and_result() {
        let dir = tempfile::tempdir().unwrap();
        let run = runner(|context: &mut JobContext<'_>, _: &str, params: &Value| {
            (context.progress)("filling", 0.5);
            Ok(JobOutcome {
                result: json!({"layer": params["layer"]}),
                ..nothing()
            })
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let job = ask(&parts, 4, json!({"layer": "y7"}));
        let ended = told.finished(1);
        assert_eq!(
            ended[0],
            json!({"job": job, "photo": "p1", "kind": "merge", "outcome": "done",
                "result": {"layer": "y7"}})
        );
        let notes = told.all();
        assert!(notes.iter().all(|note| note.connection == 4), "{notes:?}");
        assert_eq!(notes[0].method, "photo.job.progress");
        assert_eq!(
            notes[0].params,
            json!({"job": job, "photo": "p1", "kind": "merge", "stage": "queued", "share": 0.0})
        );
        assert_eq!(notes[1].params["stage"], "filling");
        assert_eq!(notes[1].params["share"], 0.5);
    }

    #[test]
    fn cancel_sets_the_cancel_that_a_running_job_reads_and_it_ends_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let started = Arc::new(AtomicBool::new(false));
        let run = runner({
            let started = Arc::clone(&started);
            move |context: &mut JobContext<'_>, _: &str, _: &Value| {
                started.store(true, Ordering::SeqCst);
                let deadline = Instant::now() + WAIT;
                while !context.cancelled() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(JobOutcome {
                    changes: vec![renamed("Cancelled")],
                    ..nothing()
                })
            }
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let before = parts.state.blocking_lock().revision();
        let job = ask(&parts, 1, json!({}));
        until(|| started.load(Ordering::SeqCst));
        parts.jobs.cancel(&job).unwrap();
        let ended = told.finished(1);
        assert_eq!(ended[0]["outcome"], "cancelled");
        assert_eq!(parts.state.blocking_lock().revision(), before);
        // Cancelled again once it has ended, it is left as it ended; one never asked is refused.
        assert_eq!(parts.jobs.cancel(&job), Ok(()));
        let refused = parts.jobs.cancel("pj99").unwrap_err();
        assert_eq!(refused.data.unwrap()["reason"], "missing");
    }

    #[test]
    fn a_job_whose_check_fails_is_told_stale_and_makes_no_step() {
        let dir = tempfile::tempdir().unwrap();
        let run = runner(|_: &mut JobContext<'_>, _: &str, _: &Value| {
            Ok(JobOutcome {
                changes: vec![renamed("Stale")],
                check: Box::new(|_: &Project| false),
                ..nothing()
            })
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let before = parts.state.blocking_lock().revision();
        ask(&parts, 1, json!({}));
        let ended = told.finished(1);
        assert_eq!(ended[0]["outcome"], "failed");
        assert_eq!(ended[0]["reason"], "stale");
        let state = parts.state.blocking_lock();
        assert_eq!(state.revision(), before);
        assert!(!state.history_for_tests().can_undo());
    }

    #[test]
    fn what_a_job_changes_is_one_step_of_the_client_that_asked() {
        let dir = tempfile::tempdir().unwrap();
        let run = runner(|_: &mut JobContext<'_>, _: &str, _: &Value| {
            Ok(JobOutcome {
                changes: vec![renamed("Merged")],
                ..nothing()
            })
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let before = parts.state.blocking_lock().revision();
        ask(&parts, 1, json!({}));
        let ended = told.finished(1);
        assert_eq!(ended[0]["outcome"], "done");
        assert_eq!(ended[0]["revision"], json!(before + 1));
        let state = parts.state.blocking_lock();
        assert!(state.history_for_tests().can_undo());
        assert_eq!(state.snapshot().timelines[0].tracks[0].name, "Merged");
    }

    #[test]
    fn an_unrecorded_outcome_is_the_engines_own_change_and_makes_no_step() {
        let dir = tempfile::tempdir().unwrap();
        let run = runner(|_: &mut JobContext<'_>, _: &str, _: &Value| {
            Ok(JobOutcome {
                changes: vec![renamed("Analysed")],
                unrecorded: true,
                ..nothing()
            })
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let before = parts.state.blocking_lock().revision();
        ask(&parts, 1, json!({}));
        let ended = told.finished(1);
        assert_eq!(ended[0]["outcome"], "done");
        assert_eq!(ended[0]["revision"], json!(before + 1));
        let state = parts.state.blocking_lock();
        assert!(!state.history_for_tests().can_undo());
        assert_eq!(state.snapshot().timelines[0].tracks[0].name, "Analysed");
    }

    #[test]
    fn the_end_of_a_connection_cancels_its_jobs_and_leaves_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let started = Arc::new(AtomicBool::new(false));
        let run = runner({
            let started = Arc::clone(&started);
            move |context: &mut JobContext<'_>, _: &str, params: &Value| {
                if params["wait"] == true {
                    started.store(true, Ordering::SeqCst);
                    let deadline = Instant::now() + WAIT;
                    while !context.cancelled() && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                }
                Ok(nothing())
            }
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        let running = ask(&parts, 7, json!({"wait": true}));
        until(|| started.load(Ordering::SeqCst));
        let waiting = ask(&parts, 7, json!({}));
        let other = ask(&parts, 8, json!({}));
        parts.jobs.cancel_of(7);
        let ended = told.finished(2);
        assert_eq!(ended[0]["job"], json!(running));
        assert_eq!(ended[0]["outcome"], "cancelled");
        assert_eq!(ended[1]["job"], json!(other));
        assert_eq!(ended[1]["outcome"], "done");
        let told_of_waiting = told
            .all()
            .into_iter()
            .filter(|note| {
                note.method == "photo.job.finished" && note.params["job"] == json!(waiting)
            })
            .count();
        assert_eq!(told_of_waiting, 0);
    }

    #[test]
    fn a_job_of_no_kind_that_there_is_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(
            dir.path(),
            runner(|_: &mut JobContext<'_>, _: &str, _: &Value| Ok(nothing())),
            &told,
        );
        let refused = parts
            .jobs
            .ask(Kind::Agent, 1, "p1", "paint", json!({}), None)
            .unwrap_err();
        assert_eq!(refused.data.unwrap()["reason"], "job_kind");
    }

    #[test]
    fn a_job_of_the_engines_own_is_told_to_nobody_and_asked_once_while_it_waits() {
        let dir = tempfile::tempdir().unwrap();
        let ran = Arc::new(AtomicUsize::new(0));
        let run = runner({
            let ran = Arc::clone(&ran);
            move |_: &mut JobContext<'_>, _: &str, _: &Value| {
                ran.fetch_add(1, Ordering::SeqCst);
                Ok(nothing())
            }
        });
        let told = Arc::new(Told::default());
        let (parts, _runtime) = parts(dir.path(), run, &told);
        // Held back as the garbage holds the jobs, both are asked while the first waits.
        assert!(parts.jobs.hold_for_garbage());
        let first = parts
            .jobs
            .ask_internal("p1", "analyze", json!({"key": "k1"}));
        let again = parts
            .jobs
            .ask_internal("p1", "analyze", json!({"key": "k1"}));
        assert_eq!(again, first);
        parts.jobs.release_for_garbage();
        until(|| ran.load(Ordering::SeqCst) == 1);
        // Asked of a client after it, and so run after it: the engine's own was told nothing.
        ask(&parts, 2, json!({}));
        told.finished(1);
        assert_eq!(ran.load(Ordering::SeqCst), 2);
        assert!(told.all().iter().all(|note| note.connection == 2));
    }
}
