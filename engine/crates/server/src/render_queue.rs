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

use clavilux_model::Project;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use crate::log::log;
use crate::paths::plain;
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
/// What gives the project as it is now, by the pointer that it is shared by, and its revision.
pub type Snapshot = Arc<dyn Fn() -> (Arc<Project>, u64) + Send + Sync>;
/// What gives the seconds since 1970.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// An export made ready: the job that `render.progress` tells it by, and what starts it, called
/// once the queue knows that job.
pub struct Prepared {
    pub render: String,
    pub go: Box<dyn FnOnce() + Send>,
}

/// Paths, estimated bytes, and available bytes for a queued export.
pub type ExportPreview = (Vec<PathBuf>, Option<u64>, Option<u64>);

/// What renders the jobs: the export of the engine, or what stands for it in a test.
pub trait Runner: Send + Sync {
    /// Check an export of `kind` with `settings` against `project` and make it ready.
    ///
    /// # Errors
    /// The export cannot be; `busy` where another export runs, `stopping` where the engine is
    /// stopping.
    fn prepare(
        &self,
        kind: Kind,
        project: Arc<Project>,
        settings: Value,
    ) -> Result<Prepared, Fault>;

    /// The files that an export of a timeline with `settings` would write in `project`, were
    /// it started (`render.files`): the film, or the film of each clip, and what is written
    /// beside it. Nothing is looked for where they would be written.
    ///
    /// # Errors
    /// The export cannot be, for another reason than a file that is there.
    fn files(&self, project: Arc<Project>, settings: Value) -> Result<Vec<PathBuf>, Fault>;

