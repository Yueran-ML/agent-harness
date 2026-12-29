//! The journal of a project: what was done to it since its file was last written whole.
//!
//! The file of a project, `project.json`, is its **snapshot**: the whole project, as pretty
//! JSON. Writing it costs what the project holds, whatever changed. So a change is not kept by
//! writing it again: a **record** of the change is put at the end of `project.journal`, which
//! costs what the change holds. The project of a directory is then its snapshot with the
//! records of its journal done to it, in order ([`recover`], as
//! [`Store::open`](crate::Store::open) opens it), and the snapshot is written again only now
//! and then (see [`Saver`](crate::Saver)), after which the journal
//! begins again with no records ([`start`]).
//!
//! # What the file holds
//!
//! A head of 52 bytes, then the records, one after another. Numbers are little-endian.
//!
//! ```text
//! head     8  "COLJRNL1"
//!          4  the schema of the operations in the records (that of the project)
//!         32  the digest of the snapshot that the records were done to: the SHA-256 of its
//!             file, with the carriage return before each newline left out ([`digest`])
//!          8  the first 8 bytes of the SHA-256 of the 44 bytes before
//! record   4  the length of what it holds, in bytes
//!          8  its number: 1 for the first record of the file, and one more for each after
//!          8  the first 8 bytes of the SHA-256 of: the 32 bytes of the snapshot in the head,
//!             the number, the length, and what it holds
//!          …  what it holds: {"next_id": …, "done": […]} as compact JSON ([`Entry`])
//! ```
//!
//! A record holds the operations of one revision as they were done, with every id that the
//! engine gave, and the `next_id` of the project after them: what every client is told of a
//! change, a step back or forth, or a change of the engine that is no step. Doing them again to
//! the project before makes the project after, with the same ids (`clavilux_model::history`).
//!
//! # What is read of it
//!
//! Only the records at the beginning that are whole: each with the number that follows the one
//! before, all its bytes there, and its check right. Reading stops at the first that is not,
//! which is what a record that was being written when the power failed looks like, and what is
//! after it is preserved before truncation. A journal whose head names another snapshot or
//! schema, or has no readable head, is preserved before the next journal replaces it. Each
//! copy is flushed and never overwrites a different copy. Only certainly missing edits are
//! reported to clients; a journal left behind an already-written snapshot is not an alarm.
//!
//! # Why the order of the files is safe
//!
//! A snapshot is written by [`Store::save`](crate::Store::save) in this order, and the engine may end between any
//! two steps. `S0` is the snapshot before, `J0` its journal, `S1` the project that is saved,
//! which holds all that the records of `J0` did (whoever saves takes the project and all the
//! records that are not yet written together, and writes none of those records).
//!
//! 1. `project.json.tmp` is written and flushed. Ended here: `S0`, `J0`, and a temporary file
//!    that the next open takes away. Opening gives `S0` with `J0` done to it, the project as it
//!    was last kept.
//! 2. `project.json.tmp` takes the place of `project.json`, in one step. Ended here: `S1` and
//!    `J0`. The head of `J0` names `S0`, not `S1`, so `J0` is not read: opening gives `S1`,
//!    and nothing is done twice.
//! 3. `project.journal.tmp` is written with a head that names `S1` and no records, and flushed.
//!    Ended here: as after 2, and a temporary file that the next open takes away.
//! 4. `project.journal.tmp` takes the place of `project.journal`, in one step. Now `S1` and a
//!    journal of `S1` with no records.
//!
//! Records are put at the end of the journal and flushed, by one thread at a time. Ended in
//! the middle of that: the journal ends in a record that is not whole, which is dropped when
//! it is read, and cut off before the journal is added to again ([`Appender::open`]).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use clavilux_model::{apply_done, Op, OpError, Project, SCHEMA};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::store::{replace, retrying, StoreError};

