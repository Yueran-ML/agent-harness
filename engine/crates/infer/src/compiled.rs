//! What `CoreML` compiles of the models that run on the graphics card of a Mac, kept on disk.
//!
//! ONNX Runtime makes a model of `CoreML` of the graph of each session on the card and compiles
//! it, which takes seconds for a large model, at every start unless what it compiled is kept (its
//! `ModelCacheDirectory`). It names what it keeps by the path of the model's file and the shape of
//! its graph alone, and takes a folder that is there as compiled: a file replaced at its path,
//! other dimensions fixed, another version of the runtime, or a compiling cut short as the engine
//! ended would be read as they were. So each session is given a folder of its own,
//! `<ai>/coreml/<file>/<identity>/<dims>`:
//!
//! - `<file>` names the model's file by its canonical path (that of its folder, where the file
//!   itself is not there);
//! - `<identity>` names what the file is: its SHA-256 and those of the files that it reads beside
//!   it, as they were checked (each hashed once for each size and time of change, so never again
//!   for this), and the library of ONNX Runtime that compiles it, by its path, size and time of
//!   change;
//! - `<dims>` names the dimensions that the session fixes.
//!
//! Each is the first [`NAME_DIGITS`] hexadecimal digits of a SHA-256. A folder is taken as
//! compiled only once a session was made with it (`<dims>.done` beside it): one without that is
//! deleted before it is used, and so is one that no session could be made with. As a file is
//! used, what was kept of it as it was before (each other `<identity>`) is deleted, and all that
//! was kept of it as it is removed ([`forget`]). Nothing outside `<ai>/coreml/<file>` is ever
//! deleted for it, and nothing at all is made or deleted where `<ai>/coreml` is a link to another
//! folder (nor where `<file>` is, as a session is made). The folder of a file is locked while a
//! session of it is made (`<file>/lock`), so that two engines never compile into the same folder
//! at once: one that waits [`LOCK_WITHIN`] for the other makes its session without what is kept.
//! A session whose folder cannot be made ready for another reason, or that cannot be made with
//! its folder (its making fails or panics), is made without what is kept as well
//! (`crate::runtime`): what is kept never sends a model that runs on the card to the processor.
//! A folder that no session could be made with is not given again until the engine starts again,
//! and why is noted.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};

/// The folder of the data root that what `CoreML` compiles is kept in.
pub const FOLDER: &str = "coreml";

/// The file in the folder of a model's file that is locked while a session of it is made.
const LOCK: &str = "lock";

/// How many hexadecimal digits of a SHA-256 name each folder.
const NAME_DIGITS: usize = 16;

/// How long the folder of a file is waited for while another engine makes a session of it.
const LOCK_WITHIN: Duration = Duration::from_mins(2);

/// How often a folder that is locked is looked at again.
const LOCK_EVERY: Duration = Duration::from_millis(50);

/// The folder that `CoreML` keeps what it compiled of one session in, and what names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Compiled {
    /// `<ai>/coreml/<file>`.
    file: PathBuf,
    /// `<identity>`.
    identity: String,
    /// `<dims>`.
    dims: String,
}

impl Compiled {
    /// What is kept of the session of the model's file at `path` with the dimensions `dims`
    /// fixed, under the data root `root`: `digests` are the name and SHA-256 of each file of the
    /// session (the file first, then those that it reads beside it), and `library` is the
    /// library of ONNX Runtime that compiles it, where it is known.
    pub(crate) fn of(
        root: &Path,
        path: &Path,
        digests: &[(String, String)],
        library: Option<&Path>,
        dims: &[(String, i64)],
    ) -> Compiled {
        let mut identity = Sha256::new();
        for (name, digest) in digests {
            identity.update(format!("{name}\0{}\n", digest.to_ascii_lowercase()));
        }
        let compiler = library.and_then(|library| {
            let library = std::fs::canonicalize(library).ok()?;
            let metadata = std::fs::metadata(&library).ok()?;
            let modified = crate::session::modified_us(&metadata)?;
            Some((library, metadata.len(), modified))
        });
        match compiler {
            Some((library, size, modified)) => {
                identity.update(library.as_os_str().as_encoded_bytes());
                identity.update(format!("\0{size}\0{modified}\n"));
            }
            None => identity.update("no library\n"),
        }
        let mut sorted = dims.to_vec();
        sorted.sort();
        let mut fixed = Sha256::new();
        for (name, size) in &sorted {
            fixed.update(format!("{name}\0{size}\n"));
        }
        Compiled {
            file: file_folder(root, path),
            identity: name_of(&identity.finalize()),
            dims: name_of(&fixed.finalize()),
        }
    }