    fn preview(&self, project: Arc<Project>, settings: Value) -> Result<ExportPreview, Fault> {
        self.files(project, settings)
            .map(|files| (files, None, None))
    }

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
    fn prepare(
        &self,
        kind: Kind,
        project: Arc<Project>,
        settings: Value,
    ) -> Result<Prepared, Fault> {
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

    fn files(&self, project: Arc<Project>, settings: Value) -> Result<Vec<PathBuf>, Fault> {
        let request: crate::render::Request = serde_json::from_value(settings)
            .map_err(|error| not_settings("render.start", &error))?;
        self.renders.files(project, request)
    }

    fn preview(&self, project: Arc<Project>, settings: Value) -> Result<ExportPreview, Fault> {
        let request = serde_json::from_value(settings)
            .map_err(|error| not_settings("render.start", &error))?;
        self.renders
            .preview(project, request)
            .map(|(files, bytes, free)| (files, Some(bytes), free))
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

/// `render.queue.name`: the settings of a job of a timeline whose name is worked out.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Name {
    pub settings: Map<String, Value>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub utc_offset: i32,
    /// The job that would be changed to these settings, which is not in its own way.
    #[serde(default)]
    pub job: Option<String>,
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
    run: std::collections::BTreeMap<String, Option<u64>>,
    active: Option<Active>,
    /// How many times the table, or whether the queue runs, was changed.
    serial: u64,
    /// Whether the engine is stopping.
    stopped: bool,
    /// The file that a `renders.json` that was no table was set aside as.
    set_aside: Option<PathBuf>,
    read_error: Option<String>,
    runner: Option<Arc<dyn Runner>>,
    /// What wakes the thread that starts the jobs.
    wake: Option<mpsc::Sender<()>>,
}

/// What is asked of a job, and what it is worked out by.
struct Asked<'a> {
    settings: &'a Map<String, Value>,
    /// The name of the preset that it was made from.
    preset: Option<&'a str>,
    /// The snapshot that the job is checked against, which what works out its files keeps by
    /// its pointer.
    project: &'a Arc<Project>,
    /// The seconds since 1970 by the clock of the place of the job.
    now: i64,
}

/// What a job writes, as it is checked.
#[derive(Clone)]
struct Checked {
    estimated: Option<u64>,
    available: Option<u64>,
    /// The file that its `path` names, the name of it made (of photos, the folder).
    path: PathBuf,
    /// What it is shown to write: that file; of a job of clips and of photos, the folder.
    output: PathBuf,
    /// Every file that it would write, as `render.files` says them; none, of photos.
    files: Vec<PathBuf>,
    /// The settings that it starts with: its `path` and the names of its clips made.
    settings: Map<String, Value>,
    /// The variables of its name, by their names.
    variables: Vec<&'static str>,
    /// The name of the job where none is given.
    name: String,
    /// Whether no other job is held to write other files: the name of its one film has a
    /// `{counter}`, or it is of photos, whose names are kept apart as they are written.
    apart: bool,
}

/// What is in the way of a job: the files of it that are there, and the job that waits or
/// renders and writes one of its files, with that file.
struct InTheWay {
    exists: Vec<PathBuf>,
    duplicate: Option<(String, PathBuf)>,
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

/// Whether a job of a timeline with `settings` is kept apart from the others: it writes one
/// film, and the name of its file has a `{counter}`.
fn counted(settings: &Map<String, Value>) -> bool {
    settings.get("mode").and_then(Value::as_str) != Some("clips")
        && settings
            .get("path")
            .and_then(Value::as_str)
            .and_then(|path| Path::new(path).file_name()?.to_str())
            .and_then(|file| Pattern::of_file(file).ok())
            .is_some_and(|(pattern, _)| pattern.has(Variable::Counter))
}

/// The refusal of a variable `name` that is not of the name that it is written in (`-32602`,
/// `variable`).
fn not_a_variable(name: &str, why: &str) -> Fault {
    Fault::params(format!("{{{name}}} {why}"))
        .with_data(json!({"reason": "variable", "variable": name}))
}

/// The minutes that a clock is ahead of UTC, `offset`, where a clock has them.
fn checked_offset(offset: i32) -> Result<i32, Fault> {
    if !(UTC_OFFSETS.0..=UTC_OFFSETS.1).contains(&offset) {
        return Err(Fault::params(
            "utc_offset: the minutes that a clock is ahead of UTC, from -720 to 840",
        )
        .with_data(json!({"reason": "utc_offset"})));
    }
    Ok(offset)
}

/// The films that an export of clips told that it wrote (`written` of `render.progress`).
fn written_of(note: &Value) -> Vec<String> {
    note["written"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file.as_str().map(str::to_owned))
        .collect()
}

/// What a job that is done came to: what the last `render.progress` of it told, without what
/// names the export and its state, and the bytes of its file; of a job of clips, of all its
/// films together.
fn result_of(note: &Value) -> Value {
    let mut result = note.as_object().cloned().unwrap_or_default();
    for key in ["job", "state", "measuring"] {
        result.remove(key);
    }
    let size = |path: &str| {
        fs::metadata(path)
            .ok()
            .filter(fs::Metadata::is_file)
            .map(|meta| meta.len())
    };
    let films = written_of(note);
    let bytes = if films.is_empty() {
        note["path"].as_str().and_then(size)
    } else {
        Some(films.iter().filter_map(|film| size(film)).sum())
    };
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
        let (table, set_aside, read_error) = table::open_table(dir);
        Arc::new(Queue {
            dir: dir.to_owned(),
            tell,
            snapshot,
            clock,
            state: Mutex::new(State {
                table,
                run: std::collections::BTreeMap::new(),
                active: None,
                serial: 0,
                stopped: false,
                set_aside,
                read_error,
                runner: None,
                wake: None,
            }),
            thread: Mutex::new(None),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Give the queue what renders its jobs, and start the thread that starts them, which first
    /// makes again what each job that waits writes ([`Queue::refresh`]).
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
                // On this thread, as the project may be held while the engine is made.
                if let Some(queue) = queue.upgrade() {
                    queue.refresh(runner.as_ref());
                }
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

    /// What each job that waits writes (`output`, `files`) made again of its settings, as
    /// [`Queue::change`] makes it: a table read from `renders.json` says whatever was written
    /// there, and the Deliver page shows what is made here, as the search for jobs that write
    /// the same file goes on from it. A job whose settings make nothing (its timeline or its
    /// photos are gone) keeps no target, and is refused where it starts. A job that was
    /// changed or started meanwhile is left as that made it.
    fn refresh(&self, runner: &dyn Runner) {
        let waiting: Vec<Job> = self
            .lock()
            .table
            .jobs
            .iter()
            .filter(|job| job.status == Status::Queued)
            .cloned()
            .collect();
        if waiting.is_empty() {
            return;
        }
        let (project, _) = (self.snapshot)();
        let made: Vec<(Job, Option<String>, Vec<String>)> = waiting
            .into_iter()
            .map(|job| {
                let asked = Asked {
                    settings: &job.settings,
                    preset: job.preset.as_deref(),
                    project: &project,
                    now: (self.clock)() + i64::from(job.utc_offset) * 60,
                };
                let (output, files) = match self.check(job.kind, &asked, Some(runner)) {
                    Ok(found) => (
                        Some(found.output.to_string_lossy().into_owned()),
                        lossy(&found.files),
                    ),
                    Err(fault) => {
                        log(
                            "render_queue_unmade",
                            &json!({"job": job.id, "message": fault.message}),
                        );
                        (None, Vec::new())
                    }
                };
                (job, output, files)
            })
            .collect();
        let note = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let mut changed = false;
            for (before, output, files) in made {
                let Some(at) = state.table.at(&before.id) else {
                    continue;
                };
                let job = &mut state.table.jobs[at];
                if *job != before || (job.output == output && job.files == files) {
                    continue;
                }
                job.output = output;
                job.files = files;
                changed = true;
            }
            if !changed {
                return;
            }
            self.keep(state);
            Queue::listed(state)
        };
        (self.tell)(CHANGED, &note);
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
        if state.active.is_some() || !state.run.is_empty() {
            let run: Vec<_> = state
                .table
                .jobs
                .iter()
                .filter(|job| {
                    state.run.contains_key(&job.id)
                        || state
                            .active
                            .as_ref()
                            .is_some_and(|active| active.job == job.id)
                })
                .map(|job| &job.id)
                .collect();
            listed["run"] = json!(run);
        }
        if let Some(error) = &state.read_error {
            listed["read_error"] = json!(error);
        }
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
        if let Some(error) = &state.read_error {
            return Err(Fault::new(rpc::CANNOT_READ, error.clone())
                .with_data(json!({"reason": "renders", "path": self.dir.join(table::FILE)})));
        }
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
        if state.read_error.is_some() {
            return;
        }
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

    /// What a job of a timeline writes, as `asked` says it, its `{counter}` the first that
    /// `taken` does not take: its path with the name of its file made, the settings that it
    /// starts with, and every file that it would write, as `runner` says them (`render.files`).
    ///
    /// # A job of clips
    ///
    /// Of a job that renders each clip as a file of its own (`"mode": "clips"`) the names of
    /// the films are a pattern of the export's (`clips.name`), in which the queue's variables
    /// may be written too: they are filled here, and what is of each clip (`{clip}`, `{reel}`,
    /// `{index}`, `{track}`, `{stem}`) is handed on. That pattern may be written in the name of
    /// the file instead, where no `clips.name` is given: the name of the file is then that
    /// pattern without what is of each clip.
    #[allow(
        clippy::too_many_lines,
        reason = "each check of the settings in turn, then what they make"
    )]
    fn timeline_job(
        &self,
        asked: &Asked,
        runner: Option<&dyn Runner>,
        taken: impl Fn(&Path) -> bool,
    ) -> Result<Checked, Fault> {
        let settings = asked.settings;
        serde_json::from_value::<crate::render::Request>(Value::Object(settings.clone()))
            .map_err(|error| not_settings("render.start", &error))?;
        let id = settings
            .get("timeline")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let timeline = asked
            .project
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
        // What is of each clip is of a job of clips, and is said once.
        let clips = settings.get("mode").and_then(Value::as_str) == Some("clips");
        let named = settings
            .get("clips")
            .and_then(|clips| clips.get("name"))
            .and_then(Value::as_str);
        let of_a_clip = pattern.of_a_clip();
        let refusal = if pattern.has(Variable::Stem) {
            Some((
                Variable::Stem,
                "is the name of the file itself: it is written in the names of the clips \
                 (clips.name)",
            ))
        } else if let Some(variable) = of_a_clip.filter(|_| !clips) {
            Some((
                variable,
                "is of a job that renders each clip as a file of its own (mode clips): a job of \
                 one film writes its timeline as one file",
            ))
        } else {
            of_a_clip.filter(|_| named.is_some()).map(|variable| {
                (
                    variable,
                    "is written in the name of the file or in clips.name, and not in both",
                )
            })
        };
        if let Some((variable, why)) = refusal {
            return Err(not_a_variable(variable.name(), why));
        }
        let of_clips = if let Some(named) = named {
            Some(Pattern::parse(named)?)
        } else if of_a_clip.is_some() {
            Some(pattern.clone())
        } else {
            None
        };
        // A counter is the first whose one film is not there: of clips there is no such film.
        let numbered = pattern.has(Variable::Counter)
            || of_clips
                .as_ref()
                .is_some_and(|names| names.has(Variable::Counter));
        if clips && numbered {
            return Err(not_a_variable(
                "counter",
                "is of a job of one film: the clips of a job of clips are numbered by {index}",
            ));
        }
        let picture = settings.get("size");
        let side = |name: &str, of_timeline: u32| {
            picture
                .and_then(|size| size.get(name))
                .and_then(Value::as_u64)
                .and_then(|side| u32::try_from(side).ok())
                .unwrap_or(of_timeline)
        };
        // The frames a second of the film: those asked for, or the timeline's.
        let whole = |rate: &Value, part: &str| {
            rate.get(part)
                .and_then(Value::as_u64)
                .and_then(|part| u32::try_from(part).ok())
        };
        let rate = settings
            .get("rate")
            .and_then(|rate| Some((whole(rate, "num")?, whole(rate, "den")?)))
            .unwrap_or((timeline.rate.num, timeline.rate.den));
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
            preset: asked.preset.unwrap_or(""),
            codec,
            width: side("width", timeline.width),
            height: side("height", timeline.height),
            rate,
            now: asked.now,
        };
        let path = pattern
            .without_clips()
            .file(folder, extension.as_deref(), &facts, taken);
        let mut resolved = settings.clone();
        resolved.insert(
            "path".to_owned(),
            Value::String(path.to_string_lossy().into_owned()),
        );
        let mut variables = pattern.variables();
        if let Some(names) = &of_clips {
            let handed = resolved.entry("clips").or_insert_with(|| json!({}));
            if let Some(handed) = handed.as_object_mut() {
                handed.insert("name".to_owned(), Value::String(names.clips_name(&facts)));
            }
            for variable in names.variables() {
                if !variables.contains(&variable) {
                    variables.push(variable);
                }
            }
        }
        let (files, estimated, available) = if let Some(runner) = runner {
            runner.preview(Arc::clone(asked.project), Value::Object(resolved.clone()))?
        } else {
            (vec![path.clone()], None, None)
        };
        Ok(Checked {
            estimated,
            available,
            output: if clips {
                folder.to_owned()
            } else {
                path.clone()
            },
            path,
            files,
            settings: resolved,
            variables,
            name: timeline.name.clone(),
            apart: pattern.has(Variable::Counter),
        })
    }

