//! The pictures of photos, decoded once and kept, with a pyramid of each, so that a photo is not
//! decoded again for each setting that is moved.
//!
//! A picture is the still of a photo's media read whole (`clavilux_media::photo::decode`), its
//! colours made those of the working space of photos (`clavilux_media::photo::working_halves`:
//! linear light of BT.2020, in half floats), as it is stored: not turned. Its pyramid
//! ([`Still::level`]) halves it again and again across and down, each pixel the mean of the
//! pixels it covers, to 64 pixels on its longer side or fewer: a view of the whole photo, and a
//! thumbnail, read a level of about their size rather than the whole picture.
//!
//! The pictures are kept by their media and what their file is, its length and when it was
//! written ([`Stamp`]): a file written again is read again, and a picture that is no longer the
//! file's is let go as the next is kept. What is kept is held to a budget of bytes, the pictures
//! used longest ago let go first; one picture larger than the budget is kept alone.
//!
//! # Camera raw
//!
//! The picture of a raw file of a camera is developed with the settings of the version of the
//! photo drawn (`clavilux_model::Look::raw`, as the Raw tab sets them), and kept by them too: a
//! setting changed is another picture, and one that an undo brings back is kept still where it
//! was among the last few ([`OTHER_DEVELOPINGS`]). The file is read once into a negative
//! (`clavilux_media::raw_still::negative`), kept beside the pictures and held to the same
//! budget, and developed as large as what is drawn needs ([`Wanted::level`]): its pyramid then
//! begins at that level ([`Still::finest`]). A draft ([`Wanted::draft`]), drawn while a setting
//! is dragged, is the picture of another developing of the file that is kept, with the matrix
//! that makes its colours those of the settings asked for ([`Picture::correction`]); or, where
//! none is kept, the quarter of the file developed with them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use clavilux_media::clavilux_raw::{Develop, Developed};
use clavilux_media::raw_still::{
    self,
    negative::{self, Negative, Sensing, Size},
};
use clavilux_media::{photo, Alpha, ColorRange, NativePicture, PictureFormat};
use clavilux_model::raw::CameraRaw;
use clavilux_model::Media;
use serde_json::json;

use crate::rpc::{self, Fault};

/// How many bytes of pictures are kept, of all photos: some three pictures of 60 megapixels,
/// with their pyramids.
pub const BUDGET: u64 = 2 << 30;

/// The longest side of the coarsest level of a pyramid: none is made smaller.
const SMALLEST: u32 = 64;

/// How many pictures of a file developed with other settings than the last are kept, those used
/// last: what an undo of a setting of the Raw tab shows at once.
pub const OTHER_DEVELOPINGS: usize = 2;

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

