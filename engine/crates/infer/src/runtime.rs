//! The runtime of inference (§12.3 of the photo tiers spec): ONNX Runtime loaded when a model
//! first runs, never before, and the sessions of the models' files on it.
//!
//! - [`Runtime::new`] loads nothing: the engine starts as ever with no library of ONNX Runtime,
//!   and [`Runtime::state`] says why models cannot run.
//! - [`Runtime::environment`] loads the library of the device wanted the first time it is asked
//!   for: for the GPU on Windows, `DirectML.dll` first (`ort::util::preload_dylib`, since the
//!   library of ONNX Runtime beside it would not find it), then that library; on macOS the CPU
//!   library itself, whose `CoreML` runs the card ([`GPU_IN_CPU_LIBRARY`]). The GPU falls back
//!   to the CPU library where its own is missing or fails, and the state says so. A library is
//!   probed for its version before it is loaded (`ort::util::probe`), and one older than 1.24 is
//!   refused.
//!   No other call of `ort` comes before it: any would load `onnxruntime.dll` from the system's
//!   path and panic where there is none. A panic of the loading, or of a run, is caught and
//!   told. The environment sends no telemetry.
//! - `ort` allows one library and one environment for the whole process: the first loaded stays
//!   until the engine restarts, so a device chosen afterwards takes the next start
//!   ([`Runtime::set_wanted`] says so).
//!
//! What the video models add (§8.1 of the video AI spec):
//!
//! - A model runs on one device, which [`Runtime::device_of`] tells before the library is loaded
//!   too: the card where the library is (or will be) the GPU one, the entry allows it and its
//!   files for the card are installed, and the card's memory took its first session; else the
//!   processor. A model's graph (`encoder`, `decoder`) is run by the file of that device.
//! - Before the first session of a model is made on the card, its memory is asked: the idle
//!   sessions of other models are let go, least recently used first, where that makes the model
//!   fit; where nothing does, the model runs on the processor and the state says why (`vram`).
//!   On macOS the card's memory is the processor's ([`SHARED_MEMORY`]): there the idle sessions
//!   are let go all the same, and the model stays on the card.
//!   Sessions that no one used for five minutes are let go ([`Runtime::trim`]).
//! - A session may fix dimensions of its file ([`Runtime::run_with`]): one session for each set.
//!   On macOS what `CoreML` compiles of a session on the card is kept on disk, for each version
//!   of the file and of the library and each set of dimensions, so that it is compiled once and
//!   not at every start (`crate::compiled`).
//! - The files that a model's code reads (data, vocabularies, configurations) are given checked
//!   ([`Runtime::data_file`]); a decoder is run step by step ([`Runtime::stepper`]).

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsStr;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ort::environment::Environment;
use ort::session::Session;
use serde::{Deserialize, Serialize};

use crate::decode::Stepper;
use crate::memory::{self, CardMemory, Memory};
use crate::paths::{self, Paths, IMPORTED};
use crate::registry::{Entry, File, Kind, Registry};
use crate::session::{
    self, ByDevice, Cancel, Checks, EntryStatus, FileStatus, Imported, Resident, Sessions,
    SharedSession, State,
};
use crate::tensor::{Input, Output};
use crate::{lock, InferError};

/// The oldest minor version of ONNX Runtime that the engine takes (`ort`'s `api-24`).
pub const NEEDED_MINOR: u32 = 24;

/// How long a session that no one used is kept before it is let go.
pub const IDLE: Duration = Duration::from_mins(5);

/// The bytes on the graphics card that a model is taken to need where its entry names none.
pub const DEFAULT_VRAM: u64 = 512 << 20;

/// The bytes on the graphics card that are kept free beside what a model is taken to need.
pub const VRAM_MARGIN: u64 = 512 << 20;

/// Whether the memory of the graphics card is the processor's too, as the unified memory of
/// Apple silicon is (macOS). A model that does not fit there would take as much on the
/// processor, and `CoreML` runs it faster on the card: letting go of idle sessions frees memory,
/// but sending the model to the processor would free none. So where it is shared a model that
/// does not fit stays on the card, once every idle session is let go.
pub const SHARED_MEMORY: bool = cfg!(target_os = "macos");

/// Whether the graphics card is run by the library of the CPU runtime, and not by a GPU runtime
/// of its own downloaded on demand: on macOS, where Microsoft's builds of ONNX Runtime hold
/// `CoreML`, the GPU is that library with `CoreML` (`session::CARD_PROVIDER`); on Windows it is
/// the GPU runtime of the registry, ONNX Runtime with `DirectML`.
pub const GPU_IN_CPU_LIBRARY: bool = cfg!(target_os = "macos");

/// The library of ONNX Runtime in the GPU runtime's folder.
pub const GPU_LIBRARY: &str = "onnxruntime.dll";

/// The library of `DirectML` in the GPU runtime's folder, loaded before ONNX Runtime.
pub const DIRECTML_LIBRARY: &str = "DirectML.dll";

/// The most notes kept ([`Runtime::notes`]).
const NOTES: usize = 32;

/// Why models do not run as wanted, as [`RuntimeState::problem`] says it.
pub mod problem {
    /// There is no library of ONNX Runtime where the CPU runtime is looked for.
    pub const NO_RUNTIME: &str = "no_runtime";
    /// The library of ONNX Runtime is older than 1.24.
    pub const OLD_RUNTIME: &str = "old_runtime";
    /// The library of ONNX Runtime failed to load.
    pub const RUNTIME_FAILED: &str = "runtime_failed";
    /// The GPU is wanted, but its runtime is not installed: models run on the CPU.
    pub const GPU_MISSING: &str = "gpu_missing";
    /// The GPU is wanted, but its runtime or `DirectML` failed: models run on the CPU.
    pub const GPU_FAILED: &str = "gpu_failed";
    /// A single model failed on a working graphics runtime.
    pub const MODEL_GPU_FAILED: &str = "model_gpu_failed";
    /// The device wanted is not the one loaded: it takes the next start of the engine.
    pub const RESTART: &str = "restart";
    /// The graphics card's memory is full: a model runs on the processor.
    pub const VRAM: &str = "vram";
}

/// Where models run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    /// The processor, with the library of ONNX Runtime shipped beside the engine.
    #[default]
    Cpu,
    /// The graphics card: through `DirectML`, with the GPU runtime downloaded on demand, on
    /// Windows; through `CoreML`, with the library of the CPU runtime, on macOS.
    Gpu,
}

/// `ai.json`: the device wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    device: Device,
}

/// What this process loaded of ONNX Runtime: the library that `ort` took (one for the whole
/// process, whichever runtime asked first) and the environment made on it.
struct Process {
    taken: Option<Taken>,
    environment: Option<Environment>,
}

/// A library of ONNX Runtime that `ort` took.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Taken {
    library: PathBuf,
    device: Device,
    minor: u32,
}

static PROCESS: Mutex<Process> = Mutex::new(Process {
    taken: None,
    environment: None,
});

/// The minor version that a library of ONNX Runtime was probed for, at its size and time of
/// change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Probed {
    size: u64,
    modified: Option<SystemTime>,
    minor: Option<u32>,
}

/// A reason of [`problem`] and what happened.
type Trouble = (&'static str, String);

/// What is installed and loaded of the runtime, and why models cannot run where they cannot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuntimeState {
    /// Whether a model can run: a library is loaded, or one of the device wanted (or of the CPU)
    /// is there and of a version taken.
    pub available: bool,
    /// The device that models run on: the one loaded, else the one that would be.
    pub device: Device,
    pub wanted: Device,
    /// The library loaded in this process, where one is.
    pub loaded: Option<Loaded>,
    /// The library of the CPU runtime, where it is there.
    pub cpu: Option<CpuRuntime>,
    pub gpu: GpuRuntime,
    /// Why models do not run as wanted: a reason of [`problem`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What happened, in words (the paths and versions concerned).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The description of the graphics card that the sessions on the GPU are made on (and whose
    /// memory is read), where there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
}

/// The library of ONNX Runtime loaded in this process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Loaded {
    /// Its version, `1.<minor>`.
    pub version: String,
    pub device: Device,
}

/// The library of the CPU runtime.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CpuRuntime {
    pub path: PathBuf,
    /// Its version, `1.<minor>`, where it could be probed.
    pub version: Option<String>,
}

/// The GPU runtime.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GpuRuntime {
    /// Whether its libraries are there and checked: on macOS, whether the library of the CPU
    /// runtime is there ([`GPU_IN_CPU_LIBRARY`]).
    pub installed: bool,
    /// The version that the registry names; on macOS that of the library of the CPU runtime,
    /// where it could be probed.
    pub version: Option<String>,
}