/// How far this process has come in reading projects: the bytes of `project.json` and of
/// journals read, and the records done again. It only grows, so that whoever waits for a
/// project to open can tell a read that goes on from one that hangs.
static READ: AtomicU64 = AtomicU64::new(0);

/// How far this process has come in reading projects (see `READ`): a count that grows while a
/// project and its journal are read and replayed, and stands still while a read hangs.
#[must_use]
pub fn reading_progress() -> u64 {
    READ.load(Ordering::Relaxed)
}

/// The bytes of the file at `path`, read a mebibyte at a time, each counted in
/// [`reading_progress`] as it is read; an error as [`fs::read`] gives it.
pub(crate) fn read_counted(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut bytes = Vec::new();
    let mut block = vec![0_u8; 1 << 20];
    loop {
        let read = match file.read(&mut block) {
            Ok(0) => return Ok(bytes),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        bytes.extend_from_slice(&block[..read]);
        READ.fetch_add(wide(read), Ordering::Relaxed);
    }
}

/// The name of the file that holds the journal of the project.
pub const JOURNAL_FILE: &str = "project.journal";

/// The name of the file that a journal is written to before it takes the place of the last one.
pub const JOURNAL_TMP: &str = "project.journal.tmp";

/// The name of the file that a journal is copied to, as it was, where one of its whole records
/// could not be done to the project again, before it is cut off there as the project is opened.
pub const JOURNAL_REFUSED: &str = "project.journal.refused";

/// Why the original journal was retained before recovery could discard its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupReason {
    /// Whole records could not be applied to this project.
    Refused,
    /// The journal uses another operation schema.
    Schema,
    /// The journal belongs to another snapshot, or no snapshot is present.
    Snapshot,
    /// Its header cannot be read as a journal header.
    Unknown,
    /// Bytes after the complete prefix were retained before truncation.
    Tail,
}

impl BackupReason {
    fn suffix(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Schema => "schema",
            Self::Snapshot => "snapshot",
            Self::Unknown => "unknown",
            Self::Tail => "tail",
        }
    }
}

/// An untouched copy of a journal, kept in the project's directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JournalBackup {
    /// The retained original, never overwritten or deleted by recovery.
    pub path: PathBuf,
    /// What prevented all of the journal from being used.
    pub reason: BackupReason,
    /// Whether whole edits are certainly absent from the opened project. A snapshot mismatch
    /// alone does not prove that: a crash after saving the snapshot is normal.
    pub missing: bool,
}

/// Recovery's project base, complete-record count and retained journals.
pub(crate) struct Recovered {
    pub records: usize,
    pub base: Option<Digest>,
    pub backups: Vec<JournalBackup>,
}

