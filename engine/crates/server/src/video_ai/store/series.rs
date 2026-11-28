//! The series of the derived cache of video AI (video spec §6.2): the per-frame or per-block
//! results of one media for one key, kept in chunk files of the project's cache folder
//! (`<project>/cache/ai/series/<kind>/<key[0..2]>/<key>/`, see [`super::room`]).
//!
//! # What names a series
//!
//! Its key ([`SeriesKey`]) is the first 16 bytes of the SHA-256 of the compact JSON of
//! `{"version": SERIES_VERSION, "kind", "media", "settings"}`: the kind of series, the identity
//! digest of its media, and the settings that decide its results (the model's id, version and
//! graph, the device class, the analysis size, the parameters of the kind; §6.3). Two keys never
//! meet across kinds, and a result made again with other settings has another key: nothing is
//! ever invalidated, only no longer asked for. A [`SeriesId`] holds the four together, so that
//! whoever opens a series can write its manifest, and the clearing of a media's series finds them.
//!
//! # Chunk files
//!
//! Items are numbered (a source frame, a block of sound, or what the kind says) and kept in chunks
//! of `chunk` consecutive numbers, `c<index>.bin` for the numbers `index × chunk` to
//! `index × chunk + chunk − 1`. A chunk file is `b"CLMBSER1"`, a `u32` count, then `count`
//! entries of (`i64` item, `u64` offset from the start of the file, `u32` length) in the order of
//! the items, then the items one after the other ([`Encoding`]: zlib of level 1, or as given),
//! then a CRC-32 of everything before it; every number is little-endian. A file is written whole
//! under the name of a file in the making and then given its own, so that a file of its own name
//! was written to its end.
//!
//! A table is checked when it is listed (its entries in order, each item where the one before it
//! ends, the file as long as they say), and the whole file against its CRC-32 the first time an
//! item of it is read: a file that fails either is deleted and its items are not held. Listing a
//! series ([`Series::done`]) reads the tables alone, so that asking what a series of thousands of
//! made pictures holds reads kilobytes, not gigabytes.
//!
//! `manifest.json` (`{"kind", "key", "chunk", "encoding", "media", "settings"}`) is written once,
//! as the first chunk of the series is.

#![allow(
    dead_code,
    reason = "the kinds of video AI of the next waves write and read series; in this wave only \
              the RPCs of the cache list them"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use columbina_ai::ranges::Ranges;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use super::room::Inner;
// The cache that series are kept in, its room and its memory, are named with the series too, as
// the API of series names them (video spec §6.2); they are made in `room`.
#[allow(
    unused_imports,
    reason = "named from here by the kinds of video AI of the next waves"
)]
pub use super::room::{Stores, MEMORY, ROOM};

/// The version of what a series key is made of (§6.1).
pub const SERIES_VERSION: u32 = 1;

/// The kinds of series (§6.3), each the folder of its series.
pub const SERIES_KINDS: [&str; 14] = [
    "transcribe",
    "scene",
    "vad",
    "mask",
    "parts",
    "depth",
    "normals",
    "fill",
    "face",
    "warp",
    "smooth",
    "ultra_nr",
    "stems",
    "leveler",
];

/// What every chunk file begins with.
const MAGIC: &[u8; 8] = b"CLMBSER1";

/// The bytes before the entries of a chunk file: its magic and its count.
const HEAD: usize = 12;

/// The bytes of an entry of a chunk file: its item, offset and length.
const ENTRY: usize = 20;

/// The most items of one chunk file: more is a file that is not read.
const MOST_ITEMS: u32 = 1 << 20;

/// The longest chunk file that is read whole to be checked, before the item asked is taken from
/// it; a longer one is checked as it is read through, and its item read alone.
const WHOLE: u64 = 64 << 20;

/// The name of the manifest of a series, in its folder.
pub(super) const MANIFEST: &str = "manifest.json";

/// The key of a series: 32 lowercase hexadecimal digits where it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SeriesKey(pub [u8; 16]);