/// The runtime of inference: where its files are, the registry, the device wanted, the sessions
/// made. It is shared between the engine's threads (`Arc<Runtime>`).
pub struct Runtime {
    paths: Paths,
    registry: Registry,
    wanted: Mutex<Device>,
    sessions: Arc<Sessions>,
    checks: Checks,
    probes: Mutex<BTreeMap<PathBuf, Probed>>,
    /// Why the GPU wanted is not what models run on.
    fallback: Mutex<Option<Trouble>>,
    /// Why the last loading failed, where it did and none succeeded since.
    failure: Mutex<Option<Trouble>>,
    crowded: Mutex<BTreeMap<String, String>>,
    model_failures: Mutex<BTreeMap<String, String>>,
    notes: Mutex<VecDeque<String>>,
    /// The folders of what `CoreML` compiles that no session could be made with, where one was
    /// then made without: the sessions of each are made without it until the engine starts
    /// again ([`made_compiled`]).
    #[cfg(target_os = "macos")]
    unkept: Mutex<std::collections::BTreeSet<PathBuf>>,
}

impl fmt::Debug for Runtime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Runtime")
            .field("paths", &self.paths)
            .field("wanted", &self.wanted())
            .finish_non_exhaustive()
    }
}

impl Runtime {
    /// The runtime of the registry that the engine is built with. Loads nothing.
    #[must_use]
    pub fn new(paths: Paths) -> Runtime {
        Runtime::with_registry(paths, Registry::builtin().clone())
    }

    /// The runtime of another registry (tests). Loads nothing.
    #[must_use]
    pub fn with_registry(paths: Paths, registry: Registry) -> Runtime {
        let wanted = wanted_in(&paths.settings());
        let checks = Checks::with_memo_moved(
            paths.hashes(),
            paths.former_root().map(|former| (former, paths.root())),
        );
        Runtime {
            paths,
            registry,
            wanted: Mutex::new(wanted),
            sessions: Arc::default(),
            checks,
            probes: Mutex::default(),
            fallback: Mutex::default(),
            failure: Mutex::default(),
            crowded: Mutex::default(),
            model_failures: Mutex::default(),
            notes: Mutex::default(),
            #[cfg(target_os = "macos")]
            unkept: Mutex::default(),
        }
    }

    /// Where its files are.
    #[must_use]
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// The registry it runs models of.
    #[must_use]
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The device wanted: `ai.json`'s, the CPU unless set.
    #[must_use]
    pub fn wanted(&self) -> Device {
        *lock(&self.wanted)
    }

    /// Save the device wanted into `ai.json`; true where a library of another device is loaded
    /// already in this process (the device takes the next start).
    ///
    /// # Errors
    /// `ai.json` cannot be written.
    pub fn set_wanted(&self, device: Device) -> Result<bool, InferError> {
        let bytes = serde_json::to_vec(&Settings { device })
            .map_err(|error| InferError::Io(error.to_string()))?;
        paths::write_atomically(&self.paths.settings(), &bytes)?;
        *lock(&self.wanted) = device;
        Ok(loaded_device().is_some_and(|loaded| loaded != device))
    }

