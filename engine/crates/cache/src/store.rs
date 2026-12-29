//! Where the entries of the render cache are kept, and how much room they may take.
//!
//! The entries of a project lie in `render` in its cache folder, beside its proxies, its
//! thumbnails and its waveforms: one file for each, named by its key in hexadecimal and by its
//! format (`<key>.lossless`, `<key>.lossy`), in one of 256 folders named by the first two
//! digits of the key. A file begins with a header that says everything the index knows of it
//! (its kind, its format, its key, the keys of the frames that it covers, how long what it
//! holds is and the check of it), so that the index is made again from the files whenever the
//! store is opened; only the times of use are kept beside them (`index.json`), and without
//! that file every entry is as old as every other.
//!
//! A file is written under another name (`.part`) and given its own when it is whole: a file
//! with its own name was written to its end, and one that was cut short by a crash has the
//! name that is never read. What a file holds is checked against its header when it is read
//! ([`Store::read`]); a file that fails is not trusted, is taken out and is told of
//! ([`Store::skipped`]). A file that is not the store's is left where it is and told of.
//!
//! The room: [`PROJECT_BYTES`] for a project, the proxies counted with the entries
//! ([`Store::count_proxies`]), and [`FREE_BYTES`] left free on the volume. Room is made by
//! deleting entries, never proxies: first those that were not marked by the user, the ones
//! that no timeline asks for before the others, the longest unused first; then those that the
//! user marked, in the same order. An entry that is being read ([`Store::hold`]) is never
//! deleted. Nothing here works on its own: these are functions.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::key::Key;

/// The name of the folder of the entries, in the cache folder of a project.
pub const RENDER_DIR: &str = "render";

/// The room of the cache of one project, its proxies counted in: 100 GiB.
pub const PROJECT_BYTES: u64 = 100 * 1024 * 1024 * 1024;

/// What is left free on the volume of the cache whatever the room of the project: 20 GiB.
pub const FREE_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// The name of the file of the times of use, in the folder of the entries.
const INDEX_FILE: &str = "index.json";

/// What a file is called while it is written.
const PART: &str = ".part";

/// What every file of an entry begins with.
const MAGIC: &[u8; 8] = b"CLMBCACH";

/// The version of the header.
const CONTAINER: u32 = 1;

/// The length of the header before the keys of the frames.
const FIXED: usize = 48;

/// The most frames that one entry covers: more is a file that is not read.
const MOST_FRAMES: u32 = 1 << 20;

/// What an entry was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The picture of the source side of a clip, cached because the engine found it heavy.
    Smart,
    /// The picture of the source side of a clip, cached because the user marked the clip.
    User,
    /// The picture of a span of a timeline after every layer.
    Span,
    /// A proxy: counted in the room ([`Store::count_proxies`]), never written or deleted here.
    Proxy,
}

impl Kind {
    const fn code(self) -> u8 {
        match self {
            Self::Smart => 0,
            Self::User => 1,
            Self::Span => 2,
            Self::Proxy => 3,
        }
    }

    const fn of_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Smart),
            1 => Some(Self::User),
            2 => Some(Self::Span),
            _ => None,
        }
    }
}

/// How the pictures of an entry are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// As they were drawn, to the bit: what the cache keeps unless the settings say otherwise,
    /// and the only format that an export may read.
    Lossless,
    /// In 10 bits, smaller and not to the bit: for the player only.
    Lossy,
}

impl Format {
    const fn code(self) -> u8 {
        match self {
            Self::Lossless => 0,
            Self::Lossy => 1,
        }
    }

    const fn of_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Lossless),
            1 => Some(Self::Lossy),
            _ => None,
        }
    }

    /// What the name of a file of it ends in.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Lossless => "lossless",
            Self::Lossy => "lossy",
        }
    }

    fn of_extension(extension: &str) -> Option<Self> {
        match extension {
            "lossless" => Some(Self::Lossless),
            "lossy" => Some(Self::Lossy),
            _ => None,
        }
    }
}

