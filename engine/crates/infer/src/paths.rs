//! Where inference keeps what it uses (§12.2 of the photo tiers spec):
//!
//! - the data root `<ai>`: `%LOCALAPPDATA%\Clavilux` on Windows, the folder that the desktop's
//!   main process downloads into (it computes the same path), else `ai` in this user's folder of
//!   Clavilux (`%CLAVILUX_HOME%`, else `.clavilux` in the home folder); `CLAVILUX_AI_HOME`
//!   names another, for tests and development. Where the folder of the default name is not
//!   there and the one that an older version, Columbina, made is (`%LOCALAPPDATA%\Columbina`,
//!   `.columbina`), that one is used, as it is until it is renamed ([`current_or_former`]); an
//!   engine that finds `%LOCALAPPDATA%\Columbina` so, which the desktop renames as it starts,
//!   renames it itself, and uses it where it cannot;
//! - the CPU runtime, shipped beside the engine as `onnxruntime/onnxruntime.dll` in the folder of
//!   its executable (`onnxruntime/libonnxruntime.dylib` on macOS, which runs the card too);
//!   `CLAVILUX_ORT` names another in development, as the library itself or the folder that
//!   holds it;
//! - the runtimes downloaded on demand: `<ai>/runtime/<id>/<version>/<file>` (the GPU runtime of
//!   Windows, ONNX Runtime with `DirectML`);
//! - the models: `<ai>/models/<id>/<version>/<file>`, each with its part `<file>.part` while it is
//!   downloaded, and `imported.json` beside them where files were imported by hand;
//! - on macOS, what `CoreML` compiles of the models that run on the card:
//!   `<ai>/coreml/<file>/<identity>/<dims>` (`crate::compiled`);
//! - the settings: `<ai>/ai.json`, the device wanted;
//! - the memo of the files hashed: `<ai>/hashes.json`, the SHA-256 of each file checked at its
//!   size and time of change, so that a start does not hash gigabytes again (§8.1 of the video
//!   AI spec).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::registry::{Entry, Kind, Registry};
use crate::InferError;

/// The variable of the environment that names the data root.
pub const AI_HOME_VARIABLE: &str = "CLAVILUX_AI_HOME";

/// The variable of the environment that names the CPU runtime: its library, or the folder that
/// holds it.
pub const ORT_VARIABLE: &str = "CLAVILUX_ORT";

/// The name of the file in an entry's folder that records the SHA-256 of each file imported by
/// hand (`{"files": {"<name>": "<sha256>"}}`).
pub const IMPORTED: &str = "imported.json";

/// The variable of the environment that names this user's folder of what every project shares.
pub const HOME_VARIABLE: &str = "CLAVILUX_HOME";

/// That folder in the home folder, where the variable does not name one.
pub const HOME_FOLDER: &str = ".clavilux";

/// That folder as an older version of the program, Columbina, named it.
pub const FORMER_HOME_FOLDER: &str = ".columbina";

/// The data root in the local application data of Windows.
const LOCAL_FOLDER: &str = "Clavilux";

/// The data root there as an older version named it.
const FORMER_LOCAL_FOLDER: &str = "Columbina";

/// The name of the settings' file in the data root.
pub const SETTINGS: &str = "ai.json";

/// The name of the memo of the files hashed in the data root
/// (`{"<path>": {"size", "modified_us", "sha256"}}`).
pub const HASHES: &str = "hashes.json";

/// The folder beside the engine's executable that the CPU runtime is shipped in.
const SHIPPED_FOLDER: &str = "onnxruntime";

/// Where inference keeps what it uses: the data root, and the library of the CPU runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
    cpu: Option<PathBuf>,
    /// The data root as an older version named it, where the root is found by its default
    /// name and that folder is not used (see [`current_or_former`]).
    former_root: Option<PathBuf>,
    /// The data root of the former name renamed, or not, as these paths were found
    /// ([`current_or_renamed`]).
    renamed: Option<Renamed>,
}

/// The data root of an older version renamed by the engine, where the desktop had not renamed
/// it (an engine that runs without the desktop): from where, to where, and why it could not be,
/// where it could not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    pub from: PathBuf,
    pub to: PathBuf,
    pub error: Option<String>,
}