impl SeriesKey {
    /// The key of the series of `kind` of the media whose identity digest is `media_digest`, of
    /// results decided by `settings`.
    #[must_use]
    pub fn of(kind: &str, media_digest: &str, settings: &Value) -> SeriesKey {
        let named = json!({
            "version": SERIES_VERSION,
            "kind": kind,
            "media": media_digest,
            "settings": settings,
        });
        // The compact JSON of a value, its keys in their order (serde_json's maps are sorted).
        let hash = Sha256::digest(named.to_string().as_bytes());
        let mut key = [0u8; 16];
        key.copy_from_slice(&hash[..16]);
        SeriesKey(key)
    }

    /// It in 32 lowercase hexadecimal digits: the name of the folder of its series.
    #[must_use]
    pub fn hex(self) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut text = String::with_capacity(32);
        for byte in self.0 {
            text.push(char::from(DIGITS[usize::from(byte >> 4)]));
            text.push(char::from(DIGITS[usize::from(byte & 15)]));
        }
        text
    }

    /// The key that 32 lowercase hexadecimal digits are; none of any other text.
    #[must_use]
    pub fn parse(hex: &str) -> Option<SeriesKey> {
        let digits = hex.as_bytes();
        if digits.len() != 32 {
            return None;
        }
        let mut key = [0u8; 16];
        for (at, byte) in key.iter_mut().enumerate() {
            *byte = (digit(digits[2 * at])? << 4) | digit(digits[2 * at + 1])?;
        }
        Some(SeriesKey(key))
    }
}

/// The value of a lowercase hexadecimal digit.
fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// What a series is of: its kind, the identity digest of its media, the settings that decide its
/// results, and the key made of them (`SeriesId::new` makes it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesId {
    pub kind: &'static str,
    pub media: String,
    pub settings: Value,
    pub key: SeriesKey,
}

impl SeriesId {
    /// The series of `kind` of the media whose identity digest is `media_digest`, of results
    /// decided by `settings`.
    #[must_use]
    pub fn new(kind: &'static str, media_digest: &str, settings: Value) -> SeriesId {
        let key = SeriesKey::of(kind, media_digest, &settings);
        SeriesId {
            kind,
            media: media_digest.to_owned(),
            settings,
            key,
        }
    }
}

/// How the items of a series are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// zlib (flate2, level 1) per item.
    Packed,
    /// As given.
    Raw,
}

impl Encoding {
    /// Its name in a manifest.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Packed => "packed",
            Self::Raw => "raw",
        }
    }

    /// An item as it is kept.
    fn encode(self, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
        match self {
            Self::Packed => {
                let unpackable =
                    |error: io::Error| StoreError::Io(format!("an item cannot be packed: {error}"));
                let mut packer = flate2::write::ZlibEncoder::new(
                    Vec::with_capacity(bytes.len() / 2 + 64),
                    flate2::Compression::new(1),
                );
                packer.write_all(bytes).map_err(unpackable)?;
                packer.finish().map_err(unpackable)
            }
            Self::Raw => Ok(bytes.to_vec()),
        }
    }

    /// An item as it was put, of what is kept of it; none where that is not what this encoding
    /// keeps.
    pub(super) fn decode(self, kept: Vec<u8>) -> Option<Vec<u8>> {
        match self {
            Self::Packed => {
                let mut bytes = Vec::with_capacity(kept.len() * 2);
                flate2::read::ZlibDecoder::new(kept.as_slice())
                    .read_to_end(&mut bytes)
                    .ok()?;
                Some(bytes)
            }
            Self::Raw => Some(kept),
        }
    }
}

/// What the derived cache cannot do. Written by hand (the server crate has no `thiserror`):
/// displayed as the message held, and "the cache of AI has no room".
#[derive(Debug)]
pub enum StoreError {
    /// A file or a folder of the cache cannot be read or written: what the system said.
    Io(String),
    /// A file of the cache does not hold what it says.
    Corrupt(String),
    /// There is no room for what was to be written, whatever is deleted.
    Full,
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) | Self::Corrupt(message) => formatter.write_str(message),
            Self::Full => formatter.write_str("the cache of AI has no room"),
        }
    }
}

