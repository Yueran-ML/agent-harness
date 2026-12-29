//! Why a model could not be run, or the runtime that runs it loaded: what every function of the
//! crate that can fail answers, and the reason reported to clients.

use thiserror::Error;

/// Why a model could not be run, or ONNX Runtime loaded.
///
/// It is cloned and compared, so that a job can keep the reason it failed with and a test can
/// say which it expects; the error of the system behind [`InferError::Io`] is kept as its text.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum InferError {
    /// ONNX Runtime could not be loaded: its library is not one, a library it needs is missing,
    /// or another was loaded first in this process. The reason is said.
    #[error("ONNX Runtime could not be loaded: {0}")]
    Load(String),
    /// The library of ONNX Runtime is older than the engine takes (`ort`'s `api-24`).
    #[error("ONNX Runtime 1.{found} is older than 1.{needed}, the oldest that the engine takes")]
    Version {
        /// Its minor version.
        found: u32,
        /// The oldest minor version taken.
        needed: u32,
    },
    /// A model, a file of one, or a runtime that is not on this computer (or not known to the
    /// registry): which.
    #[error("Unavailable: {0}")]
    Missing(String),
    /// A file whose SHA-256 is not the one that the registry pins or its import recorded, or a
    /// registry that is not well formed: which, and how.
    #[error("{0} is damaged")]
    Corrupt(String),
    /// A file that nothing can be checked against: the registry does not pin its SHA-256 and it
    /// was not imported by hand.
    #[error("{0} cannot be checked: its SHA-256 is not pinned and it was not imported")]
    Unpinned(String),
    /// The run was cancelled ([`crate::Cancel`]), before it began or while it ran.
    #[error("the run was cancelled")]
    Cancelled,
    /// The model failed, or answered what its contract does not hold: the reason.
    #[error("the model failed: {0}")]
    Run(String),
    /// A file could not be read or written: the system's reason.
    #[error("{0}")]
    Io(String),
}

impl InferError {
    /// Only missing assets can be fixed by installing the requested model.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            InferError::Cancelled => "cancelled",
            InferError::Missing(_) => "model",
            InferError::Corrupt(_) => "model_corrupt",
            InferError::Unpinned(_) => "model_unpinned",
            InferError::Load(_) | InferError::Version { .. } => "model_runtime",
            InferError::Io(_) => "model_io",
            InferError::Run(message) => {
                // ONNX Runtime reports these as model execution errors with a diagnostic.
                let detail = message.to_ascii_lowercase();
                if detail.contains("out of memory")
                    || detail.contains("failed to allocate memory")
                    || detail.contains("bad_alloc")
                {
                    "model_memory"
                } else if detail.contains("protobuf parsing failed")
                    || detail.contains("invalid protobuf")
                    || detail.contains("invalid model")
                {
                    "model_invalid"
                } else {
                    "model_run"
                }
            }
        }
    }
}

impl From<std::io::Error> for InferError {
    fn from(error: std::io::Error) -> InferError {
        InferError::Io(error.to_string())
    }
}