    /// Check a job of `kind` as it is added or changed, as `asked` says it: what it would
    /// write if it started now.
    ///
    /// # Errors
    /// Its settings are not those of its export or hold a `revision` (`settings`); its
    /// timeline, its photos or its folder are not there; its name is no pattern (`name`,
    /// `variable`); or its export cannot be, as `render.files` refuses it.
    fn check(
        &self,
        kind: Kind,
        asked: &Asked,
        runner: Option<&dyn Runner>,
    ) -> Result<Checked, Fault> {
        if asked.settings.contains_key("revision") {
            return Err(Fault::params(
                "a job of the queue takes no revision: it renders the project as it is when it \
                 starts",
            )
            .with_data(json!({"reason": "settings"})));
        }
        if kind == Kind::Timeline {
            return self.timeline_job(asked, runner, |_| false);
        }
        let request: crate::photo::export::Request =
            serde_json::from_value(Value::Object(asked.settings.clone()))
                .map_err(|error| not_settings("photo.export", &error))?;
        let plan = crate::photo::export::Plan::new(asked.project, &request, &self.dir)?;
        let folder = plain(plan.folder);
        Ok(Checked {
            estimated: None,
            available: None,
            path: folder.clone(),
            output: folder,
            files: Vec::new(),
            settings: asked.settings.clone(),
            variables: Vec::new(),
            name: format!("Photos ({})", request.photos.len()),
            apart: true,
        })
    }

