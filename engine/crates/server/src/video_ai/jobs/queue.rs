//! The queue of the video jobs (video spec §7.3–§7.6): the jobs asked, in two lanes, each run one
//! at a time on a thread of its own (`clavilux-video-gpu`, `clavilux-video-cpu`); what they
//! tell, told to every connection on another (`clavilux-video-notes`); and the fill of the
//! engine's own jobs on a fourth (`clavilux-video-fill`, `crate::video_ai::fill`).
//!
//! Within a lane the jobs that clients asked run first, in the order asked, then the engine's own,
//! in the order asked. An engine's own job starts only while the background permit allows work and
//! no monitor plays, and is asked to give way once the permit says to stop or a monitor plays: it
//! stops at its next chunk and fails as `yielded`, and is put back at the end of its lane, told
//! nothing but `queued`. A client that asks the same kind with the same fields while a job waits or
//! runs is answered that job's id; of one of the engine's own, it takes it over: the job becomes
//! the client's, at the client's priority, and never gives way. After each job, the lane lets go
//! of the sessions of models that were idle (`Runtime::trim`).
//!
//! The queue has a lock of its own, never held while the state of the engine is taken: a job may
//! be asked while the state is held (`video.job`, and the engine's own from every revision through
//! the fill), and the state is taken only once a job is out of the queue (to apply what it
//! changes) and on the thread of the notes. Nothing of it is written to disk: after a restart
//! nothing runs until it is asked again, and the fill asks its own again by itself.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use clavilux_infer::Cancel;
use clavilux_model::{Op, Project};
use serde_json::{json, Map, Value};

use super::{checked, lane_of, run_kind, subject_of, Lane, Progress, Refusal, VideoJobContext};
use crate::log::log;
use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::Fault;
use crate::session::Kind;
use crate::video_ai::fill;
use crate::video_ai::VideoParts;

/// How long the threads of the queue wait for something to do before they look again whether the
/// engine is still there, and whether an engine's own job may start.
const IDLE: Duration = Duration::from_millis(500);

/// The least time between two `video.job.progress` of one stage of a job.
const TELL_EVERY: Duration = Duration::from_millis(250);

/// How often a wait for a job's end ([`VideoJobs::ask_and_wait`]) looks whether it is cancelled.
const POLL: Duration = Duration::from_millis(50);

/// What runs a job: the module of its kind ([`run_kind`]); the tests give their own.
pub(crate) type Runner =
    Arc<dyn Fn(&mut VideoJobContext<'_>, &Value) -> Result<JobOutcome, JobFailure> + Send + Sync>;

/// What puts a job in its lane: the module of its kind ([`lane_of`]); the tests give their own.
pub(crate) type LaneOf = Arc<dyn Fn(&VideoParts, &Value) -> Lane + Send + Sync>;

/// What a lane does after each job: lets go of the sessions of models that were idle
/// (`Runtime::trim`); the tests give their own.
pub(crate) type Trim = Arc<dyn Fn(&VideoParts) + Send + Sync>;

/// What tells every connection what is told of the jobs, on the thread of the notes: through the
/// state of the engine ([`crate::session::State::notify_all`]); the tests give their own.
pub(crate) type Teller = Box<dyn Fn(&VideoParts, &Note) + Send>;

/// A notification of a job, to every connection.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Note {
    pub(crate) method: &'static str,
    pub(crate) params: Value,
}

/// What waits for the end of a job ([`VideoJobs::ask_and_wait`]): told its result, or why it
/// failed.
type Waiter = Sender<Result<Value, JobFailure>>;

/// Whose a job is: the kind of client that asked it, none of the engine's own. A client that asks
/// a job of the engine's own takes it over, while it waits or as it runs, so it is shared with the
/// thread that runs it.
#[derive(Debug, Default)]
struct Owner(Mutex<Option<Kind>>);

impl Owner {
    /// Of `asker`, none for the engine's own.
    fn of(asker: Option<Kind>) -> Arc<Owner> {
        Arc::new(Owner(Mutex::new(asker)))
    }

