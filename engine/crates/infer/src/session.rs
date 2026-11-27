//! The sessions of the models' files, the runs on them and their cancelling, and the checks of
//! the files of models and runtimes on this computer (§12.3–12.4 of the photo tiers spec).
//!
//! - A session is made once per model file (`Sessions`) and kept until it is let go; a file is
//!   checked by its SHA-256 before it is loaded, against what the registry pins or what its
//!   import by hand recorded, each file hashed once for each size and time of change (`Checks`).
//! - A run binds its inputs by position, in the registry's order, and copies its outputs out of
//!   the runtime (`run`). A thread watches its [`Cancel`] while it runs and terminates it once
//!   the cancel is set (`Watcher`): a run so terminated is [`InferError::Cancelled`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{RunOptions, Session, SessionInputValue, SessionInputs, SessionOutputs};
use ort::value::{DynValue, Tensor};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::registry::{Element, Entry, File, Kind, TensorSpec};
use crate::runtime::Device;
use crate::tensor::{Input, Output, OutputData};
use crate::{lock, InferError};

/// How often the watcher of a run looks at its cancel.
const WATCH: Duration = Duration::from_millis(10);

/// The most threads of the processor that a session on the CPU runs on.
const MOST_THREADS: usize = 8;

/// The bytes read at a time from a file that is hashed.
const HASHED_AT_A_TIME: usize = 1 << 20;

/// A session of a model's file, shared between the runs that hold it and the cache that keeps
/// it.
pub(crate) type SharedSession = Arc<Mutex<Session>>;

/// Shared between a job, its watcher thread and whoever cancels it.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A cancel that is not set.
    #[must_use]
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Set it: every run given it is terminated, and every later one refused.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether it is set.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A thread that watches a [`Cancel`] while a run lasts and terminates the run, once, as soon as
/// the cancel is set.
pub(crate) struct Watcher {
    done: Arc<AtomicBool>,
    thread: Option<JoinHandle<bool>>,
}

impl Watcher {
    /// Watch `cancel` until stopped, calling `terminate` once it is set. Where the thread cannot
    /// be started, nothing watches: the run then ends as it would.
    pub(crate) fn start(cancel: Cancel, terminate: impl FnOnce() + Send + 'static) -> Watcher {
        let done = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&done);
        let thread = std::thread::Builder::new()
            .name("columbina-infer-cancel".to_owned())
            .spawn(move || watch(&cancel, &seen, terminate))
            .ok();
        Watcher { done, thread }
    }

    /// Stop watching (the thread is woken, so that the run's end does not wait for its next
    /// look), and say whether the run was terminated.
    pub(crate) fn stop(mut self) -> bool {
        self.done.store(true, Ordering::SeqCst);
        self.thread.take().is_some_and(|thread| {
            thread.thread().unpark();
            thread.join().unwrap_or(false)
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

/// Look at `cancel` every [`WATCH`] (or when woken) until `done`; once it is set, `terminate`
/// and say so.
fn watch(cancel: &Cancel, done: &AtomicBool, terminate: impl FnOnce()) -> bool {
    while !done.load(Ordering::SeqCst) {
        if cancel.is_cancelled() {
            terminate();
            return true;
        }
        std::thread::park_timeout(WATCH);
    }
    false
}

/// What an entry of the registry, or a file of one, is on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Not there.
    Missing,
    /// Only its part is there: a download that runs, or one that was let go.
    Partial,
    /// There, and of the SHA-256 that the registry pins.
    Installed,
    /// There, imported by hand, and of the SHA-256 that its import recorded (the registry pins
    /// none).
    Imported,
    /// There, but of another SHA-256 (or size) than it is known by.
    Corrupt,
    /// Nothing to check it against: the registry pins no SHA-256 and it was not imported. An
    /// entry of such files cannot be downloaded, only imported by hand.
    Unpinned,
}

impl State {
    /// Whether it is there and checked: installed or imported.
    #[must_use]
    pub fn is_present(self) -> bool {
        matches!(self, State::Installed | State::Imported)
    }
}

/// A file of an entry, where it is and what it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileStatus {
    pub name: String,
    /// Where it is kept, under the data root.
    pub path: PathBuf,
    /// Where it is written while it is downloaded.
    pub part: PathBuf,
    pub state: State,
}

/// What an entry of the registry is on this computer: the state of its files that run (licence
/// texts aside, whose lack is told apart), whether a session of it is loaded (of a runtime:
/// whether this process loaded it), and each of its files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntryStatus {
    pub id: String,
    pub kind: Kind,
    pub state: State,
    pub loaded: bool,
    /// Whether one of its licence texts is not there (an import by hand without them): told,
    /// not refused.
    pub licence_missing: bool,
    pub files: Vec<FileStatus>,
}

