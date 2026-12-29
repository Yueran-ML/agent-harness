//! The sessions of the models' files, the runs on them and their cancelling, and the checks of
//! the files of models and runtimes on this computer (§12.3–12.4 of the photo tiers spec).
//!
//! - A session is made once per model file and set of dimensions fixed (`Sessions`) and kept
//!   until it is let go, or until it was not used for a while (§8.1 of the video AI spec); a
//!   file is checked by its SHA-256 before it is loaded, against what the registry pins or what
//!   its import by hand recorded, each file hashed once for each size and time of change
//!   (`Checks`), which `<ai>/hashes.json` remembers across starts.
//! - A run binds its inputs by position, in the registry's order, and copies its outputs out of
//!   the runtime (`run`). A thread watches its [`Cancel`] while it runs and terminates it once
//!   the cancel is set (`Watcher`): a run so terminated is [`InferError::Cancelled`].
//! - An entry whose files name devices is judged for one device: its files of that device and
//!   of none (`entry_state`).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use ort::environment::Environment;
#[cfg(target_os = "macos")]
use ort::ep::coreml::{ComputeUnits, ModelFormat};
#[cfg(not(target_os = "macos"))]
use ort::ep::directml::{DeviceFilter, PerformancePreference};
use ort::ep::ExecutionProviderDispatch;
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

// Session creation also happens deep inside tokenizers and lazy model loaders.
// Scope the job's cancellation to this worker, restoring an outer job on unwind.
thread_local! {
    static ACTIVE: std::cell::RefCell<Vec<Cancel>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Cancel {
    /// Make nested synchronous model loads interruptible by this job.
    pub fn during<T>(&self, work: impl FnOnce() -> T) -> T {
        struct Pop;
        impl Drop for Pop {
            fn drop(&mut self) {
                ACTIVE.with_borrow_mut(|stack| {
                    stack.pop();
                });
            }
        }
        ACTIVE.with_borrow_mut(|stack| stack.push(self.clone()));
        let _pop = Pop;
        work()
    }

    pub(crate) fn poll() -> Result<(), InferError> {
        if ACTIVE.with_borrow(|stack| stack.iter().any(Self::is_cancelled)) {
            return Err(InferError::Cancelled);
        }
        Ok(())
    }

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
            .name("clavilux-infer-cancel".to_owned())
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
/// texts aside, whose lack is told apart) for the device in force, whether a session of it is
/// loaded (of a runtime: whether this process loaded it), and each of its files.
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
    /// Its state for each device, where its files name devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_device: Option<ByDevice>,
}

/// The state of an entry whose files name devices, for each device: of its files of that device
/// and of none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ByDevice {
    pub cpu: State,
    pub gpu: State,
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
        Cancel::poll()?;
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(hex(&hasher.finalize()))
}

/// Compute the registry checksum over the exact bytes copied into the
/// staging file, avoiding a second full pass over a large model.
pub(crate) fn copy_verified(
    source: &Path,
    part: &Path,
    cancel: &Cancel,
    progress: &mut dyn FnMut(u64),
) -> Result<String, InferError> {
    use std::io::Write as _;
    let mut file = std::fs::File::open(source)?;
    let mut output = std::fs::File::create(part)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; HASHED_AT_A_TIME];
    let mut copied = 0_u64;
    loop {
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        output.write_all(&buffer[..read])?;
        hasher.update(&buffer[..read]);
        copied += read as u64;
        progress(copied);
    }
    output.sync_all()?;
    if cancel.is_cancelled() {
        return Err(InferError::Cancelled);
    }
    Ok(hex(&hasher.finalize()))
}

/// Bytes as lowercase hexadecimal digits.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    text
}

/// A file's SHA-256, as it was when its size and time of change (microseconds since 1970) were
/// these: what `<ai>/hashes.json` holds of each file, by its path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Known {
    pub(crate) size: u64,
    pub(crate) modified_us: i64,
    pub(crate) sha256: String,
}

