//! The pictures of photos, decoded once and kept, with a pyramid of each, so that a photo is not
//! decoded again for each setting that is moved.
//!
//! A picture is the still of a photo's media read whole (`columbina_media::photo::decode`), its
//! colours made those of the working space of photos (`columbina_media::photo::working_halves`:
//! linear light of BT.2020, in half floats), as it is stored: not turned. Its pyramid
//! ([`Still::level`]) halves it again and again across and down, each pixel the mean of the
//! pixels it covers, to 64 pixels on its longer side or fewer: a view of the whole photo, and a
//! thumbnail, read a level of about their size rather than the whole picture.
//!
//! The pictures are kept by their media and what their file is, its length and when it was
//! written ([`Stamp`]): a file written again is read again, and a picture that is no longer the
//! file's is let go as the next is kept. What is kept is held to a budget of bytes, the pictures
//! used longest ago let go first; one picture larger than the budget is kept alone.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use columbina_media::{photo, Alpha, ColorRange, NativePicture, PictureFormat};
use columbina_model::Media;
use serde_json::json;

use crate::rpc::{self, Fault};

/// How many bytes of pictures are kept, of all photos: some three pictures of 60 megapixels,
/// with their pyramids.
pub const BUDGET: u64 = 2 << 30;

/// The longest side of the coarsest level of a pyramid: none is made smaller.
const SMALLEST: u32 = 64;

/// What a file is: its length, and when it was written last, as the system says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub length: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    /// What the file at `path` is now.
    ///
    /// # Errors
    /// It cannot be read.
    pub fn of(path: &Path) -> std::io::Result<Stamp> {
        let metadata = std::fs::metadata(path)?;
        Ok(Stamp {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// A level of the pyramid of a picture: R, G, B and alpha of each pixel in half floats, row after
/// row.
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub width: u32,
    pub height: u32,
    halves: Vec<u16>,
}

impl Level {
    /// Its half floats: R, G, B and alpha of each pixel, row after row.
    #[must_use]
    pub fn halves(&self) -> &[u16] {
        &self.halves
    }

    /// The half floats of the pixel at `(x, y)`.
    #[cfg(test)]
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u16; 4] {
        let at = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.halves[at],
            self.halves[at + 1],
            self.halves[at + 2],
            self.halves[at + 3],
        ]
    }

    /// The level after this one: half as wide and as high, rounded up, each pixel the mean of
    /// the two by two pixels of this one that it covers (fewer at the right and the bottom).
    fn halved(&self) -> Level {
        let table = halves_table();
        let (width, height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let mut halves = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            let rows = (2 * y..(2 * y + 2).min(self.height)).collect::<Vec<_>>();
            for x in 0..width {
                let columns = 2 * x..(2 * x + 2).min(self.width);
                let mut sum = [0.0_f32; 4];
                let mut count = 0.0_f32;
                for &row in &rows {
                    for column in columns.clone() {
                        let at = (row as usize * self.width as usize + column as usize) * 4;
                        for (total, half) in sum.iter_mut().zip(&self.halves[at..at + 4]) {
                            *total += table[usize::from(*half)];
                        }
                        count += 1.0;
                    }
                }
                halves.extend(sum.map(|total| photo::half(total / count)));
            }
        }
        Level {
            width,
            height,
            halves,
        }
    }
}

/// The value of each half float, made once: the pyramid reads many.
fn halves_table() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| (0..=u16::MAX).map(photo::float_of_half).collect())
}

/// A picture of a photo, as it is stored, with its pyramid.
#[derive(Debug, PartialEq)]
pub struct Still {
    /// Whether it has alpha, straight.
    pub alpha: bool,
    levels: Vec<Level>,
}