/// Compare existing copies by their bytes, in bounded blocks, without adding a content hash.
fn same_bytes(file: &mut File, bytes: &[u8]) -> io::Result<bool> {
    if file.metadata()?.len() != wide(bytes.len()) {
        return Ok(false);
    }
    let mut block = [0_u8; 16 * 1024];
    for part in bytes.chunks(block.len()) {
        file.read_exact(&mut block[..part.len()])?;
        if block[..part.len()] != *part {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether the file that is at `path` already holds `bytes` and could be flushed. Anything else
/// (another kind of file, other bytes, a file that cannot be read, or opened for writing to be
/// flushed: read-only, or held by another program) only means that this name is not the copy,
/// so that the next one is tried: none of them may keep a project from opening.
fn same_and_flushed(path: &Path, bytes: &[u8]) -> bool {
    if !fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()) {
        return false;
    }
    let same = File::open(path).and_then(|mut file| same_bytes(&mut file, bytes));
    same.unwrap_or(false)
        && OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|file| file.sync_all())
            .is_ok()
}

/// Keep the bytes before any destructive recovery step. A failed or partial copy stays for
/// inspection; a later attempt uses another name. Identical complete copies are reused only
/// after another successful flush, so a previous flush failure cannot authorize truncation. A
/// name whose file cannot be read or flushed is passed over ([`same_and_flushed`]): only a new
/// copy that cannot be made and flushed is an error.
fn preserve(
    dir: &Path,
    bytes: &[u8],
    reason: BackupReason,
    missing: bool,
) -> Result<JournalBackup, StoreError> {
    let mut number = 0_u64;
    loop {
        let stem = format!("{JOURNAL_FILE}.{}", reason.suffix());
        let path = dir.join(if number == 0 {
            stem
        } else {
            format!("{stem}.{number}")
        });
        let keep = || -> io::Result<bool> {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                        // Only the create_new winner may remove this unfinished copy.
                        drop(file);
                        let _ = fs::remove_file(&path);
                        return Err(error);
                    }
                    Ok(true)
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    Ok(same_and_flushed(&path, bytes))
                }
                Err(error) => Err(error),
            }
        };
        if keep().map_err(|source| StoreError::Write {
            path: path.clone(),
            source,
        })? {
            #[cfg(unix)]
            File::open(dir)
                .and_then(|file| file.sync_all())
                .map_err(|source| StoreError::Write {
                    path: dir.to_path_buf(),
                    source,
                })?;
            let backup = JournalBackup {
                path,
                reason,
                missing,
            };
            // The path as text, whatever it holds: `json!` of a path that is not Unicode panics.
            let logged = serde_json::json!({
                "path": backup.path.to_string_lossy(),
                "reason": backup.reason,
                "missing": backup.missing,
            });
            eprintln!(
                "{}",
                serde_json::json!({"kind": "journal_preserved", "backup": logged})
            );
            return Ok(backup);
        }
        number = number.checked_add(1).ok_or_else(|| StoreError::Write {
            path,
            source: io::Error::other("no unused journal backup name remains"),
        })?;
    }
}

/// A whole-save fallback must obey the same preservation rule as the appender. In particular,
/// a failed backup must not turn an append failure into permission to replace the journal.
pub(crate) fn before_snapshot(dir: &Path, base: Option<Digest>) -> Result<(), StoreError> {
    let path = dir.join(JOURNAL_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => return Err(StoreError::Read { path, source }),
    };
    if bytes.len() <= HEAD {
        return Ok(());
    }
    let reason = match header_of(&bytes) {
        Some((schema, _)) if schema != SCHEMA => BackupReason::Schema,
        Some((_, held)) if Some(held) == base => {
            let whole =
                records(&bytes, &held).and_then(|records| records.last().map(|record| record.end));
            if whole == Some(bytes.len()) {
                return Ok(());
            }
            BackupReason::Tail
        }
        Some(_) => BackupReason::Snapshot,
        None => BackupReason::Unknown,
    };
    preserve(dir, &bytes, reason, false)?;
    Ok(())
}

/// A checked header's schema and snapshot. Record framing can then be checked even when the
/// current engine cannot apply that schema, without parsing its operations.
fn header_of(bytes: &[u8]) -> Option<(u32, Digest)> {
    let head = bytes.get(..HEAD)?;
    if head[..8] != MAGIC || head[44..] != check(&[&head[..44]]) {
        return None;
    }
    Some((
        u32::from_le_bytes(head[8..12].try_into().ok()?),
        head[12..44].try_into().ok()?,
    ))
}

/// The digest of the file of a project ([`digest`]): what tells a snapshot from every other,
/// whichever line ends its file has.
pub type Digest = [u8; 32];

/// What a journal begins with.
const MAGIC: [u8; 8] = *b"COLJRNL1";

/// The bytes of the head of a journal.
const HEAD: usize = 52;

/// The bytes of a record before what it holds.
const FRAME: usize = 20;