/// A picture of a photo, as it is stored, with its pyramid: all of it, or, of camera raw
/// developed smaller than it is, from a level of it on ([`Still::finest`]).
#[derive(Debug, PartialEq)]
pub struct Still {
    /// Whether it has alpha, straight.
    pub alpha: bool,
    /// The level of the pyramid that its first level is: 0, the picture itself, but where it
    /// was developed smaller.
    finest: u32,
    /// Its size as it is stored, whatever its first level is.
    size: (u32, u32),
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
        let first = Level {
            width: width.max(1),
            height: height.max(1),
            halves,
        };
        Still::of_levels(first, 0, (width.max(1), height.max(1)), alpha)
    }

    /// The picture of `size` (as it is stored) of which level `finest` alone was made, opaque:
    /// its pixels `halves`, `width` × `height` of R, G, B and alpha in half floats, made the
    /// size of that level of the whole (`size` halved `finest` times, rounded up) by repeating
    /// its last column and its last row, or leaving out what is beyond; with the levels after
    /// it made. Of no pixels, black.
    ///
    /// # Panics
    /// The halves are not `width · height · 4`.
    #[must_use]
    pub fn at_level(
        size: (u32, u32),
        finest: u32,
        (width, height): (u32, u32),
        halves: Vec<u16>,
    ) -> Still {
        assert_eq!(
            halves.len(),
            width as usize * height as usize * 4,
            "the halves of a picture of {width}×{height}"
        );
        let size = (size.0.max(1), size.1.max(1));
        let finest = finest.min(16);
        let factor = 1_u32 << finest;
        let wanted = (size.0.div_ceil(factor), size.1.div_ceil(factor));
        let halves = if (width, height) == wanted {
            halves
        } else if width == 0 || height == 0 {
            [0, 0, 0, photo::half(1.0)].repeat(wanted.0 as usize * wanted.1 as usize)
        } else {
            let mut made = Vec::with_capacity(wanted.0 as usize * wanted.1 as usize * 4);
            for y in 0..wanted.1 {
                let row = y.min(height - 1) as usize;
                for x in 0..wanted.0 {
                    let at = (row * width as usize + x.min(width - 1) as usize) * 4;
                    made.extend_from_slice(&halves[at..at + 4]);
                }
            }
            made
        };
        let first = Level {
            width: wanted.0,
            height: wanted.1,
            halves,
        };
        Still::of_levels(first, finest, size, false)
    }

    /// A developed picture of camera raw of `size` (as it is stored), developed at level
    /// `finest` of its pyramid ([`Still::at_level`]).
    #[must_use]
    pub fn developed(size: (u32, u32), finest: u32, developed: &Developed) -> Still {
        let one = photo::half(1.0);
        let mut halves = Vec::with_capacity(developed.pixels.len() * 4);
        for pixel in &developed.pixels {
            halves.extend(pixel.map(photo::half));
            halves.push(one);
        }
        let width = u32::try_from(developed.width).unwrap_or(0);
        let height = u32::try_from(developed.height).unwrap_or(0);
        if halves.len() != width as usize * height as usize * 4 {
            return Still::at_level(size, finest, (0, 0), Vec::new());
        }
        Still::at_level(size, finest, (width, height), halves)
    }

    /// The pyramid of `first`, level `finest` of a picture of `size`: halved again and again to
    /// [`SMALLEST`] pixels on its longer side, or 16 levels in all.
    fn of_levels(first: Level, finest: u32, size: (u32, u32), alpha: bool) -> Still {
        let mut levels = vec![first];
        while let Some(last) = levels.last() {
            if last.width.max(last.height) <= SMALLEST || levels.len() >= 16 {
                break;
            }
            let next = last.halved();
            levels.push(next);
        }
        Still {
            alpha,
            finest,
            size,
            levels,
        }
    }

    /// Its size, as it is stored.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The finest level of its pyramid that it holds: 0, the picture itself, but where it was
    /// developed smaller. A finer level asked for is this one.
    #[must_use]
    pub fn finest(&self) -> u32 {
        self.finest
    }

    /// The coarsest level of its pyramid: the picture itself is level 0.
    #[must_use]
    pub fn coarsest(&self) -> u32 {
        self.finest + u32::try_from(self.levels.len() - 1).unwrap_or(0)
    }

    /// Level `level` of its pyramid: the finest that it holds where it holds none so fine, the
    /// coarsest where there is no such.
    #[must_use]
    pub fn level(&self, level: u32) -> &Level {
        let at = usize::try_from(level.saturating_sub(self.finest))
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
pub fn unreadable(path: &str, error: &clavilux_media::MediaError) -> Fault {
    Fault::new(
        rpc::CANNOT_READ,
        format!("the picture of {path} cannot be read: {error}"),
    )
    .with_data(json!({"path": path, "reason": error.reason(), "message": error.to_string()}))
}

/// What a picture is kept by: its media, its file as it is, and the settings that it was
/// developed with (none of a file that is not camera raw).
#[derive(Clone, Debug, PartialEq)]
struct Key {
    media: String,
    path: PathBuf,
    stamp: Stamp,
    raw: CameraRaw,
}

impl Key {
    /// Whether what is kept of `media`, `path` and `stamp` is of a file that this one is no
    /// longer: of the same media or the same path, but not of both as the file is now.
    fn supersedes(&self, media: &str, path: &Path, stamp: Stamp) -> bool {
        let same_media = self.media == media;
        let same_path = self.path == path;
        (same_media || same_path) && !(same_media && same_path && self.stamp == stamp)
    }

    /// Whether `other` is of the same file as it is now.
    fn same_file(&self, other: &Key) -> bool {
        self.media == other.media && self.path == other.path && self.stamp == other.stamp
    }
}

/// How a picture of camera raw was developed: what its file says of its sensor, and the
/// developing done.
type Developing = (Sensing, Develop);

struct Entry {
    key: Key,
    /// When it was used last, by the clock of the library.
    used: u64,
    still: Arc<Still>,
    /// How it was developed, of camera raw.
    developed: Option<Developing>,
}

/// A raw file read, kept to be developed again.
struct Held {
    media: String,
    path: PathBuf,
    stamp: Stamp,
    used: u64,
    negative: Arc<Negative>,
}

#[derive(Default)]
struct Kept {
    budget: u64,
    clock: u64,
    entries: Vec<Entry>,
    negatives: Vec<Held>,
    /// The pixel store of the project whose photos are drawn, which every drawer made with the
    /// library reads the layers of their versions from ([`Library::use_pixels`]): none where it
    /// was given none, as in the tests.
    pixels: Option<Arc<clavilux_pixels::Store>>,
    /// How many pictures were kept, for the tests.
    #[cfg(test)]
    decoded: u64,
}

impl Kept {
    fn bytes(&self) -> u64 {
        let pictures: u64 = self.entries.iter().map(|entry| entry.still.bytes()).sum();
        let negatives: u64 = self
            .negatives
            .iter()
            .map(|held| held.negative.bytes())
            .sum();
        pictures + negatives
    }

    /// Let go of the pictures and the negatives used longest ago, but the picture of `keep`,
    /// until what is kept is within the budget.
    fn trim(&mut self, keep: &Key) {
        while self.bytes() > self.budget {
            let picture = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.key != *keep)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(at, entry)| (at, entry.used));
            let negative = self
                .negatives
                .iter()
                .enumerate()
                .min_by_key(|(_, held)| held.used)
                .map(|(at, held)| (at, held.used));
            // The one used longer ago goes first.
            let picture_first = match (picture, negative) {
                (None, None) => break,
                (Some((_, used)), Some((_, older))) => used <= older,
                (one, _) => one.is_some(),
            };
            if let (true, Some((at, _))) = (picture_first, picture) {
                self.entries.remove(at);
            } else if let Some((at, _)) = negative {
                self.negatives.remove(at);
            }
        }
    }

    /// A picture of `key` that serves `wanted`: of its settings, as fine as it asks or finer (of
    /// any level, for a draft). Marked as used now.
    fn exact(&mut self, key: &Key, wanted: &Wanted<'_>) -> Option<Arc<Still>> {
        self.clock += 1;
        let now = self.clock;
        let entry = self
            .entries
            .iter_mut()
            .filter(|entry| entry.key == *key)
            .filter(|entry| wanted.draft || entry.still.finest() <= wanted.level)
            .min_by_key(|entry| entry.still.finest())?;
        entry.used = now;
        Some(Arc::clone(&entry.still))
    }

    /// The picture of the same file developed with other settings that was used last, and how,
    /// for a draft. Marked as used now.
    fn other(&mut self, key: &Key) -> Option<(Arc<Still>, Developing)> {
        self.clock += 1;
        let now = self.clock;
        let entry = self
            .entries
            .iter_mut()
            .filter(|entry| entry.key.same_file(key) && entry.developed.is_some())
            .max_by_key(|entry| entry.used)?;
        entry.used = now;
        let developed = entry.developed.clone()?;
        Some((Arc::clone(&entry.still), developed))
    }
}