    /// What is installed and loaded, and why models cannot run where they cannot. It loads
    /// nothing: the library of the CPU runtime is probed for its version (once for each size and
    /// time of change, and not while another library is loaded), that of the GPU is not.
    #[must_use]
    #[allow(
        clippy::similar_names,
        reason = "the runtimes of the CPU and of the GPU are named alike but for which they are of"
    )]
    pub fn state(&self) -> RuntimeState {
        let wanted = self.wanted();
        let (taken, built) = {
            let process = lock(&PROCESS);
            (process.taken.clone(), process.environment.is_some())
        };
        let cpu_library = self
            .paths
            .cpu_library()
            .filter(|library| library.is_file())
            .map(Path::to_owned);
        let cpu_minor = cpu_library.as_deref().and_then(|library| match &taken {
            Some(taken) if taken.library == library => Some(taken.minor),
            Some(_) => self.probed_already(library),
            None => self.probed(library).ok().flatten(),
        });
        let cpu = cpu_library.map(|path| CpuRuntime {
            path,
            version: cpu_minor.map(version_text),
        });
        let gpu = GpuRuntime {
            installed: self.gpu_libraries().is_ok(),
            version: if GPU_IN_CPU_LIBRARY {
                cpu_minor.map(version_text)
            } else {
                self.registry.gpu().map(|entry| entry.version.clone())
            },
        };
        // A library taken for the process with no environment made on it: nothing runs until
        // the engine restarts.
        let stuck = taken.as_ref().filter(|_| !built).map(|taken| taken.device);
        let loaded = taken.filter(|_| built).map(|taken| Loaded {
            version: version_text(taken.minor),
            device: taken.device,
        });
        let cpu_usable = cpu_minor.is_some_and(|minor| minor >= NEEDED_MINOR);
        // A GPU runtime that failed to load in this process is not what models would run on:
        // they fall back to the CPU's (one that was missing is tried again once it is installed).
        // On macOS the GPU's library is the CPU's, which must load as well.
        let gpu_failed = lock(&self.fallback)
            .as_ref()
            .is_some_and(|(reason, _)| *reason == problem::GPU_FAILED);
        let gpu_usable = wanted == Device::Gpu
            && gpu.installed
            && !gpu_failed
            && (cpu_usable || !GPU_IN_CPU_LIBRARY);
        let (available, device) = match (&loaded, stuck) {
            (Some(loaded), _) => (true, loaded.device),
            (None, Some(device)) => (false, device),
            (None, None) if gpu_usable => (true, Device::Gpu),
            (None, None) => (cpu_usable, Device::Cpu),
        };
        let mut state = RuntimeState {
            available,
            device,
            wanted,
            loaded,
            cpu,
            gpu,
            problem: None,
            detail: None,
            adapter: memory::adapter(),
        };
        if let Some((reason, detail)) = self.trouble(&state, cpu_minor, stuck.is_some()) {
            state.problem = Some(reason.to_owned());
            state.detail = Some(detail);
        }
        state
    }

    /// Why models do not run as wanted, where they do not: of `state` as it is made so far, the
    /// minor version of the CPU's library where it was probed, and whether a library was taken
    /// with no environment made on it.
    fn trouble(
        &self,
        state: &RuntimeState,
        cpu_minor: Option<u32>,
        stuck: bool,
    ) -> Option<Trouble> {
        let wanted = state.wanted;
        // Why the GPU is not what models run on matters only while the GPU is wanted, and its
        // runtime's lack only until it is installed (it is then tried again, or takes the next
        // start).
        let fallback = lock(&self.fallback).clone().filter(|(reason, _)| {
            wanted == Device::Gpu && !(*reason == problem::GPU_MISSING && state.gpu.installed)
        });
        if let Some(loaded) = &state.loaded {
            if let Some(fallback) = fallback {
                return Some(fallback);
            }
            if let Some(detail) = self.crowded_now() {
                return Some((problem::VRAM, detail));
            }
            if let Some(detail) = lock(&self.model_failures)
                .iter()
                .find_map(|(model, detail)| {
                    (self.sessions.device_of(model) == Some(Device::Cpu)).then(|| detail.clone())
                })
            {
                return Some((problem::MODEL_GPU_FAILED, detail));
            }
            return (loaded.device != wanted).then(|| {
                let detail = format!(
                    "models run on the {} until the engine restarts",
                    device_name(loaded.device)
                );
                (problem::RESTART, detail)
            });
        }
        // A loading that failed although the library was there and new enough: what its file
        // does not show (a missing or old library is seen in the file as it is now).
        let failed = lock(&self.failure)
            .clone()
            .filter(|(reason, _)| *reason == problem::RUNTIME_FAILED);
        if stuck {
            return failed.or_else(|| {
                let detail = "ONNX Runtime was loaded, but no environment could be made on it: \
                              models run after the engine restarts"
                    .to_owned();
                Some((problem::RUNTIME_FAILED, detail))
            });
        }
        let cpu_trouble = self.cpu_trouble(state.cpu.as_ref(), cpu_minor).or(failed);
        match wanted {
            // On macOS the GPU's library is the CPU's: what keeps it from loading keeps the card
            // from running too.
            Device::Gpu if state.gpu.installed && GPU_IN_CPU_LIBRARY => cpu_trouble.or(fallback),
            // The GPU's runtime is there: nothing runs only where it failed, and the CPU's too.
            Device::Gpu if state.gpu.installed => {
                fallback.map(|gpu_trouble| cpu_trouble.unwrap_or(gpu_trouble))
            }
            Device::Gpu => cpu_trouble.or_else(|| {
                let detail = "the GPU runtime is not installed: models run on the CPU".to_owned();
                Some((problem::GPU_MISSING, detail))
            }),
            Device::Cpu => cpu_trouble,
        }
    }

    /// What keeps the library of the CPU runtime from loading, as its file shows it: none there,
    /// none that loads here, or one too old.
    fn cpu_trouble(&self, cpu: Option<&CpuRuntime>, cpu_minor: Option<u32>) -> Option<Trouble> {
        match (cpu, cpu_minor) {
            (None, _) => Some((problem::NO_RUNTIME, self.no_cpu_library())),
            (Some(cpu), None) => Some((problem::RUNTIME_FAILED, not_loadable(&cpu.path))),
            (Some(_), Some(found)) if found < NEEDED_MINOR => {
                let error = InferError::Version {
                    found,
                    needed: NEEDED_MINOR,
                };
                Some((problem::OLD_RUNTIME, error.to_string()))
            }
            (Some(_), Some(_)) => None,
        }
    }

    fn no_cpu_library(&self) -> String {
        match self.paths.cpu_library() {
            Some(library) => format!("there is no ONNX Runtime at {}", library.display()),
            None => "there is no folder to look for ONNX Runtime in".to_owned(),
        }
    }

    /// The environment of ONNX Runtime, the library of the device wanted loaded the first time
    /// (the GPU's falling back to the CPU's where it is missing or fails); the same afterwards,
    /// whatever device is wanted then.
    ///
    /// # Errors
    /// [`InferError::Missing`] where there is no library to load, [`InferError::Version`] where
    /// it is older than 1.24, [`InferError::Load`] where it fails to load (or panics, or another
    /// library was loaded in this process before an environment could be made on it).
    pub fn environment(&self) -> Result<Environment, InferError> {
        let mut process = lock(&PROCESS);
        if let Some(environment) = &process.environment {
            return Ok(environment.clone());
        }
        if self.wanted() == Device::Gpu {
            match self.load_gpu(&mut process) {
                Ok(environment) => {
                    *lock(&self.failure) = None;
                    *lock(&self.fallback) = None;
                    return Ok(environment);
                }
                Err((reason, error)) => {
                    let detail = format!("{error}: models run on the CPU");
                    *lock(&self.fallback) = Some((reason, detail));
                }
            }
        }
        let loaded = self.load_cpu(&mut process);
        *lock(&self.failure) = match &loaded {
            Ok(_) => None,
            Err(error) => Some((reason_of_load(error), error.to_string())),
        };
        loaded
    }

    fn load_cpu(&self, process: &mut Process) -> Result<Environment, InferError> {
        let library = self
            .paths
            .cpu_library()
            .ok_or_else(|| InferError::Missing(self.no_cpu_library()))?;
        self.load(process, library, Device::Cpu)
    }

    fn load_gpu(&self, process: &mut Process) -> Result<Environment, GpuTrouble> {
        let (library, directml) = self
            .gpu_libraries()
            .map_err(|error| (problem::GPU_MISSING, error))?;
        if let Some(directml) = directml {
            guarded(|| {
                ort::util::preload_dylib(directml.as_path())
                    .map_err(|error| InferError::Load(format!("{} ({error})", directml.display())))
            })
            .map_err(|error| (problem::GPU_FAILED, error))?;
        }
        self.load(process, &library, Device::Gpu)
            .map_err(|error| (problem::GPU_FAILED, error))
    }

    /// Load `library` for `device` and make the environment on it: probed first (missing, not
    /// loadable or too old is refused before `ort` touches it), then `ort::init_from`, which
    /// takes it for the process, then the environment, which sends no telemetry (Microsoft's
    /// builds of ONNX Runtime send it unless told not to).
    fn load(
        &self,
        process: &mut Process,
        library: &Path,
        device: Device,
    ) -> Result<Environment, InferError> {
        if let Some(taken) = process
            .taken
            .as_ref()
            .filter(|taken| taken.library != library)
        {
            return Err(InferError::Load(format!(
                "{} is loaded in this process already; another library takes the next start",
                taken.library.display()
            )));
        }
        let minor = self.probe(library)?;
        let builder = guarded(|| {
            ort::init_from(library).map_err(|error| InferError::Load(error.to_string()))
        })?;
        process.taken = Some(Taken {
            library: library.to_owned(),
            device,
            minor,
        });
        let environment = guarded(|| {
            builder
                .with_name("clavilux")
                .with_telemetry(false)
                .build()
                .map_err(|error| InferError::Load(error.to_string()))
        })?;
        process.environment = Some(environment.clone());
        Ok(environment)
    }

    /// The minor version of `library`, where it is one of ONNX Runtime that is taken.
    fn probe(&self, library: &Path) -> Result<u32, InferError> {
        match self.probed(library)? {
            Some(found) if found >= NEEDED_MINOR => Ok(found),
            Some(found) => Err(InferError::Version {
                found,
                needed: NEEDED_MINOR,
            }),
            None => Err(InferError::Load(not_loadable(library))),
        }
    }

    /// The minor version of the library at `library` (`ort::util::probe`, which loads it for a
    /// moment and lets it go), probed once for each size and time of change; none where it is
    /// not a library of ONNX Runtime that loads here.
    fn probed(&self, library: &Path) -> Result<Option<u32>, InferError> {
        let metadata = std::fs::metadata(library)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .ok_or_else(|| InferError::Missing(format!("ONNX Runtime at {}", library.display())))?;
        let (size, modified) = (metadata.len(), metadata.modified().ok());
        if let Some(probed) = self.cached_probe(library, size, modified) {
            return Ok(probed.minor);
        }
        let minor = catch_unwind(AssertUnwindSafe(|| ort::util::probe(library)))
            .ok()
            .flatten();
        let probed = Probed {
            size,
            modified,
            minor,
        };
        lock(&self.probes).insert(library.to_owned(), probed);
        Ok(minor)
    }

    /// The probe of `library` at this size and time of change, where one was made (and the
    /// system tells the time).
    fn cached_probe(
        &self,
        library: &Path,
        size: u64,
        modified: Option<SystemTime>,
    ) -> Option<Probed> {
        lock(&self.probes).get(library).copied().filter(|probed| {
            probed.size == size && probed.modified == modified && modified.is_some()
        })
    }

    /// What the last probe of `library` found, without probing it again.
    fn probed_already(&self, library: &Path) -> Option<u32> {
        lock(&self.probes)
            .get(library)
            .and_then(|probed| probed.minor)
    }

    /// The libraries of the GPU: those of the GPU runtime, ONNX Runtime's and `DirectML`'s (to be
    /// loaded first), where both are there and checked; on macOS the library of the CPU runtime,
    /// where it is there, and nothing to load before it ([`GPU_IN_CPU_LIBRARY`]).
    fn gpu_libraries(&self) -> Result<(PathBuf, Option<PathBuf>), InferError> {
        if GPU_IN_CPU_LIBRARY {
            return match self.paths.cpu_library() {
                Some(library) if library.is_file() => Ok((library.to_owned(), None)),
                _ => Err(InferError::Missing(self.no_cpu_library())),
            };
        }
        let entry = self
            .registry
            .gpu()
            .ok_or_else(|| InferError::Missing("the GPU runtime".to_owned()))?;
        let files = self.files_of(Kind::Runtime, entry);
        let present = |name: &str| {
            files
                .iter()
                .find(|file| file.name == name && file.state.is_present())
                .map(|file| file.path.clone())
        };
        match (present(GPU_LIBRARY), present(DIRECTML_LIBRARY)) {
            (Some(library), Some(directml)) => Ok((library, Some(directml))),
            _ => Err(InferError::Missing(entry.title.clone())),
        }
    }

    /// The session of graph (or file) `graph` of a model for the device of the model, made once
    /// (its file checked first, the runtime loaded where it is not) and kept: on the CPU with
    /// the threads of its physical cores (at most 8) and every optimisation of the graph; on the
    /// GPU with `DirectML` (`CoreML` on macOS), which falls back to the CPU where it cannot start
    /// (the state says so).
    ///
    /// # Errors
    /// [`InferError::Missing`] where the model or the file is not in the registry or not on this
    /// computer, [`InferError::Corrupt`] or [`InferError::Unpinned`] where the file cannot be
    /// trusted, those of [`Runtime::environment`], and [`InferError::Run`] where the session
    /// cannot be made of the file.
    pub fn session(&self, model: &str, graph: &str) -> Result<Arc<Mutex<Session>>, InferError> {
        self.session_of(model, graph, &[]).map(|made| made.session)
    }

    /// Run the file of graph (or name) `graph` of a model for the device of the model on
    /// `inputs`, bound by position in the order of the registry's inputs; the outputs copied out
    /// in the order of its outputs. A name that is a file's runs that file, as the photo models
    /// call it. A run whose `cancel` is set, before or while it runs, is terminated.
    ///
    /// # Errors
    /// [`InferError::Cancelled`] where `cancel` is set, those of [`Runtime::session`], and
    /// [`InferError::Run`] where the run fails.
    pub fn run(
        &self,
        model: &str,
        graph: &str,
        inputs: Vec<Input>,
        cancel: &Cancel,
    ) -> Result<Vec<Output>, InferError> {
        self.run_with(model, graph, &[], inputs, cancel)
    }

    /// As [`Runtime::run`], on a session made with the dimensions `dims` fixed (each by its name
    /// in the file, `SessionBuilder::with_dimension_override`): one session for each set of
    /// dimensions, kept.
    ///
    /// # Errors
    /// Those of [`Runtime::run`].
    pub fn run_with(
        &self,
        model: &str,
        graph: &str,
        dims: &[(&str, i64)],
        inputs: Vec<Input>,
        cancel: &Cancel,
    ) -> Result<Vec<Output>, InferError> {
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let made = cancel.during(|| self.session_of(model, graph, dims))?;
        let spec = made.file;
        if !spec.inputs.is_empty() && spec.inputs.len() != inputs.len() {
            self.note(format!(
                "{model}/{}: given {} inputs, of the {} that the registry declares",
                spec.name,
                inputs.len(),
                spec.inputs.len()
            ));
        }
        if cancel.is_cancelled() {
            return Err(InferError::Cancelled);
        }
        let mut held = lock(&made.session);
        let result = caught(
            || session::run(&mut held, inputs, &spec.outputs, cancel),
            InferError::Run,
        );
        if let Err(error) = &result {
            self.sessions.failed(&made.session, error);
        }
        result
    }

    /// The path of the file `name` of `model` that does not run (data, a vocabulary, a
    /// configuration), checked by its SHA-256 (pinned, or recorded at its import) before it is
    /// given.
    ///
    /// # Errors
    /// [`InferError::Missing`] where the model is not in the registry, has no such file that
    /// does not run, or the file is not on this computer; [`InferError::Corrupt`] or
    /// [`InferError::Unpinned`] where it cannot be trusted.
    pub fn data_file(&self, model: &str, name: &str) -> Result<PathBuf, InferError> {
        let entry = self.model_entry(model)?;
        let file = entry
            .file(name)
            .filter(|file| file.is_read())
            .ok_or_else(|| InferError::Missing(format!("{name} of {model}, a file it reads")))?;
        let path = self.paths.file(Kind::Model, entry, &file.name);
        self.check(entry, file, &path)?;
        Ok(path)
    }

    /// A stepper of the decoder graph (or file) `graph` of a model, for the device of the model
    /// ([`Stepper`]): its session made as [`Runtime::session`] makes it.
    ///
    /// # Errors
    /// Those of [`Runtime::session`]; [`InferError::Missing`] where the file has no cache, and
    /// those of making a stepper of it.
    pub fn stepper(&self, model: &str, graph: &str) -> Result<Stepper, InferError> {
        let made = self.session_of(model, graph, &[])?;
        let cache = made.file.cache.as_ref().ok_or_else(|| {
            InferError::Missing(format!("the cache of {} of {model}", made.file.name))
        })?;
        Stepper::new(
            format!("{model}/{}", made.file.name),
            made.session,
            Arc::clone(&self.sessions),
            made.device,
            made.file,
            cache,
        )
    }

    /// Where the sessions of `model` run: the card where the runtime loaded (or will load) is
    /// the GPU one, the entry allows it, its files for the card are there, and the card's memory
    /// let its last session onto the card; else the processor. It answers before the library is
    /// loaded too: from the device wanted and the GPU runtime installed, as [`Runtime::state`]
    /// tells what models would run on.
    #[must_use]
    pub fn device_of(&self, model: &str) -> Device {
        let Some(entry) = self.registry.model(model) else {
            return Device::Cpu;
        };
        if let Some(device) = self.sessions.device_of(model) {
            return device;
        }
        let card = self.runtime_device() == Device::Gpu
            && entry.devices.allows(Device::Gpu)
            && self.present_for(entry, Device::Gpu);
        if card {
            Device::Gpu
        } else {
            Device::Cpu
        }
    }

    /// Predict admission without evicting a resident session or changing runtime state.
    #[must_use]
    pub fn fits_card(&self, model: &str) -> bool {
        if self.device_of(model) != Device::Gpu {
            return false;
        }
        if self.sessions.device_of(model) == Some(Device::Gpu) {
            return true;
        }
        let Some(entry) = self.registry.model(model) else {
            return false;
        };
        let residents = self.sessions.on_card(model, |name| {
            self.registry.model(name).map_or(DEFAULT_VRAM, vram_of)
        });
        let need = vram_of(entry).saturating_add(VRAM_MARGIN);
        !matches!(
            admit(need, memory::card(), &residents, SHARED_MEMORY),
            Admission::Processor
        )
    }

    /// Whether `model` can be run as it is: its files for the device that it runs on
    /// ([`Runtime::device_of`]) and those of none are there and checked, as its state for that
    /// device says. What a job that needs it asks before it reads anything: the entry's `state`
    /// is for the device in force, and a model whose files for the card are not installed runs
    /// on the processor all the same.
    #[must_use]
    pub fn ready(&self, model: &str) -> bool {
        let Some(entry) = self.registry.model(model) else {
            return false;
        };
        let states: Vec<State> = self
            .files_of(Kind::Model, entry)
            .iter()
            .map(|file| file.state)
            .collect();
        session::entry_state(entry, &states, self.device_of(model)).is_present()
    }

    /// Let go of the sessions that no one used for [`IDLE`]: what the video jobs call between
    /// jobs (each call of [`Runtime::session`] does it too).
    pub fn trim(&self) {
        self.sessions.let_go_idle(Instant::now(), IDLE);
    }

    /// Let go of the sessions of a model, or of every model (their memory goes once the runs
    /// that hold them end).
    pub fn unload(&self, model: Option<&str>) {
        self.sessions.unload(model);
        lock(&self.crowded).retain(|id, _| model.is_some_and(|name| id != name));
        lock(&self.model_failures).retain(|id, _| model.is_some_and(|name| id != name));
    }

    /// Whether a session of `model` is made.
    #[must_use]
    pub fn is_loaded(&self, model: &str) -> bool {
        self.sessions.models().contains(model)
    }

    /// The memory that inference holds: the registry's estimates of the models that a session is
    /// made of, of those on the graphics card there, and the card's own.
    #[must_use]
    pub fn memory(&self) -> Memory {
        let loaded = self.sessions.models();
        let on_card = self.sessions.models_on(Device::Gpu);
        let models: u64 = self
            .registry
            .models
            .iter()
            .filter(|entry| loaded.contains(&entry.id))
            .filter_map(|entry| entry.memory)
            .sum();
        let gpu_models: u64 = self
            .registry
            .models
            .iter()
            .filter(|entry| on_card.contains(&entry.id))
            .map(vram_of)
            .sum();
        Memory {
            models,
            gpu_models,
            card: memory::card(),
        }
    }

    /// What the entry `id` (a model or a runtime) is on this computer, each file checked (hashed
    /// once for each size and time of change).
    #[must_use]
    pub fn status(&self, id: &str) -> Option<EntryStatus> {
        let (kind, entry) = self.registry.entry(id)?;
        Some(self.status_of(kind, entry))
    }

    /// What every entry is on this computer, the runtimes first.
    #[must_use]
    pub fn statuses(&self) -> Vec<EntryStatus> {
        self.registry
            .entries()
            .map(|(kind, entry)| self.status_of(kind, entry))
            .collect()
    }

    /// What the entry `id` is now, its files hashed again: after a download was put in place.
    #[must_use]
    pub fn verify(&self, id: &str) -> Option<EntryStatus> {
        let (kind, entry) = self.registry.entry(id)?;
        self.checks
            .forget_under(&self.paths.entry_folder(kind, entry));
        Some(self.status_of(kind, entry))
    }

    /// Take `source`, a file that the user chose, as the file of entry `id` of its name (any
    /// name, for an entry of one file that runs): copied into the entry's folder through its
    /// part, checked against the SHA-256 that the registry pins (one that differs is deleted and
    /// refused), or its SHA-256 recorded in `imported.json` where the registry pins none. An
    /// entry imported without its licence texts is told so in its state, not refused.
    ///
    /// # Errors
    /// [`InferError::Missing`] where `id` is not in the registry, `source` is not a file or no
    /// file of the entry is of its name; [`InferError::Corrupt`] where its SHA-256 is not the
    /// one pinned; [`InferError::Load`] where it would replace the library loaded in this
    /// process; [`InferError::Io`] where it cannot be read or written.
    pub fn import(&self, id: &str, source: &Path) -> Result<EntryStatus, InferError> {
        self.import_with(id, source, &Cancel::new(), &mut |_| {})
    }

    /// Import one registered file with byte progress and cooperative cancellation.
    ///
    /// # Errors
    /// As with `import`, or `Cancelled` before the staged file is installed.
    pub fn import_with(
        &self,
        id: &str,
        source: &Path,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64),
    ) -> Result<EntryStatus, InferError> {
        let (kind, entry) = self.known(id)?;
        if !source.is_file() {
            return Err(InferError::Missing(format!(
                "the file {}",
                source.display()
            )));
        }
        let file = chosen(entry, source)?;
        self.refuse_loaded(kind, entry)?;
        let folder = self.paths.entry_folder(kind, entry);
        std::fs::create_dir_all(&folder)?;
        let path = folder.join(&file.name);
        let part = Paths::part(&path);
        let found = session::copy_verified(source, &part, cancel, progress).inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })?;
        if let Some(pinned) = file
            .sha256
            .as_deref()
            .filter(|pinned| !pinned.eq_ignore_ascii_case(&found))
        {
            let _ = std::fs::remove_file(&part);
            return Err(InferError::Corrupt(format!(
                "{} of {} (it is {found}, the registry pins {pinned})",
                file.name, entry.id
            )));
        }
        // The sessions made of the file that is replaced are let go before it is.
        if kind == Kind::Model {
            self.sessions.unload(Some(id));
        }
        if let Err(error) = std::fs::rename(&part, &path) {
            let _ = std::fs::remove_file(&part);
            return Err(error.into());
        }
        if file.sha256.is_none() {
            let record = folder.join(IMPORTED);
            let mut imported = Imported::read(&record);
            imported.files.insert(file.name.clone(), found.clone());
            imported.write(&record)?;
        }
        self.checks.forget_under(&folder);
        // It was hashed as it was copied: it is not hashed again.
        self.checks.hashed(&path, &found);
        Ok(self.status_of(kind, entry))
    }

    /// The file of entry `id` that `source` is imported as ([`Runtime::import`]): the one of its
    /// name (letter case aside), else, for an entry of one file that runs, that one. What goes
    /// with it (its [`File::with`]) is for the caller to take in from beside it, each by its own
    /// name (`ai.import` does).
    ///
    /// # Errors
    /// [`InferError::Missing`] where `id` is not in the registry or no file of it is the one.
    pub fn import_target(&self, id: &str, source: &Path) -> Result<&File, InferError> {
        let (_, entry) = self.known(id)?;
        chosen(entry, source)
    }

    /// Let go of the sessions of entry `id` and delete its files, their parts and its
    /// `imported.json` (its folder too, where it is then empty).
    ///
    /// # Errors
    /// [`InferError::Missing`] where `id` is not in the registry; [`InferError::Load`] where it
    /// is the runtime loaded in this process; [`InferError::Io`] where a file cannot be deleted.
    pub fn remove(&self, id: &str) -> Result<EntryStatus, InferError> {
        let (kind, entry) = self.known(id)?;
        self.refuse_loaded(kind, entry)?;
        if kind == Kind::Model {
            self.sessions.unload(Some(id));
        }
        let folder = self.paths.entry_folder(kind, entry);
        for file in &entry.files {
            let path = folder.join(&file.name);
            #[cfg(target_os = "macos")]
            if kind == Kind::Model {
                crate::compiled::forget(self.paths.root(), &path);
            }
            remove_if_there(&path)?;
            remove_if_there(&Paths::part(&path))?;
        }
        remove_if_there(&folder.join(IMPORTED))?;
        let _ = std::fs::remove_dir(&folder);
        self.checks.forget_under(&folder);
        Ok(self.status_of(kind, entry))
    }

    /// What the runtime noted and did not refuse (a file whose inputs are named otherwise than
    /// the registry assumes), the latest last.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        lock(&self.notes).iter().cloned().collect()
    }

    /// Note `text`, once: kept for [`Runtime::notes`] and written into the engine's log (its
    /// standard error, which the desktop keeps).
    fn note(&self, text: String) {
        let mut notes = lock(&self.notes);
        if notes.contains(&text) {
            return;
        }
        eprintln!("clavilux-infer: {text}");
        if notes.len() == NOTES {
            notes.pop_front();
        }
        notes.push_back(text);
    }

    fn known(&self, id: &str) -> Result<(Kind, &Entry), InferError> {
        self.registry
            .entry(id)
            .ok_or_else(|| InferError::Missing(format!("the registry has no entry for {id}")))
    }

    /// A model of the registry.
    fn model_entry(&self, model: &str) -> Result<&Entry, InferError> {
        self.registry
            .model(model)
            .ok_or_else(|| InferError::Missing(format!("the registry has no model named {model}")))
    }

    /// The device that models would run on: that of the library loaded (or taken), else the GPU
    /// where it is wanted, its runtime is installed and did not fail in this process, else the
    /// CPU; as [`Runtime::state`] tells it, without probing a library.
    fn runtime_device(&self) -> Device {
        if let Some(device) = loaded_device() {
            return device;
        }
        let gpu_failed = lock(&self.fallback)
            .as_ref()
            .is_some_and(|(reason, _)| *reason == problem::GPU_FAILED);
        if self.wanted() == Device::Gpu && !gpu_failed && self.gpu_libraries().is_ok() {
            Device::Gpu
        } else {
            Device::Cpu
        }
    }

    /// Whether the files of `entry` that are of `device` (named so) are all there and checked:
    /// an entry whose files for the card are not installed runs on the processor. Only those
    /// files are looked at, each hashed once for each size and time of change.
    fn present_for(&self, entry: &Entry, device: Device) -> bool {
        let folder = self.paths.entry_folder(Kind::Model, entry);
        let imported = Imported::read(&folder.join(IMPORTED));
        entry
            .files
            .iter()
            .filter(|file| !file.is_licence() && file.device == Some(device))
            .all(|file| {
                let path = folder.join(&file.name);
                session::file_state(&self.checks, &path, file, &imported).is_present()
            })
    }

    /// The session of graph (or file) `graph` of a model, with the dimensions `dims` fixed, for
    /// the device of the model: kept where it is made, else made, the runtime loaded and the
    /// card's memory asked first. Sessions that no one used for [`IDLE`] are let go first.
    ///
    /// A model that the card's memory sends to the processor needs the processor's files:
    /// missing or corrupt files are refused before a session is made.
    fn session_of(
        &self,
        model: &str,
        graph: &str,
        dims: &[(&str, i64)],
    ) -> Result<Made<'_>, InferError> {
        Cancel::poll()?;
        self.trim();
        let entry = self.model_entry(model)?;
        let wanted = self.device_of(model);
        let file = file_of(entry, graph, wanted)?;
        if let Some(found) = self.kept(entry, file, dims) {
            return Ok(found);
        }
        let path = self.paths.file(Kind::Model, entry, &file.name);
        self.check(entry, file, &path)?;
        Cancel::poll()?;
        let environment = self.environment()?;
        Cancel::poll()?;
        // The library loaded decides first (a GPU wanted may have fallen back to the CPU's),
        // then the card's memory.
        let on_library = if loaded_device() == Some(Device::Gpu) {
            wanted
        } else {
            Device::Cpu
        };
        let device = self.admitted(entry, on_library);
        if device == wanted {
            return self.made(&environment, entry, graph, file, device, dims);
        }
        let fallback = |error| {
            if on_library == Device::Gpu && matches!(&error, InferError::Missing(_)) {
                let detail = format!(
                    "out of memory on the graphics card ({} bytes needed including margin), processor fallback unavailable: {error}",
                    vram_of(entry).saturating_add(VRAM_MARGIN)
                );
                lock(&self.crowded).insert(entry.id.clone(), detail.clone());
                InferError::Run(detail)
            } else {
                error
            }
        };
        let processor = file_of(entry, graph, device).map_err(fallback)?;
        if let Some(found) = self.kept(entry, processor, dims) {
            return Ok(found);
        }
        let path = self.paths.file(Kind::Model, entry, &processor.name);
        self.check(entry, processor, &path).map_err(fallback)?;
        self.made(&environment, entry, graph, processor, device, dims)
    }

    /// The session of `file` of `entry` with `dims` fixed, where one is kept.
    fn kept<'a>(&self, entry: &Entry, file: &'a File, dims: &[(&str, i64)]) -> Option<Made<'a>> {
        self.sessions
            .get(&session::key(&entry.id, &file.name, dims))
            .map(|(session, device)| Made {
                session,
                device,
                file,
            })
    }

    /// Make the session of `file` (of graph `graph`) of `entry` for `device` with `dims` fixed,
    /// and keep it: where `DirectML` (`CoreML` on macOS) cannot make it, the CPU's file of the
    /// graph is made on the CPU, and the state says why.
    fn made<'a>(
        &self,
        environment: &Environment,
        entry: &'a Entry,
        graph: &str,
        file: &'a File,
        device: Device,
        dims: &[(&str, i64)],
    ) -> Result<Made<'a>, InferError> {
        allowed(entry, device)?;
        let key = session::key(&entry.id, &file.name, dims);
        let path = self.paths.file(Kind::Model, entry, &file.name);
        let (made, device, file, key) =
            match guarded(|| self.make(environment, entry, file, device, &path, &key.2)) {
                Ok(made) => (made, device, file, key),
                Err(InferError::Cancelled) => return Err(InferError::Cancelled),
                Err(error) if device == Device::Gpu => {
                    Cancel::poll()?;
                    let detail = format!(
                        "{} could not run {} ({error}): it runs on the CPU",
                        session::CARD_PROVIDER,
                        entry.id
                    );
                    lock(&self.model_failures).insert(entry.id.clone(), detail);
                    allowed(entry, Device::Cpu)?;
                    let file = file_of(entry, graph, Device::Cpu)?;
                    let path = self.paths.file(Kind::Model, entry, &file.name);
                    self.check(entry, file, &path)?;
                    let key = session::key(&entry.id, &file.name, dims);
                    let made =
                        guarded(|| session::make(environment, Device::Cpu, &path, &key.2, None))?;
                    (made, Device::Cpu, file, key)
                }
                Err(error) => return Err(error),
            };
        if let Some(note) = session::names_differ(&made, file) {
            self.note(format!("{}/{}: {note}", entry.id, file.name));
        }
        Cancel::poll()?;
        let (session, device) = self.sessions.keep(key, made, device);
        if device == Device::Gpu {
            lock(&self.model_failures).remove(&entry.id);
            lock(&self.crowded).remove(&entry.id);
        }
        Ok(Made {
            session,
            device,
            file,
        })
    }

    /// The session of `file` of `entry`, at `path`, for `device` with `dims` fixed: on the card,
    /// with what `CoreML` compiles of it kept and read the next time ([`made_compiled`]). Where
    /// what is kept could not be used and the session was made without it, why is noted.
    #[cfg(target_os = "macos")]
    fn make(
        &self,
        environment: &Environment,
        entry: &Entry,
        file: &File,
        device: Device,
        path: &Path,
        dims: &[(String, i64)],
    ) -> Result<Session, InferError> {
        if device == Device::Gpu {
            if let Some(compiled) = self.compiled(entry, file, path, dims) {
                let (made, unkept) = made_compiled(&compiled, &self.unkept, |folder| {
                    Cancel::poll()?;
                    session::make(environment, Device::Gpu, path, dims, folder)
                })?;
                if let Some(error) = unkept {
                    self.note(format!(
                        "{}/{}: what {} compiles of it cannot be kept ({error}), so it is compiled \
                         at every start",
                        entry.id,
                        file.name,
                        session::CARD_PROVIDER
                    ));
                }
                return Ok(made);
            }
        }
        session::make(environment, device, path, dims, None)
    }

    /// The session of the file at `path`, for `device` with `dims` fixed: nothing that the card
    /// compiles is kept here.
    #[cfg(not(target_os = "macos"))]
    #[allow(
        clippy::unused_self,
        reason = "the shape of macOS, where what the card compiles is kept by the runtime's paths"
    )]
    fn make(
        &self,
        environment: &Environment,
        _entry: &Entry,
        _file: &File,
        device: Device,
        path: &Path,
        dims: &[(String, i64)],
    ) -> Result<Session, InferError> {
        session::make(environment, device, path, dims, None)
    }

    /// Where what `CoreML` compiles of the session of `file` of `entry`, at `path`, with `dims`
    /// fixed is kept: by the file's canonical path, by what it and the files that it reads
    /// beside it are (their SHA-256, as they were checked before it is made, so not hashed
    /// again) and by the library loaded, and by the dimensions. None where a file cannot be
    /// read: the session is then made without it.
    #[cfg(target_os = "macos")]
    fn compiled(
        &self,
        entry: &Entry,
        file: &File,
        path: &Path,
        dims: &[(String, i64)],
    ) -> Option<crate::compiled::Compiled> {
        let mut digests = vec![(file.name.clone(), self.checks.sha256(path).ok()?)];
        for name in &file.with {
            let beside = self.paths.file(Kind::Model, entry, name);
            digests.push((name.clone(), self.checks.sha256(&beside).ok()?));
        }
        let library = lock(&PROCESS)
            .taken
            .as_ref()
            .map(|taken| taken.library.clone());
        Some(crate::compiled::Compiled::of(
            self.paths.root(),
            path,
            &digests,
            library.as_deref(),
            dims,
        ))
    }

    /// The device that a new session of `entry`, wanted on `device`, is made on: the processor
    /// where it is wanted there; the card where the model has a session there already, or where
    /// the card's memory takes it (the idle sessions of other models let go, least recently
    /// used first, where that makes it fit), or where that memory is the processor's too
    /// ([`SHARED_MEMORY`], every idle session let go); else the processor, which the state then
    /// tells.
    fn admitted(&self, entry: &Entry, device: Device) -> Device {
        if device == Device::Cpu || self.sessions.models_on(Device::Gpu).contains(&entry.id) {
            return device;
        }
        let need = vram_of(entry).saturating_add(VRAM_MARGIN);
        let residents = self.sessions.on_card(&entry.id, |model| {
            self.registry.model(model).map_or(DEFAULT_VRAM, vram_of)
        });
        match admit(need, memory::card(), &residents, SHARED_MEMORY) {
            Admission::Fits => Device::Gpu,
            Admission::Unload(models) | Admission::Anyway(models) => {
                for model in &models {
                    self.sessions.unload_from_card(model);
                }
                Device::Gpu
            }
            Admission::Processor => {
                let detail = format!(
                    "the graphics card's memory is full: {} runs on the processor",
                    entry.id
                );
                lock(&self.crowded).insert(entry.id.clone(), detail);
                Device::Cpu
            }
        }
    }

    /// What the state says of the model that the card's memory sent to the processor, while its
    /// sessions are there.
    fn crowded_now(&self) -> Option<String> {
        lock(&self.crowded).iter().find_map(|(model, detail)| {
            (self.sessions.device_of(model) != Some(Device::Gpu)).then(|| detail.clone())
        })
    }

    /// At job boundaries only, let idle CPU fallbacks try the card again.
    pub fn retry_crowded(&self) {
        let crowded: Vec<_> = lock(&self.crowded).keys().cloned().collect();
        for model in crowded {
            if self.runtime_device() != Device::Gpu {
                break;
            }
            let Some(entry) = self.registry.model(&model) else {
                continue;
            };
            let residents = self.sessions.on_card(&model, |name| {
                self.registry.model(name).map_or(DEFAULT_VRAM, vram_of)
            });
            let need = vram_of(entry).saturating_add(VRAM_MARGIN);
            if !matches!(
                admit(need, memory::card(), &residents, SHARED_MEMORY),
                Admission::Processor
            ) {
                self.sessions.retry_idle_cpu(&model);
            }
        }
    }

    /// Whether the file `file` of `entry`, kept at `path`, and every external file that it
    /// names may be loaded: there, and of the SHA-256 that each is known by.
    fn check(&self, entry: &Entry, file: &File, path: &Path) -> Result<(), InferError> {
        self.check_file(entry, file, path)?;
        for name in &file.with {
            let companion = entry
                .file(name)
                .ok_or_else(|| InferError::Missing(format!("{name} of {}", entry.id)))?;
            let path = self.paths.file(Kind::Model, entry, name);
            self.check_file(entry, companion, &path)?;
        }
        Ok(())
    }

    /// Check one file against its pinned or imported digest, without following its companions.
    fn check_file(&self, entry: &Entry, file: &File, path: &Path) -> Result<(), InferError> {
        let imported = Imported::read(&self.paths.imported(Kind::Model, entry));
        let what = format!("{} of {}", file.name, entry.id);
        Cancel::poll()?;
        let state = session::file_state(&self.checks, path, file, &imported);
        Cancel::poll()?;
        match state {
            State::Installed | State::Imported => Ok(()),
            State::Corrupt => Err(InferError::Corrupt(what)),
            State::Unpinned => Err(InferError::Unpinned(what)),
            State::Missing | State::Partial => Err(InferError::Missing(what)),
        }
    }

    /// Each file of an entry, where it is and what it is.
    fn files_of(&self, kind: Kind, entry: &Entry) -> Vec<FileStatus> {
        let folder = self.paths.entry_folder(kind, entry);
        let imported = Imported::read(&folder.join(IMPORTED));
        entry
            .files
            .iter()
            .map(|file| {
                let path = folder.join(&file.name);
                let part = Paths::part(&path);
                let state = session::file_state(&self.checks, &path, file, &imported);
                FileStatus {
                    name: file.name.clone(),
                    path,
                    part,
                    state,
                }
            })
            .collect()
    }

    /// What `entry` is on this computer: its state for the device in force (the library loaded,
    /// else the one wanted), and for each device where its files name devices.
    fn status_of(&self, kind: Kind, entry: &Entry) -> EntryStatus {
        let files = self.files_of(kind, entry);
        let states: Vec<State> = files.iter().map(|file| file.state).collect();
        let licence_missing = entry
            .files
            .iter()
            .zip(&files)
            .any(|(file, status)| file.is_licence() && !status.state.is_present());
        let loaded = match kind {
            Kind::Model => self.is_loaded(&entry.id),
            Kind::Runtime => self.runtime_loaded(entry),
        };
        let in_force = self.runtime_device();
        let by_device = entry.names_devices().then(|| ByDevice {
            cpu: session::entry_state(entry, &states, Device::Cpu),
            gpu: session::entry_state(entry, &states, Device::Gpu),
        });
        EntryStatus {
            id: entry.id.clone(),
            kind,
            state: session::entry_state(entry, &states, in_force),
            loaded,
            licence_missing,
            files,
            by_device,
        }
    }

    /// Whether the library that this process loaded is one of the runtime `entry`.
    fn runtime_loaded(&self, entry: &Entry) -> bool {
        let folder = self.paths.entry_folder(Kind::Runtime, entry);
        lock(&PROCESS)
            .taken
            .as_ref()
            .is_some_and(|taken| taken.library.starts_with(folder.as_path()))
    }

    fn refuse_loaded(&self, kind: Kind, entry: &Entry) -> Result<(), InferError> {
        if kind == Kind::Runtime && self.runtime_loaded(entry) {
            return Err(InferError::Load(format!(
                "{} is loaded in this process: it can be changed after the engine restarts",
                entry.title
            )));
        }
        Ok(())
    }
}