/// The SHA-256 of the files checked, kept while their size and time of change are as they were
/// (the files of models are hundreds of megabytes: hashing one takes a second), and remembered
/// across starts in a memo (`<ai>/hashes.json`, written whole or not at all), so that a start
/// does not hash gigabytes again.
#[derive(Debug, Default)]
pub(crate) struct Checks {
    known: Mutex<BTreeMap<PathBuf, Known>>,
    /// The memo that `known` is read from and written into, where there is one.
    memo: Option<PathBuf>,
}

impl Checks {
    /// The checks that the memo at `memo` remembers (none where it is not there or cannot be
    /// read), remembered there from now on.
    #[cfg(test)]
    pub(crate) fn with_memo(memo: PathBuf) -> Checks {
        Checks::with_memo_moved(memo, None)
    }

    /// The checks of a memo (as `with_memo`), in a folder that was `former` and is now `current`
    /// (`moved`): what it remembers of a file in `former` is of the same file in `current`, as
    /// the data root that an older version named otherwise is renamed (`Paths::former_root`).
    /// The size and the time of change of each are still checked.
    pub(crate) fn with_memo_moved(memo: PathBuf, moved: Option<(&Path, &Path)>) -> Checks {
        let mut known = read_memo(&memo);
        if let Some((former, current)) = moved {
            known = known
                .into_iter()
                .map(|(path, known)| match path.strip_prefix(former) {
                    Ok(rest) => (current.join(rest), known),
                    Err(_) => (path, known),
                })
                .collect();
        }
        Checks {
            known: Mutex::new(known),
            memo: Some(memo),
        }
    }

    /// The SHA-256 of the file at `path`, hashed again only where its size or time of change
    /// is not what it was (or the system does not tell the time).
    pub(crate) fn sha256(&self, path: &Path) -> Result<String, InferError> {
        let metadata = std::fs::metadata(path)?;
        let size = metadata.len();
        let modified_us = modified_us(&metadata);
        let cached = modified_us.and_then(|modified_us| {
            lock(&self.known)
                .get(path)
                .filter(|known| known.size == size && known.modified_us == modified_us)
                .map(|known| known.sha256.clone())
        });
        if let Some(sha256) = cached {
            return Ok(sha256);
        }
        let sha256 = sha256_file(path)?;
        if let Some(modified_us) = modified_us {
            let known = Known {
                size,
                modified_us,
                sha256: sha256.clone(),
            };
            self.remember(path, known);
        }
        Ok(sha256)
    }

    /// Remember that the file at `path`, as it is now, is of `sha256`: a file that was just
    /// hashed as it was written, so that it is not hashed again.
    pub(crate) fn hashed(&self, path: &Path, sha256: &str) {
        let Ok(metadata) = std::fs::metadata(path) else {
            return;
        };
        if let Some(modified_us) = modified_us(&metadata) {
            let known = Known {
                size: metadata.len(),
                modified_us,
                sha256: sha256.to_owned(),
            };
            self.remember(path, known);
        }
    }

    /// Forget what is known of the files under `folder`.
    pub(crate) fn forget_under(&self, folder: &Path) {
        let mut known = lock(&self.known);
        let before = known.len();
        known.retain(|path, _| !path.starts_with(folder));
        if known.len() != before {
            self.write_memo(&known);
        }
    }

    fn remember(&self, path: &Path, known: Known) {
        let mut all = lock(&self.known);
        all.insert(path.to_owned(), known);
        self.write_memo(&all);
    }

    /// Write `known` into the memo, where there is one, while its lock is held (so that two
    /// writes never meet in its part). A memo that cannot be written is let be: it only saves
    /// hashing.
    fn write_memo(&self, known: &BTreeMap<PathBuf, Known>) {
        let Some(memo) = &self.memo else {
            return;
        };
        let written: BTreeMap<String, &Known> = known
            .iter()
            .map(|(path, known)| (path.to_string_lossy().into_owned(), known))
            .collect();
        if let Ok(bytes) = serde_json::to_vec(&written) {
            let _ = crate::paths::write_atomically(memo, &bytes);
        }
    }
}

