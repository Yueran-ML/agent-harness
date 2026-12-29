//! `CinemaDNG`: a folder of DNG files, a frame each, numbered in their names, read as one media
//! with `LibRaw` (`clavilux_libraw`) and developed by the engine (`clavilux_raw`), as `ProRes`
//! RAW is ([`crate::prores_raw`]): a frame is a [`crate::PictureFormat::Mosaic`] picture, its
//! mosaic and its sensor, which the card develops as it is drawn.
//!
//! # A sequence is one media
//!
//! The frames of a clip are the files of one folder whose names are one prefix, a number and
//! the extension `.dng` (`A001_C002_0101XY_000123.dng`), from the least number to the most
//! ([`Sequence`]). A file whose name begins with `._` is no frame, whatever it ends with: it is
//! the `AppleDouble` file that macOS writes beside a frame on a volume that keeps no extended
//! attributes ([`crate::is_apple_double`]). The media is kept by the path of its first frame,
//! so that its path is still one file; the others are found from it by their names, never by
//! the order that a folder is listed in. A number that no file has between the first and the
//! last is a gap: the frame there is the one before it (or, before the first that is there,
//! after it). A sequence of which more than half is missing, or of more than ten million frames
//! (the missing ones among them), is refused, as is a single DNG, which is a photograph
//! ([`crate::raw_still`]), and a folder that holds more than one sequence.
//!
//! Its identity is its own ([`Sequence::identity`]): the bytes of all its frames, the latest
//! time that one of its ends was written, and a digest of how many frames it has, the numbers of
//! its first and its last, and the identities of those two (as [`crate::identity()`] makes
//! them), so that a frame added or taken away at an end, or a folder of other frames, is
//! another file; a frame changed in the middle is not seen, as a file changed in its middle is
//! not.
//!
//! # What is read of it
//!
//! `LibRaw` reads the samples and what DNG says of the sensor and its colours; the tags of
//! `CinemaDNG` it does not read, and [`cinema_tags`] reads them from the first directory of the
//! first frame: `FrameRate` (the rate of the media), `TimeCodes` (the timecode of its first
//! frame) and `ReelName` (its reel; the name of its folder where it says none). A sequence that
//! says no rate cannot be taken in by itself: [`probe`] refuses it with
//! [`MediaError::NeedsRate`] unless a rate is given, which the import asks the user for.
//!
//! # Its sound
//!
//! The sound of a clip of `CinemaDNG` is the WAV that the camera writes beside its frames, which
//! is heard as the sound of the media ([`sound`]): its facts say the sound of the WAV, as one
//! stream numbered 0, and its clip gives the samples of the WAV as those of camera raw are given.
//!
//! # Gaps
//!
//! What frames are missing is told by the metadata of the clip (`missing_count`, and the first
//! [`TOLD_RANGES`] runs of them in `missing_frames`), and by [`Sequence::gaps`] to whoever takes
//! it in.
//!
//! # Frames decoded ahead
//!
//! A frame of lossless JPEG cannot be decoded in parts at once, so that frames are decoded side
//! by side: as a frame is asked for, the [`AHEAD`] after it are decoded on threads of their own,
//! each with a `LibRaw` of its own, no more of them at once in the whole engine than half the
//! processors (`workers`). A clip keeps the [`KEPT`] frames that are nearest the last asked.
//!
//! # Developing and its settings
//!
//! The settings are those of `ProRes` RAW ([`crate::prores_raw::specs`]): the white balance as
//! shot or a temperature and a tint of our own, the exposure, the recovery of highlights and the
//! demosaic of the whole size. A white of a temperature and a tint is made gains the DNG way
//! ([`gains_of`]): its chromaticity ([`crate::prores_raw::white_of`]) through the matrix from XYZ
//! of the calibration that lies between the two illuminants of the file by the reciprocal of
//! its temperature (`clavilux_raw::Calibration::gains_of`), and the matrix to the working space
//! is found again for the white that the gains make neutral
//! (`clavilux_raw::CameraColour::to_working`).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "numbers of frames are counted in the integers of names and of the timeline, and \
              temperatures in floats"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use clavilux_libraw::LibRawError;
use clavilux_model::project::LONGEST_REEL;
use clavilux_model::{Facts, Identity, Rate, Time, Timecode, VideoFacts};
use clavilux_raw::colour;
use clavilux_raw::{CameraColour, Demosaic, Develop, Highlights, Mosaic, Sensor};
use sha2::{Digest, Sha256};

use crate::raw::{
    Cancel, RawAudio, RawClip, RawFacts, RawFrame, RawPixels, RawRequest, RawSettings, RawSource,
    SettingSpec, SettingValue, Tier,
};
use crate::{MediaError, NativePicture, RawMosaic};

#[path = "cinema_dng_sound.rs"]
pub mod sound;

/// What the source is known by: the `read_by` of the media that it reads.
pub const ID: &str = "cinema-dng";

/// Its name, as it is shown.
pub const NAME: &str = "CinemaDNG (LibRaw)";

/// The codec of its media, as the facts of the media name it.
pub const CODEC: &str = "cinemadng";

/// The name of the format, as it is shown.
pub const FORMAT: &str = "CinemaDNG";

/// The extension of its frames, in lowercase.
pub const EXTENSION: &str = "dng";

/// How many frames after one that is asked for are decoded ahead of it.
pub const AHEAD: i64 = 4;

/// How many decoded frames a clip keeps.
pub const KEPT: usize = 10;

/// How many runs of missing frames are told: the first few.
pub const TOLD_RANGES: usize = 5;

/// The most frames from the first to the last of a sequence, the missing ones among them: more
/// than four days at 24 a second. Numbers farther apart are not of one clip.
const MOST_FRAMES: u64 = 10_000_000;

/// The rate of a clip that is opened while its file says none: what its frames are numbered
/// by does not depend on it, and the media's own rate is what the user gave as it was taken in.
const NO_RATE: Rate = Rate { num: 24, den: 1 };

/// The temperature of a white that says none: D65's.
const NO_TEMPERATURE: f64 = 6504.0;

/// The settings' ranges, as those of `ProRes` RAW.
const TEMPERATURES: (f64, f64) = (2000.0, 25000.0);
const TINTS: f64 = 150.0;
const STOPS: f64 = 5.0;

