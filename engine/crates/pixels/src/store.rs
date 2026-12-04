//! The store of the pixels of a project (photo spec §5.2–5.6).
//!
//! Its files lie in `<project>/pixels`, which is made at the first write:
//!
//! ```text
//! pixels/tiles/<hh>/<hash>.tile       a tile: its canonical bytes deflated
//! pixels/sets/<hh>/<hash>.json        a set: its canonical bytes
//! pixels/analyses/<hh>/<hash>.json    an analysis: its bytes
//! pixels/index/analyses.json          the analysis of each picture key (derived: may be lost)
//! pixels/index/unnamed.json           when the garbage first saw each file unnamed (may be lost)
//! pixels/.part/<random>.part          files being written
//! ```
//!
//! `<hh>` is the first two digits of the hash. A `pixels` folder (or a folder in it) that is a
//! link or a junction is refused, as the Gallery refuses one (`server/src/gallery.rs`,
//! `own_dir`), the more so as the garbage deletes files here. Where `pixels` itself is refused,
//! the store of the project takes no write ([`Store::refusing`]). A file is written into `.part`,
//! synced, renamed into its place and marked read-only; nothing is ever rewritten. A file whose
//! content does not hash to its name is taken for missing, and told of.
//!
//! What a stroke in progress makes is **staged**: kept in memory under provisional digests
//! (`Digest::is_provisional`), answered like anything stored, never written; `persist_set`
//! writes a staged set and its staged tiles under their real digests. Decoded tiles and their
//! pyramids are kept in memory up to [`CACHE_BYTES`] together, sets and analyses up to
//! [`CACHE_COUNT`] each, those used longest ago let go first. Every digest that the store writes,
//! reads or stages is remembered until it is dropped ([`Store::touched`]), with the tiles of each
//! set that it reads, writes or stages, for the garbage, which keeps them ([`Store::collect`]).
//! A digest is remembered before its file is looked at, and the garbage deletes a file only
//! while it holds the lock under which digests are remembered and sees that its digest is not:
//! so a file that is being used is never taken away, whenever the garbage runs.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File};
use std::hash::{BuildHasher, Hash};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::mips::Mips;
use crate::unnamed::{self, Record, Verdict, UNNAMED_FILE};
use crate::{named_in, Digest, PixelsError, Placed, Tile, TileSet};

/// The folder of the pixel store in the folder of a project.
pub const PIXELS_DIR: &str = "pixels";

/// How many bytes of decoded tiles and of their pyramids are kept in memory together: 512 MiB.
pub const CACHE_BYTES: u64 = 512 << 20;

/// How many sets, and how many analyses, are kept in memory.
pub const CACHE_COUNT: u64 = 4096;

/// How many bytes may be staged at once: 1 GiB. A tool whose stroke would stage more commits it
/// at once and goes on with a new stroke (photo spec §5.3); the store itself refuses nothing.
pub const MOST_STAGED: u64 = 1 << 30;

/// The folder of the files being written, in the store's folder.
const PART_DIR: &str = ".part";

/// The folder of the index of analyses, in the store's folder, and its file.
const INDEX_DIR: &str = "index";
const INDEX_FILE: &str = "analyses.json";

/// How many stores this process has opened: the number of each, in its provisional digests.
static STORES: AtomicU64 = AtomicU64::new(0);

/// How many files this process has begun to write: in the names of the files being written.
static PARTS: AtomicU64 = AtomicU64::new(0);

/// What a file of the store is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Tile,
    Set,
    Analysis,
}

impl Kind {
    /// Its folder in the store's folder.
    const fn folder(self) -> &'static str {
        match self {
            Kind::Tile => "tiles",
            Kind::Set => "sets",
            Kind::Analysis => "analyses",
        }
    }

    /// What the name of its file ends in.
    const fn extension(self) -> &'static str {
        match self {
            Kind::Tile => "tile",
            Kind::Set | Kind::Analysis => "json",
        }
    }

    /// Its name, as the log tells it.
    const fn name(self) -> &'static str {
        match self {
            Kind::Tile => "tile",
            Kind::Set => "set",
            Kind::Analysis => "analysis",
        }
    }
}

/// What the garbage deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Collected {
    /// How many files.
    pub files: u64,
    /// How many bytes they held.
    pub bytes: u64,
    /// How many files that nothing names stay until they have been unnamed for 30 days
    /// ([`crate::UNNAMED_FOR`]).
    pub waiting: u64,
}

/// What a collection finds of the files of the store that nothing names, before it deletes any.
struct Sweep<'a> {
    /// What is kept: named, touched, or followed from either.
    kept: &'a HashSet<Digest>,
    /// When the engine started: a file written since is of this session.
    before: SystemTime,
    /// The clock now, in seconds since 1970.
    now: u64,
    /// The record as it was read.
    record: &'a Record,
    /// The record as it is written next: each file that nothing names and that stays.
    next: Record,
    /// The files whose time has come.
    due: Vec<(Kind, Digest, PathBuf)>,
}

/// What the store tells the log of the engine through: an event and its fields, as
/// `server/src/log.rs` (`log`) takes them.
pub type Log = fn(&str, &serde_json::Value);

/// What is kept of tiles in memory, by what: a decoded tile by its digest; a pyramid by the
/// tile's digest, the extent of its set inside the tile and the set's fill.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Held {
    Tile(Digest),
    Mips(Digest, (u32, u32), u8),
}

/// A decoded tile or a pyramid kept in memory.
#[derive(Clone)]
enum Kept {
    Tile(Arc<Tile>),
    Mips(Arc<Mips>),
}

/// A value kept in memory: what it costs of the budget, and when it was last used.
struct Entry<V> {
    value: V,
    cost: u64,
    used: u64,
}

/// Values kept in memory up to a budget, those used longest ago let go first; one that costs
/// more than the budget alone is kept alone.
struct Lru<K, V> {
    entries: HashMap<K, Entry<V>>,
    /// The keys by when they were last used.
    order: BTreeMap<u64, K>,
    cost: u64,
    budget: u64,
    clock: u64,
}