impl std::error::Error for StoreError {}

/// What the system said of `path`, as the cache says it.
pub(super) fn io_error(path: &Path, error: &io::Error) -> StoreError {
    StoreError::Io(format!(
        "the cache of AI cannot read or write {}: {error}",
        path.display()
    ))
}

/// Whether `kind` may name a folder of the cache: a few lowercase letters, digits and `_`.
#[must_use]
pub fn is_name(kind: &str) -> bool {
    !kind.is_empty()
        && kind.len() <= 32
        && kind
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

// --- chunk files -----------------------------------------------------------------------------

/// Where an item is in a chunk file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) item: i64,
    pub(super) offset: u64,
    pub(super) length: u32,
}

impl Entry {
    /// What it holds, of the bytes of its whole file.
    pub(super) fn of(self, file: &[u8]) -> Option<&[u8]> {
        let start = usize::try_from(self.offset).ok()?;
        let end = start.checked_add(usize::try_from(self.length).ok()?)?;
        file.get(start..end)
    }
}

/// The table of a chunk file, as it was read or written.
#[derive(Debug)]
pub(super) struct Table {
    /// Its entries, in the order of their items.
    pub(super) entries: Vec<Entry>,
    /// How long its file is.
    pub(super) len: u64,
    /// Whether the file was found to hold what its check says since it was read or written.
    pub(super) checked: AtomicBool,
}

impl Table {
    /// The entry of `item`.
    pub(super) fn find(&self, item: i64) -> Option<Entry> {
        self.entries
            .binary_search_by_key(&item, |entry| entry.item)
            .ok()
            .map(|at| self.entries[at])
    }

    /// Mark it checked.
    pub(super) fn set_checked(&self) {
        self.checked.store(true, Ordering::Release);
    }

    /// Whether it was checked.
    pub(super) fn is_checked(&self) -> bool {
        self.checked.load(Ordering::Acquire)
    }
}

/// The name of the chunk file of the chunk `index`.
pub(super) fn chunk_name(index: i64) -> String {
    format!("c{index}.bin")
}