/// A reason of [`problem`] with the error of the GPU runtime that it is about.
type GpuTrouble = (&'static str, InferError);

/// A session found or made: the device it was made for and the file it is of.
struct Made<'a> {
    session: SharedSession,
    device: Device,
    file: &'a File,
}

/// The file of `entry` that runs graph (or file) `graph` on `device`: the graph's file of that
/// device, else of none ([`Entry::graph_file`]); else the file of that name that runs, as the
/// photo models name their files.
fn file_of<'a>(entry: &'a Entry, graph: &str, device: Device) -> Result<&'a File, InferError> {
    entry
        .graph_file(graph, device)
        .or_else(|| entry.file(graph).filter(|file| file.is_running()))
        .ok_or_else(|| InferError::Missing(format!("{graph} of {}", entry.id)))
}

/// The bytes on the graphics card that the sessions of `entry` are estimated to take there.
fn vram_of(entry: &Entry) -> u64 {
    entry.vram.unwrap_or(DEFAULT_VRAM)
}

/// That `entry` may run on `device`: an entry of the card alone cannot run on the processor.
fn allowed(entry: &Entry, device: Device) -> Result<(), InferError> {
    if entry.devices.allows(device) {
        Ok(())
    } else {
        Err(InferError::Missing(format!(
            "{} cannot run on the {}",
            entry.id,
            device_name(device)
        )))
    }
}