impl<K: Copy + Eq + Hash, V: Clone> Lru<K, V> {
    fn new(budget: u64) -> Self {
        Lru {
            entries: HashMap::new(),
            order: BTreeMap::new(),
            cost: 0,
            budget,
            clock: 0,
        }
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// The value of `key`, used now.
    fn get(&mut self, key: &K) -> Option<V> {
        let now = self.tick();
        let entry = self.entries.get_mut(key)?;
        self.order.remove(&entry.used);
        entry.used = now;
        self.order.insert(now, *key);
        Some(entry.value.clone())
    }

    /// `value` kept as that of `key`, and those used longest ago let go while the budget is
    /// passed.
    fn insert(&mut self, key: K, value: V, cost: u64) {
        self.remove(&key);
        let now = self.tick();
        self.entries.insert(
            key,
            Entry {
                value,
                cost,
                used: now,
            },
        );
        self.order.insert(now, key);
        self.cost += cost;
        while self.cost > self.budget {
            let Some((&used, &oldest)) = self.order.first_key_value() else {
                break;
            };
            if used == now {
                break;
            }
            self.remove(&oldest);
        }
    }

    fn remove(&mut self, key: &K) {
        if let Some(entry) = self.entries.remove(key) {
            self.order.remove(&entry.used);
            self.cost -= entry.cost;
        }
    }
}

/// What a store holds in memory.
struct State {
    staged_tiles: HashMap<Digest, Arc<Tile>>,
    staged_sets: HashMap<Digest, Arc<TileSet>>,
    /// How many bytes are staged.
    staged_bytes: u64,
    /// The count of the last provisional digest given.
    given: u64,
    /// Every digest written, read or staged since the store was opened.
    touched: HashSet<Digest>,
    /// The sets whose tiles are in `touched` already.
    followed: HashSet<Digest>,
    pictures: Lru<Held, Kept>,
    sets: Lru<Digest, Arc<TileSet>>,
    analyses: Lru<Digest, Arc<Vec<u8>>>,
    /// The folders that were checked to be the store's own, not links.
    checked: HashSet<PathBuf>,
}

impl State {
    /// The tile `digest`, staged or decoded already.
    fn tile(&mut self, digest: &Digest) -> Option<Arc<Tile>> {
        if let Some(tile) = self.staged_tiles.get(digest) {
            return Some(Arc::clone(tile));
        }
        match self.pictures.get(&Held::Tile(*digest)) {
            Some(Kept::Tile(tile)) => Some(tile),
            Some(Kept::Mips(_)) | None => None,
        }
    }

    /// The set `digest`, staged or read already.
    fn set(&mut self, digest: &Digest) -> Option<Arc<TileSet>> {
        if let Some(set) = self.staged_sets.get(digest) {
            return Some(Arc::clone(set));
        }
        self.sets.get(digest)
    }

    /// `set`, whose digest is `digest`, remembered as touched with its tiles (those of each set
    /// once), so that the garbage keeps its tiles as long as it keeps it.
    fn touch_set(&mut self, digest: &Digest, set: &TileSet) {
        self.touched.insert(*digest);
        if self.followed.insert(*digest) {
            self.touched.extend(set.tiles.iter().map(|placed| placed.2));
        }
    }
}

/// The files of a store in memory, by their kind and digest, as they would be on the disk.
type Files = HashMap<(Kind, Digest), Arc<Vec<u8>>>;

/// The pixel store of a project: one per engine (photo spec §5.4).
pub struct Store {
    /// `<project>/pixels`; none of a store in memory, whose files are in `memory`, nor of one
    /// that refuses, which has no files.
    root: Option<PathBuf>,
    memory: Mutex<Files>,
    /// Why nothing is written into it, of a store that refuses ([`Store::refusing`]).
    refused: Option<String>,
    state: Mutex<State>,
    /// The index of analyses, read at its first use.
    index: Mutex<Option<BTreeMap<String, Digest>>>,
    /// Its number among the stores of the process, in its provisional digests.
    number: u64,
    log: Option<Log>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("root", &self.root)
            .field("number", &self.number)
            .finish_non_exhaustive()
    }
}

/// The error of a link, a junction or a file where a folder of the project's own has to be.
fn linked(dir: &Path) -> PixelsError {
    PixelsError::Io(io::Error::other(format!(
        "{} is a link, a junction or a file, not a folder of the project's own",
        dir.display()
    )))
}

/// The file of `digest` of `kind` in the store's folder `root`.
fn file_of(root: &Path, kind: Kind, digest: &Digest) -> PathBuf {
    let hex = digest.hex();
    root.join(kind.folder())
        .join(&hex[..2])
        .join(format!("{hex}.{}", kind.extension()))
}

/// The digest that the name of a file of `kind` says; none of a name of anything else.
fn named(path: &Path, kind: Kind) -> Option<Digest> {
    if path.extension()? != OsStr::new(kind.extension()) {
        return None;
    }
    Digest::parse(path.file_stem()?.to_str()?)
}

/// Whether the file at `path` holds what `digest` of `kind` names.
fn sound(kind: Kind, digest: &Digest, path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    match kind {
        Kind::Tile => Tile::decode(&bytes).is_ok_and(|tile| tile.digest() == *digest),
        Kind::Set | Kind::Analysis => Digest::of(&bytes) == *digest,
    }
}

/// A name for a file being written that no other has.
fn part_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let count = PARTS.fetch_add(1, Ordering::Relaxed);
    format!("{}-{nanos}-{count}.part", std::process::id())
}

/// The file at `path` marked read-only.
fn mark_read_only(path: &Path) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions)
}