/// What the imports by hand of an entry's files recorded: each file's SHA-256 (`imported.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Imported {
    pub files: BTreeMap<String, String>,
}

impl Imported {
    /// The record at `path`; empty where there is none or it cannot be read.
    #[must_use]
    pub fn read(path: &Path) -> Imported {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Write the record at `path`, whole or not at all.
    ///
    /// # Errors
    /// The record cannot be written (the system's reason).
    pub fn write(&self, path: &Path) -> Result<(), InferError> {
        let bytes = serde_json::to_vec(self).map_err(|error| InferError::Io(error.to_string()))?;
        crate::paths::write_atomically(path, &bytes)
    }
}

/// The SHA-256 of the file at `path`, in lowercase hexadecimal.
///
/// # Errors
/// The file cannot be read (the system's reason).
pub fn sha256_file(path: &Path) -> Result<String, InferError> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; HASHED_AT_A_TIME];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(hex(&hasher.finalize()))
}

/// Bytes as lowercase hexadecimal digits.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

/// A file's SHA-256, as it was when its size and time of change were these.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    size: u64,
    modified: SystemTime,
    sha256: String,
}

/// The SHA-256 of the files checked, kept while their size and time of change are as they were
/// (the files of models are hundreds of megabytes: hashing one takes a second).
#[derive(Debug, Default)]
pub(crate) struct Checks {
    known: Mutex<BTreeMap<PathBuf, Known>>,
}

impl Checks {
    /// The SHA-256 of the file at `path`, hashed again only where its size or time of change
    /// is not what it was (or the system does not tell the time).
    pub(crate) fn sha256(&self, path: &Path) -> Result<String, InferError> {
        let metadata = std::fs::metadata(path)?;
        let size = metadata.len();
        let modified = metadata.modified().ok();
        let cached = modified.and_then(|modified| {
            lock(&self.known)
                .get(path)
                .filter(|known| known.size == size && known.modified == modified)
                .map(|known| known.sha256.clone())
        });
        if let Some(sha256) = cached {
            return Ok(sha256);
        }
        let sha256 = sha256_file(path)?;
        if let Some(modified) = modified {
            let known = Known {
                size,
                modified,
                sha256: sha256.clone(),
            };
            lock(&self.known).insert(path.to_owned(), known);
        }
        Ok(sha256)
    }

    /// Forget what is known of the files under `folder`.
    pub(crate) fn forget_under(&self, folder: &Path) {
        lock(&self.known).retain(|path, _| !path.starts_with(folder));
    }
}

/// The state of the file `file` of an entry, kept at `path` in the entry's folder, its imports
/// by hand `imported`.
pub(crate) fn file_state(checks: &Checks, path: &Path, file: &File, imported: &Imported) -> State {
    let Ok(metadata) = std::fs::metadata(path) else {
        return if crate::paths::Paths::part(path).is_file() {
            State::Partial
        } else {
            State::Missing
        };
    };
    if !metadata.is_file() {
        return State::Missing;
    }
    let pinned = file.sha256.as_deref();
    let Some(expected) = pinned.or_else(|| imported.files.get(&file.name).map(String::as_str))
    else {
        return State::Unpinned;
    };
    if pinned.is_some() && file.size.is_some_and(|size| size != metadata.len()) {
        return State::Corrupt;
    }
    match checks.sha256(path) {
        Ok(found) if found.eq_ignore_ascii_case(expected) => {
            if pinned.is_some() {
                State::Installed
            } else {
                State::Imported
            }
        }
        Ok(_) => State::Corrupt,
        Err(_) => State::Missing,
    }
}

/// The state of an entry from those of its files (`states`, in the order of its files): of the
/// files that run, licence texts aside (an entry of licence texts alone by all of them).
pub(crate) fn entry_state(entry: &Entry, states: &[State]) -> State {
    let running: Vec<State> = entry
        .files
        .iter()
        .zip(states)
        .filter(|(file, _)| !file.is_licence())
        .map(|(_, state)| *state)
        .collect();
    let judged = if running.is_empty() {
        states
    } else {
        running.as_slice()
    };
    if judged.contains(&State::Corrupt) {
        State::Corrupt
    } else if judged.iter().all(|state| *state == State::Installed) {
        State::Installed
    } else if judged.iter().all(|state| state.is_present()) {
        State::Imported
    } else if judged.contains(&State::Partial) {
        State::Partial
    } else if entry.pinned() {
        State::Missing
    } else {
        State::Unpinned
    }
}