/// A sequence of DNG files in a folder, numbered in their names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    /// The folder of its files.
    pub folder: PathBuf,
    /// What the name of each begins with, before its number.
    pub prefix: String,
    /// What the name of each ends with, after its number: the extension, as the first frame's
    /// name writes it (`.dng`, `.DNG`).
    pub suffix: String,
    /// How many digits the number of a name is written in, at least (with zeros before it).
    pub digits: usize,
    /// The number of its first frame.
    pub first: u64,
    /// The number of its last frame.
    pub last: u64,
    /// The numbers between the first and the last that no file has, in order.
    pub missing: Vec<u64>,
    /// The bytes of all its files.
    pub bytes: u64,
}

/// The refusal of a single DNG as a clip: it is a photograph, and no sequence of `CinemaDNG`.
#[must_use]
pub fn single() -> MediaError {
    MediaError::Unsupported(
        "it is a single DNG, which is a photograph and not a clip of CinemaDNG: import it on \
         the Photo page"
            .into(),
    )
}

/// The name of a frame of `CinemaDNG` split into its prefix, its number (as written) and its
/// suffix (the extension, with its dot); none of a name that is not of a DNG or has no number.
fn split_name(name: &str) -> Option<(&str, &str, &str)> {
    let dot = name.rfind('.')?;
    let (stem, suffix) = name.split_at(dot);
    if !suffix[1..].eq_ignore_ascii_case(EXTENSION) {
        return None;
    }
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let (prefix, number) = stem.split_at(stem.len() - digits);
    Some((prefix, number, suffix))
}

/// Paths of which those that are frames of one sequence, or its folder, are kept once: the first
/// of them that is given, so that an import of every frame of a clip takes the clip in once. A
/// path of no DNG or folder, or of none that is of a sequence, is kept as it is. This blocks
/// (each folder of a DNG is listed).
#[must_use]
pub fn once_each(paths: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut scanned = BTreeMap::new();
    paths
        .into_iter()
        .filter(|path| {
            let path = Path::new(path);
            if !is_dng(path) && !path.is_dir() {
                return true;
            }
            let key = path
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .filter(|name| !crate::is_apple_double(name))
                .and_then(split_name)
                .map(|(prefix, _, suffix)| {
                    (
                        path.parent().map(Path::to_path_buf),
                        prefix.to_owned(),
                        suffix.to_ascii_lowercase(),
                    )
                });
            let first = if let Some(key) = key {
                scanned
                    .entry(key)
                    .or_insert_with(|| {
                        Sequence::of_path(path)
                            .ok()
                            .flatten()
                            .map(|sequence| sequence.first_path())
                    })
                    .clone()
            } else {
                Sequence::of_path(path)
                    .ok()
                    .flatten()
                    .map(|sequence| sequence.first_path())
            };
            first.is_none_or(|first| seen.insert(first))
        })
        .collect()
}

/// Whether a path names a DNG, by its extension.
#[must_use]
pub fn is_dng(path: &Path) -> bool {
    crate::raw::extension_of(path).as_deref() == Some(EXTENSION)
}

impl Sequence {
    /// The sequence that a path names: of a DNG file, the sequence that it is a frame of; of a
    /// folder, the one sequence of DNG files in it; none of any other path, the `AppleDouble`
    /// file of a frame among them ([`crate::is_apple_double`]).
    ///
    /// # Errors
    /// The folder cannot be read; a DNG that has no number in its name, or is the only one of
    /// its sequence, is a photograph; a folder holds more than one sequence; more than half of
    /// the frames of the sequence are missing, or it has more than ten million (the missing ones
    /// among them).
    pub fn of_path(path: &Path) -> Result<Option<Sequence>, MediaError> {
        if path.is_dir() {
            return Self::of_folder(path);
        }
        if !is_dng(path) {
            return Ok(None);
        }
        let name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or(MediaError::NotUtf8)?;
        if crate::is_apple_double(name) {
            return Ok(None);
        }
        let (prefix, _, suffix) = split_name(name).ok_or_else(single)?;
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Self::scanned(&folder, prefix, suffix).map(Some)
    }