    /// The folder that `CoreML` keeps the compiled model of the session in.
    pub(crate) fn folder(&self) -> PathBuf {
        self.file.join(&self.identity).join(&self.dims)
    }

    /// What says that [`Compiled::folder`] holds a model compiled whole: a session was made
    /// with it.
    fn done(&self) -> PathBuf {
        self.file
            .join(&self.identity)
            .join(format!("{}.done", self.dims))
    }

    /// Make the folder ready to be compiled into or read, the folder of the file locked until
    /// what is returned is let go ([`LOCK_WITHIN`] waited for at most): what was kept of the file
    /// as it was before is deleted, and the folder of the session too where it holds no model
    /// compiled whole.
    ///
    /// # Errors
    /// As [`Compiled::prepare_within`].
    pub(crate) fn prepare(&self) -> std::io::Result<Prepared<'_>> {
        self.prepare_within(LOCK_WITHIN)
    }

    /// As [`Compiled::prepare`], the folder of the file waited for `within` at most.
    ///
    /// # Errors
    /// A folder cannot be made, read or deleted, or the lock cannot be taken (the system's
    /// reason); the folder of the file is still locked after `within` ([`ErrorKind::TimedOut`]);
    /// or `<ai>/coreml` or the folder of the file is a link to another folder, which nothing is
    /// made or deleted in.
    pub(crate) fn prepare_within(&self, within: Duration) -> std::io::Result<Prepared<'_>> {
        // The data root is made as it is named, through any links on its way; `<ai>/coreml` and
        // then the folder of the file are made one at a time (`make_folder`), the second only
        // once the first is known not to be a link, so that nothing is made in another folder.
        if let Some(root) = self.file.parent().and_then(Path::parent) {
            std::fs::create_dir_all(root)?;
        }
        for folder in [self.file.parent(), Some(self.file.as_path())]
            .into_iter()
            .flatten()
        {
            make_folder(folder)?;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.file.join(LOCK))?;
        let until = Instant::now() + within;
        loop {
            if crate::session::Cancel::poll().is_err() {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(LOCK_EVERY);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(std::io::Error::new(
                        ErrorKind::TimedOut,
                        "another engine makes a session of the file",
                    ));
                }
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        for entry in std::fs::read_dir(&self.file)? {
            let entry = entry?;
            let name = entry.file_name();
            if name != LOCK && name != self.identity.as_str() {
                remove(&entry.path())?;
            }
        }
        // A link where the folder of the identity is would lead what is deleted in it elsewhere.
        let identity = self.file.join(&self.identity);
        if std::fs::symlink_metadata(&identity).is_ok_and(|metadata| !metadata.is_dir()) {
            remove(&identity)?;
        }
        let done = self.done().is_file();
        if !done {
            remove(&self.folder())?;
        }
        std::fs::create_dir_all(self.folder())?;
        Ok(Prepared {
            compiled: self,
            done,
            _lock: lock,
        })
    }
}

/// The folder of a session made ready ([`Compiled::prepare`]), the folder of its file locked
/// until it is let go.
pub(crate) struct Prepared<'a> {
    compiled: &'a Compiled,
    /// Whether it holds a model compiled whole.
    done: bool,
    _lock: File,
}

impl Prepared<'_> {
    /// Whether the folder holds a model compiled whole, which `CoreML` reads and does not compile
    /// again.
    pub(crate) fn done(&self) -> bool {
        self.done
    }

    /// Delete what was compiled into the folder, so that it is compiled again.
    ///
    /// # Errors
    /// The folder cannot be deleted or made again (the system's reason).
    pub(crate) fn renew(&mut self) -> std::io::Result<()> {
        self.done = false;
        remove(&self.compiled.done())?;
        remove(&self.compiled.folder())?;
        std::fs::create_dir_all(self.compiled.folder())
    }

    /// Say whether a session was made with the folder: it is then taken as compiled whole, and
    /// else deleted. The folder of the file is let go.
    pub(crate) fn made(self, made: bool) {
        if made {
            if !self.done {
                let _ = File::create(self.compiled.done());
            }
        } else {
            let _ = remove(&self.compiled.done());
            let _ = remove(&self.compiled.folder());
        }
    }
}

