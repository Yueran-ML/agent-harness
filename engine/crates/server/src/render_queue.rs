//! The render queue (plan of phase 5, T9): a table of jobs kept beside the project, rendered one
//! at a time, in their order, by the one export of the engine ([`crate::render::Renders`]).
//!
//! - [`table`]: the jobs and their file, `<project folder>/renders.json`.
//! - [`names`]: the variables of the name of the file of a job.
//!
//! # A job
//!
//! A job is an export that waits: of a timeline (its `settings` are the params of
//! `render.start`) or of photos (those of `photo.export`), without a `revision`. It is checked
//! as it is added (its settings are of that shape, its timeline is there, its folder is there,
//! its name is one, no other job that waits writes the same file), and again, whole, as it
//! starts. The snapshot of the project is taken when the job **starts**, and the job keeps the
//! revision that it rendered: a job that waits follows the edits made meanwhile.
//!
//! ```text
//! queued -> rendering -> done | failed | cancelled | interrupted -> (retry) queued
//! ```
//!
//! `interrupted` is a job whose engine ended while it rendered: read so from the file, or told
//! as cancelled once the engine is stopping.
//!
//! # A run
//!
//! `render.queue.start` makes a run of the jobs that wait then (or of those it names): they are
//! rendered in the order of the table, each as an export of the engine, until none of them
//! waits. Jobs added meanwhile wait for the next run. `render.queue.stop` ends the run: the job
//! that renders is cancelled, the others go on waiting.
//!
//! One export runs at a time in the engine, of the queue or not. While a run goes on,
//! `render.start` and `photo.export` are refused as `busy` ([`Queue::refuse_while_running`]), as
//! they are while any export runs; a run started while such an export runs waits for it to end.
//!
//! # Who tells
//!
//! What an export of a job tells (`render.progress`) is told as `render.queue.progress`, with
//! the id of the job of the queue as `job` and that of the export as `render`
//! ([`Queue::observe`]); each change of the table as `render.queue.changed`, with the table and a
//! serial that only grows, so that a client keeps the latest whatever order they come in.

pub mod names;
pub mod table;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use columbina_model::Project;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use crate::log::log;
use crate::render::output::identity;
use crate::render::Renders;
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Reply};
use names::{Facts, Pattern, Variable};
pub use table::{Job, Kind, Progress, Status, Table};

/// The notification of a change of the table.
pub const CHANGED: &str = "render.queue.changed";
/// The notification of how far a job has come.
pub const PROGRESS: &str = "render.queue.progress";

/// The most jobs of the table.
const MOST_JOBS: usize = 500;
/// The most jobs added at once.
const MOST_AT_ONCE: usize = 64;
/// The longest name of a job, and of the preset it names, in characters.
const LONGEST_NAME: usize = 200;
/// The least and the most minutes that a clock is ahead of UTC.
const UTC_OFFSETS: (i32, i32) = (-12 * 60, 14 * 60);

/// What tells every client a notification of the queue: its method and its params. It is
/// called on threads of the queue's own and of the exports, never on a task of the runtime.
pub type Tell = Arc<dyn Fn(&str, &Value) + Send + Sync>;
/// What gives the project as it is now, and its revision.
pub type Snapshot = Arc<dyn Fn() -> (Project, u64) + Send + Sync>;
/// What gives the seconds since 1970.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// An export made ready: the job that `render.progress` tells it by, and what starts it, called
/// once the queue knows that job.
pub struct Prepared {
    pub render: String,
    pub go: Box<dyn FnOnce() + Send>,
}

/// What renders the jobs: the export of the engine, or what stands for it in a test.
pub trait Runner: Send + Sync {
    /// Check an export of `kind` with `settings` against `project` and make it ready.
    ///
    /// # Errors
    /// The export cannot be; `busy` where another export runs, `stopping` where the engine is
    /// stopping.
    fn prepare(&self, kind: Kind, project: Project, settings: Value) -> Result<Prepared, Fault>;

    /// Ask for the export `render` to be cancelled.
    fn cancel(&self, render: &str);
}

/// The export of the engine, as the queue runs it.
pub struct Exports {
    renders: Arc<Renders>,
    library: crate::photo::Library,
}

impl Exports {
    #[must_use]
    pub fn new(renders: Arc<Renders>, library: crate::photo::Library) -> Exports {
        Exports { renders, library }
    }
}

impl Runner for Exports {
    fn prepare(&self, kind: Kind, project: Project, settings: Value) -> Result<Prepared, Fault> {
        let launch = match kind {
            Kind::Timeline => {
                let request: crate::render::Request = serde_json::from_value(settings)
                    .map_err(|error| not_settings("render.start", &error))?;
                self.renders.prepare(project, request)?
            }
            Kind::Photos => {
                let request: crate::photo::export::Request = serde_json::from_value(settings)
                    .map_err(|error| not_settings("photo.export", &error))?;
                self.renders
                    .prepare_photos(project, &request, self.library.clone())?
            }
        };
        Ok(Prepared {
            render: launch.job.clone(),
            go: Box::new(move || launch.start()),
        })
    }

    fn cancel(&self, render: &str) {
        // It ended meanwhile: its end is told all the same.
        let _ = self.renders.cancel(render);
    }
}

/// A job to add.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewJob {
    /// Its name; that of its timeline where it is left out.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub kind: Kind,
    pub settings: Map<String, Value>,
    #[serde(default)]
    pub preset: Option<String>,
}