/// What the memo at `memo` holds, by path; nothing where it is not there or cannot be read.
fn read_memo(memo: &Path) -> BTreeMap<PathBuf, Known> {
    std::fs::read(memo)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<BTreeMap<String, Known>>(&bytes).ok())
        .map(|read| {
            read.into_iter()
                .map(|(path, known)| (PathBuf::from(path), known))
                .collect()
        })
        .unwrap_or_default()
}

/// The time of change of a file, in microseconds since 1970, where the system tells it.
pub(crate) fn modified_us(metadata: &std::fs::Metadata) -> Option<i64> {
    let since = metadata
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?;
    i64::try_from(since.as_micros()).ok()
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

/// The state of an entry for `device` from those of its files (`states`, in the order of its
/// files): of its files that run and that it reads (data, vocabularies, configurations), each
/// required, licence texts aside (an entry of licence texts alone by all of them); of those, the
/// files of `device` and of none, never those of the other device, which may never be fetched.
pub(crate) fn entry_state(entry: &Entry, states: &[State], device: Device) -> State {
    let needed: Vec<State> = entry
        .files
        .iter()
        .zip(states)
        .filter(|(file, _)| !file.is_licence() && file.is_for(device))
        .map(|(_, state)| *state)
        .collect();
    let judged = if needed.is_empty() {
        states
    } else {
        needed.as_slice()
    };
    if judged.contains(&State::Corrupt) {
        State::Corrupt
    } else if judged.iter().all(|state| *state == State::Installed) {
        State::Installed
    } else if judged.iter().all(|state| state.is_present()) {
        State::Imported
    } else if judged.contains(&State::Partial) {
        State::Partial
    } else if entry.pinned_for(device) {
        State::Missing
    } else {
        State::Unpinned
    }
}

/// The key of a session: its model, its file, and the dimensions that it fixes, by name.
pub(crate) type SessionKey = (String, String, Vec<(String, i64)>);

/// The key of the session of `file` of `model` that fixes the dimensions `dims`: those sorted by
/// name, so that the order they are given in does not make another session.
pub(crate) fn key(model: &str, file: &str, dims: &[(&str, i64)]) -> SessionKey {
    let mut fixed: Vec<(String, i64)> = dims
        .iter()
        .map(|&(name, size)| (name.to_owned(), size))
        .collect();
    fixed.sort();
    (model.to_owned(), file.to_owned(), fixed)
}

/// A session kept: the device it was made for, when it was made, and when it was last used.
struct Kept {
    session: SharedSession,
    device: Device,
    made: Instant,
    used: Instant,
}

/// A model with sessions on the graphics card, as the admission of another model sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resident {
    pub(crate) model: String,
    /// The bytes that its sessions are estimated to take on the card.
    pub(crate) vram: u64,
    /// When one of its sessions was last used.
    pub(crate) used: Instant,
    /// Whether one of its sessions is held now, by a run or a stepper: it is not let go.
    pub(crate) busy: bool,
}

/// The sessions made, one per model file and dimensions fixed, kept until they are let go. A
/// run (or a stepper) holds its session while it runs, so that one let go meanwhile ends with
/// that run.
#[derive(Default)]
pub(crate) struct Sessions {
    made: Mutex<BTreeMap<SessionKey, Kept>>,
}

impl Sessions {
    /// The session of `key` and the device it was made for, where one is made; it is used now.
    pub(crate) fn get(&self, key: &SessionKey) -> Option<(SharedSession, Device)> {
        let mut made = lock(&self.made);
        let kept = made.get_mut(key)?;
        kept.used = Instant::now();
        Some((Arc::clone(&kept.session), kept.device))
    }