    /// The one sequence of DNG files in a folder, its `AppleDouble` files left out
    /// ([`crate::is_apple_double`]); none of a folder that holds none (which is no media, as any
    /// folder).
    fn of_folder(folder: &Path) -> Result<Option<Sequence>, MediaError> {
        let mut found: BTreeMap<(String, String), usize> = BTreeMap::new();
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            // `._A001_000001.dng` beside `A001_000001.dng` would be a sequence of its own.
            if crate::is_apple_double(&name) {
                continue;
            }
            if let Some((prefix, _, suffix)) = split_name(&name) {
                *found
                    .entry((prefix.to_owned(), suffix.to_ascii_lowercase()))
                    .or_default() += 1;
            }
        }
        let mut sequences = found.into_iter().filter(|(_, count)| *count >= 2);
        let Some(((prefix, _), _)) = sequences.next() else {
            return Ok(None);
        };
        if sequences.next().is_some() {
            return Err(MediaError::Unsupported(
                "the folder holds more than one sequence of DNG files: import a frame of the one \
                 that is wanted"
                    .into(),
            ));
        }
        // The suffix as the files write it: that of the first of them.
        let suffix = std::fs::read_dir(folder)?
            .filter_map(|entry| entry.ok()?.file_name().to_str().map(str::to_owned))
            .find_map(|name| {
                let (found, _, suffix) = split_name(&name)?;
                (found == prefix).then(|| suffix.to_owned())
            })
            .unwrap_or_else(|| format!(".{EXTENSION}"));
        Self::scanned(folder, &prefix, &suffix).map(Some)
    }

    /// The frames of a folder of a prefix and a suffix (whose extension is compared whatever its
    /// case). The `AppleDouble` files of frames are none of them: their prefix begins with `._`,
    /// and no prefix that is asked for does ([`Sequence::of_path`]).
    fn scanned(folder: &Path, prefix: &str, suffix: &str) -> Result<Sequence, MediaError> {
        let listed = if folder.as_os_str().is_empty() {
            Path::new(".")
        } else {
            folder
        };
        let mut numbers = BTreeSet::new();
        let mut digits = usize::MAX;
        let mut bytes = 0_u64;
        for entry in std::fs::read_dir(listed)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some((found, number, ending)) = split_name(&name) else {
                continue;
            };
            if found != prefix || !ending.eq_ignore_ascii_case(suffix) {
                continue;
            }
            let Ok(value) = number.parse::<u64>() else {
                continue;
            };
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            digits = digits.min(number.len());
            bytes = bytes.saturating_add(entry.metadata().map_or(0, |metadata| metadata.len()));
            numbers.insert(value);
        }
        let (Some(&first), Some(&last)) = (numbers.first(), numbers.last()) else {
            return Err(MediaError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no frame of the sequence is there",
            )));
        };
        if first == last {
            return Err(single());
        }
        // A name may say any number of 64 bits: nothing is reckoned here that can overflow, and
        // the missing numbers are listed only once they are known to be few enough.
        let after_first = last - first;
        if after_first >= MOST_FRAMES {
            return Err(MediaError::Unsupported(format!(
                "its frames are numbered too far apart: from {first} to {last} there are more \
                 than {MOST_FRAMES}"
            )));
        }
        let count = after_first + 1;
        let missing_count = count - numbers.len() as u64;
        if missing_count > count / 2 {
            return Err(MediaError::Unsupported(format!(
                "its frames are numbered too far apart: {missing_count} of the {count} from \
                 {first} to {last} are missing"
            )));
        }
        let missing = (first..=last)
            .filter(|number| !numbers.contains(number))
            .collect();
        Ok(Sequence {
            folder: folder.to_path_buf(),
            prefix: prefix.to_owned(),
            suffix: suffix.to_owned(),
            digits,
            first,
            last,
            missing,
            bytes,
        })
    }

    /// How many frames it has, the missing ones among them.
    #[must_use]
    pub fn count(&self) -> i64 {
        i64::try_from(self.last - self.first + 1).unwrap_or(i64::MAX)
    }

    /// The name of the file of a number.
    #[must_use]
    pub fn name_of(&self, number: u64) -> String {
        format!(
            "{}{number:0width$}{}",
            self.prefix,
            self.suffix,
            width = self.digits
        )
    }

    /// The path of the file of a number.
    #[must_use]
    pub fn path_of(&self, number: u64) -> PathBuf {
        self.folder.join(self.name_of(number))
    }

    /// The path of its first frame: the path of its media.
    #[must_use]
    pub fn first_path(&self) -> PathBuf {
        self.path_of(self.first)
    }

    /// Its gaps: each run of numbers that no file has, from its first to its last, in order.
    #[must_use]
    pub fn gaps(&self) -> Vec<(u64, u64)> {
        let mut gaps: Vec<(u64, u64)> = Vec::new();
        for &number in &self.missing {
            match gaps.last_mut() {
                Some((_, last)) if last.checked_add(1) == Some(number) => *last = number,
                _ => gaps.push((number, number)),
            }
        }
        gaps
    }

    /// The number of the file that the frame `frame` (from 0) is read from: its own, or, of a
    /// gap, the nearest before it that is there (after it, before the first that is there);
    /// none beyond the sequence.
    #[must_use]
    pub fn number_of(&self, frame: i64) -> Option<u64> {
        let number = self.first.checked_add(u64::try_from(frame).ok()?)?;
        if number > self.last {
            return None;
        }
        if self.missing.binary_search(&number).is_err() {
            return Some(number);
        }
        let before = (self.first..number)
            .rev()
            .find(|at| self.missing.binary_search(at).is_err());
        before.or_else(|| (number..=self.last).find(|at| self.missing.binary_search(at).is_err()))
    }

    /// The name that its media is shown by: its prefix, its first and its last number in
    /// brackets, and its suffix (`A001_[000001-000240].dng`), as Resolve shows a sequence.
    #[must_use]
    pub fn name(&self) -> String {
        format!(
            "{}[{:0width$}-{:0width$}]{}",
            self.prefix,
            self.first,
            self.last,
            self.suffix,
            width = self.digits
        )
    }

    /// The identity of the sequence (see the head of this module). This blocks.
    ///
    /// # Errors
    /// Its first or its last frame cannot be read.
    pub fn identity(&self) -> Result<Identity, MediaError> {
        let first = crate::identity(&self.first_path())?;
        let last = crate::identity(&self.path_of(self.last))?;
        let mut said = String::new();
        let _ = write!(
            said,
            "cinemadng {} {} {} {} {}",
            self.count(),
            self.first,
            self.last,
            first.digest,
            last.digest
        );
        let digest = Sha256::digest(said.as_bytes()).iter().fold(
            String::with_capacity(64),
            |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            },
        );
        Ok(Identity {
            size: self.bytes,
            modified_us: first.modified_us.max(last.modified_us),
            digest,
        })
    }
}

/// What the first directory of a frame of `CinemaDNG` says of the clip, beside what `LibRaw`
/// reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CinemaTags {
    /// `FrameRate`: a numerator and a denominator, both above 0.
    pub frame_rate: Option<(i32, i32)>,
    /// `TimeCodes`: the first time code of SMPTE 12M, its eight bytes.
    pub time_code: Option<[u8; 8]>,
    /// `ReelName`.
    pub reel: Option<String>,
}

/// A reader of the values of a TIFF, in its order of bytes.
struct Tiff<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl Tiff<'_> {
    fn u16_at(&self, at: usize) -> Option<u16> {
        let two: [u8; 2] = self.bytes.get(at..at + 2)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(two)
        } else {
            u16::from_be_bytes(two)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let four: [u8; 4] = self.bytes.get(at..at + 4)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(four)
        } else {
            u32::from_be_bytes(four)
        })
    }
}