/// Delete all that is kept of the model's file at `path` under the data root `root`, of whatever
/// it was, as the file is removed. Nothing is deleted where `<ai>/coreml` is a link to another
/// folder.
pub(crate) fn forget(root: &Path, path: &Path) {
    let kept = root.join(FOLDER);
    if std::fs::symlink_metadata(&kept).is_ok_and(|metadata| metadata.is_dir()) {
        let _ = remove(&file_folder(root, path));
    }
}

/// `<ai>/coreml/<file>` of the model's file at `path`: named by its canonical path, or by the
/// canonical path of its folder where the file is not there.
fn file_folder(root: &Path, path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(path)
        .ok()
        .or_else(|| {
            let folder = std::fs::canonicalize(path.parent()?).ok()?;
            Some(folder.join(path.file_name()?))
        })
        .unwrap_or_else(|| path.to_owned());
    root.join(FOLDER).join(name_of(&Sha256::digest(
        canonical.as_os_str().as_encoded_bytes(),
    )))
}

/// Make the folder at `path`, in a folder that is there, where it is not there already, and
/// make sure that it is not a link to another folder. A link at `path` is never followed: the
/// folder is not made where one is, and nothing is made in what it links to.
///
/// # Errors
/// The folder cannot be made or read (the system's reason), or it is a link to another folder.
fn make_folder(path: &Path) -> std::io::Result<()> {
    if let Err(error) = std::fs::create_dir(path) {
        if error.kind() != ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(std::io::Error::other(format!(
            "{} is a link to another folder",
            path.display()
        )));
    }
    Ok(())
}