/// What the memory of the graphics card lets the first session of a model there do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    /// It fits as the card is.
    Fits,
    /// It fits once the sessions of these models are let go, least recently used first.
    Unload(Vec<String>),
    /// It does not fit even once the sessions of these models, every idle one, are let go; but
    /// the card's memory is the processor's too, where it would take as much: it runs on the
    /// card all the same.
    Anyway(Vec<String>),
    /// It does not fit even then: it runs on the processor.
    Processor,
}

/// Whether a model that needs `need` bytes fits on the card whose memory is `card`, the models
/// `residents` on it: as it is; else once the sessions of the residents that no one holds are let
/// go, least recently used first, until it fits (each frees what it is estimated to take); else
/// not at all, and then none is let go, unless the card's memory is the processor's too
/// (`shared`), where every idle one is let go and it stays on the card. Where the card's memory
/// cannot be read it is taken to fit.
pub(crate) fn admit(
    need: u64,
    card: Option<CardMemory>,
    residents: &[Resident],
    shared: bool,
) -> Admission {
    let Some(card) = card else {
        return Admission::Fits;
    };
    let mut free = card.budget.saturating_sub(card.used);
    if free >= need {
        return Admission::Fits;
    }
    let mut idle: Vec<&Resident> = residents.iter().filter(|resident| !resident.busy).collect();
    idle.sort_by_key(|resident| resident.used);
    let mut unload = Vec::new();
    for resident in idle {
        free = free.saturating_add(resident.vram);
        unload.push(resident.model.clone());
        if free >= need {
            return Admission::Unload(unload);
        }
    }
    if shared {
        Admission::Anyway(unload)
    } else {
        Admission::Processor
    }
}