    /// The kind of client whose it is; none of the engine's own.
    fn get(&self) -> Option<Kind> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// It is the client's of kind `asker` from now on.
    fn set(&self, asker: Kind) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(asker);
    }
}

/// A job asked, as it waits and as it runs.
#[derive(Clone, Debug)]
struct Queued {
    /// `vj` and a number.
    id: String,
    kind: String,
    /// Its fields as asked, its kind among them.
    params: Value,
    /// What it is of, as it is told.
    subject: Value,
    lane: Lane,
    owner: Arc<Owner>,
    cancel: Cancel,
    /// What it last told of itself: `queued` while it waits.
    stage: &'static str,
    share: f64,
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
    /// It gave way, and goes back to the end of its lane.
    Yielded,
}

/// The jobs of one lane.
#[derive(Default)]
struct Waiting {
    /// The jobs that clients asked, in the order asked.
    asked: VecDeque<Queued>,
    /// The engine's own, in the order asked.
    own: VecDeque<Queued>,
    /// The job that runs, if one does.
    running: Option<Queued>,
}

/// The queue as its lock holds it.
#[derive(Default)]
struct Inner {
    /// The number of the last job asked.
    next: u64,
    gpu: Waiting,
    cpu: Waiting,
    /// Whether the engine is ending: no job is taken any more.
    stopped: bool,
    /// Who waits for the end of a job, by its id.
    waiters: HashMap<String, Vec<Waiter>>,
    /// Demand temporarily promoting an engine-owned job, counted per wait.
    borrowed: HashMap<String, usize>,
    /// Explicit cancellations and terminal model errors await changed settings.
    paused: Vec<Value>,
}

impl Inner {
    /// The jobs of `lane`.
    fn lane(&mut self, lane: Lane) -> &mut Waiting {
        match lane {
            Lane::Gpu => &mut self.gpu,
            Lane::Cpu => &mut self.cpu,
        }
    }
}

/// The video jobs of an engine (video spec §7.7).
pub struct VideoJobs {
    inner: Mutex<Inner>,
    /// Told when a job is asked, ends or may start, and as the engine ends.
    wake: Condvar,
    run: Runner,
    lane: LaneOf,
    trim: Trim,
    /// The parts of the engine that the jobs run with, once it made them ([`VideoJobs::attach`]).
    parts: OnceLock<Weak<VideoParts>>,
    /// What the jobs tell, to the thread of the notes.
    notes: Sender<Note>,
    /// Where the thread of the notes reads them, until it is started.
    told: Mutex<Option<Receiver<Note>>>,
    /// The project that the fill is to look at next.
    filling: fill::Slot,
}

impl Default for VideoJobs {
    fn default() -> Self {
        VideoJobs::new()
    }
}

impl VideoJobs {
    /// A queue of no job, whose jobs are run by the modules of their kinds once it is attached.
    #[must_use]
    pub fn new() -> VideoJobs {
        VideoJobs::with_runner(Arc::new(run_kind), Arc::new(lane_of), Arc::new(trim_idle))
    }