/// Delete what is at `path`: a folder with all that it holds, a file, or a link itself (never
/// what it links to). Nothing there is nothing to delete.
fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The name of a folder of a digest: its first [`NAME_DIGITS`] hexadecimal digits.
fn name_of(digest: &[u8]) -> String {
    let mut name = crate::session::hex(digest);
    name.truncate(NAME_DIGITS);
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of `bytes` at `path`, its folders made.
    fn write(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn digests(file: &str, with: &[(&str, &str)]) -> Vec<(String, String)> {
        std::iter::once(("model.onnx", file))
            .chain(with.iter().copied())
            .map(|(name, digest)| (name.to_owned(), digest.to_owned()))
            .collect()
    }

    fn dims(pairs: &[(&str, i64)]) -> Vec<(String, i64)> {
        pairs
            .iter()
            .map(|&(name, size)| (name.to_owned(), size))
            .collect()
    }

    #[test]
    fn what_is_compiled_is_kept_by_the_file_what_it_is_and_the_dimensions_that_are_fixed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ai");
        let model = root.join("models/fake/1/model.onnx");
        let other = root.join("models/fake/1/other.onnx");
        let library = dir.path().join("libonnxruntime.dylib");
        write(&model, b"a model");
        write(&other, b"another model");
        write(&library, b"a library");
        let square = dims(&[("height", 512), ("width", 512)]);
        let kept = |path: &Path, digests: &[(String, String)], dims: &[(String, i64)]| {
            Compiled::of(&root, path, digests, Some(&library), dims)
        };
        let first = kept(&model, &digests("aa", &[]), &square);
        // The same file, as it was, with the same dimensions: the same folder, whatever order
        // the dimensions are given in.
        assert_eq!(first, kept(&model, &digests("aa", &[]), &square));
        let turned = dims(&[("width", 512), ("height", 512)]);
        assert_eq!(first, kept(&model, &digests("AA", &[]), &turned));
        assert!(first.folder().starts_with(root.join(FOLDER)));
        assert_eq!(
            first.folder().strip_prefix(&root).unwrap().iter().count(),
            4
        );
        // Other dimensions: another folder beside it.
        let wide = kept(
            &model,
            &digests("aa", &[]),
            &dims(&[("height", 512), ("width", 768)]),
        );
        assert_eq!((&wide.file, &wide.identity), (&first.file, &first.identity));
        assert_ne!(wide.dims, first.dims);
        assert_ne!(
            first.dims,
            kept(&model, &digests("aa", &[]), &[]).dims,
            "no dimension fixed"
        );
        // The file changed, or what it reads beside it: another identity of the same file.
        for changed in [
            digests("bb", &[]),
            digests("aa", &[("model.onnx.data", "cc")]),
        ] {
            let again = kept(&model, &changed, &square);
            assert_eq!((&again.file, &again.dims), (&first.file, &first.dims));
            assert_ne!(again.identity, first.identity, "{changed:?}");
        }
        // Another library of ONNX Runtime, or none known: another identity too.
        let unknown = Compiled::of(&root, &model, &digests("aa", &[]), None, &square);
        assert_ne!(unknown.identity, first.identity);
        std::fs::write(&library, b"another library").unwrap();
        assert_ne!(
            kept(&model, &digests("aa", &[]), &square).identity,
            first.identity
        );
        // Another file: another folder of its own.
        let beside = kept(&other, &digests("aa", &[]), &square);
        assert_ne!(beside.file, first.file);
    }

    #[test]
    fn the_folder_of_a_file_is_known_by_its_canonical_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ai");
        let model = root.join("models/fake/1/model.onnx");
        write(&model, b"a model");
        let roundabout = root.join("models/fake/1/../1/model.onnx");
        let digests = digests("aa", &[]);
        assert_eq!(
            Compiled::of(&root, &model, &digests, None, &[]),
            Compiled::of(&root, &roundabout, &digests, None, &[])
        );
    }

    #[test]
    fn a_folder_is_taken_as_compiled_only_once_a_session_was_made_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ai");
        let model = root.join("models/fake/1/model.onnx");
        write(&model, b"a model");
        let compiled = Compiled::of(&root, &model, &digests("aa", &[]), None, &[]);
        let compiling = compiled.folder().join("model.mlmodelc");
        // A compiling cut short: what it left is deleted before the folder is used again.
        let prepared = compiled.prepare().unwrap();
        assert!(!prepared.done());
        write(&compiling, b"half of it");
        drop(prepared);
        let prepared = compiled.prepare().unwrap();
        assert!(!prepared.done());
        assert!(compiled.folder().is_dir() && !compiling.exists());
        // A session made with it: what it holds is read the next time.
        write(&compiling, b"all of it");
        prepared.made(true);
        let mut prepared = compiled.prepare().unwrap();
        assert!(prepared.done());
        assert_eq!(std::fs::read(&compiling).unwrap(), b"all of it");
        // Compiled again where what was compiled cannot be read.
        prepared.renew().unwrap();
        assert!(!prepared.done() && compiled.folder().is_dir() && !compiling.exists());
        write(&compiling, b"all of it, again");
        prepared.made(true);
        assert!(compiled.prepare().unwrap().done());
        // No session could be made with it: it is deleted.
        let prepared = compiled.prepare().unwrap();
        prepared.made(false);
        assert!(!compiled.folder().exists());
        assert!(!compiled.prepare().unwrap().done());
    }

    #[test]
    fn what_was_kept_of_a_file_as_it_was_before_is_deleted_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ai");
        let model = root.join("models/fake/1/model.onnx");
        let other = root.join("models/fake/1/other.onnx");
        write(&model, b"a model");
        write(&other, b"another model");
        let before = Compiled::of(&root, &model, &digests("aa", &[]), None, &[]);
        let beside = Compiled::of(&root, &other, &digests("aa", &[]), None, &[]);
        for compiled in [&before, &beside] {
            let prepared = compiled.prepare().unwrap();
            write(&compiled.folder().join("model.mlmodelc"), b"compiled");
            prepared.made(true);
        }
        // What a link in the folder of the file leads to is not deleted with the link.
        let outside = dir.path().join("outside");
        write(&outside.join("kept"), b"not of the cache");
        std::os::unix::fs::symlink(&outside, before.file.join("link")).unwrap();
        // The file is replaced: what was kept of it before is deleted as it is used.
        let after = Compiled::of(&root, &model, &digests("bb", &[]), None, &[]);
        assert_eq!(after.file, before.file);
        let prepared = after.prepare().unwrap();
        assert!(!prepared.done());
        prepared.made(true);
        assert!(!before.file.join(&before.identity).exists());
        assert!(!before.file.join("link").exists());
        assert!(after.folder().is_dir());
        // What is kept of another file, the model itself, and what the link led to are there.
        assert!(beside.prepare().unwrap().done());
        assert!(model.is_file() && other.is_file());
        assert!(outside.join("kept").is_file());
    }

    #[test]
    fn all_that_was_kept_of_a_file_is_deleted_as_it_is_removed_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ai");
        let model = root.join("models/fake/1/model.onnx");
        let other = root.join("models/fake/1/other.onnx");
        write(&model, b"a model");
        write(&other, b"another model");
        let kept: Vec<Compiled> = [
            (&model, &[][..]),
            (&model, &[("height", 512)][..]),
            (&other, &[][..]),
        ]
        .into_iter()
        .map(|(path, fixed)| {
            let compiled = Compiled::of(&root, path, &digests("aa", &[]), None, &dims(fixed));
            compiled.prepare().unwrap().made(true);
            compiled
        })
        .collect();
        forget(&root, &model);
        assert!(!kept[0].file.exists());
        assert!(kept[2].prepare().unwrap().done());
        assert!(model.is_file() && other.is_file());
        // Its folder known as the file is no longer there.
        std::fs::remove_file(&other).unwrap();
        forget(&root, &other);
        assert!(!kept[2].file.exists());
    }

    /// All that is under the folder at `path`, links not followed, in order.
    fn all_under(path: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut folders = vec![path.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    folders.push(entry.path());
                }
                found.push(entry.path());
            }
        }
        found.sort();
        found
    }

    #[test]
    fn nothing_is_made_or_deleted_where_the_folder_of_coreml_or_of_a_file_is_a_link_to_another() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ai");
        let model = root.join("models/fake/1/model.onnx");
        let other = root.join("models/fake/1/other.onnx");
        write(&model, b"a model");
        write(&other, b"another model");
        let elsewhere = dir.path().join("elsewhere");
        let compiled = Compiled::of(&root, &model, &digests("aa", &[]), None, &[]);
        let kept = elsewhere
            .join(compiled.file.file_name().unwrap())
            .join("kept");
        write(&kept, b"not ours to delete");
        // Where `<ai>/coreml` is a link to another folder, nothing is made or deleted in that
        // folder: not the folder of a file that has none there either.
        std::os::unix::fs::symlink(&elsewhere, root.join(FOLDER)).unwrap();
        let there = all_under(&elsewhere);
        assert!(compiled.prepare().is_err());
        forget(&root, &model);
        let beside = Compiled::of(&root, &other, &digests("aa", &[]), None, &[]);
        assert!(beside.prepare().is_err());
        assert_eq!(all_under(&elsewhere), there);
        // Nor where the folder of the file is a link to another folder.
        std::fs::remove_file(root.join(FOLDER)).unwrap();
        std::fs::create_dir(root.join(FOLDER)).unwrap();
        let linked = dir.path().join("linked");
        write(&linked.join("kept"), b"not ours to delete");
        std::os::unix::fs::symlink(&linked, &compiled.file).unwrap();
        let there = all_under(&linked);
        assert!(compiled.prepare().is_err());
        assert_eq!(all_under(&linked), there);
        // Nor through a link where the folder of an identity of the file is: the link alone is.
        std::fs::remove_file(&compiled.file).unwrap();
        let identity = compiled.file.join(&compiled.identity);
        std::fs::create_dir_all(&compiled.file).unwrap();
        let led = elsewhere.join("led");
        write(
            &led.join(&compiled.dims).join("kept"),
            b"not ours to delete",
        );
        std::os::unix::fs::symlink(&led, &identity).unwrap();
        let prepared = compiled.prepare().unwrap();
        assert!(!prepared.done());
        prepared.made(false);
        assert!(led.join(&compiled.dims).join("kept").is_file());
        assert!(!identity.is_symlink());
    }

    #[test]
    fn the_folder_of_a_file_is_made_ready_by_one_engine_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ai");
        let model = root.join("models/fake/1/model.onnx");
        write(&model, b"a model");
        let compiled = Compiled::of(&root, &model, &digests("aa", &[]), None, &[]);
        let held = compiled.prepare().unwrap();
        let waited = Instant::now();
        let error = compiled
            .prepare_within(Duration::from_millis(200))
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert!(waited.elapsed() >= Duration::from_millis(200));
        held.made(true);
        assert!(compiled
            .prepare_within(Duration::from_millis(200))
            .unwrap()
            .done());
    }
}