/// The read-only mark of the file at `path` cleared, so that it can be deleted or replaced: on
/// Windows a read-only file can be neither; elsewhere the mark of a file stops neither, and is
/// left.
#[allow(
    clippy::permissions_set_readonly_false,
    reason = "on Windows only, where it clears the read-only attribute and nothing else"
)]
fn unmark(path: &Path) -> io::Result<()> {
    if cfg!(windows) {
        let mut permissions = fs::metadata(path)?.permissions();
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

/// Whether the file of `digest` of `kind` is in the store in `root` (a plain file; its content is
/// not looked at).
///
/// # Errors
/// [`PixelsError::Io`]: it cannot be looked at for another reason than that it is not there, so
/// that the garbage deletes nothing on a look that failed.
fn present(root: &Path, kind: Kind, digest: &Digest) -> Result<bool, PixelsError> {
    match fs::symlink_metadata(file_of(root, kind, digest)) {
        Ok(meta) => Ok(meta.is_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Whether `path` is a folder of its own, not a link or a junction.
fn is_own_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.is_symlink())
}

/// The file at `path` deleted where it is a plain file last written before `before`; how many
/// bytes it held.
fn deleted_if_older(path: &Path, before: SystemTime) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.is_symlink() {
        return None;
    }
    if !meta.modified().is_ok_and(|modified| modified < before) {
        return None;
    }
    let _ = unmark(path);
    fs::remove_file(path).ok().map(|()| meta.len())
}

/// The files being written that were left in `dir` from before `before` deleted.
fn sweep_parts(
    dir: &Path,
    before: SystemTime,
    collected: &mut Collected,
) -> Result<(), PixelsError> {
    if !is_own_dir(dir) {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension() != Some(OsStr::new("part")) {
            continue;
        }
        if let Some(bytes) = deleted_if_older(&path, before) {
            collected.files += 1;
            collected.bytes += bytes;
        }
    }
    Ok(())
}

/// What a set takes of the staged memory, beside its tiles.
fn set_cost(set: &TileSet) -> u64 {
    (set.tiles.len() * std::mem::size_of::<Placed>()) as u64 + 64
}

impl Store {
    /// The store of the project in `project`: its files in `<project>/pixels`, which is made at
    /// the first write.
    ///
    /// # Errors
    /// [`PixelsError::Io`]: `<project>/pixels` is there and is a link or a junction, or is not
    /// a folder, or cannot be looked at.
    pub fn open(project: &Path) -> Result<Store, PixelsError> {
        let root = project.join(PIXELS_DIR);
        match fs::symlink_metadata(&root) {
            Ok(meta) if meta.is_dir() && !meta.is_symlink() => {}
            Ok(_) => return Err(linked(&root)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(PixelsError::Io(error)),
        }
        Ok(Store::made(Some(root)))
    }

    /// A store whose files are kept in memory, not on the disk: for tests.
    #[must_use]
    pub fn in_memory() -> Store {
        Store::made(None)
    }

    /// The store of a project whose `pixels` cannot be used, `why` being what [`Store::open`]
    /// failed with. It has no folder and no files: all is missing but what is staged, which is
    /// kept in memory as any store keeps it, and every write fails with `why`, so that nothing is
    /// named that is not on the disk.
    #[must_use]
    pub fn refusing(why: &PixelsError) -> Store {
        let why = match why {
            // Without the words of `PixelsError::Io`, which each write that fails says again.
            PixelsError::Io(error) => error.to_string(),
            other => other.to_string(),
        };
        Store {
            refused: Some(why),
            ..Store::made(None)
        }
    }

    fn made(root: Option<PathBuf>) -> Store {
        Store {
            root,
            memory: Mutex::new(HashMap::new()),
            refused: None,
            state: Mutex::new(State {
                staged_tiles: HashMap::new(),
                staged_sets: HashMap::new(),
                staged_bytes: 0,
                given: 0,
                touched: HashSet::new(),
                followed: HashSet::new(),
                pictures: Lru::new(CACHE_BYTES),
                sets: Lru::new(CACHE_COUNT),
                analyses: Lru::new(CACHE_COUNT),
                checked: HashSet::new(),
            }),
            index: Mutex::new(None),
            number: STORES.fetch_add(1, Ordering::Relaxed) + 1,
            log: None,
        }
    }

    /// It telling the log through `log` (by default each line is written to stderr).
    #[must_use]
    pub fn with_log(mut self, log: Log) -> Store {
        self.log = Some(log);
        self
    }

    /// Its folder, `<project>/pixels`; none of a store in memory, nor of one that refuses.
    #[must_use]
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Where the file of `digest` of `kind` is, whether or not it is there; none of a store of
    /// no folder.
    #[must_use]
    pub fn path_of(&self, kind: Kind, digest: &Digest) -> Option<PathBuf> {
        self.root.as_deref().map(|root| file_of(root, kind, digest))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn memory(&self) -> MutexGuard<'_, Files> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `event` told to the log with `fields`.
    fn told(&self, event: &str, fields: &serde_json::Value) {
        if let Some(log) = self.log {
            log(event, fields);
            return;
        }
        let mut line = serde_json::Map::new();
        line.insert("event".to_owned(), event.into());
        if let Some(fields) = fields.as_object() {
            line.extend(fields.clone());
        }
        eprintln!("{}", serde_json::Value::Object(line));
    }

    /// The file of `digest` of `kind` that does not hash to its name: told of, and missing.
    fn unsound(&self, kind: Kind, digest: &Digest) -> PixelsError {
        let path = self.path_of(kind, digest);
        self.told(
            "pixels_unsound",
            &json!({
                "kind": kind.name(),
                "hash": digest.hex(),
                "path": path.map(|path| path.to_string_lossy().into_owned()),
                "message": "the file does not hash to its name and is taken for missing",
            }),
        );
        PixelsError::Missing(*digest)
    }

    /// The file of `digest` of `kind` that hashes to its name and is not what its kind is:
    /// told of, and broken.
    fn broken(&self, kind: Kind, digest: &Digest, what: &str) -> PixelsError {
        let message = format!("the {} {digest} {what}", kind.name());
        self.told(
            "pixels_broken",
            &json!({"kind": kind.name(), "hash": digest.hex(), "message": message}),
        );
        PixelsError::Corrupt(message)
    }

    /// `digest` remembered as touched in this session: before its file is looked at, so that
    /// the garbage cannot take the file away between the look and its use.
    fn touch(&self, digest: &Digest) {
        self.state().touched.insert(*digest);
    }

    /// Whether the file of `digest` of `kind` is there (its content is not looked at).
    fn on_disk(&self, kind: Kind, digest: &Digest) -> bool {
        match &self.root {
            Some(root) => file_of(root, kind, digest).is_file(),
            None => self.memory().contains_key(&(kind, *digest)),
        }
    }

    /// That the store takes writes: all but one that refuses do ([`Store::refusing`]).
    ///
    /// # Errors
    /// [`PixelsError::Io`], saying why it refuses.
    pub fn takes_writes(&self) -> Result<(), PixelsError> {
        if let Some(why) = &self.refused {
            return Err(PixelsError::Io(io::Error::other(why.clone())));
        }
        Ok(())
    }

    /// `dir` made where it is not there, and checked to be a folder of the store's own.
    fn own(&self, dir: &Path) -> Result<(), PixelsError> {
        if self.state().checked.contains(dir) {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        if !is_own_dir(dir) {
            return Err(linked(dir));
        }
        self.state().checked.insert(dir.to_path_buf());
        Ok(())
    }

    /// `bytes` written whole to `path`: into a file of `.part`, synced, renamed into its place.
    fn put_whole(&self, root: &Path, path: &Path, bytes: &[u8]) -> Result<(), PixelsError> {
        let parts = root.join(PART_DIR);
        self.own(&parts)?;
        let part = parts.join(part_name());
        let written = File::create(&part).and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        });
        if let Err(error) = written {
            let _ = fs::remove_file(&part);
            return Err(error.into());
        }
        if let Err(error) = fs::rename(&part, path) {
            let _ = fs::remove_file(&part);
            return Err(error.into());
        }
        Ok(())
    }

    /// The file of `digest` of `kind` put in its place, of the bytes that `bytes` makes, where
    /// it is not there already holding them (taken as it is where `trusted`: what was read or
    /// written in this session).
    fn write_file(
        &self,
        kind: Kind,
        digest: &Digest,
        trusted: bool,
        bytes: impl FnOnce() -> Vec<u8>,
    ) -> Result<(), PixelsError> {
        self.takes_writes()?;
        let Some(root) = &self.root else {
            self.memory()
                .entry((kind, *digest))
                .or_insert_with(|| Arc::new(bytes()));
            return Ok(());
        };
        let path = file_of(root, kind, digest);
        if path.is_file() && (trusted || sound(kind, digest, &path)) {
            return Ok(());
        }
        self.own(root)?;
        let folder = root.join(kind.folder());
        self.own(&folder)?;
        self.own(&folder.join(&digest.hex()[..2]))?;
        if path.is_file() {
            // A file of the name that does not hold what the name says, replaced.
            let _ = unmark(&path);
        }
        if let Err(error) = self.put_whole(root, &path, &bytes()) {
            // Another may have put the same file there meanwhile.
            if path.is_file() && sound(kind, digest, &path) {
                return Ok(());
            }
            return Err(error);
        }
        let _ = mark_read_only(&path);
        Ok(())
    }

    /// What the file of `digest` of `kind` holds.
    fn read_file(&self, kind: Kind, digest: &Digest) -> Result<Arc<Vec<u8>>, PixelsError> {
        let Some(root) = &self.root else {
            return self
                .memory()
                .get(&(kind, *digest))
                .cloned()
                .ok_or(PixelsError::Missing(*digest));
        };
        match fs::read(file_of(root, kind, digest)) {
            Ok(bytes) => Ok(Arc::new(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(PixelsError::Missing(*digest))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Whether `digest` of `kind` is staged, kept in memory or stored (the content of its file
    /// is checked when it is read, not here). The digest is touched whether or not it is there:
    /// what is asked for is about to be named.
    #[must_use]
    pub fn has(&self, kind: Kind, digest: &Digest) -> bool {
        let known = {
            let mut state = self.state();
            state.touched.insert(*digest);
            match kind {
                Kind::Tile => {
                    state.staged_tiles.contains_key(digest)
                        || state.pictures.contains(&Held::Tile(*digest))
                }
                Kind::Set => state.staged_sets.contains_key(digest) || state.sets.contains(digest),
                Kind::Analysis => state.analyses.contains(digest),
            }
        };
        known || self.on_disk(kind, digest)
    }

    /// `tile` stored: its file written where it is not there; its digest.
    ///
    /// # Errors
    /// [`PixelsError::Io`]: the file cannot be written, or a folder of the store is a link.
    pub fn put_tile(&self, tile: &Tile) -> Result<Digest, PixelsError> {
        let digest = tile.digest();
        let cached = {
            let mut state = self.state();
            state.touched.insert(digest);
            state.pictures.contains(&Held::Tile(digest))
        };
        self.write_file(Kind::Tile, &digest, cached, || tile.encode())?;
        if !cached {
            let cost = tile.bytes().len() as u64;
            self.state().pictures.insert(
                Held::Tile(digest),
                Kept::Tile(Arc::new(tile.clone())),
                cost,
            );
        }
        Ok(digest)
    }

    /// The tile `digest`: staged, kept in memory, or read from its file.
    ///
    /// # Errors
    /// [`PixelsError::Missing`]: there is no such tile, or its file does not hash to its name
    /// (told of); [`PixelsError::Io`]: its file cannot be read.
    pub fn tile(&self, digest: &Digest) -> Result<Arc<Tile>, PixelsError> {
        let found = {
            let mut state = self.state();
            state.touched.insert(*digest);
            state.tile(digest)
        };
        if let Some(tile) = found {
            return Ok(tile);
        }
        let bytes = self.read_file(Kind::Tile, digest)?;
        let tile = match Tile::decode(&bytes) {
            Ok(tile) if tile.digest() == *digest => Arc::new(tile),
            Ok(_) | Err(_) => return Err(self.unsound(Kind::Tile, digest)),
        };
        let cost = tile.bytes().len() as u64;
        self.state()
            .pictures
            .insert(Held::Tile(*digest), Kept::Tile(Arc::clone(&tile)), cost);
        Ok(tile)
    }

    /// The file of the tile `digest` made sure of: there, or written again from the tile kept
    /// in memory where it was deleted meanwhile.
    fn tile_on_disk(&self, digest: &Digest) -> Result<(), PixelsError> {
        self.touch(digest);
        if self.on_disk(Kind::Tile, digest) {
            return Ok(());
        }
        let kept = {
            let mut state = self.state();
            match state.pictures.get(&Held::Tile(*digest)) {
                Some(Kept::Tile(tile)) => Some(tile),
                Some(Kept::Mips(_)) | None => None,
            }
        };
        let tile = kept.ok_or(PixelsError::Missing(*digest))?;
        self.write_file(Kind::Tile, digest, false, || tile.encode())
    }

    /// `set` stored: checked, each of its tiles on the disk (none staged), its file written
    /// where it is not there; its digest.
    ///
    /// # Errors
    /// [`PixelsError::Format`]: the set fails its check, or names a staged tile (a staged set
    /// is stored by [`Store::persist_set`]); [`PixelsError::Missing`]: a tile of it is not
    /// stored; [`PixelsError::Io`]: a file cannot be written.
    pub fn put_set(&self, set: &TileSet) -> Result<Digest, PixelsError> {
        set.check()?;
        // First, so that a store that refuses says why, not that it has none of the tiles.
        self.takes_writes()?;
        for placed in &set.tiles {
            if placed.2.is_provisional() {
                return Err(PixelsError::Format(format!(
                    "a set that names the staged tile {} is stored by persist_set",
                    placed.2
                )));
            }
            self.tile_on_disk(&placed.2)?;
        }
        let bytes = set.canonical();
        let digest = Digest::of(&bytes);
        let cached = {
            let mut state = self.state();
            state.touch_set(&digest, set);
            state.sets.contains(&digest)
        };
        self.write_file(Kind::Set, &digest, cached, || bytes)?;
        if !cached {
            self.state().sets.insert(digest, Arc::new(set.clone()), 1);
        }
        Ok(digest)
    }

    /// The set `digest`: staged, kept in memory, or read from its file.
    ///
    /// # Errors
    /// [`PixelsError::Missing`]: there is no such set, or its file does not hash to its name
    /// (told of); [`PixelsError::Corrupt`]: its file hashes to its name and is not the
    /// canonical JSON of a set that passes its check (told of); [`PixelsError::Io`]: its file
    /// cannot be read.
    pub fn set(&self, digest: &Digest) -> Result<Arc<TileSet>, PixelsError> {
        let found = {
            let mut state = self.state();
            state.touched.insert(*digest);
            let found = state.set(digest);
            if let Some(set) = &found {
                state.touch_set(digest, set);
            }
            found
        };
        if let Some(set) = found {
            return Ok(set);
        }
        let bytes = self.read_file(Kind::Set, digest)?;
        if Digest::of(&bytes) != *digest {
            return Err(self.unsound(Kind::Set, digest));
        }
        let set: TileSet = serde_json::from_slice(&bytes)
            .map_err(|error| self.broken(Kind::Set, digest, &format!("is no set: {error}")))?;
        if let Err(error) = set.check() {
            return Err(self.broken(Kind::Set, digest, &error.to_string()));
        }
        if set.canonical() != *bytes {
            return Err(self.broken(Kind::Set, digest, "is not written canonically"));
        }
        let set = Arc::new(set);
        let mut state = self.state();
        state.touch_set(digest, &set);
        state.sets.insert(*digest, Arc::clone(&set), 1);
        Ok(set)
    }

    /// An analysis stored (`json`: the compact JSON of a `photo_analysis::Analysis`): its file
    /// written where it is not there; its digest, the SHA-256 of the bytes.
    ///
    /// # Errors
    /// [`PixelsError::Format`]: the bytes are not JSON; [`PixelsError::Io`]: the file cannot
    /// be written.
    pub fn put_analysis(&self, json: &[u8]) -> Result<Digest, PixelsError> {
        if let Err(error) = serde_json::from_slice::<serde_json::Value>(json) {
            return Err(PixelsError::Format(format!("an analysis is JSON: {error}")));
        }
        let digest = Digest::of(json);
        let cached = {
            let mut state = self.state();
            state.touched.insert(digest);
            state.analyses.contains(&digest)
        };
        self.write_file(Kind::Analysis, &digest, cached, || json.to_vec())?;
        if !cached {
            self.state()
                .analyses
                .insert(digest, Arc::new(json.to_vec()), 1);
        }
        Ok(digest)
    }

    /// The bytes of the analysis `digest`: kept in memory, or read from its file.
    ///
    /// # Errors
    /// [`PixelsError::Missing`]: there is no such analysis, or its file does not hash to its
    /// name (told of); [`PixelsError::Io`]: its file cannot be read.
    pub fn analysis(&self, digest: &Digest) -> Result<Arc<Vec<u8>>, PixelsError> {
        let found = {
            let mut state = self.state();
            state.touched.insert(*digest);
            state.analyses.get(digest)
        };
        if let Some(analysis) = found {
            return Ok(analysis);
        }
        let bytes = self.read_file(Kind::Analysis, digest)?;
        if Digest::of(&bytes) != *digest {
            return Err(self.unsound(Kind::Analysis, digest));
        }
        self.state().analyses.insert(*digest, Arc::clone(&bytes), 1);
        Ok(bytes)
    }

    /// `tile` staged: kept in memory under a provisional digest, which it returns.
    #[must_use]
    pub fn stage_tile(&self, tile: Tile) -> Digest {
        let mut state = self.state();
        state.given += 1;
        let digest = Digest::provisional(self.number, state.given);
        state.staged_bytes += tile.bytes().len() as u64;
        state.staged_tiles.insert(digest, Arc::new(tile));
        state.touched.insert(digest);
        digest
    }

    /// `set` staged: kept in memory under a provisional digest, which it returns. Its tiles may
    /// be staged or stored (those stored are touched with it).
    #[must_use]
    pub fn stage_set(&self, set: TileSet) -> Digest {
        let mut state = self.state();
        state.given += 1;
        let digest = Digest::provisional(self.number, state.given);
        state.staged_bytes += set_cost(&set);
        state.touch_set(&digest, &set);
        state.staged_sets.insert(digest, Arc::new(set));
        digest
    }

    /// The set `digest` stored: of a staged set, its staged tiles stored under their real
    /// digests, the set with those written, and its real digest returned (what it staged stays
    /// staged until [`Store::unstage`]); of a set stored already, its digest.
    ///
    /// # Errors
    /// [`PixelsError::Missing`]: the set, or a tile of it, is neither staged nor stored;
    /// [`PixelsError::Format`]: the set fails its check; [`PixelsError::Io`]: a file cannot be
    /// written.
    pub fn persist_set(&self, digest: &Digest) -> Result<Digest, PixelsError> {
        if !digest.is_provisional() {
            return if self.has(Kind::Set, digest) {
                Ok(*digest)
            } else {
                Err(PixelsError::Missing(*digest))
            };
        }
        let staged = self.state().staged_sets.get(digest).cloned();
        let set = staged.ok_or(PixelsError::Missing(*digest))?;
        let mut tiles = Vec::with_capacity(set.tiles.len());
        for &Placed(column, row, tile) in &set.tiles {
            let stored = if tile.is_provisional() {
                let staged = self.state().staged_tiles.get(&tile).cloned();
                let staged = staged.ok_or(PixelsError::Missing(tile))?;
                self.put_tile(&staged)?
            } else {
                tile
            };
            tiles.push(Placed(column, row, stored));
        }
        self.put_set(&TileSet {
            format: set.format,
            width: set.width,
            height: set.height,
            cell: set.cell,
            fill: set.fill,
            tiles,
        })
    }

    /// What `digests` name let go of, of what is staged (a set's tiles are let go only where
    /// they are named too).
    pub fn unstage(&self, digests: &[Digest]) {
        let mut state = self.state();
        for digest in digests {
            if let Some(tile) = state.staged_tiles.remove(digest) {
                let bytes = tile.bytes().len() as u64;
                state.staged_bytes = state.staged_bytes.saturating_sub(bytes);
            }
            if let Some(set) = state.staged_sets.remove(digest) {
                let bytes = set_cost(&set);
                state.staged_bytes = state.staged_bytes.saturating_sub(bytes);
            }
        }
    }

    /// Whether anything is staged now (the garbage waits while it is).
    #[must_use]
    pub fn staging(&self) -> bool {
        let state = self.state();
        !state.staged_tiles.is_empty() || !state.staged_sets.is_empty()
    }

    /// How many bytes are staged now (to be held to [`MOST_STAGED`] by the tools).
    #[must_use]
    pub fn staged_bytes(&self) -> u64 {
        self.state().staged_bytes
    }

    /// The pyramid of the tile at `(column, row)` of `set` (photo spec §6.3), kept by the tile's
    /// digest and the extent of the set inside that tile; of a tile left out, all fill.
    ///
    /// # Errors
    /// [`PixelsError::Outside`]: the tile is outside the set; [`PixelsError::Format`]: the
    /// tile is of another format than the set; and what [`Store::tile`] fails with.
    pub fn mips(&self, set: &TileSet, column: u32, row: u32) -> Result<Arc<Mips>, PixelsError> {
        if column >= set.columns() || row >= set.rows() {
            return Err(PixelsError::Outside);
        }
        let Some(digest) = set.get(column, row) else {
            return Ok(Arc::new(Mips::uniform(set.format, set.fill)));
        };
        let inside = set.inside(column, row);
        let key = Held::Mips(digest, inside, set.fill);
        let cached = {
            let mut state = self.state();
            state.touched.insert(digest);
            state.pictures.get(&key)
        };
        if let Some(Kept::Mips(mips)) = cached {
            return Ok(mips);
        }
        let tile = self.tile(&digest)?;
        if tile.format() != set.format {
            return Err(PixelsError::Format(format!(
                "the tile {digest} of a set of {} is of {}",
                set.format,
                tile.format()
            )));
        }
        let mips = Arc::new(Mips::of(&tile, inside, set.fill));
        let cost = mips.bytes() as u64;
        self.state()
            .pictures
            .insert(key, Kept::Mips(Arc::clone(&mips)), cost);
        Ok(mips)
    }

    /// Every digest that this store wrote, read or staged since it was opened (photo spec §5.6),
    /// with the tiles of every set that it wrote, read or staged and every digest that
    /// [`Store::has`] was asked of: content addressing makes a file of an older session come
    /// back unchanged, its time saying nothing, so the garbage keeps these.
    #[must_use]
    pub fn touched(&self) -> HashSet<Digest> {
        self.state().touched.clone()
    }

    /// The garbage (photo spec §5.6): the files of the store that nothing keeps, last written
    /// before `before` (the engine's start), and unnamed for [`crate::UNNAMED_FOR`] by the record
    /// of `pixels/index/unnamed.json`, deleted, their read-only mark cleared first, with the
    /// files being written that were left from before it. Kept are `keep` (the digests named by
    /// the project as it was opened and as it is, and by the steps that can be undone and
    /// redone), everything [`Store::touched`], the analyses that the index names, and what each
    /// kept set and analysis names, followed. `required` are the sets and analyses that the
    /// project names: each must be there, as must each tile of each kept set that is there.
    ///
    /// A file that nothing keeps goes into the record the first time that a collection sees it
    /// so, at `now`, and is deleted only by a later collection, once it has been unnamed for 30
    /// days by the clock with no gap of more than [`crate::SEEN_WITHIN`] between two collections
    /// that saw it so; one that is named again leaves the record (see `unnamed`). The record
    /// is written whole before anything is deleted. Nothing is deleted while anything is staged,
    /// nor of a store of no folder. Files that are not the store's, links and folders that are
    /// links are left as they are.
    ///
    /// # Errors
    /// Nothing is deleted on any error, and what `keep` names leaves the record all the same:
    /// [`PixelsError::Missing`], a set or an analysis that
    /// `required` names, or a tile of a kept set, is not there; a set or an analysis that is kept
    /// and is there cannot be read; [`PixelsError::Io`]: a file or a folder of the store cannot
    /// be looked at, or listed, or is a link, or the record cannot be read or written.
    pub fn collect<S: BuildHasher, R: BuildHasher>(
        &self,
        keep: &HashSet<Digest, S>,
        required: &HashSet<Digest, R>,
        before: SystemTime,
        now: SystemTime,
    ) -> Result<Collected, PixelsError> {
        let collected = Collected::default();
        let Some(root) = &self.root else {
            return Ok(collected);
        };
        if self.staging() {
            return Ok(collected);
        }
        match fs::symlink_metadata(root) {
            Ok(meta) if meta.is_dir() && !meta.is_symlink() => {}
            Ok(_) => return Err(linked(root)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(collected),
            Err(error) => return Err(error.into()),
        }
        let swept = self.collect_in(root, keep, required, (before, now), collected);
        if swept.is_err() {
            // What the project names now leaves the record on every path: a collection that
            // stops on an error must not leave it to be deleted by a later one.
            self.forget_named(root, keep);
        }
        swept
    }

    /// [`Store::collect`] in the folder `root` of the store, which is there.
    fn collect_in<S: BuildHasher, R: BuildHasher>(
        &self,
        root: &Path,
        keep: &HashSet<Digest, S>,
        required: &HashSet<Digest, R>,
        (before, now): (SystemTime, SystemTime),
        mut collected: Collected,
    ) -> Result<Collected, PixelsError> {
        for digest in required {
            if !present(root, Kind::Set, digest)? && !present(root, Kind::Analysis, digest)? {
                return Err(PixelsError::Missing(*digest));
            }
        }
        let kept = self.followed(root, keep)?;
        let record = self.read_unnamed(root)?;
        let mut sweep = Sweep {
            kept: &kept,
            before,
            now: unnamed::seconds(now),
            record: &record,
            next: Record::new(),
            due: vec![],
        };
        for kind in [Kind::Tile, Kind::Set, Kind::Analysis] {
            self.unnamed_in(&root.join(kind.folder()), kind, &mut sweep)?;
        }
        let Sweep { next, due, .. } = sweep;
        if next != record {
            self.write_unnamed(root, &next)?;
        }
        collected.waiting = next.len() as u64;
        for (kind, digest, path) in due {
            if let Some(bytes) = self.deleted_untouched(kind, &digest, &path, before) {
                collected.files += 1;
                collected.bytes += bytes;
            }
        }
        sweep_parts(&root.join(PART_DIR), before, &mut collected)?;
        Ok(collected)
    }

    /// The record of the files that nothing named, without those that `keep` or this session
    /// names, written again where that takes any out; as far as it can be, as nothing is
    /// deleted after it.
    fn forget_named<S: BuildHasher>(&self, root: &Path, keep: &HashSet<Digest, S>) {
        let Ok(record) = self.read_unnamed(root) else {
            return;
        };
        let touched = self.touched();
        let named: HashSet<String> = keep.iter().chain(&touched).map(Digest::hex).collect();
        let mut next = record.clone();
        next.retain(|key, _| {
            key.split_once('/')
                .is_none_or(|(_, hex)| !named.contains(hex))
        });
        if next != record {
            let _ = self.write_unnamed(root, &next);
        }
    }

    /// `keep`, what was touched and what the index names, with what the kept sets and analyses
    /// that are there name, followed to the end.
    ///
    /// # Errors
    /// [`PixelsError::Missing`]: a tile of a kept set that is there is not there itself (the
    /// set is broken, or has come in part); or a kept set or analysis cannot be read, or looked
    /// at.
    fn followed<S: BuildHasher>(
        &self,
        root: &Path,
        keep: &HashSet<Digest, S>,
    ) -> Result<HashSet<Digest>, PixelsError> {
        let mut kept: HashSet<Digest> = keep.iter().copied().collect();
        kept.extend(self.touched());
        kept.extend(self.analysis_index().digests());
        let mut todo: Vec<Digest> = kept.iter().copied().collect();
        let mut seen = HashSet::new();
        while let Some(digest) = todo.pop() {
            if !seen.insert(digest) {
                continue;
            }
            if present(root, Kind::Set, &digest)? {
                let set = self.set(&digest)?;
                for placed in &set.tiles {
                    if !present(root, Kind::Tile, &placed.2)? {
                        return Err(PixelsError::Missing(placed.2));
                    }
                    kept.insert(placed.2);
                }
            }
            if present(root, Kind::Analysis, &digest)? {
                let analysis = self.analysis(&digest)?;
                for named in named_in(&analysis) {
                    kept.insert(named);
                    todo.push(named);
                }
            }
        }
        Ok(kept)
    }

    /// The files of `kind` in `dir` that are not kept, are not touched and were last written
    /// before the start, judged by the record: put into the record that is written next, or
    /// among the files whose time has come.
    fn unnamed_in(&self, dir: &Path, kind: Kind, sweep: &mut Sweep<'_>) -> Result<(), PixelsError> {
        if !is_own_dir(dir) {
            return Ok(());
        }
        for entry in fs::read_dir(dir)? {
            let folder = entry?.path();
            if !is_own_dir(&folder) {
                continue;
            }
            let Some(prefix) = folder.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            for inner in fs::read_dir(&folder)? {
                let file = inner?.path();
                let Some(digest) = named(&file, kind) else {
                    continue;
                };
                if prefix.len() != 2
                    || !digest.hex().starts_with(prefix)
                    || sweep.kept.contains(&digest)
                    || self.state().touched.contains(&digest)
                {
                    continue;
                }
                let meta = match fs::symlink_metadata(&file) {
                    Ok(meta) => meta,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.into()),
                };
                let older = meta
                    .modified()
                    .is_ok_and(|modified| modified < sweep.before);
                if !meta.is_file() || !older {
                    continue;
                }
                let key = format!("{}/{}", kind.name(), digest.hex());
                match unnamed::judged(sweep.record.get(&key).copied(), sweep.now) {
                    Verdict::Wait(next) => {
                        sweep.next.insert(key, next);
                    }
                    Verdict::Due => sweep.due.push((kind, digest, file)),
                }
            }
        }
        Ok(())
    }

    /// The record of the files that nothing named (`pixels/index/unnamed.json`): empty where
    /// there is none, and where it cannot be read as one (told of), which starts every clock
    /// again.
    ///
    /// # Errors
    /// [`PixelsError::Io`]: it is there and cannot be read.
    fn read_unnamed(&self, root: &Path) -> Result<Record, PixelsError> {
        let path = root.join(INDEX_DIR).join(UNNAMED_FILE);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Record::new()),
            Err(error) => return Err(error.into()),
        };
        Ok(unnamed::parsed(&bytes).unwrap_or_else(|| {
            self.told(
                "pixels_unnamed_unread",
                &json!({"path": path.to_string_lossy()}),
            );
            Record::new()
        }))
    }

    /// The record of the files that nothing named written whole.
    fn write_unnamed(&self, root: &Path, record: &Record) -> Result<(), PixelsError> {
        let bytes =
            serde_json::to_vec(record).map_err(|error| PixelsError::Format(error.to_string()))?;
        self.takes_writes()?;
        self.own(root)?;
        let dir = root.join(INDEX_DIR);
        self.own(&dir)?;
        self.put_whole(root, &dir.join(UNNAMED_FILE), &bytes)
    }

    /// The file of `digest` of `kind` at `path` deleted where it was last written before
    /// `before` and `digest` is not touched, with what is kept in memory of it; how many bytes
    /// it held. The look at what is touched and the deletion are made under the lock of the
    /// state, under which every read and write touches its digest before it looks at a file.
    fn deleted_untouched(
        &self,
        kind: Kind,
        digest: &Digest,
        path: &Path,
        before: SystemTime,
    ) -> Option<u64> {
        let mut state = self.state();
        if state.touched.contains(digest) {
            return None;
        }
        let bytes = deleted_if_older(path, before)?;
        match kind {
            Kind::Tile => state.pictures.remove(&Held::Tile(*digest)),
            Kind::Set => state.sets.remove(digest),
            Kind::Analysis => state.analyses.remove(digest),
        }
        Some(bytes)
    }

    /// The index of analyses: the analysis of each picture key.
    #[must_use]
    pub fn analysis_index(&self) -> AnalysisIndex<'_> {
        AnalysisIndex { store: self }
    }

    /// `act` done on the index of analyses, read from its file at its first use.
    fn with_index<R>(&self, act: impl FnOnce(&mut BTreeMap<String, Digest>) -> R) -> R {
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        let map = index.get_or_insert_with(|| self.read_index());
        act(map)
    }

    /// The index of analyses as its file has it; empty where there is none or it is not read
    /// (it is derived, and may be lost).
    fn read_index(&self) -> BTreeMap<String, Digest> {
        let Some(root) = &self.root else {
            return BTreeMap::new();
        };
        let path = root.join(INDEX_DIR).join(INDEX_FILE);
        let Ok(bytes) = fs::read(&path) else {
            return BTreeMap::new();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            self.told(
                "pixels_index_unread",
                &json!({"path": path.to_string_lossy(), "message": error.to_string()}),
            );
            BTreeMap::new()
        })
    }

    /// The index of analyses written whole.
    fn write_index(&self, map: &BTreeMap<String, Digest>) -> Result<(), PixelsError> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        let bytes =
            serde_json::to_vec(map).map_err(|error| PixelsError::Format(error.to_string()))?;
        self.own(root)?;
        let dir = root.join(INDEX_DIR);
        self.own(&dir)?;
        self.put_whole(root, &dir.join(INDEX_FILE), &bytes)
    }
}

/// The index of analyses of a store (`pixels/index/analyses.json`): the digest of the analysis
/// of each picture key, so that another version of the same picture uses it again. It is
/// derived, and may be lost.
#[derive(Clone, Debug)]
pub struct AnalysisIndex<'a> {
    store: &'a Store,
}

impl AnalysisIndex<'_> {
    /// The analysis of the picture key `key`; none where there is none.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Digest> {
        self.store.with_index(|map| map.get(key).copied())
    }

    /// The analysis of the picture key `key` made `digest`, and the index written whole.
    ///
    /// # Errors
    /// [`PixelsError::Format`]: the digest is provisional; [`PixelsError::Io`]: the index
    /// cannot be written (it is kept in memory all the same, but by a store that refuses).
    pub fn put(&self, key: &str, digest: &Digest) -> Result<(), PixelsError> {
        if digest.is_provisional() {
            return Err(PixelsError::Format(format!(
                "the provisional digest {digest} is never put into the index of analyses"
            )));
        }
        self.store.takes_writes()?;
        self.store.with_index(|map| {
            map.insert(key.to_owned(), *digest);
            self.store.write_index(map)
        })
    }

    /// Every analysis that it names.
    #[must_use]
    pub fn digests(&self) -> Vec<Digest> {
        self.store.with_index(|map| map.values().copied().collect())
    }
}
