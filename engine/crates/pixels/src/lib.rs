//! The pixel store of a project (photo plan P11, P13): the bitmaps of the layer stacks of photos
//! (pixel layers, masks, selections, liquify fields and their freeze masks, the masks of
//! analyses), kept as tiles of 256 × 256 samples, each named by the SHA-256 of what it holds, and
//! gathered into sets that a layer names by their own SHA-256; and the analyses of pictures beside
//! them.
//!
//! - [`Tile`]: the samples of one tile in one [`Format`], its canonical bytes, its digest and its
//!   file (the canonical bytes deflated by zlib).
//! - [`TileSet`]: the tiles of a bitmap in their places, written as compact JSON; how its samples
//!   lie on the picture is told by its cell alone.
//! - [`Store`]: where the files are (`<project>/pixels`), what is staged in memory under
//!   provisional digests while a stroke is drawn, the caches, the pyramids of tiles ([`Mips`]),
//!   the index of analyses and the garbage, which deletes a file only once it has been unnamed
//!   for [`UNNAMED_FOR`].
//! - [`read_rgba`], [`read_r8`], [`read_field`], [`write_rgba`], [`write_r8`], [`write_field`]: a
//!   rectangle of samples read from a set or written into one, across its tiles, at a level of
//!   its pyramid.
//! - [`raster`]: masks drawn, flooded, feathered, grown and shrunk, combined; [`outline`]: their
//!   outlines.
//!
//! Nothing here knows of projects, layers or the engine: the server names the sets and checks
//! them (a `columbina_model::layers::Hash` is the hex of a [`Digest`]).

mod digest;
mod mips;
pub mod outline;
mod plane;
pub mod raster;
mod region;
mod set;
mod store;
mod tile;
mod unnamed;

use std::sync::OnceLock;

pub use digest::{named_in, Digest};
pub use mips::Mips;
pub use plane::{Plane, Rect};
pub use region::{read_field, read_r8, read_rgba, write_field, write_r8, write_rgba};
pub use set::{Placed, TileSet, MOST_CELL, MOST_SIDE};
pub use store::{
    AnalysisIndex, Collected, Kind, Log, Store, CACHE_BYTES, CACHE_COUNT, MOST_STAGED, PIXELS_DIR,
};
pub use tile::{Format, Tile};
pub use unnamed::{SEEN_WITHIN, UNNAMED_FOR};

/// The side of a tile, in its samples.
pub const TILE: u32 = 256;

/// What the pixel store cannot do.
#[derive(Debug, thiserror::Error)]
pub enum PixelsError {
    /// A file or a folder of the store cannot be read or written, or a folder of it is a link
    /// or a junction that leads elsewhere.
    #[error("the pixel store cannot read or write: {0}")]
    Io(#[from] std::io::Error),
    /// A file of the store hashes to its name and is not what its kind is.
    #[error("a file of the pixel store is broken: {0}")]
    Corrupt(String),
    /// The tile, set or analysis of this digest is neither staged nor stored, or its file does
    /// not hash to its name (and is told of).
    #[error("the pixel store has no {0}")]
    Missing(Digest),
    /// A tile or a set of another format, size or form than what it is used for.
    #[error("{0}")]
    Format(String),
    /// A rectangle that is no rectangle, or a tile outside its set.
    #[error("outside the set")]
    Outside,
}

/// The value of each half float, made once: the reads of rgba16f and rg16f tiles take many.
fn half_floats() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=u16::MAX)
            .map(|bits| half::f16::from_bits(bits).to_f32())
            .collect()
    })
}

/// The value of the half float of `bits`, exactly.
pub(crate) fn float_of_half(bits: u16) -> f32 {
    half_floats()[usize::from(bits)]
}

/// The half float nearest to `value`, its bits; a negative zero is made a zero, so that a sample
/// of nothing is written as the fill is.
pub(crate) fn half_of(value: f32) -> u16 {
    match half::f16::from_f32(value).to_bits() {
        0x8000 => 0,
        bits => bits,
    }
}

/// `value` held to 0..=255 and rounded to the nearest byte (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and held to 0..=255 first"
)]
pub(crate) fn byte_of(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// A count of samples, or a place among them, as a float.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts and places of samples, far below 2^52"
)]
pub(crate) fn float_of(count: usize) -> f64 {
    count as f64
}

/// The whole number nearest below `value`, held to `0..=most` (a NaN: 0).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "floored and held to 0..=most first"
)]
pub(crate) fn index_below(value: f64, most: u32) -> u32 {
    value.floor().clamp(0.0, f64::from(most)) as u32
}

#[cfg(test)]
mod tests;