/// The digest of the file of a project, given all that the file holds: its SHA-256, with the
/// carriage return before each newline left out, and no other.
///
/// Git for Windows, as it is set up by default, checks a text file out with `\r\n` for each
/// `\n` of it, and leaves a binary one, such as the journal, as it is. No newline is in a
/// string of JSON but as an escape, so the file is the same snapshot either way, and its
/// journal is read beside both. The engine writes no carriage return: the digest of a file that
/// it wrote is the SHA-256 of all of it.
#[must_use]
pub fn digest(bytes: &[u8]) -> Digest {
    let mut hasher = Sha256::new();
    // Where the bytes begin that the hasher was not given yet.
    let mut from = 0;
    // A file that the engine wrote has none to leave out, which a quick pass tells. In any
    // other, one pass finds them all, however many there are.
    if bytes.contains(&b'\r') {
        for (at, pair) in bytes.windows(2).enumerate() {
            if pair == b"\r\n" {
                hasher.update(&bytes[from..at]);
                from = at + 1;
            }
        }
    }
    hasher.update(&bytes[from..]);
    let mut digest = [0; 32];
    digest.copy_from_slice(hasher.finalize().as_slice());
    digest
}

/// The first 8 bytes of the SHA-256 of `parts`, one after another.
fn check(parts: &[&[u8]]) -> [u8; 8] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    let mut check = [0; 8];
    check.copy_from_slice(&hasher.finalize()[..8]);
    check
}

/// The head of a journal of the snapshot `base`.
fn head(base: &Digest) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    head[..8].copy_from_slice(&MAGIC);
    head[8..12].copy_from_slice(&SCHEMA.to_le_bytes());
    head[12..44].copy_from_slice(base);
    let check = check(&[&head[..44]]);
    head[44..].copy_from_slice(&check);
    head
}

/// The check of the record `number` of a journal of `base`, which holds `payload`.
fn record_check(base: &Digest, number: u64, length: u32, payload: &[u8]) -> [u8; 8] {
    check(&[
        &base[..],
        &number.to_le_bytes()[..],
        &length.to_le_bytes()[..],
        payload,
    ])
}

/// The record `number` of a journal of `base`, which holds `payload`, as it is written.
fn frame(base: &Digest, number: u64, payload: &[u8]) -> io::Result<Vec<u8>> {
    let length = u32::try_from(payload.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "a record of the journal cannot hold 4 GiB",
        )
    })?;
    let mut frame = Vec::with_capacity(FRAME + payload.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(&number.to_le_bytes());
    frame.extend_from_slice(&record_check(base, number, length, payload));
    frame.extend_from_slice(payload);
    Ok(frame)
}

/// A number of bytes or of records, as the journal counts them.
fn wide(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// A whole record of a journal, as it is read.
#[derive(Clone, Copy, Debug)]
struct Record<'a> {
    /// What it holds.
    payload: &'a [u8],
    /// Where it ends in the file.
    end: usize,
}

/// The whole records at the beginning of a journal, where it is a journal of the snapshot
/// `base` and of the schema of this engine; none where it is not (see the module's docs).
fn records<'a>(bytes: &'a [u8], base: &Digest) -> Option<Vec<Record<'a>>> {
    if bytes.get(..HEAD)? != head(base).as_slice() {
        return None;
    }
    let mut records = Vec::new();
    let mut at = HEAD;
    let mut number = 1_u64;
    while let Some(record) = record_at(bytes, at, base, number) {
        at = record.end;
        number += 1;
        records.push(record);
    }
    Some(records)
}

/// The record that begins at `at`, where it is whole and is the record `number`.
fn record_at<'a>(bytes: &'a [u8], at: usize, base: &Digest, number: u64) -> Option<Record<'a>> {
    let start = at.checked_add(FRAME)?;
    let frame = bytes.get(at..start)?;
    let length = u32::from_le_bytes(frame[..4].try_into().ok()?);
    let stored = u64::from_le_bytes(frame[4..12].try_into().ok()?);
    let end = start.checked_add(usize::try_from(length).ok()?)?;
    let payload = bytes.get(start..end)?;
    let whole = stored == number && frame[12..] == record_check(base, number, length, payload);
    whole.then_some(Record { payload, end })
}