/// The device of the library loaded in this process, where one is.
fn loaded_device() -> Option<Device> {
    lock(&PROCESS).taken.as_ref().map(|taken| taken.device)
}

/// The device wanted in the settings at `path`: the CPU where there are none or they cannot be
/// read.
fn wanted_in(path: &Path) -> Device {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        .map_or(Device::Cpu, |settings| settings.device)
}

/// The reason of [`problem`] that a failed loading of the CPU library is told by.
fn reason_of_load(error: &InferError) -> &'static str {
    match error {
        InferError::Missing(_) => problem::NO_RUNTIME,
        InferError::Version { .. } => problem::OLD_RUNTIME,
        _ => problem::RUNTIME_FAILED,
    }
}

/// Why a library that is there could not be probed: it is not one of ONNX Runtime, or a library
/// that it needs (the Visual C++ runtime, which the official builds take from the system) is not
/// on this computer; on macOS, or it is made for another processor or a later macOS, which the
/// loader of the system refuses.
fn not_loadable(library: &Path) -> String {
    let why = if cfg!(target_os = "macos") {
        "it is not one, or not one that this Mac runs (made for another processor, or for a later \
         macOS)"
    } else {
        "it is not one, or a library that it needs (such as the Visual C++ runtime) is missing"
    };
    format!(
        "{} does not load as a library of ONNX Runtime: {why}",
        library.display()
    )
}