/// What picture of a photo is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Wanted<'a> {
    /// The media whose picture it is.
    pub media: &'a Media,
    /// How it is developed, where its file is camera raw: the settings of the version drawn;
    /// none, as its file says.
    pub raw: Option<&'a CameraRaw>,
    /// The level of its pyramid that is drawn, so the finest that it is to hold: 0 for the
    /// picture itself, `u32::MAX` for any.
    pub level: u32,
    /// Whether a draft will do: a picture of camera raw developed with other settings, with the
    /// matrix that corrects it, or one coarser than `level`.
    pub draft: bool,
}

impl<'a> Wanted<'a> {
    /// Any picture of `media` developed with `raw`: for its size, or to read its file. The one
    /// kept, or the least that is made.
    #[must_use]
    pub fn any(media: &'a Media, raw: Option<&'a CameraRaw>) -> Wanted<'a> {
        Wanted {
            media,
            raw,
            level: u32::MAX,
            draft: true,
        }
    }
}

/// A picture of a photo, as the library gives it.
#[derive(Clone, Debug)]
pub struct Picture {
    pub still: Arc<Still>,
    /// What its file is.
    pub stamp: Stamp,
    /// Of a draft of camera raw developed with other settings, the matrix of linear light of the
    /// working space (by its rows) that makes its colours those of the settings asked for; none
    /// where it is as asked.
    pub correction: Option<[[f64; 3]; 3]>,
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

/// A single full-size develop per monitor. While one runs the worker
/// continues showing the draft, and samples the latest request on its next
/// sharp tick. No queue of obsolete raw settings builds up.
#[derive(Default)]
pub(super) struct FullPreview {
    running: Option<(Key, std::thread::JoinHandle<Result<(), Fault>>)>,
}

impl FullPreview {
    pub(super) fn ready(
        &mut self,
        library: &Library,
        media: &Media,
        raw: Option<&CameraRaw>,
    ) -> Result<bool, Fault> {
        let path = PathBuf::from(&media.path);
        if !raw_still::is_raw(&path, true) {
            return Ok(true);
        }
        let key = Key {
            media: media.id.clone(),
            stamp: Stamp::of(&path)
                .map_err(|error| unreadable(&media.path, &clavilux_media::MediaError::Io(error)))?,
            path,
            raw: raw.cloned().unwrap_or_default(),
        };
        if self
            .running
            .as_ref()
            .is_some_and(|(_, worker)| worker.is_finished())
        {
            if let Some((was, worker)) = self.running.take() {
                let result = worker.join();
                if was == key {
                    result
                        .map_err(|_| Fault::new(rpc::CANNOT_READ, "raw preview worker failed"))??;
                }
            }
        }
        if library
            .kept()
            .exact(
                &key,
                &Wanted {
                    media,
                    raw,
                    level: 0,
                    draft: false,
                },
            )
            .is_some()
        {
            return Ok(true);
        }
        if self.running.is_none() {
            let file = media.clone();
            let target = key.clone();
            let cache = library.clone();
            let worker = std::thread::Builder::new()
                .name("clavilux-raw-preview".into())
                .spawn(move || cache.develop(&file, target, Size::Full).map(drop))
                .map_err(|e| Fault::new(rpc::CANNOT_READ, e.to_string()))?;
            self.running = Some((key, worker));
        }
        Ok(false)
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

    /// Read the layers of the versions of photos from `pixels`, the pixel store of their
    /// project: every drawer made with this library from now on reads them there (photo spec
    /// §5). The engine gives it its store as it opens the project.
    pub fn use_pixels(&self, pixels: Arc<clavilux_pixels::Store>) {
        self.kept().pixels = Some(pixels);
    }

    /// The pixel store that it was given ([`Library::use_pixels`]), if any.
    #[must_use]
    pub fn pixels(&self) -> Option<Arc<clavilux_pixels::Store>> {
        self.kept().pixels.clone()
    }

    /// A picture of a photo as `wanted` asks, of its file as it is now: the one kept, or read
    /// now. This blocks while it is read and developed (seconds, for a picture of many
    /// megapixels developed whole); others that want a picture meanwhile are not held up by it,
    /// and two that want the same may read it both, the second kept in place of the first.
    ///
    /// # Errors
    /// Its file cannot be read, decoded or developed (`-32002`).
    pub fn picture(&self, wanted: &Wanted<'_>) -> Result<Picture, Fault> {
        let media = wanted.media;
        let path = PathBuf::from(&media.path);
        let stamp = Stamp::of(&path)
            .map_err(|error| unreadable(&media.path, &clavilux_media::MediaError::Io(error)))?;
        let raw = raw_still::is_raw(&path, true);
        let key = Key {
            media: media.id.clone(),
            path,
            stamp,
            raw: if raw {
                wanted.raw.cloned().unwrap_or_default()
            } else {
                CameraRaw::default()
            },
        };
        let kept = self.kept().exact(&key, wanted);
        if let Some(still) = kept {
            return Ok(Picture {
                still,
                stamp,
                correction: None,
            });
        }
        if !raw {
            let still = self.decode(media, key)?;
            return Ok(Picture {
                still,
                stamp,
                correction: None,
            });
        }
        if wanted.draft {
            let other = self.kept().other(&key);
            if let Some((still, (sensing, from))) = other {
                let settings = crate::play::camera_raw::sent(&key.raw, &sensing.specs());
                let to = sensing
                    .develop(&settings, Size::Full)
                    .map_err(|error| unreadable(&media.path, &error))?;
                if let Some(correction) = negative::correction(&from, &to) {
                    return Ok(Picture {
                        still,
                        stamp,
                        correction: Some(correction),
                    });
                }
            }
        }
        let size = if wanted.draft {
            Size::Quarter
        } else {
            Size::for_level(wanted.level)
        };
        let still = self.develop(media, key, size)?;
        Ok(Picture {
            still,
            stamp,
            correction: None,
        })
    }

    /// The picture of `key`, a file that is not camera raw, decoded whole and kept.
    fn decode(&self, media: &Media, key: Key) -> Result<Arc<Still>, Fault> {
        let decoded = photo::decode(&key.path).map_err(|error| unreadable(&media.path, &error))?;
        let alpha = decoded.pixels.channels.has_alpha();
        let (width, height) = (decoded.pixels.width, decoded.pixels.height);
        let halves =
            photo::working_halves(&decoded).map_err(|error| unreadable(&media.path, &error))?;
        drop(decoded);
        let still = Arc::new(Still::new(width, height, alpha, halves));
        self.keep(key, Arc::clone(&still), None);
        Ok(still)
    }

    /// The picture of `key`, a file of camera raw, developed with its settings at `size` and
    /// kept.
    fn develop(&self, media: &Media, key: Key, size: Size) -> Result<Arc<Still>, Fault> {
        let negative = self.negative(media, &key)?;
        let settings = crate::play::camera_raw::sent(&key.raw, &negative.sensing.specs());
        let (developed, develop) = negative
            .develop(&settings, size)
            .map_err(|error| unreadable(&media.path, &error))?;
        let still = Arc::new(Still::developed(negative.size(), size.level(), &developed));
        drop(developed);
        self.keep(
            key,
            Arc::clone(&still),
            Some((negative.sensing.clone(), develop)),
        );
        Ok(still)
    }

    /// The negative of the raw file of `key`: the one kept, or read now and kept.
    fn negative(&self, media: &Media, key: &Key) -> Result<Arc<Negative>, Fault> {
        {
            let mut kept = self.kept();
            kept.clock += 1;
            let now = kept.clock;
            if let Some(held) = kept.negatives.iter_mut().find(|held| {
                held.media == key.media && held.path == key.path && held.stamp == key.stamp
            }) {
                held.used = now;
                return Ok(Arc::clone(&held.negative));
            }
        }
        let (read, _) =
            negative::read(&key.path).map_err(|error| unreadable(&media.path, &error))?;
        let read = Arc::new(read);
        let mut kept = self.kept();
        kept.clock += 1;
        let used = kept.clock;
        // Another of the same file, read meanwhile, or of the file as it was, is let go.
        kept.negatives
            .retain(|held| held.media != key.media && held.path != key.path);
        kept.negatives.push(Held {
            media: key.media.clone(),
            path: key.path.clone(),
            stamp: key.stamp,
            used,
            negative: Arc::clone(&read),
        });
        kept.trim(key);
        Ok(read)
    }

    /// Keep `still` as the picture of `key`, developed as `developed` says where it is camera
    /// raw: in place of any of the same media of another file or of the file as it was, and of
    /// any of the same settings that is no finer; with the few of other settings used last.
    fn keep(&self, key: Key, still: Arc<Still>, developed: Option<Developing>) {
        let mut kept = self.kept();
        kept.clock += 1;
        #[cfg(test)]
        {
            kept.decoded += 1;
        }
        let used = kept.clock;
        let finest = still.finest();
        kept.entries.retain(|entry| {
            if key.supersedes(&entry.key.media, &entry.key.path, entry.key.stamp) {
                return false;
            }
            !(entry.key == key && entry.still.finest() >= finest)
        });
        kept.negatives
            .retain(|held| !key.supersedes(&held.media, &held.path, held.stamp));
        // Of the other developings of the file, those used last.
        loop {
            let others = kept
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.key.same_file(&key) && entry.key.raw != key.raw);
            if others.clone().count() <= OTHER_DEVELOPINGS {
                break;
            }
            let Some(oldest) = others.min_by_key(|(_, entry)| entry.used).map(|(at, _)| at) else {
                break;
            };
            kept.entries.remove(oldest);
        }
        let last = key.clone();
        kept.entries.push(Entry {
            key,
            used,
            still,
            developed,
        });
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
    use std::collections::BTreeMap;

    use clavilux_media::clavilux_libraw::synthetic::Dng;
    use clavilux_model::raw::RawValue;

    use super::*;

    /// Settings of a developing moved by `stops`.
    fn exposure(stops: f64) -> CameraRaw {
        CameraRaw(BTreeMap::from([(
            "exposure".to_owned(),
            RawValue::Number(stops),
        )]))
    }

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
        assert!(clavilux_compose::yuv::check(&part).is_ok());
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
            raw: CameraRaw::default(),
        };
        library.keep(key("m1", 1), Arc::clone(&one), None);
        library.keep(key("m2", 1), Arc::clone(&one), None);
        assert_eq!(library.bytes(), bytes * 2);
        // A third: the first is let go.
        library.keep(key("m3", 1), Arc::clone(&one), None);
        let media: Vec<String> = library
            .kept()
            .entries
            .iter()
            .map(|entry| entry.key.media.clone())
            .collect();
        assert_eq!(media, ["m2", "m3"]);
        // The file of m2 written again: its picture as it was is let go as the new one is kept.
        library.keep(key("m2", 2), Arc::clone(&one), None);
        let kept = library.kept();
        assert_eq!(kept.entries.len(), 2);
        assert!(kept.entries.iter().any(|entry| entry.key == key("m2", 2)));
        assert!(!kept.entries.iter().any(|entry| entry.key == key("m2", 1)));
        drop(kept);
        // One larger than the budget is kept alone.
        let small = Library::new(1);
        small.keep(key("m1", 1), Arc::clone(&one), None);
        small.keep(key("m2", 1), Arc::clone(&one), None);
        assert_eq!(small.kept().entries.len(), 1);
        assert_eq!(small.decoded(), 2);
    }