/// The chunk that a file of the name `name` is of, where it is named as a chunk file.
pub(super) fn chunk_index(name: &str) -> Option<i64> {
    name.strip_prefix('c')?.strip_suffix(".bin")?.parse().ok()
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

fn i64_at(bytes: &[u8], at: usize) -> i64 {
    let mut eight = [0u8; 8];
    eight.copy_from_slice(&bytes[at..at + 8]);
    i64::from_le_bytes(eight)
}

/// The count of a chunk file that begins with `head`; none where it does not begin as one.
fn count_of(head: &[u8]) -> Option<u32> {
    if head.len() < HEAD || head[..8] != MAGIC[..] {
        return None;
    }
    let count = u32_at(head, 8);
    (count <= MOST_ITEMS).then_some(count)
}

/// The entries of a chunk file of `len` bytes and `count` items, of the bytes `listed` after its
/// head: none where they are not in the order of their items, each where the one before it ends,
/// and the file as long as they say.
fn entries_of(listed: &[u8], count: u32, len: u64) -> Option<Vec<Entry>> {
    let count = count as usize;
    let mut next = u64::try_from(HEAD + ENTRY * count).ok()?;
    let mut entries: Vec<Entry> = Vec::with_capacity(count);
    for raw in listed.as_chunks::<ENTRY>().0 {
        let entry = Entry {
            item: i64_at(raw, 0),
            offset: u64_at(raw, 8),
            length: u32_at(raw, 16),
        };
        let ordered = entries.last().is_none_or(|last| last.item < entry.item);
        if entry.offset != next || !ordered {
            return None;
        }
        next = next.checked_add(u64::from(entry.length))?;
        entries.push(entry);
    }
    (entries.len() == count && next.checked_add(4)? == len).then_some(entries)
}

/// The table of a chunk file of the bytes `bytes`, its check not looked at; none where it is not
/// one.
pub(super) fn table_of_bytes(bytes: &[u8]) -> Option<Table> {
    let count = count_of(bytes.get(..HEAD)?)?;
    let end = HEAD.checked_add(ENTRY.checked_mul(count as usize)?)?;
    let len = u64::try_from(bytes.len()).ok()?;
    let entries = entries_of(bytes.get(HEAD..end)?, count, len)?;
    Some(Table {
        entries,
        len,
        checked: AtomicBool::new(false),
    })
}

/// Whether the bytes of a chunk file hold what their check says.
pub(super) fn sound(bytes: &[u8]) -> bool {
    let Some(end) = bytes.len().checked_sub(4) else {
        return false;
    };
    crc32fast::hash(&bytes[..end]) == u32_at(bytes, end)
}

/// The items of the bytes of a whole chunk file, as they are kept, by item; none where it is not
/// one, or does not hold what its check says.
pub(super) fn items_of(bytes: &[u8]) -> Option<BTreeMap<i64, Vec<u8>>> {
    let table = table_of_bytes(bytes)?;
    if !sound(bytes) {
        return None;
    }
    table
        .entries
        .iter()
        .map(|entry| Some((entry.item, entry.of(bytes)?.to_vec())))
        .collect()
}

/// The bytes of a chunk file of `items`, as they are kept.
///
/// # Errors
/// More items than a chunk file holds, or an item longer than its entry can say.
pub(super) fn chunk_bytes(items: &BTreeMap<i64, Vec<u8>>) -> Result<Vec<u8>, StoreError> {
    let too_many = || StoreError::Corrupt("a chunk of the cache of AI cannot hold so much".into());
    let count = u32::try_from(items.len()).map_err(|_| too_many())?;
    if count > MOST_ITEMS {
        return Err(too_many());
    }
    let head = HEAD + ENTRY * items.len();
    let payload: usize = items.values().map(Vec::len).sum();
    let mut bytes = Vec::with_capacity(head + payload + 4);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&count.to_le_bytes());
    let mut offset = u64::try_from(head).map_err(|_| too_many())?;
    for (item, kept) in items {
        let length = u32::try_from(kept.len()).map_err(|_| too_many())?;
        bytes.extend_from_slice(&item.to_le_bytes());
        bytes.extend_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(&length.to_le_bytes());
        offset += u64::from(length);
    }
    for kept in items.values() {
        bytes.extend_from_slice(kept);
    }
    let check = crc32fast::hash(&bytes);
    bytes.extend_from_slice(&check.to_le_bytes());
    Ok(bytes)
}

/// `buffer` filled from `from`, or not, where `from` ends before it is full.
fn filled(from: &mut impl io::Read, buffer: &mut [u8]) -> io::Result<bool> {
    match from.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// The table of the chunk file at `path`, its head and entries alone read; none where it is not
/// one.
///
/// # Errors
/// The file cannot be opened or read.
pub(super) fn read_table(path: &Path) -> io::Result<Option<Table>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut head = [0u8; HEAD];
    if !filled(&mut file, &mut head)? {
        return Ok(None);
    }
    let Some(count) = count_of(&head) else {
        return Ok(None);
    };
    // A file too short for its table is no chunk, whatever its table would say.
    let least = u64::try_from(HEAD + ENTRY * count as usize).unwrap_or(u64::MAX);
    if least.saturating_add(4) > len {
        return Ok(None);
    }
    let mut listed = vec![0u8; ENTRY * count as usize];
    if !filled(&mut file, &mut listed)? {
        return Ok(None);
    }
    Ok(entries_of(&listed, count, len).map(|entries| Table {
        entries,
        len,
        checked: AtomicBool::new(false),
    }))
}

/// Whether the chunk file at `path`, of `len` bytes, holds what its check says, read through a
/// mebibyte at a time.
///
/// # Errors
/// The file cannot be opened or read.
fn checked_file(path: &Path, len: u64) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let Some(mut left) = len.checked_sub(4) else {
        return Ok(false);
    };
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0u8; 1 << 20];
    while left > 0 {
        let take = usize::try_from(left.min(1 << 20)).unwrap_or(1 << 20);
        if !filled(&mut file, &mut buffer[..take])? {
            return Ok(false);
        }
        hasher.update(&buffer[..take]);
        left -= take as u64;
    }
    let mut check = [0u8; 4];
    if !filled(&mut file, &mut check)? {
        return Ok(false);
    }
    Ok(hasher.finalize() == u32::from_le_bytes(check))
}

