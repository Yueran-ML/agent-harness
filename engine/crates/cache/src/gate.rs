//! Whether there is an entry for a frame, and where: what the player and the exporter ask
//! before they make a frame, and what the indicator of the timeline is drawn from.
//!
//! The answer comes from the index alone ([`Index`]), which is in memory: no file is looked at,
//! so that a whole timeline is asked at the cost of a hash and a lookup for each frame. An
//! entry that the index has and whose file is gone, or does not hold what it says, is found
//! out when it is read ([`crate::Store::read`]), taken out of the index then, and absent the
//! next time it is asked for.
//!
//! Nothing is invalidated here, and nothing needs to be: the keys ([`Keys`]) are made of the
//! project as it is now, so an edit that changes the pixels of a frame asks for a key that
//! has no entry, and an edit that does not asks for the one that it had. The entry of the old
//! key stays until its room is wanted, and an undo finds it again.
//!
//! Who asks decides which entries count ([`Reader`]): the player takes any; an export takes
//! none unless its switch is on, and then only those that are kept to the bit.

use std::path::PathBuf;

use crate::key::{Key, Keys};
use crate::store::{Format, Index, Kind};

/// Who asks for a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    /// The player: an entry in either format, the one kept to the bit before the other.
    Player,
    /// An export. It reads the cache only where its switch says so (off unless the user turns
    /// it on, on the Deliver page), and then only entries kept to the bit.
    Export {
        /// The switch "use the render cache" of this export.
        use_cache: bool,
    },
}

impl Reader {
    /// The formats that this reader takes, the one that it takes first first.
    #[must_use]
    pub const fn formats(self) -> &'static [Format] {
        match self {
            Self::Player => &[Format::Lossless, Format::Lossy],
            Self::Export { use_cache: true } => &[Format::Lossless],
            Self::Export { use_cache: false } => &[],
        }
    }
}

/// Where the picture of a frame is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The file of the entry.
    pub path: PathBuf,
    /// The key of the entry: what [`crate::Store::read`], [`crate::Store::hold`] and
    /// [`crate::Store::touch`] take.
    pub entry: Key,
    /// Which of the frames of the entry the frame is, counted from 0.
    pub at: u32,
    /// What the entry was made for.
    pub kind: Kind,
    /// How its pictures are kept.
    pub format: Format,
}

/// The entry that `reader` may take for the frame whose key is `frame`, if the index has one.
#[must_use]
pub fn found(index: &Index, frame: Key, reader: Reader) -> Option<Found> {
    reader.formats().iter().find_map(|format| {
        let (record, at) = index.frame(frame, *format)?;
        Some(Found {
            path: index.path_of(record.key, record.format),
            entry: record.key,
            at,
            kind: record.kind,
            format: record.format,
        })
    })
}

/// Whether the index has an entry that `reader` may take for the frame whose key is `frame`.
#[must_use]
pub fn cached(index: &Index, frame: Key, reader: Reader) -> bool {
    reader
        .formats()
        .iter()
        .any(|format| index.frame(frame, *format).is_some())
}

/// Frames of a timeline that follow each other and are all cached, or all not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// The first of them.
    pub from: i64,
    /// The one after the last of them.
    pub to: i64,
    /// Whether there is an entry for each of them: the blue of the indicator; the red where
    /// there is none and the frames are to be cached.
    pub cached: bool,
}

/// Which frames of a stretch of a timeline are cached: runs that follow each other from the
/// first frame of the stretch to its last, each of the other kind than the one before it. No
/// run of a stretch of no frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presence {
    /// The runs, in the order of their frames.
    pub runs: Vec<Run>,
}

impl Presence {
    /// Whether every frame of the stretch is cached; so is a stretch of no frames.
    #[must_use]
    pub fn whole(&self) -> bool {
        self.runs.iter().all(|run| run.cached)
    }

    /// How many frames of the stretch are cached.
    #[must_use]
    pub fn frames_cached(&self) -> i64 {
        self.runs
            .iter()
            .filter(|run| run.cached)
            .map(|run| run.to - run.from)
            .sum()
    }
}

/// The runs of the frames from `from` to the one before `to`, by whether each is cached.
fn runs(from: i64, to: i64, cached: impl Fn(i64) -> bool) -> Presence {
    let mut runs: Vec<Run> = vec![];
    for frame in from..to {
        let now = cached(frame);
        if let Some(run) = runs.last_mut().filter(|run| run.cached == now) {
            run.to = frame + 1;
        } else {
            runs.push(Run {
                from: frame,
                to: frame + 1,
                cached: now,
            });
        }
    }
    Presence { runs }
}

/// Which frames of the clip `clip` have the picture of their source side cached, in frames of
/// the timeline, for `reader`; none of a clip that is not drawn (see [`Keys::clip`]).
#[must_use]
pub fn presence_of_clip(
    keys: &Keys,
    index: &Index,
    clip: &str,
    reader: Reader,
) -> Option<Presence> {
    let (from, to) = keys.frames_of_clip(clip)?;
    Some(runs(from, to, |frame| {
        keys.clip_frame(clip, frame)
            .is_some_and(|key| cached(index, key, reader))
    }))
}

/// Which frames of the timeline from `from` to the one before `to` have their picture after
/// every layer cached, for `reader`.
#[must_use]
pub fn presence_of_span(
    keys: &Keys,
    index: &Index,
    from: i64,
    to: i64,
    reader: Reader,
) -> Presence {
    runs(from, to, |frame| {
        cached(index, keys.span_frame(frame), reader)
    })
}
