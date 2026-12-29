//! The project of a directory, read as it is opened and written whole or not at all.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use clavilux_model::{Project, ReadError};

use crate::journal::{self, Digest, Held, JOURNAL_FILE};

/// The name of the file that holds the project.
pub const PROJECT_FILE: &str = "project.json";

/// The name of the file that a project is written to before it takes the place of the last one.
pub const PROJECT_TMP: &str = "project.json.tmp";

/// The name of the file that a project of schema 1 is kept in, as it was, when it is first
/// opened by an engine that writes a later schema (see [`old_schema_file`]).
pub const SCHEMA_1_FILE: &str = "project.schema1.json";

/// A project as it is read; where it was of an earlier schema, that schema and its file; and
/// the digest of its file, where it was asked for.
type Opened = (Project, Option<(u32, Vec<u8>)>, Option<Digest>);

/// The name of the directory that holds what the engine has found out about the media.
pub const CACHE_DIR: &str = "cache";

/// How many times the written project is put in the place of the last one before the engine
/// gives up, where the system refuses for a while (see [`Store::save`]).
const REPLACE_TRIES: u32 = 8;

/// How long the engine waits before it tries a second time to put the project in place. It waits
/// twice as long before each try after that, so all the tries take a little more than a second.
const REPLACE_FIRST_WAIT: Duration = Duration::from_millis(10);

/// A file of the project of at least this many bytes has its digest taken on a thread of its
/// own while it is read as a project, so that the two passes over its bytes take as long as the
/// longer of them; a smaller one has it taken first.
const DIGEST_APART: usize = 4 << 20;

/// The directory of a project.
///
/// It is opened with [`Store::open`], which reads the project in it, and the project is written
/// back with [`Store::save`]. It holds nothing but where the directory is and which snapshot
/// its journal is of, so it is cheap to clone, and its clones are one store: what one of them
/// saves, all of them know.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
    /// The snapshot that records may be added to the journal for (see [`Base`]). Shared by
    /// the clones of the store.
    base: Arc<Mutex<Base>>,
    /// Originals retained while opening, including any edits not present in the opened project.
    recovered_journals: Arc<[crate::journal::JournalBackup]>,
    /// Whether `project.json` was there, and was read, when the store was opened.
    read_a_file: bool,
}

/// What a store knows of the snapshot that records may be added to the journal for:
/// `project.json` as it is on the disk, where the project that was opened, or saved last, is
/// that file with the whole records of `project.journal`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Base {
    /// There is none: the project has to be written whole before a record is kept of it.
    #[default]
    Whole,
    /// It is `project.json`, which has this digest. It is taken from the bytes that were read
    /// as the project was opened, on a thread of its own while they are read as a project, so
    /// that the file is read once.
    Known(Digest),
}

