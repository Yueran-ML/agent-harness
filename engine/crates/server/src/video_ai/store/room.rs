//! The derived cache of a project (video spec §6.1, §6.2): where the series of video AI are kept,
//! the memory cache of the items read from them, the room that the cache keeps to, and the
//! thread that reads ahead of playback.
//!
//! # Where
//!
//! `<project>/cache/ai/`, made a level at a time as the folders of the analyses are
//! (`crate::analysis::cache_path`): a folder that a link or a junction leads out of the project
//! is never followed, and nothing is kept, read or deleted through it. A series lies in
//! `series/<kind>/<key[0..2]>/<key>/` ([`super::series`]). What the cache holds is derived:
//! deleting it loses work, not data.
//!
//! # Room
//!
//! At most [`ROOM`] (64 GiB), and the volume keeps free what the budget of the render cache
//! keeps free (Kept free on the disk, `free_bytes` of `cache.budget`; at first
//! [`clavilux_cache::FREE_BYTES`]) whatever that room, as it is set at the time of each look. Room is made by deleting chunk files of any series but those being
//! written (a series is being written while a [`Series`] of it that was put to is open), the
//! least recently read first, by the time of their last read, which reading sets on the file at
//! most once a minute (a file written was read as it was written). The room is looked at before
//! each chunk is written: a chunk that no deleting would make room for is refused
//! ([`StoreError::Full`]), and no chunk is deleted for it; and while chunks are written, the
//! cache is brought within its room, as far as deleting does it, at most once a minute. Where the
//! volume does not say what is free, nothing is written, and no chunk is deleted for the sake of
//! the volume, as in the render cache.
//!
//! # Memory
//!
//! The items read are kept decoded, at most [`MEMORY`] (1 GiB) of them, the least used let go
//! first. [`Stores::prefetch`] fills it on a thread of its own (`clavilux-video-store`, made at
//! its first ask), so that a draw finds the items of the frames about to be shown in memory and
//! never reads them itself.

#![allow(
    dead_code,
    reason = "the kinds of video AI of the next waves write and read series, and the draw paths \
              prefetch them; in this wave only the engine opens the cache and its RPCs read it"
)]

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, Once, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
    Weak,
};
use std::time::{Duration, Instant, SystemTime};

use clavilux_ai::ranges::Ranges;
use clavilux_cache::Volume;
use serde_json::{json, Value};
use tokio::sync::watch;

use super::series::{
    self, chunk_index, chunk_name, io_error, is_name, read_entry, runs_of, Encoding, Entry, Read,
    Series, SeriesId, SeriesKey, StoreError, Table, MANIFEST,
};
use crate::cache_room::bytes_under;
use crate::log::log;
use crate::volume::SystemVolume;

/// The room of the derived cache of a project: 64 GiB.
pub const ROOM: u64 = 64 << 30;

/// The memory cache of decoded items: 1 GiB, least used first (about 85 made pictures of 1080p,
/// 21 of UHD: what playback reads ahead, §10.1).
pub const MEMORY: u64 = 1 << 30;

/// How often a chunk's time of last read is set, and the cache trimmed while it is written.
const MINUTE: Duration = Duration::from_mins(1);

/// The folder of the caches of a project, in the project.
const CACHE: &str = "cache";

/// The folder of the derived cache, in the folder of the caches.
const AI: &str = "ai";

/// The folder of the series, in the derived cache.
const SERIES: &str = "series";

/// What a file in the making is called after its name.
const PART: &str = "part";

/// The longest manifest that is read.
const LONGEST_MANIFEST: u64 = 1 << 20;

/// The longest chunk file of several items that is kept whole in memory once it is read, so that
/// the items of a chunk read one after another (the probabilities of scenes, the blocks of voice
/// activity) are taken from one reading of its file rather than each from the file.
const KEPT_WHOLE: u64 = 16 << 20;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read_lock(files: &RwLock<()>) -> RwLockReadGuard<'_, ()> {
    files.read().unwrap_or_else(PoisonError::into_inner)
}

fn write_lock(files: &RwLock<()>) -> RwLockWriteGuard<'_, ()> {
    files.write().unwrap_or_else(PoisonError::into_inner)
}

/// What the cache keeps to: its room, what the volume keeps free (0: the volume is not asked;
/// shared with the budget of the render cache, which may set it again at any time), the memory
/// of its decoded items, and what tells how much of the volume is free.
#[derive(Clone)]
pub(crate) struct Limits {
    pub(crate) room: u64,
    pub(crate) keep_free: Arc<AtomicU64>,
    pub(crate) memory: u64,
    pub(crate) volume: Arc<dyn Volume + Send + Sync>,
}

impl Limits {
    /// Those of a project: [`ROOM`], [`clavilux_cache::FREE_BYTES`] of the volume as the system
    /// says it, [`MEMORY`].
    pub(crate) fn of_project() -> Limits {
        Limits {
            room: ROOM,
            keep_free: Arc::new(AtomicU64::new(clavilux_cache::FREE_BYTES)),
            memory: MEMORY,
            volume: Arc::new(SystemVolume),
        }
    }

    /// What the volume keeps free now.
    fn keep_free(&self) -> u64 {
        self.keep_free.load(Ordering::Relaxed)
    }
}

/// What one kind of series takes of the cache: what `video.cache` tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindUse {
    pub kind: String,
    /// The bytes of its files.
    pub bytes: u64,
    /// How many series of it there are.
    pub series: u64,
}

/// The decoded items read, by series and item, the least used let go first.
struct Memory {
    most: u64,
    held: u64,
    clock: u64,
    items: HashMap<(SeriesKey, i64), Remembered>,
    /// The items by the time of their last use.
    order: BTreeMap<u64, (SeriesKey, i64)>,
}