    #[test]
    fn pictures_of_a_file_developed_with_other_settings_are_kept_apart_the_few_used_last() {
        let one = Arc::new(ramp(10, 10));
        let library = Library::new(u64::MAX);
        let key = |raw: CameraRaw, length: u64| Key {
            media: "m1".into(),
            path: PathBuf::from("m1.nef"),
            stamp: Stamp {
                length,
                modified: None,
            },
            raw,
        };
        // The key changes with the settings: both are kept.
        assert_ne!(key(CameraRaw::default(), 1), key(exposure(1.0), 1));
        library.keep(key(CameraRaw::default(), 1), Arc::clone(&one), None);
        library.keep(key(exposure(1.0), 1), Arc::clone(&one), None);
        assert_eq!(library.kept().entries.len(), 2);
        // Of the developings with other settings than the last, OTHER_DEVELOPINGS: the one used
        // longest ago is let go.
        library.keep(key(exposure(2.0), 1), Arc::clone(&one), None);
        library.keep(key(exposure(3.0), 1), Arc::clone(&one), None);
        let raws: Vec<CameraRaw> = library
            .kept()
            .entries
            .iter()
            .map(|entry| entry.key.raw.clone())
            .collect();
        assert_eq!(raws, [exposure(1.0), exposure(2.0), exposure(3.0)]);
        // A coarser picture of the same settings is kept beside a finer one; a finer one takes
        // the place of a coarser.
        let quarter = Arc::new(Still::at_level((40, 40), 2, (10, 10), vec![0; 10 * 10 * 4]));
        library.keep(key(exposure(3.0), 1), Arc::clone(&quarter), None);
        assert_eq!(library.kept().entries.len(), 4);
        library.keep(key(exposure(3.0), 1), Arc::clone(&one), None);
        assert_eq!(library.kept().entries.len(), 3);
        // The file written again: every picture of it as it was is let go.
        library.keep(key(CameraRaw::default(), 2), Arc::clone(&one), None);
        assert_eq!(library.kept().entries.len(), 1);
    }