    /// What is in the way of a job that would write what `found` says, were it added to
    /// `table` (in place of job `but`): the files of it that are there, and the job that waits
    /// or renders and writes one of them, with that file.
    fn in_the_way(table: &Table, found: &Checked, but: Option<&str>) -> InTheWay {
        let exists: Vec<PathBuf> = found
            .files
            .iter()
            .filter(|file| fs::symlink_metadata(file).is_ok())
            .cloned()
            .collect();
        let mine: Vec<PathBuf> = found.files.iter().map(|file| identity(file)).collect();
        let duplicate = table.jobs.iter().find_map(|job| {
            let rival = Some(job.id.as_str()) != but
                && job.kind == Kind::Timeline
                && matches!(job.status, Status::Queued | Status::Rendering)
                && !counted(&job.settings);
            if !rival {
                return None;
            }
            // A job kept before its files were (an older table) writes its output.
            let theirs = job
                .files
                .iter()
                .chain(job.output.iter().filter(|_| job.files.is_empty()));
            theirs
                .map(|file| identity(Path::new(file)))
                .find_map(|file| mine.iter().position(|own| *own == file))
                .map(|at| (job.id.clone(), found.files[at].clone()))
        });
        InTheWay { exists, duplicate }
    }

    /// Refuse a job that would write what `found` says where something is in its way in
    /// `table`: a file that is there, unless the job replaces it; or a job that waits or
    /// renders and writes one of its files. A job that is kept apart is never refused so.
    fn refuse_in_the_way(table: &Table, found: &Checked, but: Option<&str>) -> Result<(), Fault> {
        if found.apart {
            return Ok(());
        }
        let way = Queue::in_the_way(table, found, but);
        let replace = found
            .settings
            .get("replace")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(there) = way.exists.first().filter(|_| !replace) {
            return Err(Fault::new(rpc::REFUSED, "the export file already exists")
                .with_data(json!({"reason": "exists", "path": there.to_string_lossy()})));
        }
        if let Some((other, file)) = &way.duplicate {
            return Err(duplicate(file, other));
        }
        Ok(())
    }