/// `render.queue.add`: one job or several, all of them or none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub jobs: Vec<NewJob>,
    /// The minutes that the clock of the client is ahead of UTC, for `{date}` and `{time}`.
    #[serde(default)]
    pub utc_offset: i32,
}

/// `render.queue.change`: what is given of a job that waits is changed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub job: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub settings: Option<Map<String, Value>>,
    #[serde(default)]
    pub preset: Option<String>,
}

/// Which jobs `render.queue.clear` takes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// Those that ended: done, failed, cancelled or interrupted.
    Finished,
    /// All but the one that renders.
    All,
}

/// The job that renders.
#[derive(Clone, Debug)]
struct Active {
    job: String,
    /// The export of it, once it is made ready.
    render: Option<String>,
    /// Whether the queue was asked to stop it.
    stop: bool,
}

struct State {
    table: Table,
    /// The jobs of the run that still wait.
    run: Vec<String>,
    active: Option<Active>,
    /// How many times the table, or whether the queue runs, was changed.
    serial: u64,
    /// Whether the engine is stopping.
    stopped: bool,
    /// The file that a `renders.json` that was no table was set aside as.
    set_aside: Option<PathBuf>,
    runner: Option<Arc<dyn Runner>>,
    /// What wakes the thread that starts the jobs.
    wake: Option<mpsc::Sender<()>>,
}

/// What a job writes, as it is checked.
struct Checked {
    /// The file (of photos, the folder).
    path: PathBuf,
    /// The name of the job where none is given.
    name: String,
    /// Whether no other job is held to write another file: its name has a `{counter}`, or it
    /// is of photos, whose names are kept apart as they are written.
    apart: bool,
}

/// What the thread of the queue does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Wait to be woken.
    Wait,
    /// Look for the next job at once.
    Again,
}

/// The render queue of a project.
pub struct Queue {
    dir: PathBuf,
    tell: Tell,
    snapshot: Snapshot,
    clock: Clock,
    state: Mutex<State>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// The refusal of settings that are not those of `method`.
fn not_settings(method: &str, error: &dyn std::fmt::Display) -> Fault {
    Fault::params(format!(
        "the settings of a job are the params of {method}: {error}"
    ))
    .with_data(json!({"reason": "settings"}))
}

/// A job that is not there (`-32602`, `missing`).
fn missing(id: &str) -> Fault {
    Fault::params(format!("there is no job {id} in the render queue"))
        .with_data(json!({"reason": "missing", "what": "job", "id": id}))
}

/// A refusal of a change of the queue (`-32001`), of job `id`.
fn refused(reason: &str, message: String, id: &str) -> Fault {
    Fault::new(rpc::REFUSED, message).with_data(json!({"reason": reason, "job": id}))
}

/// A list of jobs that is not one: none, too many, or one named twice (`-32602`, `jobs`).
fn not_jobs(message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": "jobs"}))
}

/// `fault`, of the `index`th job of a request.
fn at_index(mut fault: Fault, index: usize) -> Fault {
    let mut data = fault.data.take().unwrap_or_else(|| json!({}));
    if let Some(data) = data.as_object_mut() {
        data.insert("index".to_owned(), json!(index));
    }
    fault.data = Some(data);
    fault
}

/// A name of 1 to 200 characters, not all spaces and with no control, trimmed: of a job
/// (`what` `name`) or of the preset that it names (`preset`).
fn checked_name(name: &str, what: &str) -> Result<String, Fault> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > LONGEST_NAME || name.chars().any(char::is_control)
    {
        return Err(Fault::params(format!(
            "the {what} of a job is of 1 to {LONGEST_NAME} characters"
        ))
        .with_data(json!({"reason": "out_of_range", "what": what})));
    }
    Ok(name.to_owned())
}

/// Each of `ids` once, and one at least.
fn each_once(ids: &[String]) -> Result<(), Fault> {
    if ids.is_empty() {
        return Err(not_jobs("name one job or more".to_owned()));
    }
    for (at, id) in ids.iter().enumerate() {
        if ids[..at].contains(id) {
            return Err(not_jobs(format!("job {id} is named twice")));
        }
    }
    Ok(())
}

/// Whether the name of the file of a job of a timeline has a `{counter}`.
fn counted(settings: &Map<String, Value>) -> bool {
    settings
        .get("path")
        .and_then(Value::as_str)
        .and_then(|path| Path::new(path).file_name()?.to_str())
        .and_then(|file| Pattern::of_file(file).ok())
        .is_some_and(|(pattern, _)| pattern.has(Variable::Counter))
}

/// The job of `table`, but `but`, that waits or renders and writes the file `path`.
fn writer_of<'t>(table: &'t Table, path: &Path, but: Option<&str>) -> Option<&'t Job> {
    let file = identity(path);
    table.jobs.iter().find(|job| {
        Some(job.id.as_str()) != but
            && job.kind == Kind::Timeline
            && matches!(job.status, Status::Queued | Status::Rendering)
            && !counted(&job.settings)
            && job
                .output
                .as_deref()
                .is_some_and(|output| identity(Path::new(output)) == file)
    })
}

/// What a job that is done came to: what the last `render.progress` of it told, without what
/// names the export and its state, and the bytes of its file.
fn result_of(note: &Value) -> Value {
    let mut result = note.as_object().cloned().unwrap_or_default();
    for key in ["job", "state", "measuring"] {
        result.remove(key);
    }
    let bytes = note["path"]
        .as_str()
        .and_then(|path| fs::metadata(path).ok())
        .filter(fs::Metadata::is_file)
        .map(|meta| meta.len());
    if let Some(bytes) = bytes {
        result.insert("bytes".to_owned(), json!(bytes));
    }
    Value::Object(result)
}