fn version_text(minor: u32) -> String {
    format!("1.{minor}")
}

fn device_name(device: Device) -> &'static str {
    match device {
        Device::Cpu => "CPU",
        Device::Gpu => "GPU",
    }
}

/// The session that `make` makes of a model's file on the card of a Mac, given the folder of
/// `compiled` for `CoreML` to keep what it compiles in: read from there where a session was made
/// with it before, else compiled into it. What was compiled before and can no longer be read (as
/// after an update of the system) is compiled again, once. Where what is kept cannot be used (the
/// folder cannot be made ready, or no session can be made with it, `make` failing or panicking),
/// the session is made without it (`make` is given no folder), and compiled as it is made: what
/// is kept never sends a model that runs on the card to the processor.
///
/// A folder that no session could be made with, where one was then made without it, is put in
/// `unkept`, and is not given again: the next sessions of it are made without it at once, and
/// not compiled twice. The session is given with why it could not be made with the folder,
/// where it was not.
#[cfg(target_os = "macos")]
fn made_compiled<T>(
    compiled: &crate::compiled::Compiled,
    unkept: &Mutex<std::collections::BTreeSet<PathBuf>>,
    mut make: impl FnMut(Option<&Path>) -> Result<T, InferError>,
) -> Result<(T, Option<InferError>), InferError> {
    let folder = compiled.folder();
    let given = folder.to_str().is_some() && !lock(unkept).contains(&folder);
    let prepared = given.then(|| compiled.prepare().ok()).flatten();
    Cancel::poll()?;
    let Some(mut prepared) = prepared else {
        return make(None).map(|session| (session, None));
    };
    // A panic of a session made with the folder is caught as its failure, so that the session is
    // made without it as well. It is told as a failure of the model, not as one of loading ONNX
    // Runtime, which was loaded before any session was made.
    let mut with_folder = caught(|| make(Some(&folder)), InferError::Run);
    if with_folder.is_err() && prepared.done() && prepared.renew().is_ok() {
        with_folder = caught(|| make(Some(&folder)), InferError::Run);
    }
    // The folder is deleted, and the folder of the file let go, before the session is made
    // without it.
    prepared.made(with_folder.is_ok());
    match with_folder {
        Ok(session) => Ok((session, None)),
        Err(error) => {
            let session = make(None)?;
            lock(unkept).insert(folder);
            Ok((session, Some(error)))
        }
    }
}

/// `work` with a panic of it caught and told as [`InferError::Load`]: the loading of a library
/// and the calls into it must not take the engine down.
fn guarded<T>(work: impl FnOnce() -> Result<T, InferError>) -> Result<T, InferError> {
    caught(work, InferError::Load)
}

/// `work` with a panic of it caught and told as the error that `told` makes of what it said: a
/// run that panics fails as a run, and the job that asked for it with it.
pub(crate) fn caught<T>(
    work: impl FnOnce() -> Result<T, InferError>,
    told: fn(String) -> InferError,
) -> Result<T, InferError> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let said = panic
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "with nothing said".to_owned());
        Err(told(format!("ONNX Runtime panicked: {said}")))
    })
}

/// The file of `entry` that `source` is imported as: the one of its name (letter case aside),
/// else, for an entry of one file that runs, that one.
fn chosen<'a>(entry: &'a Entry, source: &Path) -> Result<&'a File, InferError> {
    let name = source
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default();
    if let Some(file) = entry
        .files
        .iter()
        .find(|file| file.name.eq_ignore_ascii_case(name))
    {
        return Ok(file);
    }
    let mut running = entry.running_files();
    match (running.next(), running.next()) {
        (Some(file), None) => Ok(file),
        _ => Err(InferError::Missing(format!(
            "a file of {} named {name}",
            entry.id
        ))),
    }
}