/// `length` bytes from `offset` of the file at `path`; none where it ends before.
///
/// # Errors
/// The file cannot be opened, sought in or read.
fn read_range(path: &Path, offset: u64, length: u32) -> io::Result<Option<Vec<u8>>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0u8; length as usize];
    Ok(filled(&mut file, &mut bytes)?.then_some(bytes))
}

/// What reading an item of a chunk file came to.
pub(super) enum Read {
    /// The item, as it is kept.
    Item(Vec<u8>),
    /// The file does not hold what it says: why.
    Corrupt(&'static str),
    /// The file is no longer there.
    Gone,
}

/// The item of `entry` of the chunk file at `path` of the table `table`, the file checked first
/// where it was not since it was read: read whole where it is short, else read through.
///
/// # Errors
/// The file is there and cannot be read.
pub(super) fn read_entry(path: &Path, table: &Table, entry: Entry) -> Result<Read, StoreError> {
    let gone = |error: &io::Error| error.kind() == io::ErrorKind::NotFound;
    if !table.is_checked() {
        if table.len <= WHOLE {
            let bytes = match std::fs::read(path) {
                Ok(bytes) => bytes,
                Err(error) if gone(&error) => return Ok(Read::Gone),
                Err(error) => return Err(io_error(path, &error)),
            };
            if bytes.len() as u64 != table.len || !sound(&bytes) {
                return Ok(Read::Corrupt("it does not hold what its check says"));
            }
            table.set_checked();
            return Ok(entry
                .of(&bytes)
                .map_or(Read::Corrupt("an item lies outside it"), |item| {
                    Read::Item(item.to_vec())
                }));
        }
        match checked_file(path, table.len) {
            Ok(true) => table.set_checked(),
            Ok(false) => return Ok(Read::Corrupt("it does not hold what its check says")),
            Err(error) if gone(&error) => return Ok(Read::Gone),
            Err(error) => return Err(io_error(path, &error)),
        }
    }
    match read_range(path, entry.offset, entry.length) {
        Ok(Some(bytes)) => Ok(Read::Item(bytes)),
        Ok(None) => Ok(Read::Corrupt("it is shorter than its table says")),
        Err(error) if gone(&error) => Ok(Read::Gone),
        Err(error) => Err(io_error(path, &error)),
    }
}

/// Items as inclusive runs, in order.
pub(super) fn runs_of(mut items: Vec<i64>) -> Ranges {
    items.sort_unstable();
    items.dedup();
    let mut ranges = Ranges::default();
    let mut run: Option<(i64, i64)> = None;
    for item in items {
        run = match run {
            Some((first, last)) if last.checked_add(1) == Some(item) => Some((first, item)),
            Some((first, last)) => {
                ranges.add(first, last);
                Some((item, item))
            }
            None => Some((item, item)),
        };
    }
    if let Some((first, last)) = run {
        ranges.add(first, last);
    }
    ranges
}

// --- a series --------------------------------------------------------------------------------

/// What a series holds that is not written yet.
#[derive(Default)]
struct Pending {
    /// The items put since their chunks were last written, as they are kept, by item.
    items: BTreeMap<i64, Vec<u8>>,
    /// Whether it counts among the series being written, which room is never made of.
    writing: bool,
    /// Of each chunk put to, the numbers of it known to be held: those that its file held when
    /// it was first put to, and those put since. Its file is looked at once, not at each put;
    /// whatever another writer did meanwhile, a chunk written is merged with its file as it is.
    covered: HashMap<i64, BTreeSet<i64>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The series of one key: items by number (a source frame, a block of sound, or what the kind
/// says), in chunks of `chunk` consecutive numbers; written a chunk at a time, read an item at a
/// time; what is held is told as runs.
pub struct Series {
    inner: Arc<Inner>,
    id: SeriesId,
    chunk: u32,
    encoding: Encoding,
    pending: Mutex<Pending>,
}

impl fmt::Debug for Series {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Series")
            .field("id", &self.id)
            .field("chunk", &self.chunk)
            .field("encoding", &self.encoding)
            .finish_non_exhaustive()
    }
}

impl Series {
    /// The series of `id` in `store`, in chunks of `chunk` items (at least one): its folder made
    /// at the first chunk written, its `manifest.json` then written once from `id`.
    ///
    /// # Errors
    /// The kind of `id` cannot name a folder of the cache ([`is_name`]).
    pub fn open(
        store: &Stores,
        id: &SeriesId,
        chunk: u32,
        encoding: Encoding,
    ) -> Result<Series, StoreError> {
        if !is_name(id.kind) {
            return Err(StoreError::Io(format!(
                "the kind of series {} cannot name a folder of the cache of AI",
                id.kind
            )));
        }
        Ok(Series::of(store.inner(), id.clone(), chunk, encoding))
    }