    /// A queue whose jobs `run` runs, in the lanes that `lane` gives, `trim` done after each.
    pub(crate) fn with_runner(run: Runner, lane: LaneOf, trim: Trim) -> VideoJobs {
        let (notes, told) = mpsc::channel();
        VideoJobs {
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
            run,
            lane,
            trim,
            parts: OnceLock::new(),
            notes,
            told: Mutex::new(Some(told)),
            filling: fill::Slot::default(),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start the threads of `jobs`, which run its jobs with `parts`, tell every connection through
    /// the state of the engine, and fill what the project asks; once (later it does nothing). Jobs
    /// asked before wait until then. The threads end once the engine is gone.
    pub fn attach(jobs: &Arc<VideoJobs>, parts: &Arc<VideoParts>) {
        VideoJobs::attach_with(
            jobs,
            parts,
            Box::new(tell_by_state),
            Arc::new(fill::wanted_all),
        );
    }

    /// [`VideoJobs::attach`], telling through `teller` and filling what `wants` gives.
    pub(crate) fn attach_with(
        jobs: &Arc<VideoJobs>,
        parts: &Arc<VideoParts>,
        teller: Teller,
        wants: fill::Wants,
    ) {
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
        for (name, lane) in [
            ("clavilux-video-gpu", Lane::Gpu),
            ("clavilux-video-cpu", Lane::Cpu),
        ] {
            let queue = Arc::clone(jobs);
            let running = Arc::downgrade(parts);
            spawned(name, move || queue.serve(lane, &running));
        }
        let telling = Arc::downgrade(parts);
        spawned("clavilux-video-notes", move || {
            tell_all(&told, &telling, &teller);
        });
        let queue = Arc::clone(jobs);
        let filling = Arc::downgrade(parts);
        spawned("clavilux-video-fill", move || {
            fill::serve(&queue, &filling, &wants);
        });
    }

    /// A client's job, of the fields `params` (an object, its `kind` among them), asked by a client
    /// of kind `asker`: its id, `vj` and a number; the id of the job of the same fields where one
    /// waits or runs (of the engine's own, taken over). Told to every connection, from `queued`. It
    /// never waits: it may be asked while the state of the engine is held.
    ///
    /// # Errors
    /// There is no job of that kind, or its fields are not an object (`-32602`, `job_kind`); a
    /// field is one that its kind does not take (`-32602`, `job_fields`); the engine is ending
    /// (`-32001`, `stopping`).
    pub fn ask(&self, asker: Kind, params: Value) -> Result<String, Fault> {
        self.queue(Some(asker), params, None)
            .map(|(job, _)| job)
            .map_err(Refusal::fault)
    }

    /// A job of the engine's own (video spec §7.6), of the fields `params`: its id; the id of the
    /// job of the same fields where one waits or runs. One that is refused is logged, and its id
    /// is empty.
    pub fn ask_own(&self, params: Value) -> String {
        match self.queue(None, params, None) {
            Ok((job, _)) => job,
            Err(refusal) => {
                log(
                    "video_job_refused",
                    &json!({"reason": refusal.reason(), "message": refusal.message()}),
                );
                String::new()
            }
        }
    }

    /// Ask (as a client of kind `asker`) and wait for the end, on a thread that is none of the
    /// runtime's: what an export waits on. The result of the job, or why it failed. Where `cancel`
    /// is set meanwhile, the wait ends as `cancelled`, and the job too where this ask made it.
    ///
    /// # Errors
    /// The job was refused (`job_kind`, `job_fields`, `stopping`), failed, or was cancelled.
    #[allow(
        dead_code,
        reason = "what an export waits on (Super Scale, the stems), which V2-09 and V2-10 write in \
                  wave 2"
    )]
    pub fn ask_and_wait(
        &self,
        asker: Kind,
        params: Value,
        cancel: &Cancel,
    ) -> Result<Value, JobFailure> {
        let (waiter, ended) = mpsc::channel();
        let (job, made) = self
            .queue(Some(asker), params, Some(waiter))
            .map_err(Refusal::failure)?;
        loop {
            match ended.recv_timeout(POLL) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) if cancel.is_cancelled() => {
                    if made {
                        let _ = self.cancel(&job);
                    } else {
                        self.release_wait(&job);
                    }
                    return Err(JobFailure::new(
                        "cancelled",
                        format!("the wait for the job {job} was cancelled"),
                    ));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(JobFailure::new(
                        "cancelled",
                        format!("the job {job} was let go as the engine ended"),
                    ));
                }
            }
        }
    }

    fn release_wait(&self, id: &str) {
        let mut inner = self.inner();
        let Some(count) = inner.borrowed.get_mut(id) else {
            return;
        };
        *count -= 1;
        if *count > 0 {
            return;
        }
        inner.borrowed.remove(id);
        for lane in [Lane::Gpu, Lane::Cpu] {
            let waiting = inner.lane(lane);
            if let Some(job) = waiting.running.as_ref().filter(|j| j.id == id) {
                *job.owner.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
                return;
            }
            if let Some(job) = take_waiting(waiting, id) {
                *job.owner.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
                self.tell_queued(&job);
                waiting.own.push_back(job);
                self.wake.notify_all();
                return;
            }
        }
    }

    /// Retry when the fill notices that inputs changed, or a model was installed.
    pub(crate) fn changed_inputs(&self, params: &Value) {
        self.inner().paused.retain(|paused| paused != params);
    }

    /// Put the job of `params` in its lane as `asker`'s (none: the engine's own), unless one of the
    /// same fields waits or runs; `waiter` told of its end. Its id, and whether it is a job of its
    /// own (not one that waited or ran already).
    fn queue(
        &self,
        asker: Option<Kind>,
        params: Value,
        waiter: Option<Waiter>,
    ) -> Result<(String, bool), Refusal> {
        let (kind, params) = checked(params)?;
        // The kind's lane is asked before the queue is locked: it may look at the runtime of the
        // models.
        let lane = self.lane_for(&params);
        let subject = subject_of(&params);
        let mut inner = self.inner();
        if inner.stopped {
            return Err(Refusal::stopping());
        }
        if asker.is_none() && inner.paused.contains(&params) {
            return Ok((String::new(), false));
        }
        if asker.is_some() {
            inner.paused.retain(|p| *p != params);
        }
        let promoting = waiter.is_some()
            && [&inner.gpu, &inner.cpu].iter().any(|lane| {
                lane.running.iter().chain(lane.own.iter()).any(|job| {
                    job.owner.get().is_none() && job.params == params && !job.cancel.is_cancelled()
                })
            });
        let (job, made) = if let Some(job) = self.same(&mut inner, &params, asker) {
            if waiter.is_some() && (promoting || inner.borrowed.contains_key(&job)) {
                *inner.borrowed.entry(job.clone()).or_default() += 1;
            } else if asker.is_some() && waiter.is_none() {
                inner.borrowed.remove(&job);
            }
            (job, false)
        } else {
            let job = Queued {
                id: String::new(),
                kind,
                params,
                subject,
                lane,
                owner: Owner::of(asker),
                cancel: Cancel::new(),
                stage: "queued",
                share: 0.0,
            };
            (self.push(&mut inner, job), true)
        };
        if let Some(waiter) = waiter {
            inner.waiters.entry(job.clone()).or_default().push(waiter);
        }
        drop(inner);
        self.wake.notify_all();
        Ok((job, made))
    }

    /// The lane of the job of `params`: the processor while the parts are not attached.
    fn lane_for(&self, params: &Value) -> Lane {
        match self.parts.get().and_then(Weak::upgrade) {
            Some(parts) => (self.lane)(&parts, params),
            None => Lane::Cpu,
        }
    }

    /// The id of the job of the same fields that waits or runs, where there is one. A client that
    /// asks one of the engine's own takes it over: it is the client's from now on, and one that
    /// waits goes to the end of the clients' jobs of its lane, told `queued` again (without `own`).
    fn same(&self, inner: &mut Inner, params: &Value, asker: Option<Kind>) -> Option<String> {
        for lane in [Lane::Gpu, Lane::Cpu] {
            let waiting = inner.lane(lane);
            // A second click edits the mask while its earlier series is being
            // computed. A queued mask will read the latest project at start.
            if let Some(running) = waiting.running.as_ref().filter(|job| {
                !job.cancel.is_cancelled() && job.kind != "magic_mask" && job.params == *params
            }) {
                if let (Some(asker), None) = (asker, running.owner.get()) {
                    running.owner.set(asker);
                }
                return Some(running.id.clone());
            }
            if let Some(job) = waiting.asked.iter().find(|job| job.params == *params) {
                return Some(job.id.clone());
            }
            let Some(at) = waiting.own.iter().position(|job| job.params == *params) else {
                continue;
            };
            let Some(asker) = asker else {
                return Some(waiting.own[at].id.clone());
            };
            let job = waiting.own.remove(at)?;
            job.owner.set(asker);
            self.tell_queued(&job);
            let id = job.id.clone();
            waiting.asked.push_back(job);
            return Some(id);
        }
        None
    }

    /// `job` given its id and put at the end of its lane, among the clients' jobs or the engine's
    /// own; told `queued`.
    fn push(&self, inner: &mut Inner, mut job: Queued) -> String {
        inner.next += 1;
        job.id = format!("vj{}", inner.next);
        self.tell_queued(&job);
        let id = job.id.clone();
        let waiting = inner.lane(job.lane);
        if job.owner.get().is_some() {
            waiting.asked.push_back(job);
        } else {
            waiting.own.push_back(job);
        }
        id
    }

    /// Cancel the job `job`: the one that runs is cancelled (its `Cancel` set, which it reads),
    /// and one that waits ends `cancelled` at once. One that ended already is left as it ended.
    ///
    /// # Errors
    /// No such job was ever asked (`-32602`, `missing`).
    pub fn cancel(&self, job: &str) -> Result<(), Fault> {
        let mut inner = self.inner();
        for lane in [Lane::Gpu, Lane::Cpu] {
            let waiting = inner.lane(lane);
            if let Some(running) = waiting.running.as_ref().filter(|running| running.id == job) {
                running.cancel.cancel();
                let paused = running.params.clone();
                if !inner.paused.contains(&paused) {
                    inner.paused.push(paused);
                }
                return Ok(());
            }
            let Some(gone) = take_waiting(waiting, job) else {
                continue;
            };
            gone.cancel.cancel();
            inner.borrowed.remove(&gone.id);
            if !inner.paused.contains(&gone.params) {
                inner.paused.push(gone.params.clone());
            }
            let waiters = inner.waiters.remove(&gone.id);
            drop(inner);
            self.ended(&gone, &Ended::Cancelled, waiters);
            self.wake.notify_all();
            return Ok(());
        }
        let asked = job
            .strip_prefix("vj")
            .and_then(|number| number.parse::<u64>().ok())
            .is_some_and(|number| (1..=inner.next).contains(&number));
        if asked {
            Ok(())
        } else {
            Err(Fault::params(format!("there is no video job {job}"))
                .with_data(json!({"reason": "missing", "job": job})))
        }
    }

    /// Every job that waits or runs, as `video.jobs` answers them (video spec §7.1): of the lane
    /// of the card first, in each lane the one that runs, then those that wait in the order they
    /// will run.
    pub fn list(&self) -> Vec<Value> {
        let inner = self.inner();
        let mut listed = Vec::new();
        for waiting in [&inner.gpu, &inner.cpu] {
            listed.extend(waiting.running.iter().map(|job| listed_job(job, "running")));
            listed.extend(
                waiting
                    .asked
                    .iter()
                    .chain(&waiting.own)
                    .map(|job| listed_job(job, "queued")),
            );
        }
        listed
    }

    /// End the queue as the engine ends: the jobs that run are cancelled, those that wait are let
    /// go (told to nobody), whoever waits for one is told it was cancelled, and no job is taken or
    /// asked any more; the fill ends too.
    pub fn stop(&self) {
        let mut inner = self.inner();
        inner.stopped = true;
        for lane in [Lane::Gpu, Lane::Cpu] {
            let waiting = inner.lane(lane);
            waiting.asked.clear();
            waiting.own.clear();
            if let Some(running) = &waiting.running {
                running.cancel.cancel();
            }
        }
        let waiters = std::mem::take(&mut inner.waiters);
        drop(inner);
        for waiter in waiters.into_values().flatten() {
            let _ = waiter.send(Err(JobFailure::new(
                "cancelled",
                "the engine is ending, and the job was let go",
            )));
        }
        self.filling.stop();
        self.wake.notify_all();
    }

    /// Hand the fill `project`, the project as a revision left it (`fill::after`): it keeps only
    /// the latest. Never waits.
    pub(crate) fn fill(&self, project: &Arc<Project>) {
        self.filling.hand(project);
    }

    /// The project that the fill is to look at next.
    pub(crate) fn filling(&self) -> &fill::Slot {
        &self.filling
    }

    /// The thread of `lane`: each job in its turn, run and ended, while the engine is there.
    fn serve(&self, lane: Lane, parts: &Weak<VideoParts>) {
        while let Some(job) = self.next(lane, parts) {
            let Some(held) = parts.upgrade() else {
                return;
            };
            let ended = self.run_one(&held, &job);
            if ended == Ended::Yielded {
                self.requeue(job);
            } else {
                let waiters = self.ran(&job, &ended);
                self.ended(&job, &ended, waiters);
            }
            (self.trim)(&held);
            drop(held);
        }
    }

    /// The next job of `lane`, once one waits and may start: a client's first, then one of the
    /// engine's own while it may start; none once the engine is ending or gone.
    fn next(&self, lane: Lane, parts: &Weak<VideoParts>) -> Option<Queued> {
        let mut last_trim = Instant::now();
        loop {
            if lane == Lane::Cpu && last_trim.elapsed() >= Duration::from_secs(30) {
                (self.trim)(parts.upgrade()?.as_ref());
                last_trim = Instant::now();
            }
            // Asked with the queue let go: whether a monitor plays is asked of the monitors.
            let allowed = parts.upgrade().map(|held| may_start(&held))?;
            let mut inner = self.inner();
            if inner.stopped {
                return None;
            }
            let waiting = inner.lane(lane);
            let next = waiting.asked.pop_front().or_else(|| {
                if allowed {
                    waiting.own.pop_front()
                } else {
                    None
                }
            });
            if let Some(job) = next {
                waiting.running = Some(job.clone());
                return Some(job);
            }
            let (unlocked, _) = self
                .wake
                .wait_timeout(inner, IDLE)
                .unwrap_or_else(PoisonError::into_inner);
            drop(unlocked);
        }
    }

    /// Run `job` with `parts`, telling how far it comes, and apply what it changes.
    fn run_one(&self, parts: &Arc<VideoParts>, job: &Queued) -> Ended {
        if job.cancel.is_cancelled() {
            return Ended::Cancelled;
        }
        let mut throttle = Throttle::default();
        let mut progress = |progress: Progress| self.progressed(job, &mut throttle, &progress);
        // A client's job never gives way, one taken over as it runs included.
        let yielding = || {
            job.owner.get().is_none()
                && (must_give_way(parts) || !self.inner().lane(job.lane).asked.is_empty())
        };
        let mut context = VideoJobContext {
            job: &job.id,
            kind: &job.kind,
            parts: Arc::clone(parts),
            asker: job.owner.get(),
            progress: &mut progress,
            cancel: job.cancel.clone(),
            should_yield: &yielding,
        };
        let returned = std::panic::catch_unwind(AssertUnwindSafe(|| {
            parts.ai.retry_crowded();
            job.cancel.during(|| (self.run)(&mut context, &job.params))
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
            Ok(Err(failure)) if failure.reason == "yielded" => Ended::Yielded,
            Ok(Err(mut failure)) => {
                if failure.reason == "disk_space" && failure.result.is_none() {
                    failure.result = Some(parts.stores.space_failure());
                }
                Ended::Failed(failure)
            }
            Ok(Ok(outcome)) => commit(parts, job, outcome),
        }
    }

    /// `job` told `progress`: kept for `video.jobs`, and told to every connection as its stage
    /// begins and within a stage at most every [`TELL_EVERY`].
    fn progressed(&self, job: &Queued, throttle: &mut Throttle, progress: &Progress) {
        {
            let mut inner = self.inner();
            if let Some(running) = inner
                .lane(job.lane)
                .running
                .as_mut()
                .filter(|running| running.id == job.id)
            {
                running.stage = progress.stage;
                running.share = share_of(progress.share);
            }
        }
        if throttle.due(progress.stage, Instant::now()) {
            self.tell("video.job.progress", progress_note(job, progress));
        }
    }

    /// `job`, which gave way, put back at the end of its lane (of the clients' jobs where a client
    /// took it over meanwhile), told nothing but `queued`.
    fn requeue(&self, job: Queued) {
        let mut inner = self.inner();
        let stopped = inner.stopped;
        let waiting = inner.lane(job.lane);
        if waiting
            .running
            .as_ref()
            .is_some_and(|running| running.id == job.id)
        {
            waiting.running = None;
        }
        if !stopped {
            let job = Queued {
                stage: "queued",
                share: 0.0,
                ..job
            };
            self.tell_queued(&job);
            if job.owner.get().is_some() {
                waiting.asked.push_back(job);
            } else {
                waiting.own.push_back(job);
            }
        }
        drop(inner);
        self.wake.notify_all();
    }

    /// The job `job` no longer runs: whoever waits for its end.
    fn ran(&self, job: &Queued, ended: &Ended) -> Option<Vec<Waiter>> {
        let mut inner = self.inner();
        inner.borrowed.remove(&job.id);
        if matches!(ended, Ended::Failed(f) if f.reason.starts_with("model"))
            && !inner.paused.contains(&job.params)
        {
            inner.paused.push(job.params.clone());
        }
        let waiting = inner.lane(job.lane);
        if waiting
            .running
            .as_ref()
            .is_some_and(|running| running.id == job.id)
        {
            waiting.running = None;
        }
        let waiters = inner.waiters.remove(&job.id);
        drop(inner);
        self.wake.notify_all();
        waiters
    }

    /// Tell how `job` ended to every connection and to `waiters`; of the engine's own, log a
    /// failure.
    fn ended(&self, job: &Queued, ended: &Ended, waiters: Option<Vec<Waiter>>) {
        self.tell("video.job.finished", finished(job, ended));
        if let (None, Ended::Failed(failure)) = (job.owner.get(), ended) {
            log(
                "video_job_failed",
                &json!({
                    "job": job.id,
                    "kind": job.kind,
                    "reason": failure.reason,
                    "message": failure.message,
                }),
            );
        }
        for waiter in waiters.into_iter().flatten() {
            let _ = waiter.send(waited(ended));
        }
    }

    /// Tell `job` waiting: stage `queued`, share 0.
    fn tell_queued(&self, job: &Queued) {
        let queued = Progress {
            stage: "queued",
            share: 0.0,
            done: None,
            eta: None,
        };
        self.tell("video.job.progress", progress_note(job, &queued));
    }

    /// Hand a note to the thread of the notes.
    fn tell(&self, method: &'static str, params: Value) {
        let _ = self.notes.send(Note { method, params });
    }
}

/// The job `job` taken out of those that wait in `waiting`, where it waits there.
fn take_waiting(waiting: &mut Waiting, job: &str) -> Option<Queued> {
    if let Some(at) = waiting.asked.iter().position(|queued| queued.id == job) {
        return waiting.asked.remove(at);
    }
    let at = waiting.own.iter().position(|queued| queued.id == job)?;
    waiting.own.remove(at)
}

/// Whether an engine's own job may start: the background permit allows work and no monitor plays.
fn may_start(parts: &VideoParts) -> bool {
    parts.permit.allowed(Instant::now()).may_start() && !(parts.playing)()
}

/// Whether an engine's own job that runs is to give way: the background permit says to stop, or
/// a monitor plays.
fn must_give_way(parts: &VideoParts) -> bool {
    parts.permit.allowed(Instant::now()).must_stop() || (parts.playing)()
}

/// What a lane does after each job: the sessions of models that were idle let go.
fn trim_idle(parts: &VideoParts) {
    parts.ai.trim();
}

/// When the progress of a job was told last, and of which stage.
#[derive(Default)]
struct Throttle {
    stage: &'static str,
    told: Option<Instant>,
}

impl Throttle {
    /// Whether a progress of `stage` is to be told at `now`: the first of each stage, and within a
    /// stage at most every [`TELL_EVERY`].
    fn due(&mut self, stage: &'static str, now: Instant) -> bool {
        if stage == self.stage
            && self
                .told
                .is_some_and(|told| now.duration_since(told) < TELL_EVERY)
        {
            return false;
        }
        self.stage = stage;
        self.told = Some(now);
        true
    }
}

/// A share held to 0..1; 0 of one that is no number.
fn share_of(share: f64) -> f64 {
    if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The fields that every note of `job` begins with.
fn note_of(job: &Queued) -> Map<String, Value> {
    let mut told = Map::new();
    told.insert("job".to_owned(), json!(job.id));
    told.insert("kind".to_owned(), json!(job.kind));
    told.insert("subject".to_owned(), job.subject.clone());
    told
}

/// `own: true` put into `told` where `job` is of the engine's own.
fn owned(mut told: Map<String, Value>, job: &Queued) -> Value {
    if job.owner.get().is_none() {
        told.insert("own".to_owned(), json!(true));
    }
    Value::Object(told)
}

/// `video.job.progress` of `job` at `progress` (video spec §7.1).
fn progress_note(job: &Queued, progress: &Progress) -> Value {
    let mut told = note_of(job);
    told.insert("stage".to_owned(), json!(progress.stage));
    told.insert("share".to_owned(), json!(share_of(progress.share)));
    if let Some(done) = &progress.done {
        told.insert("done".to_owned(), json!(done.runs()));
    }
    if let Some(eta) = progress.eta.filter(|eta| eta.is_finite() && *eta >= 0.0) {
        told.insert("eta".to_owned(), json!(eta));
    }
    owned(told, job)
}

/// `video.job.finished` of `job`, which ended so (video spec §7.1).
fn finished(job: &Queued, ended: &Ended) -> Value {
    let mut told = note_of(job);
    match ended {
        Ended::Done { revision, result } => {
            told.insert("outcome".to_owned(), json!("done"));
            if let Some(reason) = result.get("reason").and_then(Value::as_str) {
                told.insert("reason".to_owned(), json!(reason));
            }
            if let Some(revision) = revision {
                told.insert("revision".to_owned(), json!(revision));
            }
            if !result.is_null() {
                told.insert("result".to_owned(), result.clone());
            }
        }
        Ended::Cancelled | Ended::Yielded => {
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
    owned(told, job)
}

/// What whoever waits for a job is told of its end.
fn waited(ended: &Ended) -> Result<Value, JobFailure> {
    match ended {
        Ended::Done { result, .. } => Ok(result.clone()),
        Ended::Failed(failure) => Err(failure.clone()),
        Ended::Cancelled | Ended::Yielded => {
            Err(JobFailure::new("cancelled", "the job was cancelled"))
        }
    }
}

/// `job` as `video.jobs` lists it, in its `state` (`queued` or `running`).
fn listed_job(job: &Queued, state: &str) -> Value {
    let owner = job.owner.get();
    let mut listed = note_of(job);
    listed.insert("lane".to_owned(), json!(job.lane));
    listed.insert("state".to_owned(), json!(state));
    listed.insert("stage".to_owned(), json!(job.stage));
    listed.insert("share".to_owned(), json!(job.share));
    listed.insert("own".to_owned(), json!(owner.is_none()));
    if let Some(asker) = owner {
        listed.insert("asker".to_owned(), json!(asker.as_str()));
    }
    Value::Object(listed)
}

/// `work` on a thread of its own named `name`; logged where it cannot be started.
fn spawned(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
    {
        log(
            "video_jobs_failed",
            &json!({"thread": name, "message": error.to_string()}),
        );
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

/// `result` with each string that is a name that the transaction gave (`$clip`) made the id that
/// it was given.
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

/// Apply what `job` changes, where what it read is as it was (video spec §7.5): as one
/// transaction of the client whose it is (the desktop's, of the engine's own), or as the engine's
/// own change, which is no step. Finished Super Scale files are retained on every outcome.
fn commit(parts: &VideoParts, job: &Queued, outcome: JobOutcome) -> Ended {
    let JobOutcome {
        changes,
        check,
        result,
        unrecorded,
    } = outcome;
    let asker = job.owner.get().unwrap_or(Kind::Desktop);
    let mut state = parts.state.blocking_lock();
    let project = state.snapshot();
    if !check(project.as_ref()) {
        return Ended::Failed(JobFailure::new(
            "stale",
            "the project changed while the job ran, and nothing of it was applied",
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
        state.apply_for_named(asker, changes)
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

/// Tell `note` to every connection through the state of the engine (one that cannot take it is
/// closed).
fn tell_by_state(parts: &VideoParts, note: &Note) {
    parts
        .state
        .blocking_lock()
        .notify_all(note.method, &note.params);
}

/// The thread of the notes: each note told by `teller` in its order, while the engine is there.
fn tell_all(told: &Receiver<Note>, parts: &Weak<VideoParts>, teller: &Teller) {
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