impl Still {
    /// The picture of `width` × `height` whose pixels are `halves` (R, G, B and alpha, in half
    /// floats, row after row), with its pyramid made.
    ///
    /// # Panics
    /// The halves are not `width · height · 4`.
    #[must_use]
    pub fn new(width: u32, height: u32, alpha: bool, halves: Vec<u16>) -> Still {
        assert_eq!(
            halves.len(),
            width as usize * height as usize * 4,
            "the halves of a picture of {width}×{height}"
        );
        let mut levels = vec![Level {
            width: width.max(1),
            height: height.max(1),
            halves,
        }];
        while let Some(last) = levels.last() {
            if last.width.max(last.height) <= SMALLEST || levels.len() >= 16 {
                break;
            }
            let next = last.halved();
            levels.push(next);
        }
        Still { alpha, levels }
    }

    /// Its size, as it is stored.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.levels[0].width, self.levels[0].height)
    }

    /// The coarsest level of its pyramid: the picture itself is level 0.
    #[must_use]
    pub fn coarsest(&self) -> u32 {
        u32::try_from(self.levels.len() - 1).unwrap_or(0)
    }

    /// Level `level` of its pyramid, or the coarsest where there is no such.
    #[must_use]
    pub fn level(&self, level: u32) -> &Level {
        let at = usize::try_from(level)
            .unwrap_or(usize::MAX)
            .min(self.levels.len() - 1);
        &self.levels[at]
    }

    /// The bytes that it takes, with its pyramid.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.levels
            .iter()
            .map(|level| level.halves.len() as u64 * 2)
            .sum()
    }

    /// The pixels from (x0, y0) to (x1, y1) of level `level` (`source`, held within it), as a
    /// picture that the compositor draws: R'G'B'A of half floats, mirrored left to right where
    /// `mirrored` is, before it is turned.
    #[must_use]
    pub fn part(&self, level: u32, source: [u32; 4], mirrored: bool) -> NativePicture {
        let of = self.level(level);
        let x1 = source[2].min(of.width);
        let y1 = source[3].min(of.height);
        let x0 = source[0].min(x1.saturating_sub(1));
        let y0 = source[1].min(y1.saturating_sub(1));
        let (width, height) = ((x1 - x0).max(1), (y1 - y0).max(1));
        let stride = (width as usize * 8).next_multiple_of(64);
        let mut luma = vec![0_u8; stride * height as usize];
        for (row, into) in luma.chunks_exact_mut(stride).enumerate() {
            let y = y0 as usize + row;
            let first = (y * of.width as usize + x0 as usize) * 4;
            let read = &of.halves[first..first + width as usize * 4];
            for (bytes, half) in into.as_chunks_mut::<2>().0.iter_mut().zip(read) {
                bytes.copy_from_slice(&half.to_le_bytes());
            }
        }
        NativePicture {
            frame: 0,
            width,
            height,
            format: PictureFormat::RgbaF16,
            bits: 16,
            range: ColorRange::Full,
            alpha: if self.alpha {
                Alpha::Straight
            } else {
                Alpha::Opaque
            },
            luma,
            luma_stride: stride,
            mirrored,
            ..NativePicture::default()
        }
    }
}

/// The refusal of a photo whose picture cannot be read: as `media.thumbnail` refuses media whose
/// file cannot be read (`-32002`, with the path, why, and what went wrong).
pub fn unreadable(path: &str, error: &columbina_media::MediaError) -> Fault {
    Fault::new(
        rpc::CANNOT_READ,
        format!("the picture of {path} cannot be read: {error}"),
    )
    .with_data(json!({"path": path, "reason": error.reason(), "message": error.to_string()}))
}

/// What a picture is kept by.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    media: String,
    path: PathBuf,
    stamp: Stamp,
}

struct Entry {
    key: Key,
    /// When it was used last, by the clock of the library.
    used: u64,
    still: Arc<Still>,
}

#[derive(Default)]
struct Kept {
    budget: u64,
    clock: u64,
    entries: Vec<Entry>,
    /// How many pictures were kept, for the tests.
    #[cfg(test)]
    decoded: u64,
}

impl Kept {
    fn bytes(&self) -> u64 {
        self.entries.iter().map(|entry| entry.still.bytes()).sum()
    }