    /// Keep `session`, made for `device`, as the session of `key`, and answer it; where another
    /// was kept meanwhile, that one, and `session` is let go.
    pub(crate) fn keep(
        &self,
        key: SessionKey,
        session: Session,
        device: Device,
    ) -> (SharedSession, Device) {
        let now = Instant::now();
        let mut made = lock(&self.made);
        let kept = made.entry(key).or_insert_with(|| Kept {
            session: Arc::new(Mutex::new(session)),
            device,
            made: now,
            used: now,
        });
        kept.used = now;
        (Arc::clone(&kept.session), kept.device)
    }

    /// Invalidate only the failed card session, never a newer replacement.
    pub(crate) fn failed(&self, session: &SharedSession, error: &InferError) {
        if matches!(error, InferError::Cancelled) {
            return;
        }
        let text = error.to_string().to_ascii_lowercase();
        let lost = [
            "device removed",
            "device lost",
            "device_removed",
            "device_hung",
            "device_reset",
        ]
        .iter()
        .any(|&term| text.contains(term));
        lock(&self.made).retain(|_, kept| {
            kept.device != Device::Gpu || (!lost && !Arc::ptr_eq(&kept.session, session))
        });
    }

    /// Let go of the sessions of `model`, or of every model.
    pub(crate) fn retry_idle_cpu(&self, model: &str) {
        let mut made = lock(&self.made);
        if made
            .iter()
            .any(|((id, ..), kept)| id == model && Arc::strong_count(&kept.session) > 1)
        {
            return;
        }
        made.retain(|(id, ..), kept| id != model || kept.device != Device::Cpu);
    }

    pub(crate) fn unload(&self, model: Option<&str>) {
        let mut made = lock(&self.made);
        if let Some(model) = model {
            made.retain(|(id, ..), _| id != model);
        } else {
            made.clear();
        }
    }

    /// Let go of the sessions of `model` on the graphics card, those on the processor kept: what
    /// the admission of another model lets go of.
    pub(crate) fn unload_from_card(&self, model: &str) {
        lock(&self.made).retain(|(id, ..), kept| id != model || kept.device != Device::Gpu);
    }

    /// The models that a session is made of.
    pub(crate) fn models(&self) -> BTreeSet<String> {
        lock(&self.made)
            .keys()
            .map(|(model, ..)| model.clone())
            .collect()
    }

    /// The models that a session is made of for `device`.
    pub(crate) fn models_on(&self, device: Device) -> BTreeSet<String> {
        lock(&self.made)
            .iter()
            .filter(|(_, kept)| kept.device == device)
            .map(|((model, ..), _)| model.clone())
            .collect()
    }

    /// The device that the session of `model` made last was made for, where one is kept: where
    /// the admission put the model.
    pub(crate) fn device_of(&self, model: &str) -> Option<Device> {
        lock(&self.made)
            .iter()
            .filter(|((id, ..), _)| id == model)
            .max_by_key(|(_, kept)| kept.made)
            .map(|(_, kept)| kept.device)
    }

    /// The models other than `but` with a session on the graphics card, each with the bytes that
    /// `vram` estimates of it, its latest use, and whether one of its sessions is held now.
    pub(crate) fn on_card(&self, but: &str, vram: impl Fn(&str) -> u64) -> Vec<Resident> {
        let made = lock(&self.made);
        let mut residents: Vec<Resident> = Vec::new();
        for ((model, ..), kept) in &*made {
            if kept.device != Device::Gpu || model == but {
                continue;
            }
            let busy = Arc::strong_count(&kept.session) > 1;
            if let Some(resident) = residents.iter_mut().find(|found| found.model == *model) {
                resident.used = resident.used.max(kept.used);
                resident.busy |= busy;
            } else {
                residents.push(Resident {
                    model: model.clone(),
                    vram: vram(model.as_str()),
                    used: kept.used,
                    busy,
                });
            }
        }
        residents
    }

