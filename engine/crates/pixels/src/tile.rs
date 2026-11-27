//! A tile: 256 × 256 samples of one format, row after row, little-endian (photo spec §5.1).
//!
//! Its canonical bytes are `b"CLMBTILE"`, the version `1u8`, the code of its format `u8`, `0u16`
//! reserved, its width `256u16` and its height `256u16`, then its samples. Its digest is the
//! SHA-256 of those bytes; its file is them deflated by zlib (`flate2`, level 6).

use std::fmt;
use std::io::{Read as _, Write as _};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{Digest, PixelsError, TILE};

/// What the samples of a tile are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// Four half floats a pixel: premultiplied R, G, B and alpha, linear Rec.2020 (pixel
    /// layers).
    Rgba16f,
    /// One byte a sample, 0 to 255 (masks, selections, freeze masks, the masks of analyses).
    R8,
    /// Two half floats a cell, dx and dy, in picture pixels (liquify fields).
    Rg16f,
}

impl Format {
    /// Its code in the canonical bytes of a tile.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Format::Rgba16f => 1,
            Format::R8 => 2,
            Format::Rg16f => 3,
        }
    }

    /// The format of a code; none of a code that is none.
    #[must_use]
    pub const fn of_code(code: u8) -> Option<Format> {
        match code {
            1 => Some(Format::Rgba16f),
            2 => Some(Format::R8),
            3 => Some(Format::Rg16f),
            _ => None,
        }
    }

    /// How many bytes one sample takes.
    #[must_use]
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Format::Rgba16f => 8,
            Format::R8 => 1,
            Format::Rg16f => 4,
        }
    }

    /// Its name, as a set writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Format::Rgba16f => "rgba16f",
            Format::R8 => "r8",
            Format::Rg16f => "rg16f",
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How many samples a tile has.
pub(crate) const SAMPLES: usize = (TILE * TILE) as usize;

/// What the canonical bytes of a tile begin with.
const MAGIC: &[u8; 8] = b"CLMBTILE";

/// The version of the canonical bytes.
const VERSION: u8 = 1;

/// How long the header of the canonical bytes is.
const HEADER: usize = 16;

/// The width and the height of a tile as its header writes them.
const SIDE: [u8; 2] = 256_u16.to_le_bytes();

/// The most bytes that a tile's file inflates to: the header and the samples of the widest
/// format.
const LONGEST: usize = HEADER + SAMPLES * 8;

/// How hard a tile's file is deflated.
const LEVEL: u32 = 6;

/// The header of the canonical bytes of a tile of `format`.
fn header(format: Format) -> [u8; HEADER] {
    let mut header = [0u8; HEADER];
    header[..8].copy_from_slice(MAGIC);
    header[8] = VERSION;
    header[9] = format.code();
    header[12..14].copy_from_slice(&SIDE);
    header[14..16].copy_from_slice(&SIDE);
    header
}

/// The samples of one tile: `256 · 256 · bytes_per_sample` bytes, row after row.
#[derive(Clone, PartialEq, Eq)]
pub struct Tile {
    format: Format,
    bytes: Vec<u8>,
}

impl Tile {
    /// The tile of `format` whose samples are `bytes`.
    ///
    /// # Errors
    /// [`PixelsError::Format`]: the bytes are not those of 256 × 256 samples of the format.
    pub fn new(format: Format, bytes: Vec<u8>) -> Result<Tile, PixelsError> {
        if bytes.len() != SAMPLES * format.bytes_per_sample() {
            return Err(PixelsError::Format(format!(
                "a tile of {format} holds {} bytes, not {}",
                SAMPLES * format.bytes_per_sample(),
                bytes.len()
            )));
        }
        Ok(Tile { format, bytes })
    }

    /// The tile of `format` whose bytes are all 0: transparent, unmasked, no displacement.
    #[must_use]
    pub fn zeroed(format: Format) -> Tile {
        Tile::filled(format, 0)
    }