    #[test]
    fn a_level_developed_alone_begins_a_pyramid_of_the_size_of_the_whole() {
        let mut halves = Vec::new();
        for x in 0..74_u16 {
            let half = photo::half(f32::from(x));
            halves.extend([half, half, half, photo::half(1.0)]);
        }
        let still = Still::at_level((300, 5), 2, (74, 1), halves);
        assert_eq!(still.size(), (300, 5));
        assert_eq!(still.finest(), 2);
        // 75 × 2, then 38 × 1.
        assert_eq!(still.coarsest(), 3);
        assert_eq!(still.level(0), still.level(2), "no finer than it holds");
        assert_eq!((still.level(2).width, still.level(2).height), (75, 2));
        assert_eq!((still.level(3).width, still.level(3).height), (38, 1));
        // The last column and the last row are repeated to the size of the level.
        assert_eq!(still.level(2).pixel(74, 1), still.level(2).pixel(73, 0));
        assert_eq!(photo::float_of_half(still.level(2).pixel(74, 1)[0]), 73.0);
        assert_eq!(still.bytes(), (75 * 2 + 38) * 8);
    }

    /// Media of the raw file at `path`, as the Photo page takes it in.
    fn raw_media(path: &Path) -> Media {
        let mut media = Media::clone(&clavilux_model::Project::sample().media[0]);
        media.id = "m9".into();
        media.path = path.to_string_lossy().into_owned();
        media
    }