/// The sessions made, one per model file, kept until they are let go. A run holds its session
/// while it runs, so that one let go meanwhile ends with that run.
#[derive(Default)]
pub(crate) struct Sessions {
    made: Mutex<BTreeMap<(String, String), SharedSession>>,
}

impl Sessions {
    /// The session of a model's file, where one is made.
    pub(crate) fn get(&self, model: &str, file: &str) -> Option<SharedSession> {
        lock(&self.made)
            .get(&(model.to_owned(), file.to_owned()))
            .cloned()
    }

    /// Keep `session` as the session of a model's file, and answer it; where another was kept
    /// meanwhile, that one, and `session` is let go.
    pub(crate) fn keep(&self, model: &str, file: &str, session: Session) -> SharedSession {
        let mut made = lock(&self.made);
        let kept = made
            .entry((model.to_owned(), file.to_owned()))
            .or_insert_with(|| Arc::new(Mutex::new(session)));
        Arc::clone(kept)
    }

    /// Let go of the sessions of `model`, or of every model.
    pub(crate) fn unload(&self, model: Option<&str>) {
        let mut made = lock(&self.made);
        match model {
            Some(model) => made.retain(|(id, _), _| id != model),
            None => made.clear(),
        }
    }

    /// The models that a session is made of.
    pub(crate) fn models(&self) -> BTreeSet<String> {
        lock(&self.made)
            .keys()
            .map(|(model, _)| model.clone())
            .collect()
    }
}

/// An error of ONNX Runtime, or of what is made of its answers, as the failure of a run.
trait OrRun<T> {
    fn or_run(self) -> Result<T, InferError>;
}

impl<T, E: std::fmt::Display> OrRun<T> for Result<T, E> {
    fn or_run(self) -> Result<T, InferError> {
        self.map_err(|error| InferError::Run(error.to_string()))
    }
}

/// How many threads of the processor a session on the CPU runs on: its physical cores, at most
/// [`MOST_THREADS`].
fn threads() -> usize {
    num_cpus::get_physical().clamp(1, MOST_THREADS)
}

/// The session of the model's file at `path` on `environment`, for `device`: on the CPU with
/// [`threads`] and every optimisation of the graph; on the GPU with `DirectML`, which must start
/// (a failure is an error, so that the caller falls back to the CPU and says why), without
/// memory patterns and with its nodes run one after another, as `DirectML` asks.
pub(crate) fn make(
    environment: &Environment,
    device: Device,
    path: &Path,
) -> Result<Session, InferError> {
    let builder = Session::builder(environment).or_run()?;
    let mut builder = match device {
        Device::Cpu => builder
            .with_intra_threads(threads())
            .or_run()?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .or_run()?,
        Device::Gpu => builder
            .with_execution_providers([ort::ep::DirectML::default().build().error_on_failure()])
            .or_run()?
            .with_memory_pattern(false)
            .or_run()?
            .with_parallel_execution(false)
            .or_run()?,
    };
    builder.commit_from_file(path).or_run()
}

/// The names that a session gives its inputs and outputs, where they differ from those the
/// registry assumes (`inputs`, `outputs`): what to note, since they are bound by position.
pub(crate) fn names_differ(
    session: &Session,
    inputs: &[TensorSpec],
    outputs: &[TensorSpec],
) -> Option<String> {
    let given = |outlets: &[ort::value::Outlet]| -> Vec<String> {
        outlets
            .iter()
            .map(|outlet| outlet.name().to_owned())
            .collect()
    };
    let assumed = |specs: &[TensorSpec]| -> Vec<String> {
        specs.iter().map(|spec| spec.name.clone()).collect()
    };
    let (given_inputs, given_outputs) = (given(session.inputs()), given(session.outputs()));
    let (assumed_inputs, assumed_outputs) = (assumed(inputs), assumed(outputs));
    if given_inputs == assumed_inputs && given_outputs == assumed_outputs {
        return None;
    }
    Some(format!(
        "the file names its inputs {given_inputs:?} and its outputs {given_outputs:?}, the \
         registry {assumed_inputs:?} and {assumed_outputs:?}; they are bound by position"
    ))
}

