//! Where the results of video AI live (video spec §5, §6): the analyses that are project content,
//! in the project's pixel store ([`analyses`]); and the derived cache of per-frame and per-block
//! results, the series of each media and key ([`series`]), kept in `<project>/cache/ai/` with
//! their room and their memory ([`room`]); and the RPCs that tell what it holds and clear it
//! ([`calls`]: `video.cache`, `video.cache.clear`, `video.series`).
//!
//! Series are source-level (D2): keyed by the media's identity, its source frames, the model, the
//! device and the settings, so that a trim, a move or a copy of a clip keeps them, the clips of
//! one media share them, and the render cache still caches the layers drawn on top of them.

pub mod analyses;
pub mod calls;
pub mod room;
pub mod series;

// The kinds of video AI of the next waves name what the cache is made of from here; in this wave
// only the engine names its cache, and the jobs the ids of series.
#[allow(
    unused_imports,
    reason = "named from here by the kinds of video AI of the next waves"
)]
pub use room::{KindUse, Stores, MEMORY, ROOM};
#[allow(
    unused_imports,
    reason = "named from here by the kinds of video AI of the next waves"
)]
pub use series::{Encoding, Series, SeriesId, SeriesKey, StoreError, SERIES_KINDS, SERIES_VERSION};

#[cfg(test)]
mod tests;