    /// The tile of `format` whose bytes are all `value`: of a set of r8, its fill; of the others
    /// a value other than 0 makes samples of no meaning.
    #[must_use]
    pub fn filled(format: Format, value: u8) -> Tile {
        Tile {
            format,
            bytes: vec![value; SAMPLES * format.bytes_per_sample()],
        }
    }

    /// What its samples are.
    #[must_use]
    pub fn format(&self) -> Format {
        self.format
    }

    /// Its samples, row after row.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Its samples, to be changed.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// Its bytes taken two by two, little-endian: of rgba16f and rg16f the bits of its half floats.
    #[must_use]
    pub fn halves(&self) -> Vec<u16> {
        self.bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect()
    }

    /// Its bytes made `halves`, little-endian.
    ///
    /// # Panics
    /// The halves are not as many as its bytes take.
    pub fn set_halves(&mut self, halves: &[u16]) {
        assert_eq!(
            halves.len() * 2,
            self.bytes.len(),
            "the halves of a tile of {}",
            self.format
        );
        for (pair, half) in self.bytes.as_chunks_mut::<2>().0.iter_mut().zip(halves) {
            *pair = half.to_le_bytes();
        }
    }

    /// Whether every byte of it is `value`.
    #[must_use]
    pub fn is_uniform(&self, value: u8) -> bool {
        self.bytes.iter().all(|byte| *byte == value)
    }

    /// Its canonical bytes: its header, then its samples.
    #[must_use]
    pub fn canonical(&self) -> Vec<u8> {
        let mut canonical = Vec::with_capacity(HEADER + self.bytes.len());
        canonical.extend_from_slice(&header(self.format));
        canonical.extend_from_slice(&self.bytes);
        canonical
    }

    /// The SHA-256 of its canonical bytes: its name.
    #[must_use]
    pub fn digest(&self) -> Digest {
        let mut hasher = Sha256::new();
        hasher.update(header(self.format));
        hasher.update(&self.bytes);
        Digest::of_hasher(hasher)
    }

    /// Its file: its canonical bytes deflated by zlib.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(
            Vec::with_capacity(self.bytes.len() / 4),
            flate2::Compression::new(LEVEL),
        );
        // Deflating into memory fails only where memory does.
        let written = encoder
            .write_all(&header(self.format))
            .and_then(|()| encoder.write_all(&self.bytes));
        written.and_then(|()| encoder.finish()).unwrap_or_default()
    }

    /// The tile of a file.
    ///
    /// # Errors
    /// [`PixelsError::Corrupt`]: the bytes do not inflate, or not to the canonical bytes of a
    /// tile of version 1.
    pub fn decode(bytes: &[u8]) -> Result<Tile, PixelsError> {
        let mut canonical = Vec::with_capacity(HEADER + SAMPLES * 2);
        ZlibDecoder::new(bytes)
            .take(LONGEST as u64 + 1)
            .read_to_end(&mut canonical)
            .map_err(|error| PixelsError::Corrupt(format!("a tile does not inflate: {error}")))?;
        Tile::of_canonical(&canonical)
    }

    /// The tile whose canonical bytes are `canonical`.
    fn of_canonical(canonical: &[u8]) -> Result<Tile, PixelsError> {
        let broken = |what: &str| PixelsError::Corrupt(format!("a tile {what}"));
        if canonical.len() < HEADER || canonical[..8] != MAGIC[..] {
            return Err(broken("does not begin as a tile does"));
        }
        if canonical[8] != VERSION || canonical[10..12] != [0, 0] {
            return Err(broken("is of another version"));
        }
        if canonical[12..14] != SIDE || canonical[14..16] != SIDE {
            return Err(broken("is not of 256 × 256 samples"));
        }
        let format = Format::of_code(canonical[9]).ok_or_else(|| broken("is of no format"))?;
        let samples = &canonical[HEADER..];
        if samples.len() != SAMPLES * format.bytes_per_sample() {
            return Err(broken("holds more or fewer samples than its format takes"));
        }
        Ok(Tile {
            format,
            bytes: samples.to_vec(),
        })
    }
}

impl fmt::Debug for Tile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tile")
            .field("format", &self.format)
            .field("digest", &self.digest())
            .finish_non_exhaustive()
    }
}