/// Run `session` on `inputs`, bound by position, watched by a thread that terminates the run
/// once `cancel` is set; its outputs copied out, in the order of `declared` where their names
/// are those the registry declares (by position where they are not).
pub(crate) fn run(
    session: &mut Session,
    inputs: Vec<Input>,
    declared: &[TensorSpec],
    cancel: &Cancel,
) -> Result<Vec<Output>, InferError> {
    let values = inputs
        .into_iter()
        .map(value_of)
        .collect::<Result<Vec<SessionInputValue<'static>>, InferError>>()?;
    let options = Arc::new(RunOptions::new().or_run()?);
    let terminating = Arc::clone(&options);
    let watcher = Watcher::start(cancel.clone(), move || {
        let _ = terminating.terminate();
    });
    let ran = session
        .run_with_options(SessionInputs::from(values.as_slice()), &*options)
        .or_run()
        .and_then(|outputs| copied(outputs, declared));
    let terminated = watcher.stop();
    if terminated || cancel.is_cancelled() {
        return Err(InferError::Cancelled);
    }
    ran
}

/// An input as a tensor of ONNX Runtime.
fn value_of(input: Input) -> Result<SessionInputValue<'static>, InferError> {
    let value: SessionInputValue<'static> = match input {
        Input::F32 { shape, data } => Tensor::from_array((shape, data)).or_run()?.into(),
        Input::U8 { shape, data } => Tensor::from_array((shape, data)).or_run()?.into(),
        Input::I64 { shape, data } => Tensor::from_array((shape, data)).or_run()?.into(),
    };
    Ok(value)
}

/// The outputs of a run copied out of the runtime, each of the type that the registry declares
/// for it (where it is not, the other types are tried).
fn copied(outputs: SessionOutputs<'_>, declared: &[TensorSpec]) -> Result<Vec<Output>, InferError> {
    let mut given = Vec::new();
    for (at, (name, value)) in outputs.into_iter().enumerate() {
        let element = declared
            .iter()
            .find(|spec| spec.name == name)
            .or_else(|| declared.get(at))
            .map(|spec| spec.element);
        given.push(copy_out(name, &value, element)?);
    }
    let names: Vec<&str> = declared.iter().map(|spec| spec.name.as_str()).collect();
    Ok(in_order(given, &names))
}

/// An output of the runtime copied out, of the type `declared` first.
fn copy_out(name: &str, value: &DynValue, declared: Option<Element>) -> Result<Output, InferError> {
    let order = match declared {
        Some(Element::U8) => [Element::U8, Element::F32, Element::I64],
        Some(Element::I64) => [Element::I64, Element::F32, Element::U8],
        Some(Element::F32) | None => [Element::F32, Element::U8, Element::I64],
    };
    for element in order {
        let copied = match element {
            Element::F32 => value
                .try_extract_tensor::<f32>()
                .ok()
                .map(|(shape, data)| (shape.to_vec(), OutputData::F32(data.to_vec()))),
            Element::U8 => value
                .try_extract_tensor::<u8>()
                .ok()
                .map(|(shape, data)| (shape.to_vec(), OutputData::U8(data.to_vec()))),
            Element::I64 => value
                .try_extract_tensor::<i64>()
                .ok()
                .map(|(shape, data)| (shape.to_vec(), OutputData::I64(data.to_vec()))),
        };
        if let Some((shape, data)) = copied {
            return Ok(Output {
                name: name.to_owned(),
                shape,
                data,
            });
        }
    }
    Err(InferError::Run(format!(
        "the output {name} is not a tensor of f32, u8 or i64"
    )))
}

/// The outputs `given` (in the session's order) in the order of the names `declared`: each takes
/// the place of the name it has, the others the places left, in the session's order, and those
/// beyond the names declared come last.
pub(crate) fn in_order(given: Vec<Output>, declared: &[&str]) -> Vec<Output> {
    let mut places: Vec<Option<Output>> = declared.iter().map(|_| None).collect();
    let mut rest = Vec::new();
    for output in given {
        match declared.iter().position(|name| *name == output.name) {
            Some(at) if places[at].is_none() => places[at] = Some(output),
            _ => rest.push(output),
        }
    }
    let mut rest = rest.into_iter();
    let mut ordered: Vec<Output> = places
        .into_iter()
        .filter_map(|place| place.or_else(|| rest.next()))
        .collect();
    ordered.extend(rest);
    ordered
}