/// The tags of `CinemaDNG` that the first directory of a DNG says, read from its bytes; none of
/// those that are not there or are not as DNG writes them. Nothing panics, whatever the bytes.
#[must_use]
pub fn cinema_tags(bytes: &[u8]) -> CinemaTags {
    let mut tags = CinemaTags::default();
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return tags,
    };
    let tiff = Tiff { bytes, little };
    let Some(directory) = tiff.u32_at(4).map(|at| at as usize) else {
        return tags;
    };
    let Some(count) = tiff.u16_at(directory) else {
        return tags;
    };
    for index in 0..usize::from(count) {
        let entry = directory + 2 + index * 12;
        let (Some(tag), Some(kind), Some(many)) = (
            tiff.u16_at(entry),
            tiff.u16_at(entry + 2),
            tiff.u32_at(entry + 4),
        ) else {
            break;
        };
        let size = match kind {
            1 | 2 | 6 | 7 => 1_usize,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => continue,
        };
        let Some(length) = (many as usize).checked_mul(size) else {
            continue;
        };
        let start = if length <= 4 {
            entry + 8
        } else {
            let Some(at) = tiff.u32_at(entry + 8) else {
                continue;
            };
            at as usize
        };
        let Some(value) = start
            .checked_add(length)
            .and_then(|end| bytes.get(start..end))
        else {
            continue;
        };
        match tag {
            51044 if kind == 10 && many >= 1 => {
                let reader = Tiff {
                    bytes: value,
                    little,
                };
                if let (Some(num), Some(den)) = (reader.u32_at(0), reader.u32_at(4)) {
                    let (num, den) = (num as i32, den as i32);
                    if num > 0 && den > 0 {
                        tags.frame_rate = Some((num, den));
                    }
                }
            }
            51043 if kind == 1 && many >= 8 => {
                let mut code = [0_u8; 8];
                code.copy_from_slice(&value[..8]);
                tags.time_code = Some(code);
            }
            51081 if kind == 2 => {
                let text: String = value
                    .iter()
                    .take_while(|byte| **byte != 0)
                    .map(|byte| char::from(*byte))
                    .collect();
                tags.reel = reel_of(&text);
            }
            _ => {}
        }
    }
    tags
}

/// A name of a reel as the model keeps it: trimmed, without control characters, cut to
/// [`LONGEST_REEL`]; none where nothing is left.
fn reel_of(name: &str) -> Option<String> {
    let kept: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST_REEL)
        .collect();
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_owned())
}

/// The greatest common divisor.
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// A rate as a file says it, made one that the model keeps: within a thousandth of a frame a
/// second of a rate of NTSC (24, 30, 48, 60 or 120 times 1000/1001), that rate exactly; else the
/// fraction in its lowest terms. None of one that is not above 0 or beyond 1000 frames a second.
#[must_use]
pub fn rate_of(num: i32, den: i32) -> Option<Rate> {
    let (num, den) = (u64::try_from(num).ok()?, u64::try_from(den).ok()?);
    if num == 0 || den == 0 {
        return None;
    }
    let value = num as f64 / den as f64;
    if value > 1000.0 {
        return None;
    }
    for whole in [24_u32, 30, 48, 60, 120] {
        let ntsc = f64::from(whole) * 1000.0 / 1001.0;
        if (value - ntsc).abs() < 0.001 {
            return Some(Rate {
                num: whole * 1000,
                den: 1001,
            });
        }
    }
    let common = gcd(num, den);
    Some(Rate {
        num: u32::try_from(num / common).ok()?,
        den: u32::try_from(den / common).ok()?,
    })
}

/// The timecode of a time code of SMPTE 12M (the first of `TimeCodes`) at a rate: its frames,
/// seconds, minutes and hours in binary-coded decimal, drop-frame where its flag (the seventh
/// bit of its first byte) says so. None of one that is no time.
#[must_use]
pub fn timecode_of(code: [u8; 8], rate: Rate) -> Option<Timecode> {
    let decimal = |byte: u8, tens: u8| u32::from(byte & 0x0f) + 10 * u32::from((byte >> 4) & tens);
    let frames = decimal(code[0], 0x3);
    let seconds = decimal(code[1], 0x7);
    let minutes = decimal(code[2], 0x7);
    let hours = decimal(code[3], 0x3);
    if seconds > 59 || minutes > 59 || hours > 23 {
        return None;
    }
    let mark = if code[0] & 0x40 == 0 { ':' } else { ';' };
    Timecode::parse(
        &format!("{hours:02}:{minutes:02}:{seconds:02}{mark}{frames:02}"),
        rate,
    )
}

/// A frame decoded and not developed.
#[derive(Clone, Debug)]
pub struct Decoded {
    /// Its samples.
    pub mosaic: Arc<Mosaic>,
    /// What its file says of its sensor.
    pub sensor: Arc<Sensor>,
    /// The colour temperature of the white balance that it was taken with, in kelvins; 0 where
    /// it cannot be told.
    pub temperature: u32,
}

/// A reading of `LibRaw` that failed, as media fails.
fn failed(error: LibRawError) -> MediaError {
    match error {
        LibRawError::Io(error) => MediaError::Io(error),
        other => MediaError::Decode(format!("a frame of CinemaDNG cannot be read: {other}")),
    }
}

/// The colour temperature of the white that a sensor was balanced for as it was shot: of a
/// calibration, the white that its gains make neutral; 0 where it cannot be told.
#[must_use]
pub fn shot_temperature(sensor: &Sensor) -> u32 {
    let CameraColour::Calibrated(calibration) = &sensor.colour else {
        return 0;
    };
    let neutral = sensor.as_shot.map(|gain| 1.0 / f64::from(gain));
    calibration
        .white_of(neutral)
        .map_or(0, |xy| colour::temperature_of(xy).round() as u32)
}

/// A frame decoded from the file at `path`. This blocks.
///
/// # Errors
/// It cannot be read, or `LibRaw` refuses it.
pub fn decode(path: &Path) -> Result<Decoded, MediaError> {
    let raw = clavilux_libraw::read_file(path).map_err(failed)?;
    let temperature = shot_temperature(&raw.sensor);
    Ok(Decoded {
        mosaic: Arc::new(raw.mosaic),
        sensor: Arc::new(raw.sensor),
        temperature,
    })
}