    /// The series of `id` in the cache of `inner`.
    pub(super) fn of(inner: Arc<Inner>, id: SeriesId, chunk: u32, encoding: Encoding) -> Series {
        Series {
            inner,
            id,
            chunk: chunk.max(1),
            encoding,
            pending: Mutex::new(Pending::default()),
        }
    }

    /// What it is of.
    #[must_use]
    pub fn id(&self) -> &SeriesId {
        &self.id
    }

    /// The chunk that `item` is in.
    fn index_of(&self, item: i64) -> i64 {
        item.div_euclid(i64::from(self.chunk))
    }

    /// The first and the last number of the chunk `index`.
    fn numbers(&self, index: i64) -> Option<(i64, i64)> {
        let chunk = i64::from(self.chunk);
        let first = index.checked_mul(chunk)?;
        Some((first, first.checked_add(chunk - 1)?))
    }

    /// The file of the chunk `index`, whether or not it is there; none where the cache keeps
    /// nothing.
    fn path_of(&self, index: i64) -> Option<PathBuf> {
        let dir = self.inner.series_dir(&self.id, false)?;
        Some(dir.join(chunk_name(index)))
    }

    /// The item `item`, decoded; kept in the memory cache of the store (least used first). None
    /// where it is not held, or where its chunk file failed its check or holds it in a form that
    /// does not unpack (the file is then deleted).
    ///
    /// # Errors
    /// Its chunk file is there and cannot be read; or an item put and not yet written does not
    /// unpack.
    pub fn get(&self, item: i64) -> Result<Option<Arc<Vec<u8>>>, StoreError> {
        let key = self.id.key;
        let index = self.index_of(item);
        if let Some(found) = self.inner.remembered(key, item) {
            if let Some(path) = self.path_of(index) {
                self.inner.touch(&path);
            }
            return Ok(Some(found));
        }
        let waiting = lock(&self.pending).items.get(&item).cloned();
        if let Some(kept) = waiting {
            return self
                .encoding
                .decode(kept)
                .map(|bytes| Some(Arc::new(bytes)))
                .ok_or_else(|| StoreError::Corrupt("an item put does not unpack".into()));
        }
        let Some(path) = self.path_of(index) else {
            return Ok(None);
        };
        let Some(kept) = self.inner.read_item(&path, item)? else {
            return Ok(None);
        };
        let Some(bytes) = self.encoding.decode(kept) else {
            self.inner.drop_unpacking(&path, item, self.encoding);
            return Ok(None);
        };
        let bytes = Arc::new(bytes);
        self.inner.remember(key, item, &bytes);
        Ok(Some(bytes))
    }

    /// Whether the item `item` is held: put, or in a chunk file whose table says so.
    #[must_use]
    pub fn has(&self, item: i64) -> bool {
        if lock(&self.pending).items.contains_key(&item)
            || self.inner.is_remembered(self.id.key, item)
        {
            return true;
        }
        self.path_of(self.index_of(item))
            .is_some_and(|path| self.inner.holds(&path, item))
    }

