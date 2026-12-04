//! Photographs: a still read whole, at the depth of its file, with what it says of its colours,
//! its EXIF and its orientation ([`decode`]); what its EXIF says ([`metadata`]); its pixels put
//! upright ([`Orientation::apply`]); its colours made those of the engine ([`working`]); and,
//! as it is exported, the colours of the engine made those of the file ([`Converter`]).
//!
//! JPEG, PNG, TIFF and WebP are read with the crate `image`; HEIF (HEIC) and AVIF with libav,
//! the picture that the file shows (its primary item), put together from its tiles where it is
//! a grid, as phones write them.
//!
//! # Depth
//!
//! The samples are those of the file: of 8 bits as bytes, of 16 as words, of floats as floats
//! ([`Samples`]). Grey stays grey, and alpha stays where there is any, straight (not multiplied
//! into the colour), as these formats store it. HEIF and AVIF code their pictures as Y'CbCr,
//! which is made R'G'B' here in words of 16 bits whatever their depth (8, 10 or 12 bits), by the
//! matrix and the range that the file says ([`Still::bits`] says the depth of the file).
//!
//! # Orientation
//!
//! The pixels are as they are stored; [`Still::orientation`] says how they are shown upright: of
//! JPEG, PNG, TIFF and WebP the orientation of their EXIF (of TIFF its own tag), of HEIF and
//! AVIF their `irot` and `imir`, which the format makes the orientation of the picture (their
//! EXIF, if it says one, is not followed, as HEIF has it).

mod colour;
mod exif_bound;
mod heif;
mod metadata;
mod orientation;
mod output;
mod raster;
mod ycc;

use std::path::Path;

pub use colour::{working, working_halves, WORKING};
pub use exif_bound::bounded as exif_bounded;
pub use metadata::{metadata, metadata_of_file, orientation_of_file, Gps, Metadata, Taken};
pub use orientation::Orientation;
pub use output::{code16, code8, Converter, Space};
pub(crate) use raster::exif_of_raw;

use crate::MediaError;

/// The formats of the stills that [`decode`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Jpeg,
    Png,
    Tiff,
    Webp,
    /// HEIF of HEVC: HEIC, as phones write it.
    Heif,
    Avif,
    /// The raw file of a camera, read with `LibRaw` and developed by the engine
    /// ([`crate::raw_still`]), by its name: it is never told by its first bytes.
    Raw,
}

impl Format {
    /// The format that the first bytes of a file say it is in, if it is one of these: by what
    /// it holds, not by the name of the file.
    #[must_use]
    pub fn of_head(head: &[u8]) -> Option<Self> {
        if head.starts_with(&[0xff, 0xd8, 0xff]) {
            return Some(Self::Jpeg);
        }
        if head.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some(Self::Png);
        }
        if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") {
            return Some(Self::Tiff);
        }
        if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
            return Some(Self::Webp);
        }
        // ISO BMFF: a box `ftyp`, whose major brand, and then its compatible brands, say what
        // it holds.
        if head.len() >= 16 && &head[4..8] == b"ftyp" {
            let length = usize::try_from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]))
                .unwrap_or(0)
                .min(head.len());
            let major = &head[8..12];
            let compatible: Vec<&[u8]> = head
                .get(16..length)
                .unwrap_or_default()
                .as_chunks::<4>()
                .0
                .iter()
                .map(<[u8; 4]>::as_slice)
                .collect();
            let has = |brand: &[u8]| major == brand || compatible.contains(&brand);
            if [b"avif", b"avis"].iter().any(|&brand| major == brand) {
                return Some(Self::Avif);
            }
            if [b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx"]
                .iter()
                .any(|&brand| has(brand))
            {
                return Some(Self::Heif);
            }
            if has(b"avif") || has(b"avis") {
                return Some(Self::Avif);
            }
            if has(b"mif1") || has(b"msf1") {
                return Some(Self::Heif);
            }
        }
        None
    }
}

/// What the samples of a pixel are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channels {
    /// Grey: one sample, which is R', G' and B'.
    Gray,
    /// Grey, then alpha.
    GrayAlpha,
    /// R', G' and B'.
    Rgb,
    /// R', G', B', then alpha.
    Rgba,
}

impl Channels {
    /// How many samples a pixel has.
    #[must_use]
    pub fn count(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::GrayAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }

    /// Whether the last sample is alpha.
    #[must_use]
    pub fn has_alpha(self) -> bool {
        matches!(self, Self::GrayAlpha | Self::Rgba)
    }
}