/// What the index knows of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// What it is known by.
    pub key: Key,
    /// What it was made for.
    pub kind: Kind,
    /// How its pictures are kept.
    pub format: Format,
    /// How long its file is, its header counted.
    pub bytes: u64,
    /// When it was last written or read: a count that goes up by one at each, not a time of
    /// day. 0 of an entry whose time of use was not kept.
    pub last_used: u64,
    /// The keys of the frames that it covers, in their order: one, its own, of an entry of one
    /// frame.
    pub frames: Vec<Key>,
}

/// An entry to be written.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    /// What it is known by: the key of its frame, or of the first of its frames.
    pub key: Key,
    /// What it is made for: not [`Kind::Proxy`].
    pub kind: Kind,
    /// How its pictures are kept.
    pub format: Format,
    /// The keys of the frames that it covers, in their order: at least one.
    pub frames: &'a [Key],
    /// What it holds, as whoever reads it back will take it.
    pub payload: &'a [u8],
}

/// How much room the cache of a project may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// The most that the entries and the proxies of the project take together.
    pub project_bytes: u64,
    /// What is left free on the volume.
    pub free_bytes: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            project_bytes: PROJECT_BYTES,
            free_bytes: FREE_BYTES,
        }
    }
}

/// What tells how much of a volume is free. The engine has no such call yet (none without a
/// new dependency or `unsafe`): whoever opens the store gives one, made of what the server has
/// (`GetDiskFreeSpaceExW` through the `windows` crate where a module may hold `unsafe`,
/// `statvfs` elsewhere, and on macOS what APFS would purge besides, as Core Foundation tells it).
pub trait Volume {
    /// The bytes that are free on the volume that `dir` is on.
    ///
    /// # Errors
    /// The system does not say. Nothing is then written, and nothing is deleted for the sake
    /// of the volume.
    fn free_bytes(&self, dir: &Path) -> io::Result<u64>;
}

/// Why a file in the folder of the entries is not an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It was being written when the engine stopped: its name is that of a file in the making.
    Leftover,
    /// It is not the store's: its name or its beginning is not that of an entry. It is left
    /// where it is.
    Foreign,
    /// It is the store's and is not whole, or does not hold what its header says.
    Corrupt,
    /// The index had it and it is no longer there.
    Missing,
}

/// A file that was not taken for an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The file.
    pub path: PathBuf,
    /// Why.
    pub why: Why,
}

/// An entry that was deleted for room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evicted {
    /// What it was known by.
    pub key: Key,
    /// What it was made for.
    pub kind: Kind,
    /// How its pictures were kept.
    pub format: Format,
    /// How long its file was.
    pub bytes: u64,
}

/// What making room came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    /// The entries that were deleted, in the order of their deletion.
    pub evicted: Vec<Evicted>,
    /// Whether there is now the room that was asked for. Where there is not, the writer of the
    /// cache stops and says that the cache is full.
    pub enough: bool,
}

/// What the store cannot do.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// A file or a folder of the cache cannot be read or written.
    #[error("the cache cannot read or write {path:?}: {source}")]
    Io {
        /// The file or the folder.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: io::Error,
    },
    /// There is no room for an entry, whatever is deleted.
    #[error("the cache has no room for {bytes} more bytes")]
    Full {
        /// How long the entry is.
        bytes: u64,
    },
    /// The folder of the entries is a link or a junction that leads elsewhere: it is not
    /// followed.
    #[error("the folder of the cache {path:?} leads elsewhere and is not followed")]
    Redirected {
        /// The folder.
        path: PathBuf,
    },
    /// An entry that cannot be: of no frame, of too many, or a proxy.
    #[error("an entry of the cache covers at least one frame and is not a proxy")]
    Entry,
}

/// The index: what there is, by key and format, and which entry covers each frame. It is all
/// in memory; nothing of it reads the disk.
#[derive(Clone, Debug, Default)]
pub struct Index {
    dir: PathBuf,
    records: HashMap<(Key, Format), Record>,
    /// The entry that covers each frame, and which of its frames that is.
    frames: HashMap<(Key, Format), (Key, u32)>,
    bytes: u64,
}