    /// Put an item; its chunk is written (atomically, a temporary file renamed) once all of the
    /// chunk's items are put or held, at [`Series::flush`], or as the series is let go. An item
    /// put again replaces the one before.
    ///
    /// # Errors
    /// The item cannot be packed; or its chunk was whole and could not be written: the cache
    /// cannot be written ([`StoreError::Io`]) or has no room ([`StoreError::Full`]); what was put
    /// of that chunk is then not kept.
    pub fn put(&self, item: i64, bytes: &[u8]) -> Result<(), StoreError> {
        let kept = self.encoding.encode(bytes)?;
        let index = self.index_of(item);
        let looked = lock(&self.pending).covered.contains_key(&index);
        let on_file = if looked {
            Vec::new()
        } else {
            self.held_on_file(index)
        };
        let whole = {
            let mut pending = lock(&self.pending);
            if !pending.writing {
                self.inner.begin_writing(self.id.key);
                pending.writing = true;
            }
            pending.items.insert(item, kept);
            let covered = pending.covered.entry(index).or_default();
            covered.extend(on_file);
            covered.insert(item);
            covered.len() >= self.chunk as usize
        };
        self.inner.forget(self.id.key, item);
        if whole {
            self.write(index)?;
        }
        Ok(())
    }

    /// The numbers of the chunk `index` that its file holds, as its table says; none of a chunk
    /// of one item, which is whole as it is put.
    fn held_on_file(&self, index: i64) -> Vec<i64> {
        let Some((first, last)) = self.numbers(index) else {
            return Vec::new();
        };
        if self.chunk == 1 {
            return Vec::new();
        }
        self.path_of(index).map_or_else(Vec::new, |path| {
            self.inner
                .items_at(&path)
                .into_iter()
                .filter(|item| (first..=last).contains(item))
                .collect()
        })
    }

    /// The chunk `index` written with what was put of it.
    fn write(&self, index: i64) -> Result<(), StoreError> {
        let fresh: BTreeMap<i64, Vec<u8>> = {
            let mut pending = lock(&self.pending);
            let Some((first, last)) = self.numbers(index) else {
                return Ok(());
            };
            let taken: Vec<i64> = pending
                .items
                .range(first..=last)
                .map(|(item, _)| *item)
                .collect();
            taken
                .into_iter()
                .filter_map(|item| pending.items.remove(&item).map(|kept| (item, kept)))
                .collect()
        };
        if fresh.is_empty() {
            return Ok(());
        }
        self.inner
            .write_chunk(&self.id, self.chunk, self.encoding, index, fresh)
    }

    /// Every chunk that something was put of written.
    ///
    /// # Errors
    /// As [`Series::put`], of the first chunk that could not be written.
    pub fn flush(&self) -> Result<(), StoreError> {
        let indices: BTreeSet<i64> = lock(&self.pending)
            .items
            .keys()
            .map(|item| self.index_of(*item))
            .collect();
        for index in indices {
            self.write(index)?;
        }
        Ok(())
    }

    /// The items held (put, or in chunk files), as inclusive runs.
    #[must_use]
    pub fn done(&self) -> Ranges {
        let mut items: Vec<i64> = lock(&self.pending).items.keys().copied().collect();
        items.extend(self.inner.listed(&self.id));
        runs_of(items)
    }

    /// Delete every chunk of it, and what was put and not written.
    ///
    /// # Errors
    /// A file of it cannot be deleted.
    pub fn clear(&self) -> Result<(), StoreError> {
        {
            let mut pending = lock(&self.pending);
            pending.items.clear();
            pending.covered.clear();
        }
        self.inner.clear_series(&self.id)
    }
}

impl Drop for Series {
    fn drop(&mut self) {
        // What was put and not written yet is written as the series is let go, so that a job
        // that stops between chunks (cancelled, yielded or failed) keeps what it made; a chunk
        // that cannot be written now is made again by the job asked again.
        let _ = self.flush();
        let writing = self
            .pending
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .writing;
        if writing {
            self.inner.end_writing(self.id.key);
        }
    }
}