    #[test]
    fn a_raw_file_is_developed_as_large_as_it_is_drawn_and_a_draft_of_other_settings_corrected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.dng");
        let mut dng = Dng::plain(64, 48);
        dng.samples = vec![1024; 64 * 48];
        std::fs::write(&path, dng.bytes()).unwrap();
        let media = raw_media(&path);
        let library = Library::default();
        let wanted = |raw: Option<&CameraRaw>, level: u32, draft: bool| {
            library.picture(&Wanted {
                media: &media,
                raw,
                level,
                draft,
            })
        };
        let as_shot = wanted(None, 2, false).unwrap();
        assert_eq!(as_shot.still.finest(), 2);
        assert_eq!(as_shot.still.size(), (64, 48));
        assert!(as_shot.correction.is_none());
        assert_eq!(library.decoded(), 1);
        // Asked again, for a coarser level, it is the one kept.
        let again = wanted(None, 4, false).unwrap();
        assert!(Arc::ptr_eq(&again.still, &as_shot.still));
        // A stop brighter, as a draft: the picture kept, corrected by twice the identity.
        let brighter = exposure(1.0);
        let draft = wanted(Some(&brighter), 2, true).unwrap();
        assert!(Arc::ptr_eq(&draft.still, &as_shot.still));
        let correction = draft.correction.unwrap();
        for (row, values) in correction.iter().enumerate() {
            for (column, value) in values.iter().enumerate() {
                let twice = if row == column { 2.0 } else { 0.0 };
                assert!((value - twice).abs() < 1e-4, "{correction:?}");
            }
        }
        assert_eq!(library.decoded(), 1);
        // Sharp: developed with them, twice as bright in linear light.
        let sharp = wanted(Some(&brighter), 2, false).unwrap();
        assert!(sharp.correction.is_none());
        assert_eq!(library.decoded(), 2);
        let plain = as_shot.still.level(2).pixel(3, 3);
        let bright = sharp.still.level(2).pixel(3, 3);
        for (one, two) in plain.iter().zip(&bright).take(3) {
            let (one, two) = (photo::float_of_half(*one), photo::float_of_half(*two));
            assert!(
                (two - 2.0 * one).abs() <= 2e-3 * one.abs().max(1e-2),
                "{one} {two}"
            );
        }
        // Whole, as an export draws it: a picture of its own, of every pixel.
        let whole = wanted(Some(&brighter), 0, false).unwrap();
        assert_eq!(whole.still.finest(), 0);
        let level = whole.still.level(0);
        assert_eq!((level.width, level.height), (64, 48));
        assert_eq!(library.decoded(), 3);
        // An undo: the picture of the settings before is kept, and given at once.
        let back = wanted(None, 2, false).unwrap();
        assert!(Arc::ptr_eq(&back.still, &as_shot.still));
        assert_eq!(library.decoded(), 3);
    }
}