struct Remembered {
    bytes: Arc<Vec<u8>>,
    used: u64,
}

impl Memory {
    fn new(most: u64) -> Memory {
        Memory {
            most,
            held: 0,
            clock: 0,
            items: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    fn get(&mut self, key: (SeriesKey, i64)) -> Option<Arc<Vec<u8>>> {
        self.clock += 1;
        let now = self.clock;
        let found = self.items.get_mut(&key)?;
        self.order.remove(&found.used);
        found.used = now;
        self.order.insert(now, key);
        Some(Arc::clone(&found.bytes))
    }

    fn holds(&self, key: (SeriesKey, i64)) -> bool {
        self.items.contains_key(&key)
    }

    fn put(&mut self, key: (SeriesKey, i64), bytes: &Arc<Vec<u8>>) {
        let size = bytes.len() as u64;
        if size > self.most {
            return;
        }
        self.forget(key);
        self.clock += 1;
        self.items.insert(
            key,
            Remembered {
                bytes: Arc::clone(bytes),
                used: self.clock,
            },
        );
        self.order.insert(self.clock, key);
        self.held += size;
        while self.held > self.most {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some(gone) = self.items.remove(&oldest) {
                self.held = self.held.saturating_sub(gone.bytes.len() as u64);
            }
        }
    }

    fn forget(&mut self, key: (SeriesKey, i64)) {
        if let Some(gone) = self.items.remove(&key) {
            self.order.remove(&gone.used);
            self.held = self.held.saturating_sub(gone.bytes.len() as u64);
        }
    }

    fn forget_series(&mut self, series: SeriesKey) {
        let keys: Vec<(SeriesKey, i64)> = self
            .items
            .keys()
            .filter(|(key, _)| *key == series)
            .copied()
            .collect();
        for key in keys {
            self.forget(key);
        }
    }
}

/// What the cache holds, as last counted and written since, and when it was last trimmed.
#[derive(Default)]
struct Account {
    bytes: Option<u64>,
    trimmed: Option<Instant>,
}

/// A read ahead asked of the reading thread.
struct Ask {
    id: SeriesId,
    chunk: u32,
    encoding: Encoding,
    items: Vec<i64>,
    /// Its number among the asks, so that a newer one of the same series is told from it.
    number: u64,
}

#[derive(Default)]
struct Asks {
    queue: VecDeque<Ask>,
    /// The number of the latest ask of each series.
    latest: HashMap<SeriesKey, u64>,
    next: u64,
    /// Set as the store is let go: the thread ends.
    stop: bool,
}

/// What the reading thread waits on.
pub(super) struct Reading {
    asks: Mutex<Asks>,
    wake: Condvar,
    started: Once,
}

/// What the cache of a project is, shared by the store, its series and its reading thread.
pub(super) struct Inner {
    /// The folder of the project, as it was given.
    project: PathBuf,
    limits: Limits,
    /// `<project>/cache/ai` as the system finds it, once it was found or made.
    root: Mutex<Option<PathBuf>>,
    /// The folders of series that were found or made, by key.
    dirs: Mutex<HashMap<SeriesKey, PathBuf>>,
    /// The tables of the chunk files read or written, by their paths.
    tables: Mutex<HashMap<PathBuf, Arc<Table>>>,
    /// Held to read a chunk file with its table, and taken whole to put another in its place or
    /// to delete one: so that a table and the file it is read with are one.
    files: RwLock<()>,
    /// Held while a chunk file is made of the one before it and put in its place: one writer at
    /// a time, so that no item put is lost to another writer of the same chunk.
    writes: Mutex<()>,
    memory: Mutex<Memory>,
    /// The series being written: by key, how many open series of it were put to.
    writing: Mutex<HashMap<SeriesKey, usize>>,
    /// When each chunk file's time of last read was last set.
    touched: Mutex<HashMap<PathBuf, Instant>>,
    /// The chunk file of several items last read whole, and its bytes: let go as anything is
    /// written or deleted in its place (which is done with `files` taken whole).
    whole: Mutex<Option<(PathBuf, Arc<Vec<u8>>)>>,
    account: Mutex<Account>,
    written: watch::Sender<u64>,
    reading: Arc<Reading>,
}

/// What the table of a chunk file was found to be.
enum Found {
    Nothing,
    Table(Arc<Table>),
    Corrupt(&'static str),
}

/// The derived cache of a project: its folder, its memory cache, its room.
pub struct Stores {
    inner: Arc<Inner>,
    /// The folder of a store of the tests, deleted with it.
    _folder: Option<tempfile::TempDir>,
}

impl fmt::Debug for Stores {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Stores")
            .field("project", &self.inner.project)
            .finish_non_exhaustive()
    }
}

impl Stores {
    /// The derived cache of the project in the folder `project`. It never fails: a folder that
    /// cannot be used keeps nothing, and what is written to it is refused.
    #[must_use]
    pub fn open(project: &Path) -> Stores {
        Stores::made(project.to_path_buf(), None, Limits::of_project())
    }

    /// The derived cache of the project in the folder `project`, as [`Stores::open`] makes it,
    /// keeping free on the volume what `kept_free` says at each look: what the budget of the
    /// render cache keeps free (`crate::cache_room::Folder::kept_free`).
    #[must_use]
    pub fn open_keeping(project: &Path, kept_free: Arc<AtomicU64>) -> Stores {
        let limits = Limits {
            keep_free: kept_free,
            ..Limits::of_project()
        };
        Stores::made(project.to_path_buf(), None, limits)
    }

    /// A cache of the tests': kept in a temporary folder of its own, deleted with it, its volume
    /// not asked.
    #[must_use]
    pub fn in_memory() -> Stores {
        let limits = Limits {
            keep_free: Arc::new(AtomicU64::new(0)),
            ..Limits::of_project()
        };
        match tempfile::tempdir() {
            Ok(folder) => Stores::made(folder.path().to_path_buf(), Some(folder), limits),
            Err(_) => Stores::made(PathBuf::new(), None, limits),
        }
    }

    /// The cache of the project in `project`, keeping to `limits`.
    #[cfg(test)]
    pub(crate) fn with_limits(project: &Path, limits: Limits) -> Stores {
        Stores::made(project.to_path_buf(), None, limits)
    }

    fn made(project: PathBuf, folder: Option<tempfile::TempDir>, limits: Limits) -> Stores {
        let (written, _) = watch::channel(0_u64);
        let memory = Memory::new(limits.memory);
        Stores {
            inner: Arc::new(Inner {
                project,
                limits,
                root: Mutex::new(None),
                dirs: Mutex::new(HashMap::new()),
                tables: Mutex::new(HashMap::new()),
                files: RwLock::new(()),
                writes: Mutex::new(()),
                memory: Mutex::new(memory),
                writing: Mutex::new(HashMap::new()),
                touched: Mutex::new(HashMap::new()),
                whole: Mutex::new(None),
                account: Mutex::new(Account::default()),
                written,
                reading: Arc::new(Reading {
                    asks: Mutex::new(Asks::default()),
                    wake: Condvar::new(),
                    started: Once::new(),
                }),
            }),
            _folder: folder,
        }
    }

    /// What its series share.
    pub(super) fn inner(&self) -> Arc<Inner> {
        Arc::clone(&self.inner)
    }

    /// The bytes of every file of the cache.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.inner.root(false).map_or(0, |root| bytes_under(&root))
    }

    /// Delete least-recently-used chunks (by the time of their last read, kept to a minute) of
    /// any series but those being written, until the cache holds at most [`ROOM`] and the volume
    /// keeps [`clavilux_cache::FREE_BYTES`] free. Where the volume does not say what is free,
    /// only [`ROOM`] is kept to.
    pub fn trim(&self) {
        self.inner.trim(self.inner.limits.room, 0, false);
    }

    /// The cache brought within `room`, as [`Stores::trim`] brings it within [`ROOM`].
    #[cfg(test)]
    pub(crate) fn trim_within(&self, room: u64) {
        self.inner.trim(room, 0, false);
    }

    /// Delete the series of `kind` (all where none), of one media where given (by its identity
    /// digest): the media of a series is read from its manifest. The bytes deleted.
    ///
    /// # Errors
    /// The folder of the series cannot be listed.
    pub fn clear(&self, kind: Option<&str>, media_digest: Option<&str>) -> Result<u64, StoreError> {
        self.clear_available(kind, media_digest)
            .map(|(bytes, _)| bytes)
    }

    pub(crate) fn clear_available(
        &self,
        kind: Option<&str>,
        media: Option<&str>,
    ) -> Result<(u64, usize), StoreError> {
        self.inner.clear(kind, media)
    }

    pub(crate) fn space_failure(&self) -> serde_json::Value {
        let keep = self.inner.limits.keep_free();
        let free = self
            .inner
            .root(false)
            .and_then(|root| self.inner.free_of(&root));
        let reason = match free {
            None if keep > 0 => "unknown",
            Some(bytes) if keep > 0 && bytes < keep => "reserved",
            _ => "limit",
        };
        json!({"reason": reason, "free": free, "keep_free": keep, "room": self.inner.limits.room})
    }

    /// Bumped whenever a chunk is written: the draw paths wait on it to draw provisional frames
    /// again.
    #[must_use]
    pub fn written(&self) -> watch::Receiver<u64> {
        self.inner.written.subscribe()
    }

    /// Read `items` of `series` into the memory cache on the store's own reading thread, the
    /// first first, never waiting: what the monitor reads ahead of playback (§10.1). Items not
    /// held, or in the cache already, are passed over; a newer ask of the same series replaces
    /// one not yet done.
    pub fn prefetch(&self, series: &SeriesId, chunk: u32, encoding: Encoding, items: Vec<i64>) {
        if items.is_empty() || !is_name(series.kind) {
            return;
        }
        let reading = &self.inner.reading;
        {
            let mut asks = lock(&reading.asks);
            asks.next += 1;
            let number = asks.next;
            asks.latest.insert(series.key, number);
            asks.queue.retain(|ask| ask.id.key != series.key);
            asks.queue.push_back(Ask {
                id: series.clone(),
                chunk,
                encoding,
                items,
                number,
            });
        }
        reading.wake.notify_one();
        reading.started.call_once(|| {
            let shared = Arc::clone(reading);
            let inner = Arc::downgrade(&self.inner);
            let spawned = std::thread::Builder::new()
                .name("clavilux-video-store".into())
                .spawn(move || read_ahead(&shared, &inner));
            if let Err(error) = spawned {
                log(
                    "video_cache_reading",
                    &json!({ "message": error.to_string() }),
                );
            }
        });
    }

    /// The items of `series` held in its chunk files, as inclusive runs, without opening it:
    /// what `video.series` answers.
    #[must_use]
    pub fn done_of(&self, series: &SeriesId) -> Ranges {
        runs_of(self.inner.listed(series))
    }

    /// What each kind of series takes of the cache, by the names of the kinds.
    #[must_use]
    pub fn kinds(&self) -> Vec<KindUse> {
        let Some(root) = self.inner.root(false) else {
            return Vec::new();
        };
        let mut dirs = folders(&root.join(SERIES));
        dirs.sort();
        dirs.into_iter()
            .filter_map(|dir| {
                let kind = dir.file_name()?.to_str()?.to_owned();
                let series = folders(&dir)
                    .iter()
                    .map(|prefix| folders(prefix).len() as u64)
                    .sum();
                Some(KindUse {
                    kind,
                    bytes: bytes_under(&dir),
                    series,
                })
            })
            .collect()
    }

    /// Whether the item `item` of `series` is in the memory cache.
    #[cfg(test)]
    pub(crate) fn in_memory_cache(&self, series: &SeriesId, item: i64) -> bool {
        self.inner.is_remembered(series.key, item)
    }
}

impl Drop for Stores {
    fn drop(&mut self) {
        lock(&self.inner.reading.asks).stop = true;
        self.inner.reading.wake.notify_all();
    }
}

/// The reading thread: each ask in turn, the items of each in their order, until a newer ask of
/// the same series comes; it ends as the store is let go.
fn read_ahead(reading: &Reading, inner: &Weak<Inner>) {
    loop {
        let ask = {
            let mut asks = lock(&reading.asks);
            loop {
                if asks.stop {
                    return;
                }
                if let Some(ask) = asks.queue.pop_front() {
                    break ask;
                }
                asks = reading
                    .wake
                    .wait(asks)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Some(cache) = inner.upgrade() else {
            return;
        };
        let (key, number) = (ask.id.key, ask.number);
        let series = Series::of(Arc::clone(&cache), ask.id, ask.chunk, ask.encoding);
        for item in ask.items {
            let current = {
                let asks = lock(&reading.asks);
                !asks.stop && asks.latest.get(&key) == Some(&number)
            };
            if !current {
                break;
            }
            if cache.is_remembered(key, item) {
                continue;
            }
            // What cannot be read is passed over: the draw shows its stand-in.
            let _ = series.get(item);
        }
    }
}

/// Make the folder `dir` where it is not there; whether it is there now.
fn made(dir: &Path) -> bool {
    match fs::create_dir(dir) {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::AlreadyExists,
    }
}

/// Whether `dir` is the folder that it says, with no link or junction on its way.
fn is_itself(dir: &Path) -> bool {
    dir.canonicalize().is_ok_and(|found| found == dir)
}

/// The folders in `dir`, no link or junction followed.
fn folders(dir: &Path) -> Vec<PathBuf> {
    let Ok(listed) = fs::read_dir(dir) else {
        return Vec::new();
    };
    listed
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

/// The files in `dir`, no link followed, each with what the system says of it.
fn files(dir: &Path) -> Vec<(PathBuf, fs::Metadata)> {
    let Ok(listed) = fs::read_dir(dir) else {
        return Vec::new();
    };
    listed
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .collect()
}

/// The name of the file in the making of `path`.
fn part_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(PART);
    PathBuf::from(name)
}

/// A file put in its place whole: written under the name of a file in the making, then given
/// its own, in the place of one that had it.
fn put_file(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let part = part_of(path);
    if let Err(error) = fs::write(&part, bytes) {
        let _ = fs::remove_file(&part);
        return Err(io_error(&part, &error));
    }
    if let Err(error) = fs::rename(&part, path) {
        let _ = fs::remove_file(&part);
        return Err(io_error(path, &error));
    }
    Ok(())
}

/// The manifest of the series of `id` in its folder `dir`, written where it is not there.
fn write_manifest(
    dir: &Path,
    id: &SeriesId,
    chunk: u32,
    encoding: Encoding,
) -> Result<(), StoreError> {
    let path = dir.join(MANIFEST);
    if path.is_file() {
        return Ok(());
    }
    let manifest = json!({
        "kind": id.kind,
        "key": id.key.hex(),
        "chunk": chunk,
        "encoding": encoding.name(),
        "media": id.media,
        "settings": id.settings,
    });
    put_file(&path, manifest.to_string().as_bytes())
}

/// The identity digest of the media of the series in `dir`, as its manifest says.
fn media_of(dir: &Path) -> Option<String> {
    let path = dir.join(MANIFEST);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > LONGEST_MANIFEST {
        return None;
    }
    let manifest: Value = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
    manifest.get("media")?.as_str().map(ToOwned::to_owned)
}

/// A chunk file found by the trimming.
struct Chunk {
    path: PathBuf,
    /// The folder of its series.
    dir: PathBuf,
    key: SeriesKey,
    len: u64,
    /// When it was last read (or written).
    read: SystemTime,
}

/// Every chunk file of the cache in `root`, and the files in the making left there a minute ago
/// or more.
fn walk(root: &Path) -> (Vec<Chunk>, Vec<PathBuf>) {
    let mut chunks = Vec::new();
    let mut parts = Vec::new();
    for kind in folders(&root.join(SERIES)) {
        for prefix in folders(&kind) {
            for dir in folders(&prefix) {
                let Some(key) = dir
                    .file_name()
                    .and_then(OsStr::to_str)
                    .and_then(SeriesKey::parse)
                else {
                    continue;
                };
                for (path, meta) in files(&dir) {
                    let read = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    let named = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
                    if chunk_index(named).is_some() {
                        chunks.push(Chunk {
                            path,
                            dir: dir.clone(),
                            key,
                            len: meta.len(),
                            read,
                        });
                    } else if path.extension().is_some_and(|extension| extension == PART)
                        && read.elapsed().is_ok_and(|age| age >= MINUTE)
                    {
                        parts.push(path);
                    }
                }
            }
        }
    }
    (chunks, parts)
}

impl Inner {
    /// `<project>/cache/ai` as the system finds it, made where `make` and it is not there: none
    /// where it is not there and is not to be made, where it cannot be made, or where a link or
    /// a junction leads it out of the project.
    pub(super) fn root(&self, make: bool) -> Option<PathBuf> {
        if let Some(root) = lock(&self.root).clone() {
            if !make || root.is_dir() {
                return Some(root);
            }
        }
        let mut dir = self.project.canonicalize().ok()?;
        for part in [CACHE, AI] {
            dir.push(part);
            if make && !made(&dir) {
                return None;
            }
            if !is_itself(&dir) {
                return None;
            }
        }
        *lock(&self.root) = Some(dir.clone());
        Some(dir)
    }

    /// The folder of the series of `id`, made where `make`: none where the cache keeps nothing,
    /// or where a link or a junction leads a folder of it elsewhere. Where it is not there and is
    /// not to be made, where it would be.
    pub(super) fn series_dir(&self, id: &SeriesId, make: bool) -> Option<PathBuf> {
        if !make {
            if let Some(dir) = lock(&self.dirs).get(&id.key) {
                return Some(dir.clone());
            }
        }
        let hex = id.key.hex();
        let root = self.root(make)?;
        let mut dir = root;
        let levels = [SERIES, id.kind, &hex[..2], hex.as_str()];
        for (at, part) in levels.iter().enumerate() {
            dir.push(part);
            if make {
                if !made(&dir) {
                    return None;
                }
            } else if !dir.is_dir() {
                for rest in &levels[at + 1..] {
                    dir.push(rest);
                }
                return Some(dir);
            }
            if !is_itself(&dir) {
                return None;
            }
        }
        lock(&self.dirs).insert(id.key, dir.clone());
        Some(dir)
    }

    /// The table of the chunk file at `path`: the one held where the file is of its length, else
    /// read again. To be called with `files` held.
    fn table_at(&self, path: &Path) -> Result<Found, StoreError> {
        let len = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => meta.len(),
            Ok(_) => return Ok(Found::Nothing),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                lock(&self.tables).remove(path);
                return Ok(Found::Nothing);
            }
            Err(error) => return Err(io_error(path, &error)),
        };
        if let Some(table) = lock(&self.tables)
            .get(path)
            .filter(|table| table.len == len)
        {
            return Ok(Found::Table(Arc::clone(table)));
        }
        match series::read_table(path) {
            Ok(Some(table)) => {
                let table = Arc::new(table);
                lock(&self.tables).insert(path.to_path_buf(), Arc::clone(&table));
                Ok(Found::Table(table))
            }
            Ok(None) => Ok(Found::Corrupt("its table is not that of a chunk")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Found::Nothing),
            Err(error) => Err(io_error(path, &error)),
        }
    }

    /// The item `item` of the chunk file at `path`, as it is kept; none where it is not held, or
    /// where the file failed its check (it is then deleted). A file of several items and of at
    /// most [`KEPT_WHOLE`] is read whole once and kept, and its items are taken from it.
    pub(super) fn read_item(&self, path: &Path, item: i64) -> Result<Option<Vec<u8>>, StoreError> {
        let read = {
            let _files = read_lock(&self.files);
            if let Some((table, bytes)) = self.kept_whole(path) {
                match table.find(item) {
                    None => return Ok(None),
                    Some(entry) => entry
                        .of(&bytes)
                        .map_or(Read::Corrupt("an item lies outside it"), |kept| {
                            Read::Item(kept.to_vec())
                        }),
                }
            } else {
                match self.table_at(path)? {
                    Found::Nothing => return Ok(None),
                    Found::Corrupt(why) => Read::Corrupt(why),
                    Found::Table(table) => match table.find(item) {
                        None => return Ok(None),
                        Some(entry) if table.entries.len() > 1 && table.len <= KEPT_WHOLE => {
                            self.read_whole(path, &table, entry)?
                        }
                        Some(entry) => read_entry(path, &table, entry)?,
                    },
                }
            }
        };
        match read {
            Read::Item(kept) => {
                self.touch(path);
                Ok(Some(kept))
            }
            Read::Corrupt(why) => {
                self.drop_corrupt(path, why);
                Ok(None)
            }
            Read::Gone => Ok(None),
        }
    }

    /// The table and the bytes of the chunk file at `path`, where it is the one kept whole and
    /// its table is of as many bytes. To be called with `files` held.
    fn kept_whole(&self, path: &Path) -> Option<(Arc<Table>, Arc<Vec<u8>>)> {
        let bytes = lock(&self.whole)
            .as_ref()
            .filter(|(at, _)| at == path)
            .map(|(_, bytes)| Arc::clone(bytes))?;
        let table = lock(&self.tables).get(path).cloned()?;
        (table.len == bytes.len() as u64).then_some((table, bytes))
    }

    /// The item of `entry` of the chunk file at `path` of the table `table`, the file read whole
    /// (and checked, where it was not since it was read) and kept whole in place of the one kept
    /// before. To be called with `files` held.
    fn read_whole(&self, path: &Path, table: &Table, entry: Entry) -> Result<Read, StoreError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Read::Gone),
            Err(error) => return Err(io_error(path, &error)),
        };
        if bytes.len() as u64 != table.len || (!table.is_checked() && !series::sound(&bytes)) {
            return Ok(Read::Corrupt("it does not hold what its check says"));
        }
        table.set_checked();
        let read = entry
            .of(&bytes)
            .map_or(Read::Corrupt("an item lies outside it"), |kept| {
                Read::Item(kept.to_vec())
            });
        *lock(&self.whole) = Some((path.to_path_buf(), Arc::new(bytes)));
        Ok(read)
    }

    /// The chunk file at `path` no longer kept whole, where it was: something is written or
    /// deleted in its place. To be called with `files` taken whole.
    fn let_whole_go(&self, path: &Path) {
        let mut whole = lock(&self.whole);
        if whole.as_ref().is_some_and(|(at, _)| at == path) {
            *whole = None;
        }
    }

    /// The items that the table of the chunk file at `path` holds; none where there is none.
    pub(super) fn items_at(&self, path: &Path) -> Vec<i64> {
        let found = {
            let _files = read_lock(&self.files);
            self.table_at(path)
        };
        match found {
            Ok(Found::Table(table)) => table.entries.iter().map(|entry| entry.item).collect(),
            Ok(Found::Corrupt(why)) => {
                self.drop_corrupt(path, why);
                Vec::new()
            }
            Ok(Found::Nothing) | Err(_) => Vec::new(),
        }
    }

    /// Whether the table of the chunk file at `path` holds `item`.
    pub(super) fn holds(&self, path: &Path, item: i64) -> bool {
        let found = {
            let _files = read_lock(&self.files);
            self.table_at(path)
        };
        match found {
            Ok(Found::Table(table)) => table.find(item).is_some(),
            Ok(Found::Corrupt(why)) => {
                self.drop_corrupt(path, why);
                false
            }
            Ok(Found::Nothing) | Err(_) => false,
        }
    }

    /// The items that the tables of the chunk files of the series of `id` hold; a file whose
    /// table is not that of a chunk is deleted.
    pub(super) fn listed(&self, id: &SeriesId) -> Vec<i64> {
        let Some(dir) = self.series_dir(id, false) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        let mut corrupt = Vec::new();
        {
            let _files = read_lock(&self.files);
            for (path, _) in files(&dir) {
                let named = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
                if chunk_index(named).is_none() {
                    continue;
                }
                match self.table_at(&path) {
                    Ok(Found::Table(table)) => {
                        items.extend(table.entries.iter().map(|entry| entry.item));
                    }
                    Ok(Found::Corrupt(why)) => corrupt.push((path, why)),
                    Ok(Found::Nothing) | Err(_) => {}
                }
            }
        }
        for (path, why) in corrupt {
            self.drop_corrupt(&path, why);
        }
        items
    }

    /// The items of the whole chunk file at `path`, as they are kept; none where there is no
    /// file, or it is not whole (it is then written over).
    fn chunk_items(&self, path: &Path) -> Result<BTreeMap<i64, Vec<u8>>, StoreError> {
        let _files = read_lock(&self.files);
        match fs::read(path) {
            Ok(bytes) => Ok(series::items_of(&bytes).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(error) => Err(io_error(path, &error)),
        }
    }

    /// The chunk file at `path` deleted and told of, where it still does not hold what it says
    /// once the writers are held (so that none put another in its place meanwhile).
    pub(super) fn drop_corrupt(&self, path: &Path, why: &str) {
        let _one = lock(&self.writes);
        let still = match fs::read(path) {
            Ok(bytes) => series::items_of(&bytes).is_none(),
            Err(_) => false,
        };
        if still {
            self.delete_corrupt(path, why);
        } else {
            lock(&self.tables).remove(path);
        }
    }

    /// The chunk file at `path` deleted and told of, where once the writers are held its item
    /// `item` still does not unpack as `encoding` keeps items, or the file no longer holds what
    /// it says: a file whose check holds but whose item is not what its series keeps.
    pub(super) fn drop_unpacking(&self, path: &Path, item: i64, encoding: Encoding) {
        let _one = lock(&self.writes);
        let still = match fs::read(path) {
            Ok(bytes) => series::items_of(&bytes).is_none_or(|items| {
                items
                    .get(&item)
                    .is_some_and(|kept| encoding.decode(kept.clone()).is_none())
            }),
            Err(_) => false,
        };
        if still {
            self.delete_corrupt(path, "an item of it does not unpack");
        } else {
            lock(&self.tables).remove(path);
        }
    }

    /// The chunk file at `path` deleted and told of; with the writers held.
    fn delete_corrupt(&self, path: &Path, why: &str) {
        let _files = write_lock(&self.files);
        self.let_whole_go(path);
        let len = fs::symlink_metadata(path).map_or(0, |meta| meta.len());
        if fs::remove_file(path).is_ok() {
            self.forget_file(path, len);
            log(
                "video_cache_corrupt",
                &json!({ "path": path.display().to_string(), "why": why }),
            );
        }
    }

    /// What the cache holds of a file deleted forgotten.
    fn forget_file(&self, path: &Path, len: u64) {
        lock(&self.tables).remove(path);
        lock(&self.touched).remove(path);
        let mut account = lock(&self.account);
        account.bytes = account.bytes.map(|bytes| bytes.saturating_sub(len));
    }

    /// The chunk `index` of the series of `id` written: the items `fresh` over those of the
    /// chunk file that is there, put in its place whole, room made for it first.
    pub(super) fn write_chunk(
        &self,
        id: &SeriesId,
        chunk: u32,
        encoding: Encoding,
        index: i64,
        fresh: BTreeMap<i64, Vec<u8>>,
    ) -> Result<(), StoreError> {
        let dir = self.series_dir(id, true).ok_or_else(|| {
            StoreError::Io(format!(
                "the cache of AI cannot be made in {}",
                self.project.display()
            ))
        })?;
        let path = dir.join(chunk_name(index));
        let put: Vec<i64> = fresh.keys().copied().collect();
        let one = lock(&self.writes);
        let mut items = self.chunk_items(&path)?;
        items.extend(fresh);
        let bytes = series::chunk_bytes(&items)?;
        let before = fs::symlink_metadata(&path).map_or(0, |meta| meta.len());
        let len = bytes.len() as u64;
        self.make_room(len.saturating_sub(before))?;
        // Once, by one writer at a time, and only for a chunk that there is room for.
        write_manifest(&dir, id, chunk, encoding)?;
        let part = part_of(&path);
        if let Err(error) = fs::write(&part, &bytes) {
            let _ = fs::remove_file(&part);
            return Err(io_error(&part, &error));
        }
        {
            let _files = write_lock(&self.files);
            self.let_whole_go(&path);
            if let Err(error) = fs::rename(&part, &path) {
                let _ = fs::remove_file(&part);
                return Err(io_error(&path, &error));
            }
            let mut tables = lock(&self.tables);
            match series::table_of_bytes(&bytes) {
                Some(table) => {
                    table.set_checked();
                    tables.insert(path.clone(), Arc::new(table));
                }
                None => {
                    tables.remove(&path);
                }
            }
        }
        drop(one);
        {
            let mut account = lock(&self.account);
            account.bytes = account
                .bytes
                .map(|bytes| bytes.saturating_sub(before).saturating_add(len));
        }
        {
            let mut memory = lock(&self.memory);
            for item in put {
                memory.forget((id.key, item));
            }
        }
        self.written.send_modify(|count| *count += 1);
        let due = lock(&self.account)
            .trimmed
            .is_none_or(|trimmed| trimmed.elapsed() >= MINUTE);
        if due {
            self.trim(self.limits.room, 0, false);
        }
        Ok(())
    }

    /// Room made for `more` bytes to be written, by trimming where the cache would be over its
    /// room or the volume would keep too little free. Where no deleting would make that room, or
    /// the volume does not say what is free, they are refused and no chunk is deleted.
    fn make_room(&self, more: u64) -> Result<(), StoreError> {
        let Some(root) = self.root(true) else {
            return Err(StoreError::Io(format!(
                "the cache of AI cannot be made in {}",
                self.project.display()
            )));
        };
        let bytes = self.counted(&root);
        let free = self.free_of(&root);
        if !self.over(bytes, free, more, self.limits.room) {
            return Ok(());
        }
        if self.trim(self.limits.room, more, true) {
            Ok(())
        } else {
            Err(StoreError::Full)
        }
    }

    /// What the cache in `root` holds: as last counted and written since, else counted now.
    fn counted(&self, root: &Path) -> u64 {
        let mut account = lock(&self.account);
        if let Some(bytes) = account.bytes {
            return bytes;
        }
        let bytes = bytes_under(root);
        account.bytes = Some(bytes);
        bytes
    }

    /// What the volume of `root` has free, where it is asked and says.
    fn free_of(&self, root: &Path) -> Option<u64> {
        if self.limits.keep_free() == 0 {
            return None;
        }
        self.limits.volume.free_bytes(root).ok()
    }

    /// Whether `more` bytes written to a cache that holds `bytes`, on a volume with `free` free,
    /// would take it over `room` or keep too little free.
    fn over(&self, bytes: u64, free: Option<u64>, more: u64, room: u64) -> bool {
        let keep = self.limits.keep_free();
        bytes.saturating_add(more) > room
            || (keep > 0 && free.is_none_or(|free| free < keep.saturating_add(more)))
    }

    /// The cache brought within the room `within` with `more` bytes to be written, as far as
    /// deleting the chunk files of the series not being written does it, the least recently read
    /// first; whether there is that room now.
    ///
    /// `to_write`: the room is for a chunk to be written. No chunk file is then deleted where
    /// deleting all of those would not make that room, or where the volume does not say what is
    /// free. Without it, they are deleted even where that is not enough, and where the volume
    /// does not say what is free, only `within` is kept to.
    fn trim(&self, within: u64, more: u64, to_write: bool) -> bool {
        let Some(root) = self.root(false) else {
            return true;
        };
        let (chunks, parts) = walk(&root);
        for part in parts {
            let _ = fs::remove_file(&part);
        }
        let mut bytes = bytes_under(&root);
        let mut free = self.free_of(&root);
        if !to_write {
            // Where the volume does not say what is free, no chunk is deleted for its sake.
            free = free.or(Some(u64::MAX));
        }
        let writing: HashSet<SeriesKey> = lock(&self.writing).keys().copied().collect();
        let mut chunks: Vec<Chunk> = chunks
            .into_iter()
            .filter(|chunk| !writing.contains(&chunk.key))
            .collect();
        if to_write {
            let most = chunks
                .iter()
                .map(|chunk| chunk.len)
                .fold(0, u64::saturating_add);
            let freed = free.map(|free| free.saturating_add(most));
            if self.over(bytes.saturating_sub(most), freed, more, within) {
                // Deleting them all would not make that room, or the volume does not say what is
                // free: none is deleted.
                chunks.clear();
            }
        }
        chunks.sort_by_key(|chunk| chunk.read);
        let target = if to_write {
            within.saturating_sub(within / 40).max(more)
        } else {
            within
        };
        for chunk in chunks {
            if !self.over(bytes, free, more, target) {
                break;
            }
            if self.delete_chunk(&chunk.path) {
                bytes = bytes.saturating_sub(chunk.len);
                free = free.map(|free| free.saturating_add(chunk.len));
                bytes = bytes.saturating_sub(self.drop_if_empty(&chunk.dir, chunk.key));
            }
        }
        let mut account = lock(&self.account);
        account.bytes = Some(bytes);
        account.trimmed = Some(Instant::now());
        drop(account);
        !self.over(bytes, free, more, within)
    }

    /// The chunk file at `path` deleted; whether it is gone.
    fn delete_chunk(&self, path: &Path) -> bool {
        let _files = write_lock(&self.files);
        self.let_whole_go(path);
        let gone = match fs::remove_file(path) {
            Ok(()) => true,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        };
        if gone {
            lock(&self.tables).remove(path);
            lock(&self.touched).remove(path);
        }
        gone
    }

    /// The folder of a series that no longer has a chunk file deleted, with its manifest, unless
    /// it is being written again; the bytes deleted.
    fn drop_if_empty(&self, dir: &Path, key: SeriesKey) -> u64 {
        let left = files(dir);
        let has_chunks = left.iter().any(|(path, _)| {
            path.file_name()
                .and_then(OsStr::to_str)
                .and_then(chunk_index)
                .is_some()
        });
        if has_chunks || lock(&self.writing).contains_key(&key) {
            return 0;
        }
        let mut deleted = 0;
        for (path, meta) in left {
            if fs::remove_file(&path).is_ok() {
                deleted += meta.len();
            }
        }
        let _ = fs::remove_dir(dir);
        lock(&self.dirs).remove(&key);
        deleted
    }

    /// Every file of the series in `dir` deleted, and its folder; the bytes deleted, and whether
    /// a file could not be.
    fn delete_series(&self, dir: &Path) -> (u64, bool) {
        let key = dir
            .file_name()
            .and_then(OsStr::to_str)
            .and_then(SeriesKey::parse);
        let mut deleted = 0;
        let mut failed = false;
        {
            let _files = write_lock(&self.files);
            for (path, meta) in files(dir) {
                self.let_whole_go(&path);
                if fs::remove_file(&path).is_ok() {
                    deleted += meta.len();
                    lock(&self.tables).remove(&path);
                    lock(&self.touched).remove(&path);
                } else {
                    failed = true;
                }
            }
            let _ = fs::remove_dir(dir);
        }
        if let Some(key) = key {
            lock(&self.dirs).remove(&key);
            lock(&self.memory).forget_series(key);
        }
        let mut account = lock(&self.account);
        account.bytes = account.bytes.map(|bytes| bytes.saturating_sub(deleted));
        (deleted, failed)
    }

    /// The series of `kind` (every kind where none) deleted, of the media whose identity digest
    /// is `media` where given; the bytes deleted.
    fn clear(&self, kind: Option<&str>, media: Option<&str>) -> Result<(u64, usize), StoreError> {
        let Some(root) = self.root(false) else {
            return Ok((0, 0));
        };
        let base = root.join(SERIES);
        let kinds = match kind {
            Some(kind) if is_name(kind) => {
                let dir = base.join(kind);
                if fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
                    vec![dir]
                } else {
                    Vec::new()
                }
            }
            Some(_) => return Ok((0, 0)),
            None => {
                if fs::symlink_metadata(&base).is_ok_and(|meta| !meta.is_dir()) {
                    return Err(StoreError::Io(format!(
                        "{} is not a folder of the cache of AI",
                        base.display()
                    )));
                }
                folders(&base)
            }
        };
        let mut deleted = 0;
        let mut skipped = 0;
        for kind in kinds {
            for prefix in folders(&kind) {
                for dir in folders(&prefix) {
                    if media.is_some_and(|media| media_of(&dir).as_deref() != Some(media)) {
                        continue;
                    }
                    let _one = lock(&self.writes);
                    let writing = lock(&self.writing);
                    if dir
                        .file_name()
                        .and_then(OsStr::to_str)
                        .and_then(SeriesKey::parse)
                        .is_some_and(|key| writing.contains_key(&key))
                    {
                        skipped += 1;
                        continue;
                    }
                    deleted += self.delete_series(&dir).0;
                }
                let _ = fs::remove_dir(&prefix);
            }
        }
        Ok((deleted, skipped))
    }

    /// Every chunk of the series of `id` deleted, and its folder.
    pub(super) fn clear_series(&self, id: &SeriesId) -> Result<(), StoreError> {
        let _one = lock(&self.writes);
        lock(&self.memory).forget_series(id.key);
        let Some(dir) = self.series_dir(id, false) else {
            return Ok(());
        };
        if !dir.is_dir() {
            return Ok(());
        }
        if self.delete_series(&dir).1 {
            return Err(StoreError::Io(format!(
                "a file of {} cannot be deleted",
                dir.display()
            )));
        }
        Ok(())
    }

    /// The decoded item `item` of the series of `key`, where the memory cache holds it.
    pub(super) fn remembered(&self, key: SeriesKey, item: i64) -> Option<Arc<Vec<u8>>> {
        lock(&self.memory).get((key, item))
    }

    /// Whether the memory cache holds the item `item` of the series of `key`.
    pub(super) fn is_remembered(&self, key: SeriesKey, item: i64) -> bool {
        lock(&self.memory).holds((key, item))
    }

    /// The decoded item `item` of the series of `key` kept in the memory cache.
    pub(super) fn remember(&self, key: SeriesKey, item: i64, bytes: &Arc<Vec<u8>>) {
        lock(&self.memory).put((key, item), bytes);
    }

    /// The item `item` of the series of `key` let go of the memory cache: it is put again.
    pub(super) fn forget(&self, key: SeriesKey, item: i64) {
        lock(&self.memory).forget((key, item));
    }

    /// An open series of `key` was put to: room is not made of its chunks until it is let go.
    pub(super) fn begin_writing(&self, key: SeriesKey) {
        *lock(&self.writing).entry(key).or_insert(0) += 1;
    }

    /// An open series of `key` that was put to is let go.
    pub(super) fn end_writing(&self, key: SeriesKey) {
        let mut writing = lock(&self.writing);
        if let Some(count) = writing.get_mut(&key) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                writing.remove(&key);
            }
        }
    }

    /// The chunk file at `path` was read now: its time of last read set, where it was not in the
    /// last minute.
    pub(super) fn touch(&self, path: &Path) {
        let now = Instant::now();
        {
            let mut touched = lock(&self.touched);
            if touched
                .get(path)
                .is_some_and(|at| now.saturating_duration_since(*at) < MINUTE)
            {
                return;
            }
            touched.insert(path.to_path_buf(), now);
        }
        // A time that cannot be set leaves the file as old as it was: it goes first.
        let _ = File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_modified(SystemTime::now()));
    }
}