impl Index {
    /// The entry `key` in `format`.
    #[must_use]
    pub fn record(&self, key: Key, format: Format) -> Option<&Record> {
        self.records.get(&(key, format))
    }

    /// The entry in `format` that covers the frame whose key is `frame`, and which of its
    /// frames that is, counted from 0.
    #[must_use]
    pub fn frame(&self, frame: Key, format: Format) -> Option<(&Record, u32)> {
        let (entry, at) = *self.frames.get(&(frame, format))?;
        Some((self.records.get(&(entry, format))?, at))
    }

    /// Every entry, in no order.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.values()
    }

    /// How long the files of the entries are together.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The file of the entry `key` in `format`, whether or not there is one.
    #[must_use]
    pub fn path_of(&self, key: Key, format: Format) -> PathBuf {
        let hex = key.hex();
        self.dir
            .join(&hex[..2])
            .join(format!("{hex}.{}", format.extension()))
    }

    fn insert(&mut self, record: Record) {
        self.remove(record.key, record.format);
        self.bytes += record.bytes;
        for (at, frame) in (0u32..).zip(&record.frames) {
            self.frames
                .insert((*frame, record.format), (record.key, at));
        }
        self.records.insert((record.key, record.format), record);
    }

    fn remove(&mut self, key: Key, format: Format) -> Option<Record> {
        let record = self.records.remove(&(key, format))?;
        self.bytes = self.bytes.saturating_sub(record.bytes);
        for frame in &record.frames {
            if self
                .frames
                .get(&(*frame, format))
                .is_some_and(|(entry, _)| *entry == key)
            {
                self.frames.remove(&(*frame, format));
            }
        }
        Some(record)
    }
}

/// An entry that may be deleted for room: whether the user marked it, whether a timeline asks
/// for it, when it was last used, its key and its format, and how long its file is.
type Candidate = (bool, bool, u64, Key, Format, u64);

/// The header of a file, as it was read.
struct Header {
    kind: Kind,
    format: Format,
    key: Key,
    frames: Vec<Key>,
    /// How long what the file holds after its header is.
    payload: u64,
    /// The check of what it holds.
    crc: u32,
    /// How long the header is.
    len: u64,
}

/// What the beginning of a file says of it.
enum Head {
    Ours(Header),
    /// It begins as an entry does and is not one.
    Broken,
    /// It does not begin as an entry does.
    Foreign,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut four = [0u8; 4];
    four.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(four)
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut eight = [0u8; 8];
    eight.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(eight)
}

fn key_at(bytes: &[u8], at: usize) -> Key {
    let mut sixteen = [0u8; 16];
    sixteen.copy_from_slice(&bytes[at..at + 16]);
    Key::from_bytes(sixteen)
}

/// `buffer` filled from `from`, or not, where `from` ends before it is full.
fn filled(from: &mut impl Read, buffer: &mut [u8]) -> io::Result<bool> {
    match from.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// The header of an entry, as [`Store::write`] writes it before what the entry holds.
fn header_of(entry: &Entry<'_>, count: u32) -> Vec<u8> {
    let mut header = Vec::with_capacity(FIXED + 16 * entry.frames.len() + 4);
    header.extend_from_slice(MAGIC);
    header.extend_from_slice(&CONTAINER.to_le_bytes());
    header.extend_from_slice(&[entry.kind.code(), entry.format.code(), 0, 0]);
    header.extend_from_slice(&entry.key.bytes());
    header.extend_from_slice(&count.to_le_bytes());
    header.extend_from_slice(&(entry.payload.len() as u64).to_le_bytes());
    header.extend_from_slice(&crc32fast::hash(entry.payload).to_le_bytes());
    for frame in entry.frames {
        header.extend_from_slice(&frame.bytes());
    }
    let check = crc32fast::hash(&header);
    header.extend_from_slice(&check.to_le_bytes());
    header
}

/// The header that `from` begins with.
fn read_header(from: &mut impl Read) -> io::Result<Head> {
    let mut fixed = [0u8; FIXED];
    if !filled(from, &mut fixed[..8])? || fixed[..8] != MAGIC[..] {
        return Ok(Head::Foreign);
    }
    if !filled(from, &mut fixed[8..])? || u32_at(&fixed, 8) != CONTAINER {
        return Ok(Head::Broken);
    }
    let count = u32_at(&fixed, 32);
    let (Some(kind), Some(format)) = (Kind::of_code(fixed[12]), Format::of_code(fixed[13])) else {
        return Ok(Head::Broken);
    };
    if count == 0 || count > MOST_FRAMES {
        return Ok(Head::Broken);
    }
    let mut rest = vec![0u8; 16 * count as usize + 4];
    if !filled(from, &mut rest)? {
        return Ok(Head::Broken);
    }
    let (keys, check) = rest.split_at(rest.len() - 4);
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&fixed);
    hasher.update(keys);
    if hasher.finalize() != u32_at(check, 0) {
        return Ok(Head::Broken);
    }
    Ok(Head::Ours(Header {
        kind,
        format,
        key: key_at(&fixed, 16),
        frames: (0..count as usize)
            .map(|at| key_at(keys, 16 * at))
            .collect(),
        payload: u64_at(&fixed, 36),
        crc: u32_at(&fixed, 44),
        len: (FIXED + rest.len()) as u64,
    }))
}