fn remove_if_there(path: &Path) -> Result<(), InferError> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use super::made_compiled;
    use crate::compiled::{Compiled, FOLDER};
    use crate::InferError;

    /// What is kept of the session of a model's file in the data root `ai` under `dir`, with the
    /// dimensions `dims` fixed, the file written there.
    fn compiled_with(dir: &Path, dims: &[(String, i64)]) -> Compiled {
        let root = dir.join("ai");
        let model = root.join("models/fake/1/model.onnx");
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&model, b"a model").unwrap();
        let digests = [("model.onnx".to_owned(), "aa".to_owned())];
        Compiled::of(&root, &model, &digests, None, dims)
    }

    /// What is kept of the session of a model's file with no dimension fixed.
    fn compiled(dir: &Path) -> Compiled {
        compiled_with(dir, &[])
    }

    /// The folders that no session could be made with, none at first.
    fn unkept() -> Mutex<BTreeSet<PathBuf>> {
        Mutex::default()
    }

    #[test]
    fn a_session_that_cannot_be_compiled_into_the_folder_is_made_without_it_and_tells_why() {
        let dir = tempfile::tempdir().unwrap();
        let compiled = compiled(dir.path());
        let folder = compiled.folder();
        let unkept = unkept();
        let mut given = Vec::new();
        let made = made_compiled(&compiled, &unkept, |kept| {
            given.push((kept.map(Path::to_owned), folder.exists()));
            match kept {
                Some(_) => Err(InferError::Io("the folder cannot be written".to_owned())),
                None => Ok("made without the folder"),
            }
        });
        // Why the session could not be made with the folder is given with the session.
        assert_eq!(
            made,
            Ok((
                "made without the folder",
                Some(InferError::Io("the folder cannot be written".to_owned()))
            ))
        );
        // The folder made ready for the first session is deleted before the second is made.
        assert_eq!(given, [(Some(folder.clone()), true), (None, false)]);
        assert!(!folder.exists());
        assert!(unkept.lock().unwrap().contains(&folder));
        // Nothing is taken as compiled: the next engine compiles into the folder again.
        assert!(!compiled.prepare().unwrap().done());
    }

    #[test]
    fn a_folder_that_no_session_could_be_made_with_is_not_given_again() {
        let dir = tempfile::tempdir().unwrap();
        let compiled = compiled(dir.path());
        let folder = compiled.folder();
        let unkept = unkept();
        let mut given = Vec::new();
        let mut make_session = |kept: Option<&Path>| {
            given.push(kept.map(Path::to_owned));
            match kept {
                Some(_) => Err(InferError::Io("the folder cannot be written".to_owned())),
                None => Ok("made without the folder"),
            }
        };
        assert!(made_compiled(&compiled, &unkept, &mut make_session).is_ok());
        // The next session is made without the folder at once: it is compiled once, not twice,
        // and the folder is not made again.
        assert_eq!(
            made_compiled(&compiled, &unkept, &mut make_session),
            Ok(("made without the folder", None))
        );
        assert_eq!(given, [Some(folder.clone()), None, None]);
        assert!(!folder.exists());
        // The folder of a session of the file with other dimensions fixed is given still.
        let wide = compiled_with(dir.path(), &[("width".to_owned(), 768)]);
        let mut given = Vec::new();
        let made = made_compiled(&wide, &unkept, |kept| {
            given.push(kept.map(Path::to_owned));
            Ok("made with the folder")
        });
        assert_eq!(made, Ok(("made with the folder", None)));
        assert_eq!(given, [Some(wide.folder())]);
    }

    #[test]
    fn a_session_that_panics_as_it_is_made_with_the_folder_is_made_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let compiled = compiled(dir.path());
        let folder = compiled.folder();
        let unkept = unkept();
        let mut given = Vec::new();
        let made = made_compiled(&compiled, &unkept, |kept| {
            given.push(kept.map(Path::to_owned));
            match kept {
                Some(_) => panic!("the folder cannot be written"),
                None => Ok("made without the folder"),
            }
        });
        // The panic is caught as the failure of the session made with the folder, which is
        // then made without it on the card, and not sent to the processor. It is told as a
        // failure of the model: ONNX Runtime was loaded by then.
        assert_eq!(
            made,
            Ok((
                "made without the folder",
                Some(InferError::Run(
                    "ONNX Runtime panicked: the folder cannot be written".to_owned()
                ))
            ))
        );
        assert_eq!(given, [Some(folder.clone()), None]);
        assert!(!folder.exists());
        assert!(unkept.lock().unwrap().contains(&folder));
    }

    #[test]
    fn a_session_that_panics_as_it_is_compiled_again_is_made_without_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let compiled = compiled(dir.path());
        let folder = compiled.folder();
        let model = folder.join("model.mlmodelc");
        let prepared = compiled.prepare().unwrap();
        std::fs::write(&model, b"compiled by an earlier system").unwrap();
        prepared.made(true);
        let unkept = unkept();
        let mut given = Vec::new();
        let made = made_compiled(&compiled, &unkept, |kept| {
            given.push((kept.map(Path::to_owned), model.exists()));
            match kept {
                Some(_) if model.exists() => Err(InferError::Run("it cannot be read".to_owned())),
                Some(_) => panic!("the folder cannot be written"),
                None => Ok("made without the folder"),
            }
        });
        // The panic of the second session made with the folder, once what was compiled before is
        // deleted, is caught as its failure as the panic of the first is.
        assert_eq!(
            made,
            Ok((
                "made without the folder",
                Some(InferError::Run(
                    "ONNX Runtime panicked: the folder cannot be written".to_owned()
                ))
            ))
        );
        assert_eq!(
            given,
            [
                (Some(folder.clone()), true),
                (Some(folder.clone()), false),
                (None, false)
            ]
        );
        assert!(!folder.exists());
        assert!(unkept.lock().unwrap().contains(&folder));
        // Nothing is taken as compiled: the next engine compiles into the folder again.
        assert!(!compiled.prepare().unwrap().done());
    }

    #[test]
    fn what_was_compiled_and_can_no_longer_be_read_is_compiled_again_once() {
        let dir = tempfile::tempdir().unwrap();
        let compiled = compiled(dir.path());
        let folder = compiled.folder();
        let model = folder.join("model.mlmodelc");
        let prepared = compiled.prepare().unwrap();
        std::fs::write(&model, b"compiled by an earlier system").unwrap();
        prepared.made(true);
        let unkept = unkept();
        let mut given = Vec::new();
        let made = made_compiled(&compiled, &unkept, |kept| {
            given.push((kept.map(Path::to_owned), model.exists()));
            match kept {
                Some(_) if model.exists() => Err(InferError::Run("it cannot be read".to_owned())),
                Some(kept) => {
                    std::fs::write(kept.join("model.mlmodelc"), b"compiled again").unwrap();
                    Ok("compiled again")
                }
                None => Ok("made without the folder"),
            }
        });
        assert_eq!(made, Ok(("compiled again", None)));
        // What was compiled before is deleted before the second session is made with the folder.
        assert_eq!(
            given,
            [(Some(folder.clone()), true), (Some(folder.clone()), false)]
        );
        assert!(compiled.prepare().unwrap().done());
        assert_eq!(std::fs::read(&model).unwrap(), b"compiled again");
        assert!(unkept.lock().unwrap().is_empty());
    }

    #[test]
    fn a_session_that_cannot_be_made_at_all_fails_as_it_failed_without_the_folder() {
        // A folder that nothing was compiled into is given once; one that a session was made
        // with is given twice, renewed in between. The session is then made without it.
        for (done, tries) in [(false, 1), (true, 2)] {
            let dir = tempfile::tempdir().unwrap();
            let compiled = compiled(dir.path());
            let folder = compiled.folder();
            if done {
                compiled.prepare().unwrap().made(true);
            }
            let unkept = unkept();
            let mut given = Vec::new();
            let made: Result<((), _), InferError> = made_compiled(&compiled, &unkept, |kept| {
                given.push(kept.map(Path::to_owned));
                Err(InferError::Run(format!("attempt {}", given.len())))
            });
            let mut expected = vec![Some(folder.clone()); tries];
            expected.push(None);
            assert_eq!(given, expected, "{done}");
            assert_eq!(made, Err(InferError::Run(format!("attempt {}", tries + 1))));
            assert!(!folder.exists());
            // A model that the card cannot run at all says nothing of the folder: the next
            // session is given it again.
            assert!(unkept.lock().unwrap().is_empty(), "{done}");
        }
    }

    #[test]
    fn a_session_is_made_without_the_folder_where_it_cannot_be_made_ready() {
        let dir = tempfile::tempdir().unwrap();
        let compiled = compiled(dir.path());
        // `<ai>/coreml` is a link to another folder, so that the folder cannot be made ready.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.path().join("ai").join(FOLDER)).unwrap();
        let unkept = unkept();
        let mut given = Vec::new();
        let made = made_compiled(&compiled, &unkept, |kept| {
            given.push(kept.map(Path::to_owned));
            Ok("made without the folder")
        });
        assert_eq!(made, Ok(("made without the folder", None)));
        assert_eq!(given, [None]);
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
        assert!(unkept.lock().unwrap().is_empty());
    }
}