/// As [`decode`], with a panic of the decoding made an error: a frame that is being decoded is
/// waited for by whoever else asks for it, and is to be let go of whatever happens. A frame
/// behind X-Trans is refused ([`bayer_only`]).
fn decode_caught(path: &Path) -> Result<Decoded, MediaError> {
    let decoded = std::panic::catch_unwind(|| decode(path))
        .unwrap_or_else(|_| {
            Err(MediaError::Decode(format!(
                "decoding the frame {} failed",
                path.display()
            )))
        })
        .and_then(|image| bayer_only(&image.mosaic).map(|()| image))
        .map_err(|why| MediaError::Decode(format!("{}: {why}", path.display())))?;
    Ok(decoded)
}

/// The refusal of a frame of a sequence that is behind an X-Trans pattern: `CinemaDNG` is read
/// behind Bayer patterns only, as `ProRes` RAW is. (A single DNG of X-Trans taken in as a still
/// is a raw still, [`crate::raw_still`], which [`decode`] reads for it.)
///
/// # Errors
/// [`MediaError::Unsupported`].
fn bayer_only(mosaic: &clavilux_raw::Mosaic) -> Result<(), MediaError> {
    if mosaic.cfa.xtrans().is_some() {
        return Err(MediaError::Unsupported(
            "a frame of CinemaDNG behind an X-Trans pattern is not read: CinemaDNG is read \
             behind a Bayer pattern of red, green and blue only"
                .into(),
        ));
    }
    Ok(())
}

/// The settings of the developing of a clip whose white balance is of `temperature` kelvins:
/// those of `ProRes` RAW.
#[must_use]
pub fn specs(temperature: u32) -> Vec<SettingSpec> {
    crate::prores_raw::specs(temperature)
}

/// A number among settings, where it is one.
fn number(settings: &RawSettings, id: &str) -> Option<f64> {
    match settings.0.get(id) {
        Some(SettingValue::Number(value)) if value.is_finite() => Some(*value),
        _ => None,
    }
}

/// The gains of the white balance that settings say, of a frame of `sensor` whose white balance
/// is of `temperature` kelvins: those of the file unless the white balance is `custom`; then
/// those of the calibration of the file for the white of the temperature (that of the file
/// where none is set) and the tint (0 where none is set), within their ranges; those of the
/// file where they cannot be found.
#[must_use]
pub fn gains_of(sensor: &Sensor, temperature: u32, settings: &RawSettings) -> [f32; 3] {
    let custom = matches!(
        settings.0.get("white_balance"),
        Some(SettingValue::Choice(value)) if value == "custom"
    );
    if !custom {
        return sensor.as_shot;
    }
    let CameraColour::Calibrated(calibration) = &sensor.colour else {
        return sensor.as_shot;
    };
    let shot = if temperature == 0 {
        NO_TEMPERATURE
    } else {
        f64::from(temperature)
    };
    let wanted = number(settings, "temperature")
        .unwrap_or(shot)
        .clamp(TEMPERATURES.0, TEMPERATURES.1);
    let tint = number(settings, "tint").unwrap_or(0.0).clamp(-TINTS, TINTS);
    let gains = calibration.gains_of(crate::prores_raw::white_of(wanted, tint));
    if gains.iter().all(|gain| gain.is_finite() && *gain > 0.0) {
        gains
    } else {
        sensor.as_shot
    }
}

/// How a frame of `sensor` (whose white balance is of `temperature` kelvins) is developed with
/// `settings` at `tier`, for a render or not (`best`): the gains of [`gains_of`], the exposure
/// in stops (within ±5), the highlights recovered where `highlight_recovery` is on, and the
/// demosaic of [`crate::prores_raw::demosaic_of`].
///
/// # Errors
/// The matrix of the sensor cannot be made that of the developing.
pub fn develop_of(
    sensor: &Sensor,
    temperature: u32,
    settings: &RawSettings,
    tier: Tier,
    best: bool,
) -> Result<Develop, MediaError> {
    let gains = gains_of(sensor, temperature, settings);
    let stops = number(settings, "exposure")
        .unwrap_or(0.0)
        .clamp(-STOPS, STOPS);
    let highlights = if matches!(
        settings.0.get("highlight_recovery"),
        Some(SettingValue::Toggle(true))
    ) {
        Highlights::Recover
    } else {
        Highlights::Clip
    };
    Develop::with(
        sensor,
        gains,
        stops as f32,
        highlights,
        crate::prores_raw::demosaic_of(settings, tier, best),
    )
    .map_err(|error| {
        MediaError::Decode(format!("a frame of CinemaDNG cannot be developed: {error}"))
    })
}

/// The first [`TOLD_RANGES`] runs of missing numbers, as they are told: `3-4, 9`, and an
/// ellipsis after them where there are more.
#[must_use]
pub fn told_gaps(gaps: &[(u64, u64)]) -> String {
    let mut told: Vec<String> = gaps
        .iter()
        .take(TOLD_RANGES)
        .map(|&(first, last)| {
            if first == last {
                first.to_string()
            } else {
                format!("{first}-{last}")
            }
        })
        .collect();
    if gaps.len() > TOLD_RANGES {
        told.push("\u{2026}".to_owned());
    }
    told.join(", ")
}