/// Why a project cannot be opened or saved. Each names the file or directory that it is about.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The directory of the project, or a directory in it, cannot be made.
    #[error("cannot make the directory {}: {source}", path.display())]
    CreateDir {
        /// The directory.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The project cannot be read from its file.
    #[error("cannot read {}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The file is empty. A file of the project that this engine has written is never empty,
    /// so the system may have lost what was written last, as it can when the power fails.
    #[error(
        "cannot open {}: it is empty{}",
        path.display(),
        tmp.as_ref().map_or_else(String::new, |tmp| format!(
            "; {} may hold the last project that was saved",
            tmp.display()
        ))
    )]
    Empty {
        /// The file.
        path: PathBuf,
        /// `project.json.tmp`, where there is such a file.
        tmp: Option<PathBuf>,
    },
    /// What the file holds is not JSON, or not text at all.
    #[error("cannot open {}: it is not JSON: {source}", path.display())]
    NotJson {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        source: serde_json::Error,
    },
    /// What the file holds is JSON, but not a project that this engine can open: one of another
    /// schema, one that is not a project, or one that the operations could not have made.
    #[error("cannot open {}: {source}", path.display())]
    NotAProject {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        source: Box<ReadError>,
    },
    /// The project cannot be written, because there is a directory where it is written first.
    /// It has to be taken away by hand. The project that was saved last is still there as it was.
    #[error(
        "cannot write {}: there is a directory in its place, which has to be taken away",
        path.display()
    )]
    Blocked {
        /// `project.json.tmp`.
        path: PathBuf,
    },
    /// A project of schema 1 cannot be kept as it was before it is upgraded, and so is not
    /// opened. It is left as it was.
    #[error("cannot keep the project of schema 1 in {}: {source}", path.display())]
    Keep {
        /// The file that it is to be kept in.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The project cannot be written. The project that was saved last is still there as it was.
    #[error("cannot write {}: {source}", path.display())]
    Write {
        /// The file that could not be written.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// A save of the project panicked, as only a fault of the engine could make it. The project
    /// that was saved last is still there as it was.
    #[error("the save of {} failed with a panic: {message}", path.display())]
    Panicked {
        /// The file of the project.
        path: PathBuf,
        /// What the panic said.
        message: String,
    },
    /// The project was written, but it cannot be put in the place of the one that was saved
    /// last, which is still there as it was.
    #[error("cannot replace {}: {source}", path.display())]
    Replace {
        /// The file of the project.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
}

impl Store {
    /// Open the project of a directory.
    ///
    /// The directory and its `cache/` are made if they are not there. Where there is no
    /// `project.json`, the project is a new one with nothing in it, which is not written until it
    /// is first saved. Otherwise the file is read once, into its bytes, and a project of this
    /// schema is read straight from them by [`Project::from_slice_with`], with no
    /// `serde_json::Value` of the whole of it; any other is read as JSON and then as a project by
    /// [`Project::from_value_upgrading`], as every project was read before, and the two give the
    /// same project. Either checks it; a file that is not a project that this engine can open is
    /// refused, and left as it is.
    ///
    /// A project of an earlier schema, 1, 2 or 3, is read into the schema of this engine (see
    /// `clavilux_model::upgrade`), and is written in it when it is first saved. Before that,
    /// the first time that it is opened, its file is copied as it is to
    /// `project.schema<N>.json`, where `N` is its schema, written whole or not at all, so that
    /// an engine of that schema can still open it. Where that file holds another project of that
    /// schema, as when one was put in the place of another, the file is copied to
    /// `project.schema<N>-<digest>.json` instead (see [`old_schema_file_of`]); a file that is
    /// kept already is never written again. A project that cannot be kept so is not opened.
    ///
    /// A `project.json.tmp` that a save left when the engine ended in the middle of it is taken
    /// away once the project has been read, where it is a file; until then it is kept, as the
    /// last project that was saved may be in it. A directory of that name is left alone, and
    /// saves fail until it is taken away.
    ///
    /// The file is the snapshot of the project, and what was done to it since is in
    /// `project.journal` beside it (see `journal`): the whole records of the journal are done
    /// to the project that was read, in order, and the project that is given is the one that
    /// was kept last. A record at the end that is not whole is dropped and cut off, and a
    /// journal of another snapshot is not read; neither is an error.
    ///
    /// # Errors
    /// A directory cannot be made, the file cannot be read, or what it holds is not JSON or not
    /// a project that this engine can open, or a project of an earlier schema cannot be kept,
    /// or the journal is there and cannot be read. Each error names the file.
    pub fn open(dir: impl Into<PathBuf>) -> Result<(Store, Project), StoreError> {
        Self::open_with(dir, |_| {}, |_| {})
    }

    /// Open a store as [`Store::open`] does, changing what the file holds before the project is
    /// checked: the engine takes away there what it does not take from a project written by
    /// hand or by another program, before that could make the project one that cannot be read.
    /// `prepare` makes the change to the JSON of the file, where the project is read from it,
    /// and `prepare_read` makes the same change to the project, where it is read straight from
    /// the bytes of the file (see [`Project::from_slice_with`]): as the file is read, one of
    /// them is called, once, or neither where there is no file. The two must make the same
    /// change, so that a project is opened as the same project whichever way it is read.
    ///
    /// Records of the journal may put back what was taken away, even one that is refused: a
    /// part of what it did is left where what takes that back is refused too. So where there
    /// was any whole record, done or refused, `prepare_read` is called on the project after
    /// them, whichever way it was read, and it is not checked again. No record tells of this
    /// change: the records that are added later were made on the changed project, and until
    /// the project is written whole, each opening does them to the project as it was before the
    /// change, and changes it only after them. So the change may only take away what nothing
    /// else of the project depends on, and what makes no difference to any operation: to
    /// whether it is refused, or to what else it does.
    ///
    /// # Errors
    /// As [`Store::open`].
    pub fn open_with(
        dir: impl Into<PathBuf>,
        prepare: impl FnOnce(&mut serde_json::Value),
        mut prepare_read: impl FnMut(&mut Project),
    ) -> Result<(Store, Project), StoreError> {
        let mut store = Store {
            dir: dir.into(),
            base: Arc::default(),
            recovered_journals: Arc::default(),
            read_a_file: false,
        };
        for path in [store.dir.clone(), store.cache_dir()] {
            fs::create_dir_all(&path).map_err(|source| StoreError::CreateDir { path, source })?;
        }
        // The file is told from every other by its digest, which costs a pass over it: it is
        // taken, from the bytes that are read, only where there is a journal, which may hold
        // records to do to the project or be added to for it.
        let held = journal::held(&store.dir);
        let read = store.read(prepare, &mut prepare_read, held != Held::Absent)?;
        store.read_a_file = read.is_some();
        let (mut project, old, snapshot) = read.unwrap_or_else(|| (Project::new(), None, None));
        let upgraded = old.is_some();
        if let Some((schema, bytes)) = old {
            store.keep_old(schema, &bytes)?;
        }
        // A journal of no record is not read: it holds nothing to do to the project.
        let recovered = journal::recover(
            &store.dir,
            snapshot.filter(|_| held == Held::Records),
            &mut project,
        )?;
        // Done or not: one that was refused may have left a part of what it did.
        if recovered.records > 0 {
            prepare_read(&mut project);
        }
        let base = match (held, recovered.base) {
            (Held::Bare, _) => snapshot.map_or(Base::Whole, Base::Known),
            (_, Some(digest)) => Base::Known(digest),
            (_, None) => Base::Whole,
        };
        // A project of an earlier schema is written whole, in the schema of this engine, before
        // a record is kept of it: its file is not what this engine reads the records against.
        store.set_base(if upgraded { Base::Whole } else { base });
        store.recovered_journals = recovered.backups.into();
        let tmp = store.dir.join(PROJECT_TMP);
        if fs::symlink_metadata(&tmp).is_ok_and(|meta| meta.is_file()) {
            // The next save writes over it anyway, so it does not matter if this fails.
            let _ = fs::remove_file(&tmp);
        }
        Ok((store, project))
    }

    /// Whether `project.json` was there, and was read, when the store was opened: where it was
    /// not, the project is a new one, which names nothing of what the folder may hold.
    #[must_use]
    pub fn read_a_file(&self) -> bool {
        self.read_a_file
    }

    /// Journals retained while opening. Only an item whose `missing` is true warrants a
    /// warning about absent edits; a snapshot mismatch after a crash is not such a warning.
    #[must_use]
    pub fn recovered_journals(&self) -> &[crate::journal::JournalBackup] {
        &self.recovered_journals
    }

    /// Read the project from its file; none where there is no file. Gives back the schema and
    /// the file too where the project was of an earlier schema, and the digest of the file where
    /// `digest` asks for it.
    ///
    /// The file is read once, into its bytes, which are let go once the project is read from
    /// them (unless they are of an earlier schema, and are to be kept): a project of this schema
    /// is read straight from them, and only another is made a `serde_json::Value` first.
    fn read(
        &self,
        prepare: impl FnOnce(&mut serde_json::Value),
        prepare_read: impl FnOnce(&mut Project),
        digest: bool,
    ) -> Result<Option<Opened>, StoreError> {
        let path = self.project_path();
        let bytes = match crate::journal::read_counted(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(StoreError::Read { path, source }),
        };
        let (straight, snapshot) = read_and_digest(&bytes, digest, |bytes| {
            Project::from_slice_with(bytes, prepare_read)
        });
        match straight {
            Ok(Some(project)) => return Ok(Some((project, None, snapshot))),
            Ok(None) => {}
            Err(source) => {
                return Err(StoreError::NotAProject {
                    path,
                    source: Box::new(source),
                })
            }
        }
        if bytes.iter().all(u8::is_ascii_whitespace) {
            let tmp = self.dir.join(PROJECT_TMP);
            let tmp = tmp.is_file().then_some(tmp);
            return Err(StoreError::Empty { path, tmp });
        }
        let mut value = match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(value) => value,
            Err(source) => return Err(StoreError::NotJson { path, source }),
        };
        prepare(&mut value);
        match Project::from_value_upgrading(value) {
            Ok((project, upgraded)) => Ok(Some((
                project,
                upgraded.map(|schema| (schema, bytes)),
                snapshot,
            ))),
            Err(source) => Err(StoreError::NotAProject {
                path,
                source: Box::new(source),
            }),
        }
    }

    /// Keep the file of a project of an earlier schema as it was, unless it was kept before: in
    /// `project.schema<N>.json`, or where that holds another project of that schema, in
    /// `project.schema<N>-<digest>.json`.
    fn keep_old(&self, schema: u32, bytes: &[u8]) -> Result<(), StoreError> {
        let first = self.dir.join(old_schema_file(schema));
        let path = match fs::read(&first) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => first,
            Ok(kept) if kept == bytes => return Ok(()),
            // Another project, or what cannot be read and so is not written over either.
            _ => {
                let other = self.dir.join(old_schema_file_of(schema, bytes));
                if fs::symlink_metadata(&other).is_ok() {
                    return Ok(());
                }
                other
            }
        };
        let tmp = self.dir.join(format!(
            "{}.tmp",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        let kept = File::create(&tmp)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            })
            .and_then(|()| replace(&tmp, &path));
        kept.map_err(|source| {
            if fs::symlink_metadata(&tmp).is_ok_and(|meta| meta.is_file()) {
                let _ = fs::remove_file(&tmp);
            }
            StoreError::Keep { path, source }
        })
    }

    /// The directory of the project.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file that holds the project.
    #[must_use]
    pub fn project_path(&self) -> PathBuf {
        self.dir.join(PROJECT_FILE)
    }

    /// The directory that holds what the engine has found out about the media.
    #[must_use]
    pub fn cache_dir(&self) -> PathBuf {
        self.dir.join(CACHE_DIR)
    }

    /// The file that holds the journal of the project: what was done to it since
    /// `project.json` was last written.
    #[must_use]
    pub fn journal_path(&self) -> PathBuf {
        self.dir.join(JOURNAL_FILE)
    }

    /// The digest of `project.json` as it is on the disk, where records may be added to the
    /// journal for it; none where the project has to be written whole first.
    pub(crate) fn base(&self) -> Option<Digest> {
        match *self.base.lock().unwrap_or_else(PoisonError::into_inner) {
            Base::Known(digest) => Some(digest),
            Base::Whole => None,
        }
    }

    /// Set what [`Store::base`] gives, for every clone of the store.
    fn set_base(&self, base: Base) {
        *self.base.lock().unwrap_or_else(PoisonError::into_inner) = base;
    }

    /// Write the project, whole or not at all.
    ///
    /// It is written as pretty JSON with a newline at the end to `project.json.tmp`, which is
    /// flushed to the disk and then put in the place of `project.json` in one step, so that the
    /// file of the project is always either the one that was saved last or this one. On Unix the
    /// directory is flushed too, where the system allows it. If anything fails, `project.json` is
    /// left as it was and `project.json.tmp` is taken away.
    ///
    /// On Windows a program that looks into files as they are written, such as a scanner of
    /// viruses or an indexer, may hold `project.json` open for a moment and so keep it from being
    /// replaced. Where the system refuses so, the engine tries again a few times, waiting a little
    /// longer each time, for a little more than a second in all.
    ///
    /// Once the project is in place, its journal is begun again with no records, written and
    /// put in place in the same way: the records that were in it are of the project before,
    /// and all that they did is in the project that was written. The engine may end between
    /// any two of these steps, and what is then opened is the project that was kept last (see
    /// `journal` for each step). Where the journal cannot be begun, the project is saved all
    /// the same; the journal that is left is of the project before and is not read, and the
    /// project is written whole again at its next change.
    ///
    /// Two saves of the same directory must not be made at once, as both write
    /// `project.json.tmp`: while a [`Saver`](crate::Saver) of the directory exists, the project
    /// is saved only through it.
    ///
    /// # Errors
    /// The project cannot be written, or cannot be put in place. The project that was saved last
    /// is still there as it was, and so is its journal.
    pub fn save(&self, project: &Project) -> Result<(), StoreError> {
        self.save_with(project, replace)
    }

    /// [`Store::save`], with what puts the written file in the place of the last one given, so
    /// that the tests can make it fail.
    fn save_with(
        &self,
        project: &Project,
        commit_snapshot: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> Result<(), StoreError> {
        journal::before_snapshot(&self.dir, self.base())?;
        let tmp = self.dir.join(PROJECT_TMP);
        let mut digest = None;
        let written = serde_json::to_vec_pretty(project)
            .map_err(io::Error::from)
            .and_then(|mut bytes| {
                bytes.push(b'\n');
                digest = Some(journal::digest(&bytes));
                let mut file = File::create(&tmp)?;
                file.write_all(&bytes)?;
                file.sync_all()
            });
        if let Err(source) = written {
            if tmp.is_dir() {
                return Err(StoreError::Blocked { path: tmp });
            }
            // It may not be there: either way there is nothing more to do.
            let _ = fs::remove_file(&tmp);
            return Err(StoreError::Write { path: tmp, source });
        }
        let path = self.project_path();
        // Keep one previous validated snapshot for manual recovery. Only
        // rotate a file matching the journal base: an external edit must
        // never replace the last known-good backup with corrupted bytes.
        let previous = self
            .base()
            .filter(|base| Some(*base) != digest)
            .and_then(|base| {
                fs::read(&path)
                    .ok()
                    .filter(|bytes| journal::digest(bytes) == base)
            });
        if let Some(previous) = previous {
            let backup = self.dir.join("project.previous.json");
            let pending = self.dir.join("project.previous.json.tmp");
            if let Ok(mut file) = File::create_new(&pending) {
                let saved = file.write_all(&previous).and_then(|()| file.sync_all());
                drop(file);
                if saved.and_then(|()| replace(&pending, &backup)).is_err() {
                    let _ = fs::remove_file(&pending);
                }
            }
        }
        if let Err(source) = commit_snapshot(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(StoreError::Replace { path, source });
        }
        // The file is now this project, and the journal beside it is of the one before: it is
        // not read, by its head, until it is begun again here. Records are added only once it
        // is; where it cannot be, the project is written whole again at its next change.
        let begun = digest.filter(|digest| journal::start(&self.dir, digest).is_ok());
        self.set_base(begun.map_or(Base::Whole, Base::Known));
        #[cfg(unix)]
        {
            // So that the new name of the file is on the disk too. Not every file system allows
            // a directory to be flushed, and the project is written either way.
            if let Ok(dir) = File::open(&self.dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }
}

/// The name of the file that a project of schema 1 is kept in where `project.schema1.json` holds
/// another: `project.schema1-<digest>.json` (see [`old_schema_file_of`]).
#[must_use]
pub fn schema_1_file_of(bytes: &[u8]) -> String {
    old_schema_file_of(1, bytes)
}

/// The name of the file that a project of an earlier schema is kept in, as it was, when it is
/// first opened by this engine: `project.schema<N>.json`.
#[must_use]
pub fn old_schema_file(schema: u32) -> String {
    format!("project.schema{schema}.json")
}

/// The name of the file that a project of an earlier schema is kept in where
/// `project.schema<N>.json` holds another: `project.schema<N>-<digest>.json`, where the digest
/// is the first 12 hexadecimal digits of the SHA-256 of the file.
#[must_use]
pub fn old_schema_file_of(schema: u32, bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    use sha2::{Digest, Sha256};
    let mut name = format!("project.schema{schema}-");
    for byte in &Sha256::digest(bytes)[..6] {
        let _ = write!(name, "{byte:02x}");
    }
    name + ".json"
}

/// What `read` gives for `bytes`, and their digest where `digest` asks for it: taken on a thread
/// of its own while `read` reads them, where they are many (see [`DIGEST_APART`]), so that the
/// file is read once and the digest costs no time of its own; else, or where no thread can be
/// made, taken here.
fn read_and_digest<T>(
    bytes: &[u8],
    digest: bool,
    read: impl FnOnce(&[u8]) -> T,
) -> (T, Option<Digest>) {
    if !digest {
        return (read(bytes), None);
    }
    if bytes.len() < DIGEST_APART {
        let digest = journal::digest(bytes);
        return (read(bytes), Some(digest));
    }
    thread::scope(|scope| {
        let apart = thread::Builder::new()
            .name("project digest".to_owned())
            .spawn_scoped(scope, || journal::digest(bytes));
        let read = read(bytes);
        let digest = match apart.map(thread::ScopedJoinHandle::join) {
            Ok(Ok(digest)) => digest,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(_) => journal::digest(bytes),
        };
        (read, Some(digest))
    })
}

/// Put the file `from` in the place of the file `to`, in one step.
///
/// [`fs::rename`] replaces a file that is there on Windows as well as on Unix. Where Windows
/// refuses because another program has `to` open for a moment, it is tried again.
pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    retrying(|| fs::rename(from, to))
}

/// Do something to a file, and do it again a few times, waiting a little longer each time, while
/// Windows refuses it because another program has the file open.
pub(crate) fn retrying<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut wait = REPLACE_FIRST_WAIT;
    for _ in 1..REPLACE_TRIES {
        match act() {
            Err(error) if refused_for_a_while(&error) => {
                thread::sleep(wait);
                wait *= 2;
            }
            done => return done,
        }
    }
    act()
}

/// Whether the system refused to replace a file because another program has it open, which it
/// may stop doing in a moment.
fn refused_for_a_while(error: &io::Error) -> bool {
    /// What Windows says when another program has the file open and does not let it be
    /// replaced: `ERROR_SHARING_VIOLATION`, and `ERROR_LOCK_VIOLATION`. A file that is being
    /// deleted, or that a scanner has open in another way, is refused as `ERROR_ACCESS_DENIED`,
    /// which is the kind `PermissionDenied`.
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    cfg!(windows)
        && (error.kind() == io::ErrorKind::PermissionDenied
            || matches!(
                error.raw_os_error(),
                Some(SHARING_VIOLATION | LOCK_VIOLATION)
            ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_that_cannot_be_put_in_place_leaves_the_last_one_and_no_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        store.save(&Project::new()).unwrap();
        let before = fs::read(store.project_path()).unwrap();

        let error = store
            .save_with(&Project::sample(), |from, _| {
                // The project was written whole before it was to be put in place.
                assert_eq!(
                    fs::read(from).unwrap(),
                    [
                        serde_json::to_vec_pretty(&Project::sample()).unwrap(),
                        b"\n".to_vec()
                    ]
                    .concat()
                );
                Err(io::Error::other("the disk is gone"))
            })
            .unwrap_err();

        assert!(matches!(error, StoreError::Replace { .. }), "{error}");
        let message = error.to_string();
        assert!(message.contains(PROJECT_FILE), "{message}");
        assert!(message.contains("the disk is gone"), "{message}");
        assert_eq!(fs::read(store.project_path()).unwrap(), before);
        assert!(!dir.path().join(PROJECT_TMP).exists());
    }

    #[test]
    fn a_store_says_whether_it_read_a_project_json_and_a_saver_says_it_too() {
        let dir = tempfile::tempdir().unwrap();
        // None there: a new project, which names nothing of what the folder holds.
        let (store, project) = Store::open(dir.path()).unwrap();
        assert!(!store.read_a_file());
        assert_eq!(project, Project::new());
        store.save(&Project::sample()).unwrap();
        // Still what was there when it was opened.
        assert!(!store.read_a_file());
        let (opened, _) = Store::open(dir.path()).unwrap();
        assert!(opened.read_a_file());
        let saver = crate::Saver::new(opened.clone(), |_| {}).unwrap();
        assert!(saver.read_a_file());
    }

    #[test]
    fn the_digest_of_a_file_opened_beside_a_journal_of_no_record_is_of_the_bytes_that_were_read() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path()).unwrap();
        store.save(&Project::sample()).unwrap();
        let file = fs::read(store.project_path()).unwrap();
        assert_eq!(journal::held(dir.path()), Held::Bare);

        let (opened, _) = Store::open(dir.path()).unwrap();
        // The file is not read again for the digest: what is in its place now does not change it.
        fs::write(store.project_path(), b"{}").unwrap();
        assert_eq!(opened.base(), Some(journal::digest(&file)));
    }

    #[test]
    fn a_large_file_has_its_digest_taken_beside_what_reads_it_and_a_small_one_first() {
        let large = vec![b' '; DIGEST_APART + 1];
        for bytes in [&large[..], b"{}".as_slice()] {
            let (read, digest) = read_and_digest(bytes, true, <[u8]>::len);
            assert_eq!((read, digest), (bytes.len(), Some(journal::digest(bytes))));
            assert_eq!(
                read_and_digest(bytes, false, <[u8]>::len),
                (bytes.len(), None)
            );
        }
    }

    #[test]
    fn only_a_refusal_of_windows_that_may_pass_is_tried_again() {
        let not_found = io::Error::from(io::ErrorKind::NotFound);
        assert!(!refused_for_a_while(&not_found));
        let sharing = io::Error::from_raw_os_error(32);
        assert_eq!(refused_for_a_while(&sharing), cfg!(windows));
    }

    #[test]
    fn an_error_that_will_not_pass_is_given_back_at_once() {
        let mut tries = 0;
        let error = retrying(|| -> io::Result<()> {
            tries += 1;
            Err(io::Error::from(io::ErrorKind::NotFound))
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(tries, 1);
    }
}