    /// Let go of the sessions that no one held for `idle` until `now`. A session held now (by a
    /// run or a stepper) is used now, so that its idle time counts from when it is let go of.
    /// The sessions are dropped once the lock is let go of.
    pub(crate) fn let_go_idle(&self, now: Instant, idle: Duration) {
        let mut let_go = Vec::new();
        {
            let mut made = lock(&self.made);
            made.retain(|_, kept| {
                let held = Arc::strong_count(&kept.session) > 1;
                if held {
                    kept.used = now;
                }
                let keep = still_kept(held, kept.used, now, idle);
                if !keep {
                    let_go.push(Arc::clone(&kept.session));
                }
                keep
            });
        }
        drop(let_go);
    }
}

/// Whether a session last used at `used` is kept at `now`: while it is held (by a run or a
/// stepper), or until no one used it for `idle`.
pub(crate) fn still_kept(held: bool, used: Instant, now: Instant, idle: Duration) -> bool {
    held || now.saturating_duration_since(used) < idle
}

/// An error of ONNX Runtime, or of what is made of its answers, as the failure of a run.
pub(crate) trait OrRun<T> {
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

/// The session of the model's file at `path` on `environment`, for `device`, with the
/// dimensions `dims` fixed (each by its name in the file): on the CPU with [`threads`] and every
/// optimisation of the graph; on the GPU with [`CARD_PROVIDER`] ([`card_provider`]), which must
/// start (a failure is an error, so that the caller falls back to the CPU and says why), without
/// memory patterns and with its nodes run one after another, as `DirectML` asks. On macOS
/// `CoreML` keeps what it compiles of the model in the folder `compiled`, where one is given
/// (`crate::compiled`), and reads it from there the next time; elsewhere none is given.
pub(crate) fn make(
    environment: &Environment,
    device: Device,
    path: &Path,
    dims: &[(String, i64)],
    compiled: Option<&Path>,
) -> Result<Session, InferError> {
    let mut builder = Session::builder(environment).or_run()?;
    for (name, size) in dims {
        builder = builder.with_dimension_override(name, *size).or_run()?;
    }
    let mut builder = match device {
        Device::Cpu => builder
            .with_intra_threads(threads())
            .or_run()?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .or_run()?,
        Device::Gpu => builder
            .with_execution_providers([card_provider(compiled)])
            .or_run()?
            .with_memory_pattern(false)
            .or_run()?
            .with_parallel_execution(false)
            .or_run()?,
    };
    builder.commit_from_file(path).or_run()
}

/// What runs the sessions on the graphics card, as the state names it: `DirectML` on Windows,
/// `CoreML` on macOS.
pub const CARD_PROVIDER: &str = if cfg!(target_os = "macos") {
    "CoreML"
} else {
    "DirectML"
};

/// `DirectML` on the adapter that the system prefers for high performance, a graphics card
/// (never a neural processor), which must start: the card whose memory `memory::card` reads.
/// Nothing that it compiles is kept: no folder is given to keep it in.
#[cfg(not(target_os = "macos"))]
fn card_provider(_compiled: Option<&Path>) -> ExecutionProviderDispatch {
    ort::ep::DirectML::default()
        .with_performance_preference(PerformancePreference::HighPerformance)
        .with_device_filter(DeviceFilter::Gpu)
        .build()
        .error_on_failure()
}

/// `CoreML` on the graphics card of the Mac, as an ML program (the format that takes the fp16
/// files of the card), with what the card cannot run left to the processor and never to the
/// neural engine, as `DirectML` is kept to a graphics card; it must start. What it compiles is
/// kept in the folder `compiled`, where one is given, and read from there the next time.
#[cfg(target_os = "macos")]
fn card_provider(compiled: Option<&Path>) -> ExecutionProviderDispatch {
    let provider = ort::ep::CoreML::default()
        .with_model_format(ModelFormat::MLProgram)
        .with_compute_units(ComputeUnits::CPUAndGPU);
    let provider = match compiled.and_then(Path::to_str) {
        Some(folder) => provider.with_model_cache_dir(folder),
        None => provider,
    };
    provider.build().error_on_failure()
}

/// The names that a session gives its inputs and outputs, where they differ from those the
/// registry assumes of `file` (its `inputs` and `outputs`, and the past and present of each
/// entry of its cache, which a stepper binds by name): what to note, since they are bound by
/// position.
pub(crate) fn names_differ(session: &Session, file: &File) -> Option<String> {
    let given = |outlets: &[ort::value::Outlet]| -> Vec<String> {
        outlets
            .iter()
            .map(|outlet| outlet.name().to_owned())
            .collect()
    };
    let assumed = |specs: &[TensorSpec]| -> Vec<String> {
        specs.iter().map(|spec| spec.name.clone()).collect()
    };
    let entries = file
        .cache
        .as_ref()
        .and_then(|cache| crate::decode::expand(cache).ok())
        .unwrap_or_default();
    let uncached = |names: Vec<String>, cached: &dyn Fn(&str) -> bool| -> Vec<String> {
        names
            .into_iter()
            .filter(|name| !cached(name.as_str()))
            .collect()
    };
    let past = |name: &str| entries.iter().any(|entry| entry.past == name);
    let present = |name: &str| entries.iter().any(|entry| entry.present == name);
    let given_inputs = uncached(given(session.inputs()), &past);
    let given_outputs = uncached(given(session.outputs()), &present);
    let (assumed_inputs, assumed_outputs) = (assumed(&file.inputs), assumed(&file.outputs));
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
    tensor_of(input).map(SessionInputValue::from)
}

/// An input as a value of ONNX Runtime, in the processor's memory: what a run takes, and what a
/// stepper binds.
pub(crate) fn tensor_of(input: Input) -> Result<DynValue, InferError> {
    let value = match input {
        Input::F32 { shape, data } => Tensor::from_array((shape, data)).or_run()?.into_dyn(),
        Input::U8 { shape, data } => Tensor::from_array((shape, data)).or_run()?.into_dyn(),
        Input::I64 { shape, data } => Tensor::from_array((shape, data)).or_run()?.into_dyn(),
        Input::I32 { shape, data } => Tensor::from_array((shape, data)).or_run()?.into_dyn(),
        Input::Bool { shape, data } => Tensor::from_array((shape, data)).or_run()?.into_dyn(),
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

/// The types of samples that an output is tried as, after the one declared.
const ELEMENTS: [Element; 5] = [
    Element::F32,
    Element::U8,
    Element::I64,
    Element::I32,
    Element::Bool,
];

/// An output of the runtime copied out, of the type `declared` first (floats where none is),
/// then of the others.
pub(crate) fn copy_out(
    name: &str,
    value: &DynValue,
    declared: Option<Element>,
) -> Result<Output, InferError> {
    let first = declared.unwrap_or(Element::F32);
    let order = std::iter::once(first).chain(ELEMENTS.into_iter().filter(|other| *other != first));
    for element in order {
        if let Some((shape, data)) = extracted(value, element) {
            return Ok(Output {
                name: name.to_owned(),
                shape,
                data,
            });
        }
    }
    Err(InferError::Run(format!(
        "the output {name} is not a tensor of f32, u8, i64, i32 or bool"
    )))
}

/// The dimensions and the samples of `value`, where it is a tensor of `element`.
fn extracted(value: &DynValue, element: Element) -> Option<(Vec<i64>, OutputData)> {
    match element {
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
        Element::I32 => value
            .try_extract_tensor::<i32>()
            .ok()
            .map(|(shape, data)| (shape.to_vec(), OutputData::I32(data.to_vec()))),
        Element::Bool => value
            .try_extract_tensor::<bool>()
            .ok()
            .map(|(shape, data)| (shape.to_vec(), OutputData::Bool(data.to_vec()))),
    }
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