/// What a sequence holds, as this source says it, from its first frame (`first`, decoded) and
/// the tags of that frame, and the WAV beside it as its sound is heard; at `rate`, where its
/// file says none.
///
/// # Errors
/// [`MediaError::NeedsRate`]: the file says no rate, and none is given.
fn facts_of(
    sequence: &Sequence,
    first: &Decoded,
    tags: &CinemaTags,
    rate: Option<Rate>,
) -> Result<(RawFacts, Option<sound::Beside>), MediaError> {
    let said = tags.frame_rate.and_then(|(num, den)| rate_of(num, den));
    let rate = said.or(rate).ok_or_else(|| MediaError::NeedsRate {
        path: sequence.first_path().to_string_lossy().into_owned(),
    })?;
    let area = clavilux_raw::develop::area_of(&first.mosaic, &first.sensor).map_err(|error| {
        MediaError::Unsupported(format!("its first frame cannot be developed: {error}"))
    })?;
    let frames = sequence.count();
    let reel = tags.reel.clone().or_else(|| {
        sequence
            .folder
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .and_then(reel_of)
    });
    let timecode = tags.time_code.and_then(|code| timecode_of(code, rate));
    let beside = sound::beside(sequence, frames, rate, timecode);
    let facts = Facts {
        duration: Time {
            ticks: frames.saturating_mul(i64::from(rate.den)),
            scale: rate.num,
        },
        video: Some(VideoFacts {
            still: false,
            width: area.width,
            height: area.height,
            rate,
            codec: CODEC.to_owned(),
            bits: first.mosaic.bits,
            rotation: 0,
            mirror: false,
            color: None,
        }),
        audio: beside.as_ref().map(|beside| beside.audio.clone()),
        timecode,
        reel,
        time_reference: None,
    };
    let (half_width, half_height) =
        Demosaic::Superpixel.size(area.width as usize, area.height as usize);
    let mut metadata = BTreeMap::new();
    metadata.insert("decoder".to_owned(), "LibRaw 0.22.3".to_owned());
    metadata.insert("first_frame".to_owned(), sequence.first.to_string());
    metadata.insert("last_frame".to_owned(), sequence.last.to_string());
    if !sequence.missing.is_empty() {
        metadata.insert("missing_frames".to_owned(), told_gaps(&sequence.gaps()));
        metadata.insert(
            "missing_count".to_owned(),
            sequence.missing.len().to_string(),
        );
    }
    if let Some(beside) = &beside {
        let name = beside
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        metadata.insert("sound_file".to_owned(), name);
        if beside.placed == sound::Placed::Clock {
            metadata.insert("sound_offset_samples".to_owned(), beside.lead.to_string());
        }
    }
    if first.temperature > 0 {
        metadata.insert(
            "white_balance_temperature".to_owned(),
            first.temperature.to_string(),
        );
    }
    if said.is_none() {
        metadata.insert("frame_rate".to_owned(), "given at import".to_owned());
    }
    let raw = RawFacts {
        facts,
        source: ID.to_owned(),
        format: CODEC.to_owned(),
        frames,
        sizes: vec![
            (Tier::Full, area.width, area.height),
            (Tier::Half, half_width as u32, half_height as u32),
        ],
        pixels: vec![RawPixels::RgbaF16],
        sound: beside.as_ref().map(sound::Beside::sound),
        metadata,
        settings: specs(first.temperature),
        camera: crate::prores_raw::camera(first.temperature),
        sidecar: None,
        targets: Vec::new(),
    };
    Ok((raw, beside))
}

/// A sequence, what it holds, its first frame and its sound, as they are found as it is opened.
struct Probed {
    sequence: Sequence,
    facts: RawFacts,
    first: Decoded,
    beside: Option<sound::Beside>,
}

/// The sequence of a path and what it holds, from its first frame read whole.
fn probed(path: &Path, rate: Option<Rate>) -> Result<Probed, MediaError> {
    crate::probe::checked(path)?;
    let sequence = Sequence::of_path(path)?.ok_or_else(|| {
        MediaError::Unsupported("it is not a frame or a folder of CinemaDNG".into())
    })?;
    let first_path = sequence.first_path();
    let size = std::fs::metadata(&first_path)?.len();
    if size > clavilux_libraw::MOST_FILE_BYTES {
        return Err(MediaError::Unsupported(format!(
            "its first frame is {size} bytes, more than a frame of CinemaDNG is read with"
        )));
    }
    let bytes = std::fs::read(&first_path)?;
    let tags = cinema_tags(&bytes);
    let raw = clavilux_libraw::read(bytes).map_err(|error| match error {
        LibRawError::Io(error) => MediaError::Io(error),
        other => MediaError::Unsupported(format!("its first frame cannot be read: {other}")),
    })?;
    bayer_only(&raw.mosaic)?;
    let first = Decoded {
        temperature: shot_temperature(&raw.sensor),
        mosaic: Arc::new(raw.mosaic),
        sensor: Arc::new(raw.sensor),
    };
    let (facts, beside) = facts_of(&sequence, &first, &tags, rate)?;
    Ok(Probed {
        sequence,
        facts,
        first,
        beside,
    })
}

/// How many bytes of the head of a frame are read first for its tags, for its sound alone.
const HEAD_BYTES: u64 = 1 << 20;

/// The tags of `CinemaDNG` of the frame at `path`, of `size` bytes, read from its head where both
/// the rate and the timecode are found there, else from the whole of it.
fn head_tags(path: &Path, size: u64) -> Result<CinemaTags, MediaError> {
    use std::io::Read as _;
    if size > HEAD_BYTES {
        let mut head = Vec::new();
        std::fs::File::open(path)?
            .take(HEAD_BYTES)
            .read_to_end(&mut head)?;
        let tags = cinema_tags(&head);
        if tags.frame_rate.is_some() && tags.time_code.is_some() {
            return Ok(tags);
        }
    }
    Ok(cinema_tags(&std::fs::read(path)?))
}

/// What a sequence holds for its sound alone, from the tags of its first frame and not from its
/// samples, which are not decoded: its frames at the rate that the tags say (that of [`NO_RATE`]
/// where they say none, as [`RawSource::probe`] of the source takes it), its timecode, and the WAV
/// beside it as it is heard ([`sound::beside`]). Its picture is told of by no size: a clip opened
/// so gives no frame. This blocks.
fn heard(path: &Path) -> Result<(RawFacts, Option<sound::Beside>), MediaError> {
    crate::probe::checked(path)?;
    let sequence = Sequence::of_path(path)?.ok_or_else(|| {
        MediaError::Unsupported("it is not a frame or a folder of CinemaDNG".into())
    })?;
    let first_path = sequence.first_path();
    let size = std::fs::metadata(&first_path)?.len();
    if size > clavilux_libraw::MOST_FILE_BYTES {
        return Err(MediaError::Unsupported(format!(
            "its first frame is {size} bytes, more than a frame of CinemaDNG is read with"
        )));
    }
    let tags = head_tags(&first_path, size)?;
    let recorded_rate = tags.frame_rate.and_then(|(num, den)| rate_of(num, den));
    let rate = recorded_rate.unwrap_or(NO_RATE);
    let frames = sequence.count();
    let timecode = tags.time_code.and_then(|code| timecode_of(code, rate));
    // The imported media determines the out point for untagged sequences.
    // Cutting the WAV to an assumed 24 fps here can discard its tail.
    let limit = if recorded_rate.is_some() {
        frames
    } else {
        i64::MAX
    };
    let beside = sound::beside(&sequence, limit, rate, timecode);
    let facts = RawFacts {
        facts: Facts {
            duration: Time {
                ticks: frames.saturating_mul(i64::from(rate.den)),
                scale: rate.num,
            },
            video: None,
            audio: beside.as_ref().map(|beside| beside.audio.clone()),
            timecode: None,
            reel: None,
            time_reference: None,
        },
        source: ID.to_owned(),
        format: CODEC.to_owned(),
        frames,
        sizes: Vec::new(),
        pixels: Vec::new(),
        sound: beside.as_ref().map(sound::Beside::sound),
        metadata: BTreeMap::new(),
        settings: Vec::new(),
        camera: RawSettings::default(),
        sidecar: None,
        targets: Vec::new(),
    };
    Ok((facts, beside))
}

