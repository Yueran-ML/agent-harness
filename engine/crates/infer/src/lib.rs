//! Inference in the engine (P18 of the photo plan, §12 of the photo tiers spec): the models that
//! select subjects, people, objects and skies, fill what is removed, enlarge photos and find faces
//! and bodies, run on ONNX Runtime, which is loaded when a model first runs and never before.
//!
//! - [`registry`]: the models and runtimes that the engine knows (`models.json`), their files,
//!   how those are checked, what they take and give, and their licence texts.
//! - [`paths`]: where the models, the GPU runtime and the settings are kept, and where the CPU
//!   runtime is shipped.
//! - [`runtime`]: the library of ONNX Runtime of the device wanted, loaded once for the process,
//!   the sessions of the models' files, the runs, and what is installed and why a model cannot
//!   run where it cannot.
//! - [`session`]: the sessions, the runs on them and their cancelling ([`Cancel`]), and the
//!   checks of the files by their SHA-256.
//! - [`tensor`]: the inputs and outputs of a run as plain vectors, and the helpers that make
//!   them of pictures.
//! - `memory`: what the sessions and the graphics card hold.
//! - `compiled`: what `CoreML` compiles of the models on the card of a Mac, kept on disk.
//! - [`models`]: what each model takes and gives, made of and into pictures.
//!
//! What the video models add (§8 of the video AI spec):
//!
//! - [`decode`]: a decoder run step by step, its key-value cache kept by the runtime.
//! - [`audio`]: the front-ends that make the models' inputs of sound (log-mel, fbank, STFT).
//! - [`text`]: the byte-level BPE of the speech models.
//!
//! The engine starts as ever with no library of ONNX Runtime: nothing of `ort` is called before
//! a model is run, and what cannot be loaded is told, never a panic.

pub mod audio;
#[cfg(target_os = "macos")]
mod compiled;
pub mod decode;
pub mod error;
#[allow(unsafe_code)]
mod memory;
pub mod models;
pub mod paths;
pub mod registry;
pub mod runtime;
pub mod session;
pub mod tensor;
pub mod text;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use decode::{Step, Stepper};
pub use error::InferError;
pub use memory::{CardMemory, Memory};
pub use paths::Paths;
pub use registry::Registry;
pub use runtime::{Device, Runtime, RuntimeState};
pub use session::{ByDevice, Cancel, EntryStatus, FileStatus, State};
pub use tensor::{Input, Output, OutputData};

/// The lock of `mutex`, taken also where a thread that held it panicked: what it guards is
/// whole at every step that could panic here (a cache, a list, a setting).
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_real;
#[cfg(test)]
mod tests_video;