impl Paths {
    /// The paths of this process: its environment (`CLAVILUX_AI_HOME`, `LOCALAPPDATA`,
    /// `CLAVILUX_HOME`, the home folder, `CLAVILUX_ORT`) and the folder of its executable.
    #[must_use]
    pub fn from_env() -> Paths {
        let executable = std::env::current_exe().ok();
        Paths::from_lookup(&variable, executable.as_deref().and_then(Path::parent))
    }

    /// The paths that an environment read through `lookup` gives, with `executable_dir` the
    /// folder of the engine's executable, where it is known.
    #[must_use]
    pub fn from_lookup(
        lookup: &dyn Fn(&str) -> Option<OsString>,
        executable_dir: Option<&Path>,
    ) -> Paths {
        let named = |name: &str| {
            lookup(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let local = if cfg!(windows) {
            named("LOCALAPPDATA")
        } else {
            None
        };
        let mut renamed = None;
        let (root, former_root) = if let Some(named) = named(AI_HOME_VARIABLE) {
            (named, None)
        } else if let Some(local) = local {
            let (root, former, done) =
                current_or_renamed(local.join(LOCAL_FOLDER), local.join(FORMER_LOCAL_FOLDER));
            renamed = done;
            (root, former)
        } else if let Some((home, former)) = user_folder_of(lookup) {
            (home.join("ai"), former.map(|former| former.join("ai")))
        } else {
            (std::env::temp_dir().join(LOCAL_FOLDER), None)
        };
        let cpu = named(ORT_VARIABLE)
            .map(|given| {
                if given.is_dir() {
                    given.join(library_name())
                } else {
                    given
                }
            })
            .or_else(|| executable_dir.map(|dir| dir.join(SHIPPED_FOLDER).join(library_name())));
        Paths {
            former_root: former_root.map(absolute),
            renamed,
            ..Paths::new(root, cpu)
        }
    }

    /// The paths of a data root and of the library of the CPU runtime (none: there is none),
    /// each made absolute.
    #[must_use]
    pub fn new(root: PathBuf, cpu: Option<PathBuf>) -> Paths {
        Paths {
            root: absolute(root),
            cpu: cpu.map(absolute),
            former_root: None,
            renamed: None,
        }
    }

    /// The data root, `<ai>`.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The data root as an older version, Columbina, named it, where the root is found by its
    /// default name and is not that folder: what was written of its files by their whole paths
    /// (the memo of the files hashed) is of the same files in the root, once it is renamed.
    #[must_use]
    pub fn former_root(&self) -> Option<&Path> {
        self.former_root.as_deref()
    }

    /// The data root of the former name, where these paths renamed it or could not (for the
    /// log of the engine).
    #[must_use]
    pub fn renamed(&self) -> Option<&Renamed> {
        self.renamed.as_ref()
    }

    /// The library of the CPU runtime, where one is named or shipped (it may not be there).
    #[must_use]
    pub fn cpu_library(&self) -> Option<&Path> {
        self.cpu.as_deref()
    }

    /// `<ai>/ai.json`.
    #[must_use]
    pub fn settings(&self) -> PathBuf {
        self.root.join(SETTINGS)
    }

    /// `<ai>/hashes.json`, the memo of the files hashed.
    #[must_use]
    pub fn hashes(&self) -> PathBuf {
        self.root.join(HASHES)
    }

    /// The folder of an entry of the registry and version: `<ai>/runtime/<id>/<version>` for a
    /// runtime, `<ai>/models/<id>/<version>` for a model.
    #[must_use]
    pub fn folder(&self, kind: Kind, id: &str, version: &str) -> PathBuf {
        let under = match kind {
            Kind::Runtime => "runtime",
            Kind::Model => "models",
        };
        self.root.join(under).join(id).join(version)
    }

    /// The folder of an entry of the registry.
    #[must_use]
    pub fn entry_folder(&self, kind: Kind, entry: &Entry) -> PathBuf {
        self.folder(kind, &entry.id, &entry.version)
    }

    /// The folder of the GPU runtime that `registry` names (ONNX Runtime with `DirectML`,
    /// downloaded on demand): `<ai>/runtime/onnxruntime-directml/<version>`.
    #[must_use]
    pub fn gpu_folder(&self, registry: &Registry) -> Option<PathBuf> {
        registry
            .gpu()
            .map(|entry| self.entry_folder(Kind::Runtime, entry))
    }

    /// Where the file `name` of an entry is.
    #[must_use]
    pub fn file(&self, kind: Kind, entry: &Entry, name: &str) -> PathBuf {
        self.entry_folder(kind, entry).join(name)
    }

    /// The `imported.json` of an entry.
    #[must_use]
    pub fn imported(&self, kind: Kind, entry: &Entry) -> PathBuf {
        self.entry_folder(kind, entry).join(IMPORTED)
    }

    /// The part of a file: where it is written before it is renamed into place (`<path>.part`).
    #[must_use]
    pub fn part(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(".part");
        PathBuf::from(name)
    }
}

/// The name of the library of ONNX Runtime here: `onnxruntime.dll`, `libonnxruntime.so`,
/// `libonnxruntime.dylib`.
#[must_use]
pub fn library_name() -> String {
    format!(
        "{}onnxruntime{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

/// The variable `name` of this process's environment.
fn variable(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// This user's folder of what every project shares, read through `lookup`: `%CLAVILUX_HOME%`,
/// else [`HOME_FOLDER`] in the home folder, or the folder of an older version there where that
/// is not yet renamed ([`current_or_former`]). The server finds its galleries, presets, LUTs,
/// plugins and the database of Lensfun in it.
#[must_use]
pub fn user_folder(lookup: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    user_folder_of(lookup).map(|(folder, _)| folder)
}

/// [`user_folder`], and that folder as an older version named it, where the folder is found by
/// its default name and is not that one.
fn user_folder_of(lookup: &dyn Fn(&str) -> Option<OsString>) -> Option<(PathBuf, Option<PathBuf>)> {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    if let Some(named) = lookup(HOME_VARIABLE).filter(|value| !value.is_empty()) {
        return Some((PathBuf::from(named), None));
    }
    let home = PathBuf::from(lookup(home).filter(|value| !value.is_empty())?);
    Some(current_or_former(
        home.join(HOME_FOLDER),
        home.join(FORMER_HOME_FOLDER),
    ))
}

/// A folder of this user's that an older version of the program, Columbina, kept by another
/// name, `former`: the program that the user starts renames it `current` once, and where it
/// could not (the folder was in use, or the rename failed otherwise), it goes on with the former
/// folder for that run. So the folder is `current`, unless that is not there and `former` is.
/// With it, `former` where the folder is `current`, to find what was written of its files by
/// their whole paths; none where the folder is `former`.
#[must_use]
pub fn current_or_former(current: PathBuf, former: PathBuf) -> (PathBuf, Option<PathBuf>) {
    if !current.exists() && former.is_dir() {
        (former, None)
    } else {
        (current, Some(former))
    }
}

/// [`current_or_former`], for the data root in the local application data of Windows, whose
/// folder of the former name the desktop renames as it starts (naming the former folder in
/// `CLAVILUX_AI_HOME` where it cannot): an engine that runs without the desktop renames it in the
/// same way, where `current` is not there and `former` is. Where that fails, the former folder is
/// used, as it is where another process renamed neither. With them, what was done, where
/// anything was.
pub(crate) fn current_or_renamed(
    current: PathBuf,
    former: PathBuf,
) -> (PathBuf, Option<PathBuf>, Option<Renamed>) {
    if current.exists() || !former.is_dir() {
        return (current, Some(former), None);
    }
    let error = match std::fs::rename(&former, &current) {
        Ok(()) => None,
        // Renamed meanwhile by another process.
        Err(_) if current.exists() => return (current, Some(former), None),
        Err(error) => Some(error.to_string()),
    };
    let renamed = Renamed {
        from: former.clone(),
        to: current.clone(),
        error,
    };
    if renamed.error.is_some() {
        (former, None, Some(renamed))
    } else {
        (current, Some(former), Some(renamed))
    }
}

/// A path made absolute against the folder the engine runs in (as it was, where that cannot be
/// told), so that no library is ever looked for along the system's search path.
fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

/// Write `bytes` into `path` whole or not at all: into its part, then renamed over it; its
/// folder is made where it is not there.
///
/// # Errors
/// The folder, the part or the renaming fail (the system's reason).
pub fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), InferError> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = Paths::part(path);
    std::fs::write(&part, bytes)?;
    if let Err(error) = std::fs::rename(&part, path) {
        let _ = std::fs::remove_file(&part);
        return Err(error.into());
    }
    Ok(())
}