/// What a sequence of `CinemaDNG` holds, at `rate` where its first frame says none: the
/// sequence that `path` names (a frame of it, or its folder), its picture of the size of the
/// area of its first frame, its frames, its timecode, its reel, and the sound of the WAV beside
/// its frames ([`sound`]). This blocks.
///
/// # Errors
/// [`MediaError::NeedsRate`]: its first frame says no rate, and none is given. As
/// [`Sequence::of_path`]; or its first frame cannot be read or developed.
pub fn probe(path: &Path, rate: Option<Rate>) -> Result<RawFacts, MediaError> {
    probed(path, rate).map(|probed| probed.facts)
}

/// Whether media of the codec `codec` is read with `LibRaw`: a sequence of `CinemaDNG`, or the
/// raw file of a camera as a still.
#[must_use]
pub fn by_libraw(codec: &str) -> bool {
    codec == CODEC || codec == crate::raw_still::CODEC
}

/// A frame of media of the codec `codec` read with `LibRaw` ([`by_libraw`]) at `path` (the
/// first frame of a sequence, or a raw still), developed on the processor as its file says, in
/// superpixels, and made a small picture of 8 bits of `width` × `height` for a display
/// ([`crate::prores_raw::rgba_of`]), as it is stored: a thumbnail. Of a sequence ([`CODEC`]),
/// the frame `frame` (from 0; of a gap, the one before it); of a still, its one picture. This
/// blocks.
///
/// # Errors
/// There is no such frame; or it cannot be read or developed.
pub fn thumbnail(
    path: &Path,
    codec: &str,
    frame: i64,
    width: u32,
    height: u32,
) -> Result<crate::Rgba, MediaError> {
    let file = if codec == CODEC {
        let sequence = Sequence::of_path(path)?
            .ok_or_else(|| MediaError::Unsupported("it is not a frame of CinemaDNG".into()))?;
        let number = sequence.number_of(frame).ok_or(MediaError::OutOfRange {
            frame,
            last: Some(sequence.count() - 1),
        })?;
        sequence.path_of(number)
    } else {
        path.to_path_buf()
    };
    let decoded = decode(&file)?;
    let develop = Develop::as_shot(&decoded.sensor, Demosaic::Superpixel)
        .map_err(|error| MediaError::Decode(format!("the frame cannot be developed: {error}")))?;
    let developed = clavilux_raw::develop(&decoded.mosaic, &decoded.sensor, &develop)
        .map_err(|error| MediaError::Decode(format!("the frame cannot be developed: {error}")))?;
    Ok(crate::prores_raw::rgba_of(&developed, width, height))
}

/// The source of the process.
#[must_use]
pub fn source() -> Arc<dyn RawSource> {
    static SOURCE: OnceLock<Arc<dyn RawSource>> = OnceLock::new();
    Arc::clone(SOURCE.get_or_init(|| Arc::new(CinemaDng)))
}

/// The source.
#[derive(Clone, Copy, Debug, Default)]
pub struct CinemaDng;

impl RawSource for CinemaDng {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> Vec<String> {
        vec![EXTENSION.to_owned()]
    }

    /// As [`probe`]; of a sequence whose frames say no rate, at a rate of its own (24 frames a
    /// second), since media of it was given its rate as it was taken in: only the import asks.
    fn probe(&self, path: &Path) -> Result<RawFacts, MediaError> {
        match probe(path, None) {
            Err(MediaError::NeedsRate { .. }) => probe(path, Some(NO_RATE)),
            other => other,
        }
    }

    /// What `heard` finds: no frame is decoded for the sound.
    fn probe_sound(&self, path: &Path) -> Result<RawFacts, MediaError> {
        heard(path).map(|(facts, _)| facts)
    }

    /// A clip of the sound of `heard` alone, which gives no frame.
    fn open_sound(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        let (facts, beside) = heard(path)?;
        Ok(Box::new(SoundClip {
            facts,
            sound: beside.map(sound::Heard::new),
        }))
    }

    fn open(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        let Probed {
            sequence,
            facts,
            first,
            beside,
        } = match probed(path, None) {
            Err(MediaError::NeedsRate { .. }) => probed(path, Some(NO_RATE))?,
            other => other?,
        };
        let number = sequence.first;
        let frames = Arc::new(Frames {
            sequence,
            state: Mutex::new(State {
                kept: vec![(number, Arc::new(first))],
                pending: BTreeSet::new(),
                last: 0,
            }),
            ready: Condvar::new(),
        });
        Ok(Box::new(Clip {
            facts,
            frames,
            sound: beside.map(sound::Heard::new),
        }))
    }
}

/// The most threads that decode frames ahead at once, in the whole engine: half the processors.
fn workers() -> usize {
    std::thread::available_parallelism().map_or(2, |count| (count.get() / 2).max(1))
}

/// How many threads decode frames ahead now.
static WORKING: AtomicUsize = AtomicUsize::new(0);

/// The frames of a clip, decoded or being decoded.
struct Frames {
    sequence: Sequence,
    state: Mutex<State>,
    ready: Condvar,
}

struct State {
    /// The frames decoded, by the numbers of their files.
    kept: Vec<(u64, Arc<Decoded>)>,
    /// The numbers of the files being decoded.
    pending: BTreeSet<u64>,
    /// The number of the file asked for last.
    last: u64,
}

