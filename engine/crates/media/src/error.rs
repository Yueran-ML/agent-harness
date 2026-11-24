//! Why a file cannot be read, or a frame of it cannot be given, or a file cannot be written.

/// Why a file cannot be read, or a frame of it cannot be given, or a file cannot be written.
/// Nothing of this crate panics on a file, whatever is in it.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// Its path is not UTF-8, which a project cannot hold, or it holds a NUL.
    #[error("its path is not UTF-8")]
    NotUtf8,
    /// It cannot be read: it is not there, or it may not be read, or it is not a file.
    #[error("it cannot be read: {0}")]
    Io(#[from] std::io::Error),
    /// libav cannot open it as media: it is not media, or it is broken.
    #[error("it cannot be opened as media: {0}")]
    Open(String),
    /// It holds neither picture nor sound.
    #[error("it holds neither picture nor sound")]
    NoStreams,
    /// It has no picture, and a picture of it was asked for.
    #[error("it has no picture")]
    NoVideo,
    /// What it holds cannot be used: no duration, a picture with no rate or size, a codec that
    /// this build of libav cannot decode.
    #[error("{0}")]
    Unsupported(String),
    /// A frame of it cannot be decoded.
    #[error("a frame cannot be decoded: {0}")]
    Decode(String),
    /// The graphics card failed: frames on it failed to decode, one after another, or a frame
    /// cannot be copied from it. A [`crate::VideoDecoder`] goes on on the processor instead,
    /// and this comes only from a [`crate::Converter`] of the caller's own, which the decoder
    /// does not see: the caller then calls [`crate::VideoDecoder::device_failed`] and asks for
    /// the frame again with [`crate::VideoDecoder::decoded_at`].
    #[error("the graphics card failed: {0}")]
    Device(String),
    /// The file cannot be read on, after it was opened.
    #[error("{0}")]
    Read(String),
    /// A place in it cannot be sought.
    #[error("{0}")]
    Seek(String),
    /// An encoder cannot be opened, or fails, or is given what it cannot take: a picture of
    /// another size than the file's, or sound for a file without sound.
    #[error("{0}")]
    Encode(String),
    /// No encoder of the codec that was asked for opens on this machine: the graphics card has
    /// none, or none that takes what was asked (as HEVC of 10 bits); the reasons follow.
    #[error("no encoder of {0}")]
    NoEncoder(String),
    /// The file cannot be made, or written into.
    #[error("{0}")]
    Write(String),
    /// There is no such frame: it is before the first frame or after the last one. `last` is the
    /// last frame, where it is known.
    #[error("there is no frame {frame}{}", last.map(|last| format!(": the last is {last}")).unwrap_or_default())]
    OutOfRange {
        /// The frame that was asked for.
        frame: i64,
        /// The number of the last frame, if it is known.
        last: Option<i64>,
    },
    /// It is of a format that a plugin reads (see [`crate::raw`]), and no plugin that reads it
    /// can be used: none is installed, or the one that is cannot be used (`problem` says why).
    /// Nothing of it was read.
    #[error("{}", needs_plugin(plugin, name, format, problem.as_deref()))]
    NeedsPlugin {
        /// The id of the plugin that reads the format (`blackmagic-raw`).
        plugin: String,
        /// The name of that plugin, as it is shown.
        name: String,
        /// The name of the format, as it is shown (`Blackmagic RAW`).
        format: String,
        /// Why the plugin cannot be used, where it is installed.
        problem: Option<String>,
    },
    /// The plugin that reads it failed: it could not be started, it ended, it did not answer in
    /// time, or it answered what it was not asked. It is started again when it is next needed,
    /// after a wait that grows.
    #[error("the plugin {plugin} failed: {message}")]
    Plugin {
        /// The id of the plugin.
        plugin: String,
        /// What happened.
        message: String,
    },
    /// What was asked was cancelled by whoever asked for it ([`crate::raw::Cancel`]).
    #[error("it was cancelled")]
    Cancelled,
    /// It is a sequence of `CinemaDNG` whose frames say no rate ([`crate::cinema_dng`]): it is
    /// taken in only with a rate that the user gives.
    #[error("its frames say no rate: give one to take it in")]
    NeedsRate {
        /// The path of its first frame.
        path: String,
    },
}

/// What [`MediaError::NeedsPlugin`] says.
fn needs_plugin(plugin: &str, name: &str, format: &str, problem: Option<&str>) -> String {
    let lacks = problem.map_or_else(
        || "is not installed".to_owned(),
        |why| format!("cannot be used: {why}"),
    );
    format!("it is {format}, which the plugin {name} ({plugin}) reads, and that plugin {lacks}")
}

impl MediaError {
    /// What went wrong, for a program to read: `not_utf8`, `not_found`, `unreadable`,
    /// `not_media`, `no_streams`, `no_video`, `unsupported`, `decode`, `device`, `read`, `seek`,
    /// `encode`, `no_encoder`, `write`, `out_of_range`, `needs_plugin`, `plugin`, `cancelled` or
    /// `needs_rate`.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::NotUtf8 => "not_utf8",
            Self::Io(error) if error.kind() == std::io::ErrorKind::NotFound => "not_found",
            Self::Io(_) => "unreadable",
            Self::Open(_) => "not_media",
            Self::NoStreams => "no_streams",
            Self::NoVideo => "no_video",
            Self::Unsupported(_) => "unsupported",
            Self::Decode(_) => "decode",
            Self::Device(_) => "device",
            Self::Read(_) => "read",
            Self::Seek(_) => "seek",
            Self::Encode(_) => "encode",
            Self::NoEncoder(_) => "no_encoder",
            Self::Write(_) => "write",
            Self::OutOfRange { .. } => "out_of_range",
            Self::NeedsPlugin { .. } => "needs_plugin",
            Self::Plugin { .. } => "plugin",
            Self::Cancelled => "cancelled",
            Self::NeedsRate { .. } => "needs_rate",
        }
    }
}