    /// `render.queue.name`: what a job of a timeline with these settings would write if it
    /// were added now, worked out as [`Queue::add`] works it out, and what is in its way; of
    /// the job `job`, as it would be changed to.
    ///
    /// ```text
    /// {"name": "Cut_1920x1080.mp4", "path": "C:/Exports/Cut_1920x1080.mp4",
    ///  "output": "C:/Exports/Cut_1920x1080.mp4", "files": ["C:/Exports/Cut_1920x1080.mp4"],
    ///  "variables": ["timeline", "resolution"], "exists": [], "duplicate": null}
    /// ```
    ///
    /// # Errors
    /// As [`Queue::add`] refuses the settings and the name of a job; a file that is there and a
    /// job that writes the same file are answered (`exists`, `duplicate`), not refused.
    pub fn name(&self, request: &Name) -> Result<Value, Fault> {
        let offset = checked_offset(request.utc_offset)?;
        let preset = request
            .preset
            .as_deref()
            .map(|preset| checked_name(preset, "preset"))
            .transpose()?;
        let (project, _) = (self.snapshot)();
        let runner = self.lock().runner.clone();
        let asked = Asked {
            settings: &request.settings,
            preset: preset.as_deref(),
            project: &project,
            now: (self.clock)() + i64::from(offset) * 60,
        };
        let found = self.check(Kind::Timeline, &asked, runner.as_deref())?;
        // The files of the other jobs may be on a machine that does not answer: the queue is not
        // held while they are looked for, or the job that renders would wait for it too.
        let table = self.lock().table.clone();
        let way = Queue::in_the_way(&table, &found, request.job.as_deref());
        let mut said = json!({
            "name": found.path.file_name().map(|name| name.to_string_lossy().into_owned()),
            "path": found.path.to_string_lossy(),
            "output": found.output.to_string_lossy(),
            "files": lossy(&found.files),
            "variables": found.variables,
            "exists": lossy(&way.exists),
            "duplicate": way.duplicate.map(|(job, _)| job),
        });
        if let Some(id) = request.settings.get("timeline").and_then(Value::as_str) {
            let fonts = crate::render::missing_fonts(&project, id);
            if !fonts.is_empty() {
                said["missing_fonts"] = json!(fonts);
            }
        }
        if let Some(bytes) = found.estimated {
            said["estimated_bytes"] = json!(bytes);
        }
        if let Some(bytes) = found.available {
            said["available_bytes"] = json!(bytes);
        }
        if let Some(names) = found
            .settings
            .get("clips")
            .and_then(|clips| clips.get("name"))
        {
            said["clips_name"] = names.clone();
        }
        Ok(said)
    }