/// A lock, through the poison of a thread that panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Frames {
    /// Keep a frame decoded, and no more than [`KEPT`]: those farthest from the last asked go.
    fn keep(state: &mut State, number: u64, decoded: Arc<Decoded>) {
        state.kept.retain(|(at, _)| *at != number);
        state.kept.push((number, decoded));
        while state.kept.len() > KEPT {
            let last = state.last;
            let farthest = state
                .kept
                .iter()
                .enumerate()
                .max_by_key(|(_, (at, _))| at.abs_diff(last))
                .map(|(index, _)| index);
            if let Some(index) = farthest {
                state.kept.remove(index);
            } else {
                break;
            }
        }
    }

    /// The frame of the file of a number: kept, or being decoded by another (waited for), or
    /// decoded now on this thread.
    fn decoded(&self, number: u64, cancel: Option<&Cancel>) -> Result<Arc<Decoded>, MediaError> {
        let mut state = lock(&self.state);
        state.last = number;
        loop {
            if let Some((_, found)) = state.kept.iter().find(|(at, _)| *at == number) {
                return Ok(Arc::clone(found));
            }
            if cancel.is_some_and(Cancel::is_cancelled) {
                return Err(MediaError::Cancelled);
            }
            if !state.pending.contains(&number) {
                break;
            }
            state = self
                .ready
                .wait_timeout(state, Duration::from_millis(50))
                .map_or_else(|poisoned| poisoned.into_inner().0, |(state, _)| state);
        }
        state.pending.insert(number);
        drop(state);
        let made = decode_caught(&self.sequence.path_of(number)).map(Arc::new);
        let mut state = lock(&self.state);
        state.pending.remove(&number);
        if let Ok(decoded) = &made {
            Self::keep(&mut state, number, Arc::clone(decoded));
        }
        drop(state);
        self.ready.notify_all();
        made
    }

    /// Decode the frames after the frame `frame` on threads of their own, as many as [`AHEAD`]
    /// and as there are workers free.
    fn ahead(frames: &Arc<Frames>, frame: i64, count: i64) {
        for next in frame + 1..=(frame + AHEAD).min(count - 1) {
            let Some(number) = frames.sequence.number_of(next) else {
                continue;
            };
            {
                let mut state = lock(&frames.state);
                let known = state.pending.contains(&number)
                    || state.kept.iter().any(|(at, _)| *at == number);
                if known {
                    continue;
                }
                let taken = WORKING
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |working| {
                        (working < workers()).then_some(working + 1)
                    })
                    .is_ok();
                if !taken {
                    return;
                }
                state.pending.insert(number);
            }
            let worker = Arc::clone(frames);
            let spawned = std::thread::Builder::new()
                .name("cinemadng-ahead".to_owned())
                .spawn(move || {
                    let made = decode_caught(&worker.sequence.path_of(number));
                    let mut state = lock(&worker.state);
                    state.pending.remove(&number);
                    if let Ok(decoded) = made {
                        Self::keep(&mut state, number, Arc::new(decoded));
                    }
                    drop(state);
                    worker.ready.notify_all();
                    WORKING.fetch_sub(1, Ordering::AcqRel);
                });
            if spawned.is_err() {
                lock(&frames.state).pending.remove(&number);
                WORKING.fetch_sub(1, Ordering::AcqRel);
                return;
            }
        }
    }
}

/// A sequence of `CinemaDNG`, open.
struct Clip {
    facts: RawFacts,
    frames: Arc<Frames>,
    /// The WAV beside its frames, where it has one.
    sound: Option<sound::Heard>,
}

impl RawClip for Clip {
    fn facts(&self) -> &RawFacts {
        &self.facts
    }

    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        let count = self.facts.frames;
        if !(0..count).contains(&request.frame) {
            return Err(MediaError::OutOfRange {
                frame: request.frame,
                last: Some(count - 1),
            });
        }
        if self.facts.size(request.tier).is_none() {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed at {}",
                request.tier.name()
            )));
        }
        if !self.facts.pixels.contains(&request.pixels) {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed in {}",
                request.pixels.name()
            )));
        }
        if let Some(target) = request.target {
            return Err(MediaError::Unsupported(format!(
                "the clip is not developed to {target}"
            )));
        }
        let number =
            self.frames
                .sequence
                .number_of(request.frame)
                .ok_or(MediaError::OutOfRange {
                    frame: request.frame,
                    last: Some(count - 1),
                })?;
        let decoded = self.frames.decoded(number, request.cancel)?;
        Frames::ahead(&self.frames, request.frame, count);
        let develop = develop_of(
            &decoded.sensor,
            decoded.temperature,
            request.settings,
            request.tier,
            request.best,
        )?;
        let picture = NativePicture::of_mosaic(
            request.frame,
            RawMosaic {
                mosaic: Arc::clone(&decoded.mosaic),
                sensor: Arc::clone(&decoded.sensor),
                develop,
            },
        )?;
        Ok(RawFrame {
            picture,
            tier: request.tier,
            color: crate::prores_raw::developed_colour(),
        })
    }

    fn audio(
        &self,
        start: i64,
        frames: u32,
        cancel: Option<&Cancel>,
    ) -> Result<RawAudio, MediaError> {
        let Some(sound) = &self.sound else {
            return Err(MediaError::NoStreams);
        };
        sound.read(start, frames, cancel)
    }
}

/// A sequence of `CinemaDNG` opened for its sound alone ([`RawSource::open_sound`]).
struct SoundClip {
    facts: RawFacts,
    /// The WAV beside its frames, where it has one.
    sound: Option<sound::Heard>,
}

impl RawClip for SoundClip {
    fn facts(&self) -> &RawFacts {
        &self.facts
    }

    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        Err(MediaError::Unsupported(format!(
            "the clip was opened for its sound, and gives no frame ({} was asked for)",
            request.frame
        )))
    }

    fn audio(
        &self,
        start: i64,
        frames: u32,
        cancel: Option<&Cancel>,
    ) -> Result<RawAudio, MediaError> {
        let Some(sound) = &self.sound else {
            return Err(MediaError::NoStreams);
        };
        sound.read(start, frames, cancel)
    }
}

#[cfg(test)]
#[path = "cinema_dng_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cinema_dng_xtrans_tests.rs"]
mod xtrans_tests;