/// The key and the format that the name of a file of an entry says.
fn named(name: &str) -> Option<(Key, Format)> {
    let (stem, extension) = name.rsplit_once('.')?;
    Some((Key::from_hex(stem)?, Format::of_extension(extension)?))
}

/// The cache of one project on the disk.
#[derive(Debug)]
pub struct Store {
    index: Index,
    budget: Budget,
    /// The count that the times of use are taken from.
    clock: u64,
    /// The entries that are being read, and by how many.
    held: HashMap<(Key, Format), u32>,
    /// How long the proxies of the project are together.
    proxies: u64,
    skipped: Vec<Skipped>,
}

impl Store {
    /// The cache in `cache_dir`, the cache folder of a project, with room for `budget`: its
    /// index made from the files that are there. The folder of the entries is made if it is
    /// not there. A file that was being written is deleted; one that is the store's and is not
    /// whole is deleted; one that is not the store's is left; each is told of
    /// ([`Store::skipped`]). What the files hold is not read here: it is checked when it is
    /// read.
    ///
    /// # Errors
    /// The folder cannot be made or listed, or is a link that leads elsewhere.
    pub fn open(cache_dir: &Path, budget: Budget) -> Result<Self, CacheError> {
        // As the thumbnails and the waveforms have it: a folder that a link or a junction
        // leads out of the project is never followed, the more so as files are deleted here.
        fs::create_dir_all(cache_dir).map_err(failed(cache_dir))?;
        let root = cache_dir.canonicalize().map_err(failed(cache_dir))?;
        let dir = root.join(RENDER_DIR);
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(source) => return Err(CacheError::Io { path: dir, source }),
        }
        if dir.canonicalize().map_err(failed(&dir))? != dir {
            return Err(CacheError::Redirected { path: dir });
        }
        let (clock, used) = times_of_use(&dir);
        let mut store = Self {
            index: Index {
                dir: dir.clone(),
                ..Index::default()
            },
            budget,
            clock,
            held: HashMap::new(),
            proxies: 0,
            skipped: vec![],
        };
        for listed in fs::read_dir(&dir).map_err(failed(&dir))? {
            let path = listed.map_err(failed(&dir))?.path();
            if path.is_dir() {
                for inner in fs::read_dir(&path).map_err(failed(&path))? {
                    let file = inner.map_err(failed(&path))?.path();
                    store.take_in(&file, &used);
                }
            } else if path.file_name().is_some_and(|name| name != INDEX_FILE) {
                store.take_in(&path, &used);
            }
        }
        let latest = store.index.records().map(|record| record.last_used).max();
        store.clock = store.clock.max(latest.unwrap_or(0));
        Ok(store)
    }

    /// One file of the folder taken into the index, or told of.
    fn take_in(&mut self, path: &Path, used: &HashMap<String, u64>) {
        let name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or_default();
        if let Some(whole) = name.strip_suffix(PART) {
            // Only what the store itself was writing: a file in the making of anything else
            // is not the store's to delete.
            if named(whole).is_some() || whole == INDEX_FILE {
                let _ = fs::remove_file(path);
                self.skip(path, Why::Leftover);
            } else {
                self.skip(path, Why::Foreign);
            }
            return;
        }
        let Some((key, format)) = named(name) else {
            self.skip(path, Why::Foreign);
            return;
        };
        let opened = File::open(path).and_then(|mut file| {
            let head = read_header(&mut file)?;
            Ok((head, file.metadata()?.len()))
        });
        let (header, bytes) = match opened {
            Ok((Head::Ours(header), bytes)) => (header, bytes),
            Ok((Head::Foreign, _)) | Err(_) => {
                self.skip(path, Why::Foreign);
                return;
            }
            Ok((Head::Broken, _)) => {
                let _ = fs::remove_file(path);
                self.skip(path, Why::Corrupt);
                return;
            }
        };
        if header.key != key
            || header.format != format
            || header.len.checked_add(header.payload) != Some(bytes)
        {
            let _ = fs::remove_file(path);
            self.skip(path, Why::Corrupt);
            return;
        }
        self.index.insert(Record {
            key,
            kind: header.kind,
            format,
            bytes,
            last_used: used.get(name).copied().unwrap_or(0),
            frames: header.frames,
        });
    }

    fn skip(&mut self, path: &Path, why: Why) {
        self.skipped.push(Skipped {
            path: path.to_path_buf(),
            why,
        });
    }

    /// Last access recorded by the index. Used to avoid writing unchanged usage data.
    #[must_use]
    pub const fn access_clock(&self) -> u64 {
        self.clock
    }

    /// The index: what the gate answers from.
    #[must_use]
    pub const fn index(&self) -> &Index {
        &self.index
    }

    /// The room that the store keeps to.
    #[must_use]
    pub const fn budget(&self) -> Budget {
        self.budget
    }

    /// The room that the store keeps to from now on, as the settings have it. Nothing is
    /// deleted until room is next made ([`Store::trim`]).
    pub fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
    }

    /// The files that were not taken for entries since the store was opened, in the order that
    /// they were met in.
    #[must_use]
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// How long the proxies of the project are together, as whoever makes them counts them:
    /// they take of the same room as the entries, and are never deleted for it.
    pub fn count_proxies(&mut self, bytes: u64) {
        self.proxies = bytes;
    }

    /// How much of the room of the project is taken: the entries and the proxies.
    #[must_use]
    pub const fn used(&self) -> u64 {
        self.index.bytes.saturating_add(self.proxies)
    }

    /// How much of the room each kind takes: the proxies as they were counted, the entries by
    /// their files.
    #[must_use]
    pub fn used_by(&self, kind: Kind) -> u64 {
        if kind == Kind::Proxy {
            return self.proxies;
        }
        self.index
            .records()
            .filter(|record| record.kind == kind)
            .map(|record| record.bytes)
            .sum()
    }

    /// The next time of use.
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// The entry `key` in `format` is being read from now on: it is not deleted for room until
    /// it is let go ([`Store::release`]) as many times as it was held.
    pub fn hold(&mut self, key: Key, format: Format) {
        *self.held.entry((key, format)).or_insert(0) += 1;
    }

    /// The entry `key` in `format` is let go by one of those that held it.
    pub fn release(&mut self, key: Key, format: Format) {
        if let Some(count) = self.held.get_mut(&(key, format)) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.held.remove(&(key, format));
            }
        }
    }

    /// The entry `key` in `format` was used now, without being read here (its file was read by
    /// a decoder).
    pub fn touch(&mut self, key: Key, format: Format) {
        let now = self.tick();
        if let Some(record) = self.index.records.get_mut(&(key, format)) {
            record.last_used = now;
        }
    }

    /// An entry written: room is made for it ([`Store::make_room`]), it is written under the
    /// name of a file in the making and then given its own. An entry of the same key and
    /// format that is there already is kept as it is and counted as used now, unless the new
    /// one was marked by the user and the old one was not: then it is written again as the
    /// user's.
    ///
    /// `live` says whether a timeline of the project still asks for the frame of a key: the
    /// entries that none asks for are deleted first.
    ///
    /// # Errors
    /// There is no room, whatever is deleted ([`CacheError::Full`]): nothing was deleted. The
    /// entry covers no frame or is a proxy. The file cannot be written: no file of its name is
    /// left, and what was there before is as it was.
    pub fn write(
        &mut self,
        entry: &Entry<'_>,
        volume: &dyn Volume,
        live: &dyn Fn(Key) -> bool,
    ) -> Result<Record, CacheError> {
        self.write_preserving(entry, volume, live, &|_| false)
    }

    /// As [`Self::write`], with the frames of an active render plan excluded from eviction.
    ///
    /// # Errors
    /// As [`Self::write`]. Returns [`CacheError::Full`] if the plan cannot fit.
    pub fn write_preserving(
        &mut self,
        entry: &Entry<'_>,
        volume: &dyn Volume,
        live: &dyn Fn(Key) -> bool,
        wanted: &dyn Fn(Key) -> bool,
    ) -> Result<Record, CacheError> {
        let count = u32::try_from(entry.frames.len()).map_err(|_| CacheError::Entry)?;
        if count == 0 || count > MOST_FRAMES || entry.kind == Kind::Proxy {
            return Err(CacheError::Entry);
        }
        let at = (entry.key, entry.format);
        let before = self.index.records.get(&at).map(|old| (old.kind, old.bytes));
        if let Some((kind, _)) = before {
            if kind == entry.kind || entry.kind != Kind::User {
                self.touch(entry.key, entry.format);
                return self
                    .index
                    .record(entry.key, entry.format)
                    .cloned()
                    .ok_or(CacheError::Entry);
            }
        }
        let header = header_of(entry, count);
        let bytes = (header.len() + entry.payload.len()) as u64;
        let more = bytes.saturating_sub(before.map_or(0, |(_, old)| old));
        // The one that it takes the place of is not deleted for its room.
        self.hold(entry.key, entry.format);
        let room = self.room_preserving(more, volume, live, wanted);
        self.release(entry.key, entry.format);
        if !room.enough {
            return Err(CacheError::Full { bytes });
        }
        let path = self.index.path_of(entry.key, entry.format);
        put(&path, &[header.as_slice(), entry.payload])?;
        let record = Record {
            key: entry.key,
            kind: entry.kind,
            format: entry.format,
            bytes,
            last_used: self.tick(),
            frames: entry.frames.to_vec(),
        };
        self.index.insert(record.clone());
        Ok(record)
    }

    /// What the entry `key` in `format` holds, checked against its header, and the entry
    /// counted as used now; none where there is no such entry, where its file is gone, and
    /// where the file does not hold what its header says: the entry is then taken out of the
    /// index, a file that fails its check is deleted, and it is told of ([`Store::skipped`]).
    ///
    /// # Errors
    /// The file is there and cannot be read.
    pub fn read(&mut self, key: Key, format: Format) -> Result<Option<Vec<u8>>, CacheError> {
        let Some(record) = self.index.record(key, format) else {
            return Ok(None);
        };
        let frames = record.frames.clone();
        let path = self.index.path_of(key, format);
        let mut bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.index.remove(key, format);
                self.skip(&path, Why::Missing);
                return Ok(None);
            }
            Err(source) => return Err(CacheError::Io { path, source }),
        };
        let mut rest = bytes.as_slice();
        let whole = match read_header(&mut rest) {
            Ok(Head::Ours(header)) => {
                header.key == key
                    && header.format == format
                    && header.frames == frames
                    && header.payload == rest.len() as u64
                    && header.crc == crc32fast::hash(rest)
            }
            Ok(Head::Broken | Head::Foreign) | Err(_) => false,
        };
        if !whole {
            self.index.remove(key, format);
            let _ = fs::remove_file(&path);
            self.skip(&path, Why::Corrupt);
            return Ok(None);
        }
        let header = bytes.len() - rest.len();
        bytes.drain(..header);
        self.touch(key, format);
        Ok(Some(bytes))
    }

    /// The entry `key` in `format` deleted, whoever holds it: what "delete the render cache"
    /// does. Whether there was one.
    ///
    /// # Errors
    /// Its file is there and cannot be deleted: the entry is kept.
    pub fn delete(&mut self, key: Key, format: Format) -> Result<bool, CacheError> {
        if self.index.record(key, format).is_none() {
            return Ok(false);
        }
        let path = self.index.path_of(key, format);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(CacheError::Io { path, source }),
        }
        self.index.remove(key, format);
        Ok(true)
    }

    /// Every entry that no timeline asks for deleted, but those that are being read: what
    /// "delete the render cache: unused" does. `live` says whether a timeline of the project
    /// still asks for the frame of a key. The entries that were deleted, in no order.
    pub fn delete_unused(&mut self, live: &dyn Fn(Key) -> bool) -> Vec<Evicted> {
        let unused = self
            .index
            .records()
            .filter(|record| !self.held.contains_key(&(record.key, record.format)))
            .filter(|record| !record.frames.iter().any(|frame| live(*frame)))
            .map(|record| (record.key, record.format))
            .collect();
        let mut evicted = vec![];
        self.evict(unused, &mut evicted);
        evicted
    }

    /// The entries that would be deleted, in their order, for `more` bytes to be written with
    /// `free` bytes free on the volume, and whether that is enough.
    fn plan(
        &self,
        more: u64,
        free: Option<u64>,
        live: &dyn Fn(Key) -> bool,
        wanted: &dyn Fn(Key) -> bool,
    ) -> (Vec<(Key, Format)>, bool) {
        let budget = self.budget;
        let over = |used: u64, free: Option<u64>| {
            used.saturating_add(more) > budget.project_bytes
                || free.is_some_and(|free| free < budget.free_bytes.saturating_add(more))
        };
        let mut used = self.used();
        let mut free = free;
        if !over(used, free) {
            return (vec![], true);
        }
        // Those that the user did not mark before those that the user marked; of each, those
        // that no timeline asks for before the others; of each, the longest unused first. The
        // key last, so that the order is one order.
        let mut candidates: Vec<Candidate> = self
            .index
            .records()
            .filter(|record| !self.held.contains_key(&(record.key, record.format)))
            .filter(|record| !record.frames.iter().any(|key| wanted(*key)))
            .map(|record| {
                (
                    record.kind == Kind::User,
                    record.frames.iter().any(|frame| live(*frame)),
                    record.last_used,
                    record.key,
                    record.format,
                    record.bytes,
                )
            })
            .collect();
        candidates.sort_unstable_by_key(|&(marked, asked, last_used, key, format, _)| {
            (marked, asked, last_used, key, format.code())
        });
        let mut planned = vec![];
        for (_, _, _, key, format, bytes) in candidates {
            if !over(used, free) {
                break;
            }
            used = used.saturating_sub(bytes);
            free = free.map(|free| free.saturating_add(bytes));
            planned.push((key, format));
        }
        (planned, !over(used, free))
    }

    /// The planned entries deleted; whether every one of them was.
    fn evict(&mut self, planned: Vec<(Key, Format)>, evicted: &mut Vec<Evicted>) -> bool {
        let mut all = true;
        for (key, format) in planned {
            let path = self.index.path_of(key, format);
            let gone = match fs::remove_file(&path) {
                Ok(()) => true,
                Err(error) => error.kind() == io::ErrorKind::NotFound,
            };
            if !gone {
                all = false;
                continue;
            }
            if let Some(record) = self.index.remove(key, format) {
                evicted.push(Evicted {
                    key,
                    kind: record.kind,
                    format,
                    bytes: record.bytes,
                });
            }
        }
        all
    }

    /// Room made for `more` bytes to be written: entries are deleted, in the order that the
    /// module tells of, until the entries and the proxies with `more` are within the room of
    /// the project and the volume keeps what is to be left free after `more`. Where no
    /// deleting would make that room (the proxies fill it, the volume is full of other
    /// things, the entries that are left are being read), or the volume does not say what is
    /// free, **nothing is deleted** and the room is not enough.
    pub fn make_room(
        &mut self,
        more: u64,
        volume: &dyn Volume,
        live: &dyn Fn(Key) -> bool,
    ) -> Room {
        self.room_preserving(more, volume, live, &|_| false)
    }

    fn room_preserving(
        &mut self,
        more: u64,
        volume: &dyn Volume,
        live: &dyn Fn(Key) -> bool,
        wanted: &dyn Fn(Key) -> bool,
    ) -> Room {
        let mut evicted = vec![];
        let Ok(free) = volume.free_bytes(&self.index.dir) else {
            return Room {
                evicted,
                enough: false,
            };
        };
        let (planned, enough) = self.plan(more, Some(free), live, wanted);
        let enough = enough && self.evict(planned, &mut evicted);
        Room { evicted, enough }
    }

    /// The cache brought back within its room, as far as deleting entries does it: after the
    /// room was made smaller in the settings, after proxies were made, or when the volume has
    /// less free than is to be left. Unlike [`Store::make_room`] it deletes what it can where
    /// that is not enough; where the volume does not say what is free, only the room of the
    /// project is looked at.
    pub fn trim(&mut self, volume: &dyn Volume, live: &dyn Fn(Key) -> bool) -> Room {
        let free = volume.free_bytes(&self.index.dir).ok();
        let (planned, enough) = self.plan(0, free, live, &|_| false);
        let mut evicted = vec![];
        let enough = self.evict(planned, &mut evicted) && enough;
        Room { evicted, enough }
    }

    /// The times of use written beside the entries, so that the next opening knows which entry
    /// was used last. The entries are whole without it.
    ///
    /// # Errors
    /// The file cannot be written: the one that was there is as it was.
    pub fn flush(&self) -> Result<(), CacheError> {
        let used: serde_json::Map<String, Value> = self
            .index
            .records()
            .map(|record| {
                let name = format!("{}.{}", record.key.hex(), record.format.extension());
                (name, json!(record.last_used))
            })
            .collect();
        let text = json!({ "version": 1, "clock": self.clock, "used": used }).to_string();
        put(&self.index.dir.join(INDEX_FILE), &[text.as_bytes()])
    }
}