    /// Let go of the pictures used longest ago, but `keep`, until what is kept is within the
    /// budget.
    fn trim(&mut self, keep: &Key) {
        while self.bytes() > self.budget {
            let oldest = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.key != *keep)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(at, _)| at);
            match oldest {
                Some(at) => {
                    self.entries.remove(at);
                }
                None => break,
            }
        }
    }
}

/// The pictures of photos, decoded and kept, shared by all that draw photos: the viewer, the
/// thumbnails and what draws apart from the monitors.
#[derive(Clone)]
pub struct Library(Arc<Mutex<Kept>>);

impl Default for Library {
    fn default() -> Self {
        Library::new(BUDGET)
    }
}

impl Library {
    /// A library that keeps `budget` bytes of pictures.
    #[must_use]
    pub fn new(budget: u64) -> Library {
        Library(Arc::new(Mutex::new(Kept {
            budget,
            ..Kept::default()
        })))
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The picture of `media` as its file is now, and what its file is: the one kept, or read
    /// now. This blocks while it is read (seconds, for a picture of many megapixels); others
    /// that want a picture meanwhile are not held up by it, and two that want the same may read
    /// it both, the second kept in place of the first.
    ///
    /// # Errors
    /// Its file cannot be read or decoded (`-32002`).
    pub fn still(&self, media: &Media) -> Result<(Arc<Still>, Stamp), Fault> {
        let path = PathBuf::from(&media.path);
        let stamp = Stamp::of(&path)
            .map_err(|error| unreadable(&media.path, &columbina_media::MediaError::Io(error)))?;
        let key = Key {
            media: media.id.clone(),
            path,
            stamp,
        };
        {
            let mut kept = self.kept();
            kept.clock += 1;
            let now = kept.clock;
            if let Some(entry) = kept.entries.iter_mut().find(|entry| entry.key == key) {
                entry.used = now;
                return Ok((Arc::clone(&entry.still), stamp));
            }
        }
        let decoded = photo::decode(&key.path).map_err(|error| unreadable(&media.path, &error))?;
        let alpha = decoded.pixels.channels.has_alpha();
        let (width, height) = (decoded.pixels.width, decoded.pixels.height);
        let halves =
            photo::working_halves(&decoded).map_err(|error| unreadable(&media.path, &error))?;
        drop(decoded);
        let still = Arc::new(Still::new(width, height, alpha, halves));
        self.keep(key, Arc::clone(&still));
        Ok((still, stamp))
    }

    /// Keep `still` as the picture of `key`, in place of any of the same media and file.
    fn keep(&self, key: Key, still: Arc<Still>) {
        let mut kept = self.kept();
        kept.clock += 1;
        #[cfg(test)]
        {
            kept.decoded += 1;
        }
        let used = kept.clock;
        // A picture of the same media of another file, or of the same file as it was, is no
        // longer what the media is.
        kept.entries
            .retain(|entry| entry.key.media != key.media && entry.key.path != key.path);
        let last = key.clone();
        kept.entries.push(Entry { key, used, still });
        kept.trim(&last);
    }

    /// How many pictures were read and kept since it was made, for the tests.
    #[cfg(test)]
    #[must_use]
    pub fn decoded(&self) -> u64 {
        self.kept().decoded
    }

    /// How many bytes of pictures it keeps, for the tests.
    #[cfg(test)]
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.kept().bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of `width` × `height` whose pixel at (x, y) is grey of the value `x + 10 y`.
    fn ramp(width: u32, height: u32) -> Still {
        let mut halves = Vec::new();
        for y in 0..height {
            for x in 0..width {
                #[allow(clippy::cast_precision_loss, reason = "a few hundred")]
                let value = (x + 10 * y) as f32;
                let half = photo::half(value);
                halves.extend([half, half, half, photo::half(1.0)]);
            }
        }
        Still::new(width, height, false, halves)
    }

    #[test]
    fn a_pyramid_halves_a_picture_to_64_pixels_each_pixel_the_mean_of_those_it_covers() {
        let still = ramp(300, 5);
        // 300, 150, 75, 38.
        assert_eq!(still.coarsest(), 3);
        assert_eq!((still.level(1).width, still.level(1).height), (150, 3));
        assert_eq!((still.level(3).width, still.level(3).height), (38, 1));
        assert_eq!(still.level(9), still.level(3), "no coarser than there is");
        // The pixel (1, 2) of level 1 is the mean of (2, 4) and (3, 4) of the picture, the last
        // row alone: 42 and 43.
        let [r, _, _, a] = still.level(1).pixel(1, 2);
        assert_eq!(photo::float_of_half(r), 42.5);
        assert_eq!(photo::float_of_half(a), 1.0);
        // (0, 0) of level 1: the mean of 0, 1, 10 and 11.
        assert_eq!(photo::float_of_half(still.level(1).pixel(0, 0)[0]), 5.5);
        assert_eq!(still.bytes(), (300 * 5 + 150 * 3 + 75 * 2 + 38) * 8);
        // A small picture is a pyramid of itself alone.
        assert_eq!(ramp(64, 10).coarsest(), 0);
    }

    #[test]
    fn a_part_of_a_level_is_a_picture_of_half_floats_in_rows_of_64_bytes() {
        let still = ramp(300, 5);
        let part = still.part(0, [10, 1, 13, 3], true);
        assert_eq!((part.width, part.height), (3, 2));
        assert_eq!(part.format, PictureFormat::RgbaF16);
        assert_eq!((part.bits, part.luma_stride), (16, 64));
        assert!(part.mirrored);
        assert_eq!(part.alpha, Alpha::Opaque);
        let half_at = |x: usize, y: usize| {
            let at = y * part.luma_stride + x * 8;
            photo::float_of_half(u16::from_le_bytes([part.luma[at], part.luma[at + 1]]))
        };
        // Its first pixel is (10, 1) of the picture, its last (12, 2).
        assert_eq!(half_at(0, 0), 20.0);
        assert_eq!(half_at(2, 1), 32.0);
        assert!(columbina_compose::yuv::check(&part).is_ok());
        // Held within the level, a pixel at least.
        let held = still.part(1, [149, 0, 400, 400], false);
        assert_eq!((held.width, held.height), (1, 3));
        let none = still.part(0, [300, 5, 300, 5], false);
        assert_eq!((none.width, none.height), (1, 1));
    }

    #[test]
    fn the_pictures_used_longest_ago_are_let_go_first_but_never_the_one_kept_last() {
        let one = Arc::new(ramp(100, 100));
        let bytes = one.bytes();
        let library = Library::new(bytes * 2);
        let key = |media: &str, length: u64| Key {
            media: media.into(),
            path: PathBuf::from(format!("{media}.png")),
            stamp: Stamp {
                length,
                modified: None,
            },
        };
        library.keep(key("m1", 1), Arc::clone(&one));
        library.keep(key("m2", 1), Arc::clone(&one));
        assert_eq!(library.bytes(), bytes * 2);
        // A third: the first is let go.
        library.keep(key("m3", 1), Arc::clone(&one));
        let media: Vec<String> = library
            .kept()
            .entries
            .iter()
            .map(|entry| entry.key.media.clone())
            .collect();
        assert_eq!(media, ["m2", "m3"]);
        // The file of m2 written again: its picture as it was is let go as the new one is kept.
        library.keep(key("m2", 2), Arc::clone(&one));
        let kept = library.kept();
        assert_eq!(kept.entries.len(), 2);
        assert!(kept.entries.iter().any(|entry| entry.key == key("m2", 2)));
        assert!(!kept.entries.iter().any(|entry| entry.key == key("m2", 1)));
        drop(kept);
        // One larger than the budget is kept alone.
        let small = Library::new(1);
        small.keep(key("m1", 1), Arc::clone(&one));
        small.keep(key("m2", 1), Arc::clone(&one));
        assert_eq!(small.kept().entries.len(), 1);
        assert_eq!(small.decoded(), 2);
    }
}