    /// The name and the preset of a job to add, each checked, and what the job would write.
    fn check_new(
        &self,
        new: &NewJob,
        project: &Arc<Project>,
        now: i64,
        runner: Option<&dyn Runner>,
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
        let asked = Asked {
            settings: &new.settings,
            preset: preset.as_deref(),
            project,
            now,
        };
        let found = self.check(new.kind, &asked, runner)?;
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
        let Add { jobs, utc_offset } = request;
        let utc_offset = checked_offset(utc_offset)?;
        let (project, _) = (self.snapshot)();
        let runner = self.lock().runner.clone();
        let now = (self.clock)();
        let local = now + i64::from(utc_offset) * 60;
        let mut checked = Vec::with_capacity(jobs.len());
        for (index, new) in jobs.into_iter().enumerate() {
            let found = self
                .check_new(&new, &project, local, runner.as_deref())
                .map_err(|fault| at_index(fault, index))?;
            checked.push((new.kind, new.settings, found));
        }
        let (added, note) = loop {
            let (mut table, serial) = {
                let state = self.lock();
                (state.table.clone(), state.serial)
            };
            if table.jobs.len() + checked.len() > MOST_JOBS {
                return Err(Fault::new(
                    rpc::REFUSED,
                    format!("the render queue holds {MOST_JOBS} jobs at most"),
                )
                .with_data(json!({"reason": "too_many", "most": MOST_JOBS})));
            }
            let mut added = Vec::with_capacity(checked.len());
            for (index, (kind, settings, (name, preset, found))) in
                checked.iter().cloned().enumerate()
            {
                Queue::refuse_in_the_way(&table, &found, None)
                    .map_err(|fault| at_index(fault, index))?;
                let job = Job {
                    id: table.new_id(),
                    name: name.unwrap_or(found.name),
                    kind,
                    settings,
                    preset,
                    utc_offset,
                    status: Status::Queued,
                    output: Some(found.output.to_string_lossy().into_owned()),
                    files: lossy(&found.files),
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
            let mut state = self.lock();
            if state.serial != serial {
                continue;
            }
            self.commit(&mut state, table)?;
            break (added, Queue::listed(&state));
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
        if request.settings.is_some() || preset.is_some() {
            after.preset = preset;
        }
        if let Some(settings) = request.settings {
            after.settings = settings;
        }
        let (project, _) = (self.snapshot)();
        let runner = self.lock().runner.clone();
        let asked = Asked {
            settings: &after.settings,
            preset: after.preset.as_deref(),
            project: &project,
            now: (self.clock)() + i64::from(after.utc_offset) * 60,
        };
        let found = self.check(after.kind, &asked, runner.as_deref())?;
        after.output = Some(found.output.to_string_lossy().into_owned());
        after.files = lossy(&found.files);
        let note = loop {
            let (mut table, serial) = {
                let state = self.lock();
                (state.table.clone(), state.serial)
            };
            let at = table.at(&after.id).ok_or_else(|| missing(&after.id))?;
            // It may have started meanwhile.
            if table.jobs[at] != before {
                return Err(not_queued(&table.jobs[at]));
            }
            Queue::refuse_in_the_way(&table, &found, Some(&after.id))?;
            table.jobs[at].clone_from(&after);
            let mut state = self.lock();
            if state.serial != serial {
                continue;
            }
            self.commit(&mut state, table)?;
            break Queue::listed(&state);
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
            state.run.retain(|id, _| !ids.contains(id));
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
            state.run.retain(|id, _| !removed.contains(id));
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
        self.start_at(ids, None)
    }

    fn start_at(
        &self,
        ids: Option<&[String]>,
        expected: Option<u64>,
    ) -> Result<Vec<String>, Fault> {
        if let Some(expected) = expected {
            let (_, actual) = (self.snapshot)();
            if expected != actual {
                return Err(crate::session::stale_revision(expected, actual));
            }
        }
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
                // A second start must never relax an earlier approval.
                let prior = state.run.entry(id.clone()).or_insert(expected);
                if prior.is_none() {
                    *prior = expected;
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
        self.retry_with(ids, false)
    }

    fn retry_with(&self, ids: &[String], replace: bool) -> Result<Vec<Job>, Fault> {
        each_once(ids)?;
        // Refresh the names without holding the queue lock. Patterns and the list of clips
        // can both have changed since the preceding render.
        let (project, _) = (self.snapshot)();
        let (before, runner) = {
            let state = self.lock();
            (state.table.clone(), state.runner.clone())
        };
        let mut checked = Vec::with_capacity(ids.len());
        for id in ids {
            let at = before.at(id).ok_or_else(|| missing(id))?;
            let mut job = before.jobs[at].clone();
            if !job.status.ended() {
                return Err(refused("not_ended", format!("job {id} has not ended"), id));
            }
            if replace && job.kind == Kind::Timeline {
                job.settings.insert("replace".into(), Value::Bool(true));
            }
            let asked = Asked {
                settings: &job.settings,
                preset: job.preset.as_deref(),
                project: &project,
                now: (self.clock)() + i64::from(job.utc_offset) * 60,
            };
            let found = self.check(job.kind, &asked, runner.as_deref())?;
            job.output = Some(found.output.to_string_lossy().into_owned());
            job.files = lossy(&found.files);
            job.requeue();
            checked.push((job, found));
        }
        let (again, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let mut table = state.table.clone();
            let mut again = Vec::with_capacity(ids.len());
            for (job, found) in checked {
                let id = &job.id;
                let at = table.at(id).ok_or_else(|| missing(id))?;
                if table.jobs[at] != before.jobs[before.at(id).expect("checked above")] {
                    return Err(refused("not_ended", format!("job {id} has changed"), id));
                }
                Queue::refuse_in_the_way(&table, &found, Some(id))?;
                if !found.apart && found.settings.get("replace") != Some(&Value::Bool(true)) {
                    for path in &found.files {
                        let part = crate::render::output::part_of(path);
                        if part.try_exists().unwrap_or(false) {
                            return Err(Fault::new(
                                rpc::REFUSED,
                                "a partial export already exists",
                            )
                            .with_data(json!({"reason": "exists", "path": part})));
                        }
                    }
                }
                table.jobs[at].clone_from(&job);
                again.push(job);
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
                    let films = written_of(note);
                    if over {
                        job.ended = Some(names::rfc3339(now));
                        job.render = None;
                        // The films of a job of clips that did not finish are kept.
                        if said != "done" && !films.is_empty() {
                            job.result = Some(json!({"written": films}));
                        }
                    }
                    match said {
                        "done" => {
                            job.status = Status::Done;
                            job.result = Some(result_of(note));
                            if !films.is_empty() {
                                // Of clips: the films that were written, in their folder.
                                job.files.clone_from(&films);
                            } else if let Some(path) = note["path"].as_str() {
                                // The film as it was written: a `.mov`, where it fell back.
                                job.output = Some(path.to_owned());
                                if let Some(film) = job.files.first_mut() {
                                    path.clone_into(film);
                                }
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
        let (job, expected, note) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            if state.stopped || state.active.is_some() {
                return Step::Wait;
            }
            let next =
                state.table.jobs.iter().position(|job| {
                    job.status == Status::Queued && state.run.contains_key(&job.id)
                });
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
            let expected = state.run.remove(&job.id).flatten();
            state.active = Some(Active {
                job: job.id.clone(),
                render: None,
                stop: false,
            });
            self.keep(state);
            (job, expected, Queue::listed(state))
        };
        (self.tell)(CHANGED, &note);
        // The snapshot is taken now, as the job starts: it renders this revision.
        let (project, revision) = (self.snapshot)();
        let local = (self.clock)() + i64::from(job.utc_offset) * 60;
        let ready = match expected {
            Some(approved) if approved != revision => {
                Err(crate::session::stale_revision(approved, revision))
            }
            _ => self.ready(&job, &project, local, runner),
        };
        let prepared = ready.and_then(|found| {
            let settings = Value::Object(found.settings.clone());
            let prepared = runner.prepare(job.kind, project, settings)?;
            Ok((prepared, found))
        });
        match prepared {
            Ok((prepared, found)) => {
                let (stop, note) = {
                    let mut guard = self.lock();
                    let state = &mut *guard;
                    if let Some(at) = state.table.at(&job.id) {
                        let kept = &mut state.table.jobs[at];
                        kept.revision = Some(revision);
                        kept.render = Some(prepared.render.clone());
                        kept.output = Some(found.output.to_string_lossy().into_owned());
                        kept.files = lossy(&found.files);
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
                                state.run.insert(job.id.clone(), expected);
                            }
                        } else {
                            kept.status = Status::Failed;
                            kept.ended = Some(names::rfc3339((self.clock)()));
                            kept.error = Some(fault.message.clone());
                            kept.result.clone_from(&fault.data);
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

    /// What `job` starts with in `project` at `now`: of a timeline, its settings with the name
    /// of its file made, the `{counter}` the first whose file is not there, and the files that
    /// it writes, as `runner` says them.
    fn ready(
        &self,
        job: &Job,
        project: &Arc<Project>,
        now: i64,
        runner: &dyn Runner,
    ) -> Result<Checked, Fault> {
        let asked = Asked {
            settings: &job.settings,
            preset: job.preset.as_deref(),
            project,
            now,
        };
        if job.kind == Kind::Timeline {
            return self.timeline_job(&asked, Some(runner), |path| {
                fs::symlink_metadata(path).is_ok()
                    || fs::symlink_metadata(crate::render::output::part_of(path)).is_ok()
            });
        }
        let folder = plain(PathBuf::from(
            job.settings
                .get("folder")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ));
        Ok(Checked {
            estimated: None,
            available: None,
            path: folder.clone(),
            output: folder,
            files: Vec::new(),
            settings: job.settings.clone(),
            variables: Vec::new(),
            name: job.name.clone(),
            apart: true,
        })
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
fn duplicate(path: &Path, other: &str) -> Fault {
    Fault::new(
        rpc::REFUSED,
        format!(
            "job {other} of the queue writes {} already: give the file another name, or a \
             {{counter}}",
            path.display()
        ),
    )
    .with_data(json!({"reason": "duplicate", "path": path.to_string_lossy(), "job": other}))
}

/// Paths as they are kept in the table.
fn lossy(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// Whether `method` is one of this module's.
pub fn is_method(method: &str) -> bool {
    method.starts_with("render.queue.")
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Jobs {
    jobs: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Retry {
    jobs: Vec<String>,
    #[serde(default)]
    replace: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Start {
    #[serde(default)]
    jobs: Option<Vec<String>>,
    #[serde(default)]
    revision: Option<u64>,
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
        "render.queue.name" => {
            let request: Name = rpc::params(
                method,
                r#"{"settings": {...}, "preset"?: "...", "utc_offset"?: 480, "job"?: "job-1"}"#,
                params,
            )?;
            blocking(move || queue.name(&request)).await?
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
            let request: Start = params_or_default(
                method,
                r#"{"jobs"?: ["job-1", ...], "revision"?: 42}"#,
                params,
            )?;
            blocking(move || {
                let started = match request.revision {
                    Some(revision) => queue.start_at(request.jobs.as_deref(), Some(revision))?,
                    None => queue.start(request.jobs.as_deref())?,
                };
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
            let request: Retry = rpc::params(
                method,
                r#"{"jobs": ["job-1", ...], "replace"?: true}"#,
                params,
            )?;
            json!({"jobs": blocking(move || {
                if request.replace {
                    queue.retry_with(&request.jobs, true)
                } else {
                    queue.retry(&request.jobs)
                }
            }).await?})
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