/// The count and the times of use that were kept in `dir`, by the names of the files; nothing
/// where the file is not there or is not read as one.
fn times_of_use(dir: &Path) -> (u64, HashMap<String, u64>) {
    let read = fs::read(dir.join(INDEX_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let Some(kept) = read else {
        return (0, HashMap::new());
    };
    let clock = kept.get("clock").and_then(Value::as_u64).unwrap_or(0);
    let used = kept
        .get("used")
        .and_then(Value::as_object)
        .map(|used| {
            used.iter()
                .filter_map(|(name, at)| Some((name.clone(), at.as_u64()?)))
                .collect()
        })
        .unwrap_or_default();
    (clock, used)
}

/// What is said of a file or a folder that the system refused.
fn failed(path: &Path) -> impl FnOnce(io::Error) -> CacheError {
    let path = path.to_path_buf();
    move |source| CacheError::Io { path, source }
}

/// A file put in its place whole: its parts written one after the other under the name of a
/// file in the making, in a folder that is made if it is not there, and the file then given
/// its own name, in the place of one that had it.
fn put(path: &Path, parts: &[&[u8]]) -> Result<(), CacheError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failed(parent))?;
    }
    let mut name = path.as_os_str().to_owned();
    name.push(PART);
    let part = PathBuf::from(name);
    let written = File::create(&part).and_then(|mut file| {
        for bytes in parts {
            file.write_all(bytes)?;
        }
        file.flush()
    });
    if let Err(source) = written {
        let _ = fs::remove_file(&part);
        return Err(CacheError::Io { path: part, source });
    }
    if let Err(source) = fs::rename(&part, path) {
        let _ = fs::remove_file(&part);
        return Err(CacheError::Io {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(())
}