/// The samples of a picture, row after row from the top, each pixel's samples one after another
/// ([`Channels`]): integers at full scale (the most, 255 or 65535, is white or opaque), or
/// floats, of which 1 is white and values beyond 0..1 are kept.
#[derive(Clone, Debug, PartialEq)]
pub enum Samples {
    U8(Vec<u8>),
    U16(Vec<u16>),
    F32(Vec<f32>),
}

impl Samples {
    /// How many samples there are.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::U8(samples) => samples.len(),
            Self::U16(samples) => samples.len(),
            Self::F32(samples) => samples.len(),
        }
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The sample at `at`, from 0 to 1 at full scale (of floats, as it is).
    #[must_use]
    pub fn unit(&self, at: usize) -> f32 {
        match self {
            Self::U8(samples) => f32::from(samples[at]) / 255.0,
            Self::U16(samples) => f32::from(samples[at]) / 65535.0,
            Self::F32(samples) => samples[at],
        }
    }
}

/// The pixels of a picture: its width and height, what a pixel holds, and its samples, which
/// are `width · height · channels.count()`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub channels: Channels,
    pub samples: Samples,
}

/// What a file of HEIF or AVIF says of its colours where it has no ICC profile, as H.273
/// numbers them (its `colr` of type `nclx`, or what its coded picture says).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Codes {
    /// The colour primaries: 1 BT.709 (sRGB), 9 BT.2020, 12 P3 of D65, and so on.
    pub primaries: u8,
    /// The transfer: 13 sRGB, 1 BT.709, 8 linear, 16 PQ, 18 HLG, and so on.
    pub transfer: u8,
}

/// A still, read whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Still {
    /// The format it was read from.
    pub format: Format,
    /// Its pixels, as they are stored.
    pub pixels: Pixels,
    /// The bits of each sample in the file: 8, 10, 12 or 16 of integers (fewer of grey or a
    /// palette of PNG, which are read as 8), 32 of floats.
    pub bits: u8,
    /// How its pixels are shown upright.
    pub orientation: Orientation,
    /// The ICC profile that it holds, as its bytes.
    pub icc: Option<Vec<u8>>,
    /// What a file of HEIF or AVIF says of its colours, where it says it.
    pub codes: Option<Codes>,
    /// Its EXIF, as a structure of TIFF from its header on (what follows `Exif\0\0` in a
    /// JPEG); of a TIFF, the tags of its first directory that are of the photograph and its
    /// directories of EXIF and GPS, written as such a structure of their own. [`metadata`]
    /// reads it.
    pub exif: Option<Vec<u8>>,
}

impl Still {
    /// Its width and height as it is shown upright.
    #[must_use]
    pub fn shown_size(&self) -> (u32, u32) {
        self.orientation
            .shown_size((self.pixels.width, self.pixels.height))
    }
}

/// A float as the half float (IEEE 754 binary16) nearest to it, ties to even, as
/// [`working_halves`] makes them: beyond the largest half (65504), infinity; a NaN stays a NaN.
#[must_use]
pub fn half(value: f32) -> u16 {
    crate::native::half_of(value)
}

/// The value of a half float (IEEE 754 binary16), exactly.
#[must_use]
pub fn float_of_half(half: u16) -> f32 {
    crate::native::float_of_half(half)
}

/// The most bytes that the pixels of a still may take as they are decoded: more is refused,
/// rather than taken from the memory of the system (a picture of 16384 × 16384 in R'G'B'A of
/// words takes 2 GiB).
pub const MOST_BYTES: u64 = 4 << 30;

/// Read a still whole: its pixels, at the depth of its file, as they are stored, with its
/// orientation, its ICC profile and its EXIF. This blocks.
///
/// # Errors
/// - [`MediaError::Io`]: the file cannot be read.
/// - [`MediaError::Open`]: it is of none of the formats of [`Format`].
/// - [`MediaError::Unsupported`]: it is of one of them, but of what is not read of it (as a
///   TIFF of camera raw, DNG), or its pixels would take more than [`MOST_BYTES`].
/// - [`MediaError::Decode`]: it is broken, or ends before its picture does.
///
/// The raw file of a camera (by its name, a DNG among them: [`crate::raw_still::is_raw`]) is
/// read with `LibRaw` and developed as its file says ([`crate::raw_still::decode`]), in floats of
/// linear light of BT.2020.
///
/// Nothing panics on a file, whatever it holds.
pub fn decode(path: &Path) -> Result<Still, MediaError> {
    crate::probe::checked(path)?;
    if crate::raw_still::is_raw(path, true) {
        return crate::raw_still::decode(path);
    }
    let format = Format::of_head(&head(path)?).ok_or_else(|| {
        MediaError::Open("it is not a still of JPEG, PNG, TIFF, WebP, HEIF or AVIF".into())
    })?;
    match format {
        Format::Heif | Format::Avif => heif::decode(path, format),
        _ => raster::decode(&std::fs::read(path)?, format),
    }
}