impl Queue {
    /// The queue of the project in `dir`, as its file has it: nothing is rendered until it is
    /// given what renders ([`Queue::attach`]) and started.
    #[must_use]
    pub fn open(dir: &Path, tell: Tell, snapshot: Snapshot) -> Arc<Queue> {
        let clock: Clock = Arc::new(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|since| i64::try_from(since.as_secs()).ok())
                .unwrap_or(0)
        });
        Queue::open_with(dir, tell, snapshot, clock)
    }

    /// As [`Queue::open`], by the clock `clock`.
    #[must_use]
    pub fn open_with(dir: &Path, tell: Tell, snapshot: Snapshot, clock: Clock) -> Arc<Queue> {
        let (table, set_aside) = table::read(dir);
        Arc::new(Queue {
            dir: dir.to_owned(),
            tell,
            snapshot,
            clock,
            state: Mutex::new(State {
                table,
                run: Vec::new(),
                active: None,
                serial: 0,
                stopped: false,
                set_aside,
                runner: None,
                wake: None,
            }),
            thread: Mutex::new(None),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Give the queue what renders its jobs, and start the thread that starts them.
    pub fn attach(self: &Arc<Self>, runner: Arc<dyn Runner>) {
        let (wake, woken) = mpsc::channel();
        {
            let mut state = self.lock();
            state.runner = Some(Arc::clone(&runner));
            state.wake = Some(wake);
        }
        // The thread keeps the queue only while it works, so that a queue let go ends it.
        let queue = Arc::downgrade(self);
        let thread = std::thread::Builder::new()
            .name("render-queue".into())
            .spawn(move || {
                while woken.recv().is_ok() {
                    // However many times it was woken, it looks once.
                    while woken.try_recv().is_ok() {}
                    let Some(queue) = queue.upgrade() else {
                        break;
                    };
                    while queue.step(runner.as_ref()) == Step::Again {}
                }
            });
        match thread {
            Ok(thread) => {
                *self.thread.lock().unwrap_or_else(PoisonError::into_inner) = Some(thread);
            }
            Err(error) => log(
                "render_queue_thread_failed",
                &json!({"message": error.to_string()}),
            ),
        }
    }

    /// The engine is stopping: no job is started any more, and the job that renders, which the
    /// engine cancels next, is kept as interrupted. Call it before the exports are stopped.
    pub fn stop(&self) {
        {
            let mut state = self.lock();
            state.stopped = true;
            state.run.clear();
            state.wake = None;
            state.runner = None;
        }
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }

    /// Whether a run goes on: a job renders, or one of the run waits.
    #[must_use]
    pub fn running(&self) -> bool {
        let state = self.lock();
        state.active.is_some() || !state.run.is_empty()
    }

    /// Refuse an export asked for apart from the queue (`render.start`, `photo.export`) while a
    /// run goes on, as one is refused while any export runs.
    ///
    /// # Errors
    /// A run goes on (`-32001`, `busy`, with `"queue": true`).
    pub fn refuse_while_running(&self) -> Result<(), Fault> {
        if self.running() {
            return Err(Fault::new(rpc::REFUSED, "the render queue is rendering")
                .with_data(json!({"reason": "busy", "queue": true})));
        }
        Ok(())
    }

    /// The table as `render.queue.list` answers it and `render.queue.changed` tells it.
    fn listed(state: &State) -> Value {
        let mut listed = json!({
            "jobs": state.table.jobs,
            "running": state.active.is_some() || !state.run.is_empty(),
            "serial": state.serial,
        });
        if let Some(aside) = &state.set_aside {
            listed["set_aside"] = json!(aside.to_string_lossy());
        }
        listed
    }

    /// `render.queue.list`.
    #[must_use]
    pub fn list(&self) -> Value {
        Queue::listed(&self.lock())
    }

    /// Write `table` and keep it: a change that a client asked for, refused where the file
    /// cannot be written.
    fn commit(&self, state: &mut State, table: Table) -> Result<(), Fault> {
        table::write(&self.dir, &table).map_err(|error| {
            let path = self.dir.join(table::FILE);
            Fault::new(
                rpc::CANNOT_READ,
                format!("cannot write {}: {error}", path.display()),
            )
            .with_data(json!({"reason": "renders", "path": path.to_string_lossy()}))
        })?;
        state.table = table;
        state.serial += 1;
        Ok(())
    }

    /// Write the table as it is: a change that the rendering made, which goes on where the
    /// file cannot be written.
    fn keep(&self, state: &mut State) {
        state.serial += 1;
        if let Err(error) = table::write(&self.dir, &state.table) {
            log(
                "render_queue_write_failed",
                &json!({"message": error.to_string()}),
            );
        }
    }

    fn wake(state: &State) {
        if let Some(wake) = &state.wake {
            let _ = wake.send(());
        }
    }

    /// What a job of a timeline with `settings` writes in `project` at `now` (seconds since
    /// 1970 by the clock of its place), its `{counter}` the first that `taken` does not take.
    fn timeline_job(
        &self,
        settings: &Map<String, Value>,
        preset: Option<&str>,
        project: &Project,
        now: i64,
        taken: impl Fn(&Path) -> bool,
    ) -> Result<Checked, Fault> {
        serde_json::from_value::<crate::render::Request>(Value::Object(settings.clone()))
            .map_err(|error| not_settings("render.start", &error))?;
        let id = settings
            .get("timeline")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let timeline = project
            .timelines
            .iter()
            .find(|timeline| timeline.id == id)
            .ok_or_else(|| {
                Fault::params(format!("there is no timeline {id} in the project"))
                    .with_data(json!({"reason": "missing", "timeline": id}))
            })?;
        let written = PathBuf::from(
            settings
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
        let folder = written.parent().filter(|_| written.is_absolute());
        let file = written.file_name().and_then(|name| name.to_str());
        let (Some(folder), Some(file)) = (folder, file) else {
            return Err(Fault::params("the export path must name an absolute file"));
        };
        if !folder.is_dir() {
            return Err(Fault::params("the export directory must already exist"));
        }
        let (pattern, extension) = Pattern::of_file(file)?;
        for (variable, name) in [(Variable::Clip, "clip"), (Variable::Reel, "reel")] {
            if pattern.has(variable) {
                return Err(Fault::params(format!(
                    "{{{name}}} is of Individual Clips, which the queue does not render: a job \
                     writes its timeline as one file"
                ))
                .with_data(json!({"reason": "variable", "variable": name})));
            }
        }
        let picture = settings.get("size");
        let side = |name: &str, of_timeline: u32| {
            picture
                .and_then(|size| size.get(name))
                .and_then(Value::as_u64)
                .and_then(|side| u32::try_from(side).ok())
                .unwrap_or(of_timeline)
        };
        let codec = settings
            .get("codec")
            .and_then(Value::as_str)
            .or_else(|| settings.get("audio")?.get("codec")?.as_str())
            .unwrap_or("audio");
        let project_name = self
            .dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let facts = Facts {
            timeline: &timeline.name,
            project: &project_name,
            preset: preset.unwrap_or(""),
            codec,
            width: side("width", timeline.width),
            height: side("height", timeline.height),
            rate: (timeline.rate.num, timeline.rate.den),
            now,
            clip: "",
            reel: "",
        };
        Ok(Checked {
            path: pattern.file(folder, extension.as_deref(), &facts, taken),
            name: timeline.name.clone(),
            apart: pattern.has(Variable::Counter),
        })
    }

    /// Check a job of `kind` with `settings` as it is added or changed: what it would write
    /// if it started now.
    ///
    /// # Errors
    /// Its settings are not those of its export or hold a `revision` (`settings`); its
    /// timeline, its photos or its folder are not there; its name is no pattern (`name`,
    /// `variable`); or the file that it would write is there and it does not say `replace`
    /// (`exists`).
    fn check(
        &self,
        kind: Kind,
        settings: &Map<String, Value>,
        preset: Option<&str>,
        project: &Project,
        now: i64,
    ) -> Result<Checked, Fault> {
        if settings.contains_key("revision") {
            return Err(Fault::params(
                "a job of the queue takes no revision: it renders the project as it is when it \
                 starts",
            )
            .with_data(json!({"reason": "settings"})));
        }
        match kind {
            Kind::Timeline => {
                let found = self.timeline_job(settings, preset, project, now, |_| false)?;
                let replace = settings
                    .get("replace")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !found.apart && !replace && fs::symlink_metadata(&found.path).is_ok() {
                    return Err(Fault::new(rpc::REFUSED, "the export file already exists")
                        .with_data(
                            json!({"reason": "exists", "path": found.path.to_string_lossy()}),
                        ));
                }
                Ok(found)
            }
            Kind::Photos => {
                let request: crate::photo::export::Request =
                    serde_json::from_value(Value::Object(settings.clone()))
                        .map_err(|error| not_settings("photo.export", &error))?;
                let plan = crate::photo::export::Plan::new(project, &request, &self.dir)?;
                Ok(Checked {
                    path: plan.folder,
                    name: format!("Photos ({})", request.photos.len()),
                    apart: true,
                })
            }
        }
    }

    /// The name and the preset of a job to add, each checked, and what the job would write.
    fn check_new(
        &self,
        new: &NewJob,
        project: &Project,
        now: i64,
    ) -> Result<(Option<String>, Option<String>, Checked), Fault> {
        let name = new
            .name
            .as_deref()
            .map(|name| checked_name(name, "name"))
            .transpose()?;
        let preset = new
            .preset
            .as_deref()
            .map(|preset| checked_name(preset, "preset"))
            .transpose()?;
        let found = self.check(new.kind, &new.settings, preset.as_deref(), project, now)?;
        Ok((name, preset, found))
    }

    /// `render.queue.add`: keep each job of `request` after those of the table, all of them or
    /// none, each waiting.
    ///
    /// # Errors
    /// There is no job or more than 64 (`jobs`), or the table would hold more than 500
    /// (`too_many`); an offset that no clock has (`utc_offset`); a name that is none
    /// (`out_of_range`); a job cannot be (as [`Queue::check`], with its `index`); a job would
    /// write the file of another that waits or renders (`duplicate`); or the file of the table
    /// cannot be written (`-32002`, `renders`).
    pub fn add(&self, request: Add) -> Result<Vec<Job>, Fault> {
        if request.jobs.is_empty() || request.jobs.len() > MOST_AT_ONCE {
            return Err(not_jobs(format!(
                "render.queue.add takes 1 to {MOST_AT_ONCE} jobs"
            )));
        }
        if !(UTC_OFFSETS.0..=UTC_OFFSETS.1).contains(&request.utc_offset) {
            return Err(Fault::params(
                "utc_offset: the minutes that a clock is ahead of UTC, from -720 to 840",
            )
            .with_data(json!({"reason": "utc_offset"})));
        }
        let Add { jobs, utc_offset } = request;
        let (project, _) = (self.snapshot)();
        let now = (self.clock)();
        let local = now + i64::from(utc_offset) * 60;
        let mut checked = Vec::with_capacity(jobs.len());
        for (index, new) in jobs.into_iter().enumerate() {
            let found = self
                .check_new(&new, &project, local)
                .map_err(|fault| at_index(fault, index))?;
            checked.push((new.kind, new.settings, found));
        }
        let (added, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let mut table = state.table.clone();
            if table.jobs.len() + checked.len() > MOST_JOBS {
                return Err(Fault::new(
                    rpc::REFUSED,
                    format!("the render queue holds {MOST_JOBS} jobs at most"),
                )
                .with_data(json!({"reason": "too_many", "most": MOST_JOBS})));
            }
            let mut added = Vec::with_capacity(checked.len());
            for (index, (kind, settings, (name, preset, found))) in checked.into_iter().enumerate()
            {
                if !found.apart {
                    if let Some(other) = writer_of(&table, &found.path, None) {
                        return Err(duplicate(&found.path, &other.id, Some(index)));
                    }
                }
                let job = Job {
                    id: table.new_id(),
                    name: name.unwrap_or(found.name),
                    kind,
                    settings,
                    preset,
                    utc_offset,
                    status: Status::Queued,
                    output: Some(found.path.to_string_lossy().into_owned()),
                    progress: None,
                    added: names::rfc3339(now),
                    started: None,
                    ended: None,
                    revision: None,
                    render: None,
                    result: None,
                    error: None,
                };
                table.jobs.push(job.clone());
                added.push(job);
            }
            self.commit(state, table)?;
            (added, Queue::listed(state))
        };
        (self.tell)(CHANGED, &note);
        Ok(added)
    }

    /// `render.queue.change`: give a job that waits another name, other settings or another
    /// preset, what is not given left as it is.
    ///
    /// # Errors
    /// There is no such job (`missing`); it does not wait (`not_queued`); or what is given
    /// cannot be, as for [`Queue::add`].
    pub fn change(&self, request: Change) -> Result<Job, Fault> {
        let name = request
            .name
            .as_deref()
            .map(|name| checked_name(name, "name"))
            .transpose()?;
        let preset = request
            .preset
            .as_deref()
            .map(|preset| checked_name(preset, "preset"))
            .transpose()?;
        // The job as it is, to check what it becomes while the queue is not held.
        let before = {
            let state = self.lock();
            let at = state
                .table
                .at(&request.job)
                .ok_or_else(|| missing(&request.job))?;
            state.table.jobs[at].clone()
        };
        if before.status != Status::Queued {
            return Err(not_queued(&before));
        }
        let mut after = before.clone();
        if let Some(name) = name {
            after.name = name;
        }
        if let Some(preset) = preset {
            after.preset = Some(preset);
        }
        if let Some(settings) = request.settings {
            after.settings = settings;
        }
        let (project, _) = (self.snapshot)();
        let local = (self.clock)() + i64::from(after.utc_offset) * 60;
        let found = self.check(
            after.kind,
            &after.settings,
            after.preset.as_deref(),
            &project,
            local,
        )?;
        after.output = Some(found.path.to_string_lossy().into_owned());
        let note = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let mut table = state.table.clone();
            let at = table.at(&after.id).ok_or_else(|| missing(&after.id))?;
            // It may have started meanwhile.
            if table.jobs[at] != before {
                return Err(not_queued(&table.jobs[at]));
            }
            if !found.apart {
                if let Some(other) = writer_of(&table, &found.path, Some(&after.id)) {
                    return Err(duplicate(&found.path, &other.id, None));
                }
            }
            table.jobs[at].clone_from(&after);
            self.commit(state, table)?;
            Queue::listed(state)
        };
        (self.tell)(CHANGED, &note);
        Ok(after)
    }

    /// `render.queue.remove`: take the jobs `ids` away, all of them or none.
    ///
    /// # Errors
    /// None is named or one twice (`jobs`); one is not there (`missing`); or one renders
    /// (`rendering`): stop it first.
    pub fn remove(&self, ids: &[String]) -> Result<Vec<String>, Fault> {
        each_once(ids)?;
        let note = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let mut table = state.table.clone();
            for id in ids {
                let at = table.at(id).ok_or_else(|| missing(id))?;
                if table.jobs[at].status == Status::Rendering {
                    return Err(rendering(id));
                }
                table.jobs.remove(at);
            }
            self.commit(state, table)?;
            state.run.retain(|id| !ids.contains(id));
            Queue::listed(state)
        };
        (self.tell)(CHANGED, &note);
        Ok(ids.to_vec())
    }

    /// `render.queue.reorder`: put the jobs in the order `ids`, which names every job of the
    /// table once. The job that renders goes on wherever it is put.
    ///
    /// # Errors
    /// `ids` is not every job of the table, each once (`order`).
    pub fn reorder(&self, ids: &[String]) -> Result<(), Fault> {
        let note = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let whole = ids.len() == state.table.jobs.len()
                && ids
                    .iter()
                    .enumerate()
                    .all(|(at, id)| !ids[..at].contains(id) && state.table.at(id).is_some());
            if !whole {
                return Err(Fault::params(
                    "render.queue.reorder takes every job of the queue, each once, in its new \
                     order",
                )
                .with_data(json!({"reason": "order"})));
            }
            let mut table = state.table.clone();
            table
                .jobs
                .sort_by_key(|job| ids.iter().position(|id| *id == job.id));
            self.commit(state, table)?;
            Queue::listed(state)
        };
        (self.tell)(CHANGED, &note);
        Ok(())
    }

    /// `render.queue.clear`: take away the jobs that ended, or all but the one that renders.
    ///
    /// # Errors
    /// The file of the table cannot be written.
    pub fn clear(&self, which: Which) -> Result<Vec<String>, Fault> {
        let (removed, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let goes = |job: &Job| match which {
                Which::Finished => job.status.ended(),
                Which::All => job.status != Status::Rendering,
            };
            let mut table = state.table.clone();
            let removed: Vec<String> = table
                .jobs
                .iter()
                .filter(|job| goes(job))
                .map(|job| job.id.clone())
                .collect();
            if removed.is_empty() {
                return Ok(removed);
            }
            table.jobs.retain(|job| !goes(job));
            self.commit(state, table)?;
            state.run.retain(|id| !removed.contains(id));
            (removed, Queue::listed(state))
        };
        (self.tell)(CHANGED, &note);
        Ok(removed)
    }

    /// `render.queue.start`: make a run of every job that waits, or of the jobs `ids` alone
    /// (added to the run that goes on, where one does), and give the jobs of it.
    ///
    /// # Errors
    /// No job waits (`-32001`, `empty`); or of `ids`, none is named or one twice (`jobs`), one
    /// is not there (`missing`), or one does not wait (`not_queued`).
    pub fn start(&self, ids: Option<&[String]>) -> Result<Vec<String>, Fault> {
        let (started, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            if state.stopped {
                return Err(Fault::new(rpc::REFUSED, "the engine is stopping")
                    .with_data(json!({"reason": "stopping"})));
            }
            let started: Vec<String> = match ids {
                Some(ids) => {
                    each_once(ids)?;
                    for id in ids {
                        let at = state.table.at(id).ok_or_else(|| missing(id))?;
                        if state.table.jobs[at].status != Status::Queued {
                            return Err(not_queued(&state.table.jobs[at]));
                        }
                    }
                    ids.to_vec()
                }
                None => state
                    .table
                    .jobs
                    .iter()
                    .filter(|job| job.status == Status::Queued)
                    .map(|job| job.id.clone())
                    .collect(),
            };
            if started.is_empty() {
                return Err(Fault::new(rpc::REFUSED, "no job of the render queue waits")
                    .with_data(json!({"reason": "empty"})));
            }
            for id in &started {
                if !state.run.contains(id) {
                    state.run.push(id.clone());
                }
            }
            state.serial += 1;
            Queue::wake(state);
            (started, Queue::listed(state))
        };
        (self.tell)(CHANGED, &note);
        Ok(started)
    }

    /// `render.queue.stop`: end the run. The job that renders is cancelled (its end is told as
    /// it comes) and given; the others go on waiting.
    pub fn halt(&self) -> Option<String> {
        let (stopped, cancel, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            state.run.clear();
            state.serial += 1;
            let (stopped, render) = match &mut state.active {
                Some(active) => {
                    active.stop = true;
                    (Some(active.job.clone()), active.render.clone())
                }
                None => (None, None),
            };
            let cancel = render.zip(state.runner.clone());
            (stopped, cancel, Queue::listed(state))
        };
        if let Some((render, runner)) = cancel {
            runner.cancel(&render);
        }
        (self.tell)(CHANGED, &note);
        stopped
    }

    /// `render.queue.retry`: make the jobs `ids`, which ended, wait again, with nothing kept of
    /// their last rendering; all of them or none. They are rendered by the next run.
    ///
    /// # Errors
    /// None is named or one twice (`jobs`); one is not there (`missing`); or one has not ended
    /// (`not_ended`).
    pub fn retry(&self, ids: &[String]) -> Result<Vec<Job>, Fault> {
        each_once(ids)?;
        let (again, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let mut table = state.table.clone();
            let mut again = Vec::with_capacity(ids.len());
            for id in ids {
                let at = table.at(id).ok_or_else(|| missing(id))?;
                let job = &mut table.jobs[at];
                if !job.status.ended() {
                    return Err(refused(
                        "not_ended",
                        format!("job {id} has not ended: it is tried again once it has"),
                        id,
                    ));
                }
                job.requeue();
                again.push(job.clone());
            }
            self.commit(state, table)?;
            (again, Queue::listed(state))
        };
        (self.tell)(CHANGED, &note);
        Ok(again)
    }

    /// Take what an export told (`render.progress`): whether it is of the job of the queue that
    /// renders, which the queue then tells of itself (`render.queue.progress`, and
    /// `render.queue.changed` as it ends), so that it is not told as `render.progress` too.
    /// The end of any export wakes the queue, which may have waited for it.
    pub fn observe(&self, note: &Value) -> bool {
        let Some(render) = note["job"].as_str() else {
            return false;
        };
        let said = note["state"].as_str().unwrap_or_default();
        let over = matches!(said, "done" | "failed" | "cancelled");
        let mut told = Vec::new();
        let own = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let active = state
                .active
                .clone()
                .filter(|active| active.render.as_deref() == Some(render));
            if let Some(active) = &active {
                let now = (self.clock)();
                if let Some(at) = state.table.at(&active.job) {
                    let job = &mut state.table.jobs[at];
                    job.progress = Some(Progress {
                        frame: note["frame"].as_u64().unwrap_or(0),
                        frames: note["frames"].as_u64().unwrap_or(0),
                        fps: note["fps"].as_f64().unwrap_or(0.0),
                    });
                    if over {
                        job.ended = Some(names::rfc3339(now));
                        job.render = None;
                    }
                    match said {
                        "done" => {
                            job.status = Status::Done;
                            job.result = Some(result_of(note));
                            if let Some(path) = note["path"].as_str() {
                                job.output = Some(path.to_owned());
                            }
                        }
                        "failed" => {
                            job.status = Status::Failed;
                            let why = note["message"].as_str().unwrap_or("the export failed");
                            job.error = Some(why.to_owned());
                        }
                        "cancelled" => {
                            // The engine cancels what renders as it ends: no one stopped it.
                            let interrupted = state.stopped && !active.stop;
                            job.status = if interrupted {
                                Status::Interrupted
                            } else {
                                Status::Cancelled
                            };
                            job.error = Some(
                                if interrupted {
                                    "the engine ended while the job rendered"
                                } else {
                                    "the job was stopped"
                                }
                                .to_owned(),
                            );
                        }
                        _ => {}
                    }
                }
                let mut progress = note.clone();
                progress["job"] = json!(active.job);
                progress["render"] = json!(render);
                told.push((PROGRESS, progress));
                if over {
                    state.active = None;
                    self.keep(state);
                    told.push((CHANGED, Queue::listed(state)));
                }
            }
            if over {
                Queue::wake(state);
            }
            active.is_some()
        };
        for (method, params) in told {
            (self.tell)(method, &params);
        }
        own
    }

    /// Start the next job of the run, if none renders: take the snapshot of the project, make
    /// the name of its file, and have it rendered.
    #[allow(
        clippy::too_many_lines,
        reason = "the job chosen, made ready and started, or what became of it, in turn"
    )]
    fn step(&self, runner: &dyn Runner) -> Step {
        // The job that is next, marked as rendering so that nothing changes it meanwhile.
        let (job, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            if state.stopped || state.active.is_some() {
                return Step::Wait;
            }
            let next = state
                .table
                .jobs
                .iter()
                .position(|job| job.status == Status::Queued && state.run.contains(&job.id));
            let Some(at) = next else {
                // The run is over: what is left of it waits no more.
                let ended = !state.run.is_empty();
                state.run.clear();
                if !ended {
                    return Step::Wait;
                }
                state.serial += 1;
                let note = Queue::listed(state);
                drop(guard);
                (self.tell)(CHANGED, &note);
                return Step::Wait;
            };
            let now = (self.clock)();
            let job = &mut state.table.jobs[at];
            job.requeue();
            job.status = Status::Rendering;
            job.started = Some(names::rfc3339(now));
            let job = job.clone();
            state.run.retain(|id| *id != job.id);
            state.active = Some(Active {
                job: job.id.clone(),
                render: None,
                stop: false,
            });
            self.keep(state);
            (job, Queue::listed(state))
        };
        (self.tell)(CHANGED, &note);
        // The snapshot is taken now, as the job starts: it renders this revision.
        let (project, revision) = (self.snapshot)();
        let local = (self.clock)() + i64::from(job.utc_offset) * 60;
        let prepared = self
            .ready(&job, &project, local)
            .and_then(|(settings, output)| {
                let prepared = runner.prepare(job.kind, project, Value::Object(settings))?;
                Ok((prepared, output))
            });
        match prepared {
            Ok((prepared, output)) => {
                let (stop, note) = {
                    let mut guard = self.lock();
                    let state = &mut *guard;
                    if let Some(at) = state.table.at(&job.id) {
                        let kept = &mut state.table.jobs[at];
                        kept.revision = Some(revision);
                        kept.render = Some(prepared.render.clone());
                        kept.output = Some(output);
                    }
                    let mut stop = false;
                    if let Some(active) = &mut state.active {
                        active.render = Some(prepared.render.clone());
                        stop = active.stop;
                    }
                    self.keep(state);
                    (stop, Queue::listed(state))
                };
                (self.tell)(CHANGED, &note);
                (prepared.go)();
                // It was stopped before it was made ready: it is cancelled as it starts, and
                // tells its end as any other does.
                if stop {
                    runner.cancel(&prepared.render);
                }
                Step::Wait
            }
            Err(fault) => {
                let reason = fault
                    .data
                    .as_ref()
                    .and_then(|data| data["reason"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                // Another export runs, or the engine is stopping: the job waits again.
                let waits = matches!(reason.as_str(), "busy" | "stopping");
                let note = {
                    let mut guard = self.lock();
                    let state = &mut *guard;
                    // A job that the queue was asked to stop meanwhile is of no run any more.
                    let stop = state.active.take().is_some_and(|active| active.stop);
                    if let Some(at) = state.table.at(&job.id) {
                        let kept = &mut state.table.jobs[at];
                        if waits {
                            kept.requeue();
                            if reason == "busy" && !state.stopped && !stop {
                                state.run.push(job.id.clone());
                            }
                        } else {
                            kept.status = Status::Failed;
                            kept.ended = Some(names::rfc3339((self.clock)()));
                            kept.error = Some(fault.message.clone());
                        }
                    }
                    self.keep(state);
                    Queue::listed(state)
                };
                (self.tell)(CHANGED, &note);
                if waits {
                    Step::Wait
                } else {
                    Step::Again
                }
            }
        }
    }

    /// The settings that `job` starts with in `project` at `now`, and what it writes: of a
    /// timeline, its `path` with its name made, the `{counter}` the first whose file is not
    /// there.
    fn ready(
        &self,
        job: &Job,
        project: &Project,
        now: i64,
    ) -> Result<(Map<String, Value>, String), Fault> {
        let mut settings = job.settings.clone();
        match job.kind {
            Kind::Timeline => {
                let found =
                    self.timeline_job(&settings, job.preset.as_deref(), project, now, |path| {
                        fs::symlink_metadata(path).is_ok()
                    })?;
                let path = found.path.to_string_lossy().into_owned();
                settings.insert("path".to_owned(), Value::String(path.clone()));
                Ok((settings, path))
            }
            Kind::Photos => {
                let folder = settings
                    .get("folder")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                Ok((settings, folder))
            }
        }
    }
}

/// A job that does not wait (`-32001`, `not_queued`).
fn not_queued(job: &Job) -> Fault {
    refused(
        "not_queued",
        format!(
            "job {} does not wait in the queue: it is changed and started while it waits",
            job.id
        ),
        &job.id,
    )
}

/// A job that renders (`-32001`, `rendering`).
fn rendering(id: &str) -> Fault {
    refused(
        "rendering",
        format!("job {id} is rendering: stop the queue first"),
        id,
    )
}

/// A job that would write the file `path` that job `other` writes (`-32001`, `duplicate`).
fn duplicate(path: &Path, other: &str, index: Option<usize>) -> Fault {
    let fault = Fault::new(
        rpc::REFUSED,
        format!(
            "job {other} of the queue writes {} already: give the file another name, or a \
             {{counter}}",
            path.display()
        ),
    )
    .with_data(json!({"reason": "duplicate", "path": path.to_string_lossy(), "job": other}));
    match index {
        Some(index) => at_index(fault, index),
        None => fault,
    }
}

/// Whether `method` is one of this module's.
pub fn is_method(method: &str) -> bool {
    method.starts_with("render.queue.")
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Jobs {
    jobs: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    #[serde(default)]
    jobs: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clear {
    which: Which,
}

/// The params of a method that may be given none: those of `T` by default.
pub(crate) fn params_or_default<'a, T: Deserialize<'a> + Default>(
    method: &str,
    takes: &str,
    params: Option<&'a RawValue>,
) -> Result<T, Fault> {
    match params {
        Some(given) if given.get().trim() != "null" => rpc::params(method, takes, params),
        _ => Ok(T::default()),
    }
}

/// Run `work` on a thread of its own, where it may read and write files and wait for the state
/// of the engine.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::REFUSED, error.to_string()))?
}

/// `render.queue.list`, `.add`, `.change`, `.remove`, `.reorder`, `.clear`, `.start`, `.stop`
/// and `.retry` (PROTOCOL.md, The render queue). Each change is told to every client
/// (`render.queue.changed`) before it is answered.
pub async fn call(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let queue = Arc::clone(engine.render_queue());
    let result = match method {
        "render.queue.list" => {
            params_or_default::<Nothing>(method, "{}", params)?;
            blocking(move || Ok(queue.list())).await?
        }
        "render.queue.add" => {
            let request: Add = rpc::params(
                method,
                r#"{"jobs": [{"settings": {...}, "name"?: "...", "kind"?: "timeline", "preset"?: "..."}, ...], "utc_offset"?: 480}"#,
                params,
            )?;
            json!({"jobs": blocking(move || queue.add(request)).await?})
        }
        "render.queue.change" => {
            let request: Change = rpc::params(
                method,
                r#"{"job": "job-1", "name"?: "...", "settings"?: {...}, "preset"?: "..."}"#,
                params,
            )?;
            json!(blocking(move || queue.change(request)).await?)
        }
        "render.queue.remove" => {
            let request: Jobs = rpc::params(method, r#"{"jobs": ["job-1", ...]}"#, params)?;
            json!({"removed": blocking(move || queue.remove(&request.jobs)).await?})
        }
        "render.queue.reorder" => {
            let request: Jobs =
                rpc::params(method, r#"{"jobs": ["job-2", "job-1", ...]}"#, params)?;
            blocking(move || queue.reorder(&request.jobs)).await?;
            json!({})
        }
        "render.queue.clear" => {
            let request: Clear = rpc::params(method, r#"{"which": "finished" | "all"}"#, params)?;
            json!({"removed": blocking(move || queue.clear(request.which)).await?})
        }
        "render.queue.start" => {
            let request: Start = params_or_default(method, r#"{"jobs"?: ["job-1", ...]}"#, params)?;
            blocking(move || {
                let started = queue.start(request.jobs.as_deref())?;
                // The serial from which a client tells the changes of this run from those
                // told before it: that of the queue once the run is made, or later.
                Ok(json!({"started": started, "serial": queue.list()["serial"]}))
            })
            .await?
        }
        "render.queue.stop" => {
            params_or_default::<Nothing>(method, "{}", params)?;
            json!({"stopped": blocking(move || Ok(queue.halt())).await?})
        }
        "render.queue.retry" => {
            let request: Jobs = rpc::params(method, r#"{"jobs": ["job-1", ...]}"#, params)?;
            json!({"jobs": blocking(move || queue.retry(&request.jobs)).await?})
        }
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}