/// What a record of the journal holds: one revision of the project, as every client is told
/// of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The `next_id` of the project after the operations.
    pub next_id: u64,
    /// The operations as they were done, in order, each with every id that the engine gave.
    pub done: Vec<Op>,
}

/// An [`Entry`] that is written without its operations being copied.
#[derive(Serialize)]
struct Written<'a> {
    next_id: u64,
    done: &'a [Op],
}

/// What the record of a revision holds, as it is written: the operations that were done and
/// the `next_id` of the project after them.
///
/// # Errors
/// An operation cannot be written as JSON, as none that the engine did can.
pub fn entry(next_id: u64, done: &[Op]) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&Written { next_id, done })
}

impl Entry {
    /// Do to `project` what the record tells, all of it or none: the project is given the
    /// `next_id` of the record first, where that is not lower than its own, so that the ids in
    /// the operations are taken as ids that the engine made, and the operations are done as a
    /// step is done again.
    ///
    /// # Errors
    /// An operation is refused, which those that the engine did to the same project are not.
    /// The project is then as it was, unless what takes an operation back is refused too, by a
    /// fault of the model: what that operation did is then left.
    pub fn replay(self, project: &mut Project) -> Result<(), OpError> {
        let before = project.next_id;
        // It never goes back, and no record of the engine gives a lower one. With one that is not
        // above the ids of the project, a thing that is taken away could not be put back: not as
        // this record or a later one is taken back, nor by an undo once the project is open.
        project.next_id = self.next_id.max(before);
        let mut inverses = Vec::with_capacity(self.done.len());
        for op in self.done {
            match apply_done(project, op) {
                Ok((_, inverse)) => inverses.push(inverse),
                Err(error) => {
                    // Taken back last first, as an undo takes a step back. Each was just done
                    // to this project, so none of them is refused, unless by a fault of the
                    // model.
                    for inverse in inverses.into_iter().rev() {
                        let _ = apply_done(project, inverse);
                    }
                    project.next_id = before;
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}

/// How much the journal of a directory holds, by its length alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// There is no journal.
    Absent,
    /// No more than a head: no record to do to the project, whatever snapshot it is of.
    Bare,
    /// More than a head: records, or what is left of one, or what is no journal at all.
    Records,
}

/// How much the journal of `dir` holds.
pub(crate) fn held(dir: &Path) -> Held {
    match fs::metadata(dir.join(JOURNAL_FILE)) {
        Ok(meta) if meta.is_file() && meta.len() <= wide(HEAD) => Held::Bare,
        Ok(_) => Held::Records,
        Err(_) => Held::Absent,
    }
}

/// Do the records to `project`, in order, and give how many of them were done: all of them,
/// or those before the first that is not an entry or that the project refuses.
fn replay(project: &mut Project, records: &[Record<'_>]) -> usize {
    for (at, record) in records.iter().enumerate() {
        let Ok(entry) = serde_json::from_slice::<Entry>(record.payload) else {
            return at;
        };
        if entry.replay(project).is_err() {
            return at;
        }
        READ.fetch_add(1, Ordering::Relaxed);
    }
    records.len()
}

/// Bring `project`, which was read from the snapshot of `dir`, up to what its journal tells,
/// and leave the journal holding just what was done; `snapshot` is the digest of the file of
/// the snapshot, or none where there is no such file, or where the journal holds no record
/// ([`held`]) and the digest was not taken for it.
///
/// Gives the preserved copies, how many whole records there were, and the snapshot that records may be
/// added for: `snapshot` itself, or none where the project is to be written whole before any
/// record is kept of it, as it is where there is no snapshot, and where the journal holds more
/// than was done and could not be cut.
///
/// - A journal of another snapshot or schema is preserved without replaying it.
/// - What follows the whole records, a record that was being written when the engine ended, is
///   preserved and cut off.
/// - A whole record that is not an entry, or that the project refuses, could only be made by a
///   fault of the engine or by another program: the records before it are done, the journal is
///   copied as it was to a new `project.journal.refused[.N]`, then cut before that record.
/// - A `project.journal.tmp` that a save left is taken away.
///
/// # Errors
/// The journal cannot be read, or its required copy cannot be written and flushed.
pub(crate) fn recover(
    dir: &Path,
    snapshot: Option<Digest>,
    project: &mut Project,
) -> Result<Recovered, StoreError> {
    let tmp = dir.join(JOURNAL_TMP);
    if fs::symlink_metadata(&tmp).is_ok_and(|meta| meta.is_file()) {
        // The next save writes over it anyway, so it does not matter if this fails.
        let _ = fs::remove_file(&tmp);
    }
    let mut recovered = Recovered {
        records: 0,
        base: snapshot,
        backups: Vec::new(),
    };
    let path = dir.join(JOURNAL_FILE);
    let bytes = match read_counted(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(recovered),
        Err(source) => return Err(StoreError::Read { path, source }),
    };
    if bytes.len() <= HEAD {
        return Ok(recovered);
    }
    let header = header_of(&bytes);
    let reason = match (header, snapshot) {
        (Some((schema, _)), _) if schema != SCHEMA => Some(BackupReason::Schema),
        (Some((_, old)), Some(base)) if old == base => None,
        (Some(_), _) => Some(BackupReason::Snapshot),
        (None, _) => Some(BackupReason::Unknown),
    };
    if let Some(reason) = reason {
        // Edits are certainly missing where whole records of this project's snapshot cannot be
        // read, and where whole records were kept of a snapshot that is not there at all.
        let missing = header.is_some_and(|(_, base)| {
            let whole = record_at(&bytes, HEAD, &base, 1).is_some();
            match reason {
                BackupReason::Schema => Some(base) == snapshot && whole,
                BackupReason::Snapshot => snapshot.is_none() && whole,
                _ => false,
            }
        });
        recovered
            .backups
            .push(preserve(dir, &bytes, reason, missing)?);
        return Ok(recovered);
    }
    let base = snapshot.expect("a matching header needs a snapshot");
    let Some(records) = records(&bytes, &base) else {
        unreachable!("the complete current header was checked above");
    };
    recovered.records = records.len();
    let done = replay(project, &records);
    let whole = done.checked_sub(1).map_or(HEAD, |last| records[last].end);
    if whole == bytes.len() {
        return Ok(recovered);
    }
    let refused = done < records.len();
    let reason = if refused {
        BackupReason::Refused
    } else {
        BackupReason::Tail
    };
    recovered
        .backups
        .push(preserve(dir, &bytes, reason, refused)?);
    // Where it cannot be cut, no record is added to it: the project is written whole at its
    // first change, and this journal is then of another snapshot. Until then, opening the
    // directory again does what was done here.
    recovered.base = cut(&path, whole).is_ok().then_some(base);
    Ok(recovered)
}

/// Cut the journal at `path` off after its first `length` bytes, and flush it.
fn cut(path: &Path, length: usize) -> io::Result<()> {
    let file = retrying(|| OpenOptions::new().write(true).open(path))?;
    file.set_len(wide(length))?;
    file.sync_all()
}

/// Begin the journal of `dir` again, for the snapshot `base`, with no records: written to
/// `project.journal.tmp`, flushed, and put in the place of `project.journal` in one step, so
/// that the journal is always either the one before or this one (see the module's docs for
/// why either is right).
///
/// # Errors
/// The journal cannot be written or put in place. The one before is left as it was, and is of
/// another snapshot than `base`, so that it is not read.
pub(crate) fn start(dir: &Path, base: &Digest) -> io::Result<()> {
    let tmp = dir.join(JOURNAL_TMP);
    let begun = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(&head(base))?;
            file.sync_all()
        })
        .and_then(|()| replace(&tmp, &dir.join(JOURNAL_FILE)));
    if begun.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    #[cfg(unix)]
    {
        // So that the new name of the file is on the disk too, where the system allows it.
        if let Ok(dir) = File::open(dir) {
            let _ = dir.sync_all();
        }
    }
    begun
}

/// The journal of a directory as records are added to it.
///
/// It holds no file open between two additions, so that the journal can be put in place
/// again ([`start`]) on every system: it keeps where the journal is, which snapshot it is of,
/// and how much it holds.
#[derive(Debug)]
pub(crate) struct Appender {
    path: PathBuf,
    base: Digest,
    /// The number of the next record.
    next: u64,
    /// The bytes that the journal holds, its head too.
    bytes: u64,
    /// The records that the journal holds.
    records: u64,
}

impl Appender {
    /// The journal of `dir` for the snapshot `base`, to add records to: the one that is there,
    /// where it is of that snapshot, with what follows its whole records cut off; else one
    /// that is begun in its place ([`start`]).
    ///
    /// The whole records that are there must be in the project of whoever adds to it: they
    /// are, where the directory was opened by [`recover`], which leaves no others.
    ///
    /// # Errors
    /// The journal cannot be read, cut or begun.
    pub(crate) fn open(dir: &Path, base: Digest) -> io::Result<Appender> {
        let path = dir.join(JOURNAL_FILE);
        let held = match fs::read(&path) {
            Ok(bytes) => {
                let records = records(&bytes, &base);
                let whole = records
                    .as_ref()
                    .map(|records| records.last().map_or(HEAD, |last| last.end));
                if bytes.len() > HEAD && whole.is_none_or(|whole| whole < bytes.len()) {
                    let reason = if whole.is_some() {
                        BackupReason::Tail
                    } else {
                        match header_of(&bytes) {
                            Some((schema, _)) if schema != SCHEMA => BackupReason::Schema,
                            Some(_) => BackupReason::Snapshot,
                            None => BackupReason::Unknown,
                        }
                    };
                    preserve(dir, &bytes, reason, false).map_err(io::Error::other)?;
                }
                records.map(|records| {
                    (
                        records.len(),
                        whole.expect("records have a prefix"),
                        bytes.len(),
                    )
                })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let (count, whole) = if let Some((count, whole, length)) = held {
            if whole < length {
                cut(&path, whole)?;
            }
            (count, whole)
        } else {
            start(dir, &base)?;
            (0, HEAD)
        };
        Ok(Appender {
            path,
            base,
            next: wide(count) + 1,
            bytes: wide(whole),
            records: wide(count),
        })
    }

    /// Add a record for each of `payloads`, in order, and flush them: all are written at once,
    /// and are in the journal when this gives back. Gives the bytes that were written.
    ///
    /// # Errors
    /// The journal cannot be written. Some of the records may then be in it and some not, so
    /// it must not be added to again before the project is written whole.
    pub(crate) fn append(&mut self, payloads: &[Vec<u8>]) -> io::Result<u64> {
        let mut batch = Vec::new();
        let mut number = self.next;
        for payload in payloads {
            batch.extend_from_slice(&frame(&self.base, number, payload)?);
            number += 1;
        }
        let mut file = retrying(|| OpenOptions::new().append(true).open(&self.path))?;
        file.write_all(&batch)?;
        file.sync_data()?;
        let written = wide(batch.len());
        self.next = number;
        self.bytes = self.bytes.saturating_add(written);
        self.records = self.records.saturating_add(wide(payloads.len()));
        Ok(written)
    }

    /// The snapshot that the journal is of.
    pub(crate) fn base(&self) -> Digest {
        self.base
    }

    /// The bytes that the journal holds, its head too.
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The records that the journal holds.
    pub(crate) fn records(&self) -> u64 {
        self.records
    }
}

#[cfg(test)]
mod tests;