/// The first bytes of a file, as many as tell its format (fewer of a file that is shorter).
fn head(path: &Path) -> Result<Vec<u8>, MediaError> {
    use std::io::Read as _;
    let mut head = Vec::with_capacity(64);
    std::fs::File::open(path)?.take(64).read_to_end(&mut head)?;
    Ok(head)
}

/// The format of a file of HEIF or AVIF that holds a still picture (an image of HEIF: its
/// major brand is one of a picture, not of a sequence of them); none for any other file, and
/// for one that cannot be read. The timeline reads such a file as a still, with [`decode`],
/// since libav gives a grid of it as its tiles.
pub(crate) fn still_heif(path: &Path) -> Option<Format> {
    let head = head(path).ok()?;
    let format =
        Format::of_head(&head).filter(|format| matches!(format, Format::Heif | Format::Avif))?;
    let major = head.get(8..12)?;
    [b"heic", b"heix", b"heim", b"heis", b"mif1", b"avif"]
        .iter()
        .any(|&brand| major == brand)
        .then_some(format)
}

/// What libav shows of a file of HEIF or AVIF that it has opened: the grid of tiles that is its
/// picture, or its picture as a grid of one tile, with the side data that turns it.
pub(crate) fn heif_shown(
    input: &ffmpeg_next::format::context::Input,
) -> Result<crate::ffi::TileGrid, MediaError> {
    heif::plan(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_told_by_their_first_bytes() {
        let ftyp = |major: &[u8], compatible: &[&[u8]]| {
            let mut head = Vec::new();
            let length = 16 + 4 * compatible.len();
            head.extend_from_slice(&u32::try_from(length).unwrap().to_be_bytes());
            head.extend_from_slice(b"ftyp");
            head.extend_from_slice(major);
            head.extend_from_slice(&[0; 4]);
            for brand in compatible {
                head.extend_from_slice(brand);
            }
            head
        };
        assert_eq!(
            Format::of_head(&[0xff, 0xd8, 0xff, 0xe0]),
            Some(Format::Jpeg)
        );
        assert_eq!(Format::of_head(b"\x89PNG\r\n\x1a\n...."), Some(Format::Png));
        assert_eq!(Format::of_head(b"II*\0\x08\0\0\0"), Some(Format::Tiff));
        assert_eq!(Format::of_head(b"MM\0*\0\0\0\x08"), Some(Format::Tiff));
        assert_eq!(Format::of_head(b"RIFF\0\0\0\0WEBPVP8 "), Some(Format::Webp));
        assert_eq!(
            Format::of_head(&ftyp(b"heic", &[b"mif1".as_slice(), b"heic"])),
            Some(Format::Heif)
        );
        assert_eq!(
            Format::of_head(&ftyp(b"mif1", &[b"mif1".as_slice(), b"heic"])),
            Some(Format::Heif)
        );
        assert_eq!(
            Format::of_head(&ftyp(b"avif", &[b"mif1".as_slice(), b"miaf"])),
            Some(Format::Avif)
        );
        assert_eq!(
            Format::of_head(&ftyp(b"mif1", &[b"avif".as_slice(), b"miaf"])),
            Some(Format::Avif)
        );
        // An MP4 is not a still, nor are bytes of no format.
        assert_eq!(
            Format::of_head(&ftyp(b"isom", &[b"isom".as_slice(), b"mp41"])),
            None
        );
        assert_eq!(Format::of_head(b"GIF89a"), None);
        assert_eq!(Format::of_head(&[]), None);
    }

    #[test]
    fn a_still_is_as_large_as_it_is_shown() {
        let still = Still {
            format: Format::Jpeg,
            pixels: Pixels {
                width: 4,
                height: 2,
                channels: Channels::Rgb,
                samples: Samples::U8(vec![0; 24]),
            },
            bits: 8,
            orientation: Orientation::from_exif(6).unwrap(),
            icc: None,
            codes: None,
            exif: None,
        };
        assert_eq!(still.shown_size(), (2, 4));
    }
}
