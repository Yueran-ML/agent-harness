//! The raw files of photographs (DNG, CR2, CR3, NEF, ARW, ORF, RW2, PEF and the others that
//! `LibRaw` opens, behind a Bayer pattern or Fujifilm's X-Trans), read with `LibRaw`
//! (`clavilux_libraw`) and developed by the engine (`clavilux_raw`): stills.
//!
//! - As media ([`probe`]) a raw file is a still of the codec [`CODEC`], of the size of the
//!   picture that is developed, turned as its camera says, at the rate of a still (25 frames a
//!   second, one frame long, as libav says a JPEG). Its source ([`RawStill`]) gives its one
//!   picture as a mosaic, as the frames of `CinemaDNG` are given, so that a timeline develops it
//!   on the card with the settings of its clip (those of [`crate::cinema_dng::specs`]).
//! - As a photograph ([`decode`], which [`crate::photo::decode`] calls for a raw file) it is
//!   developed on the processor as its file says (its white balance, no exposure, highlights
//!   cut) with Menon's demosaic, the best of the three, into linear light of BT.2020, the
//!   working space of photographs ([`crate::photo::WORKING`]).
//!
//! A DNG is a still here only where it is asked to be (the Photo page takes its files in so, see
//! `media.import`'s `stills`): by its name alone, a DNG is a frame of `CinemaDNG`
//! ([`crate::cinema_dng`]), and a single one is refused as such.
//!
//! - As a photograph whose version sets how it is developed (the Raw tab of the Photo page), it
//!   is read once into a [`negative::Negative`] and developed with those settings, as large as
//!   it is drawn ([`negative`]).
//!
//! The corrections of lenses, and the opcodes that a DNG holds of them, are done to a photograph
//! after it is developed, as to any other (`server/src/photo/lens.rs`). What is not done yet: the
//! profiles that a DNG holds, and its gain maps.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sizes of pictures in the integers of the model, and halves of them"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use clavilux_libraw::{Described, LibRawError};
use clavilux_model::{Facts, Rate, Time, VideoFacts};
use clavilux_raw::{colour, CameraColour, Demosaic, Develop};

use crate::cinema_dng::Decoded;
use crate::photo::{Channels, Codes, Format, Orientation, Pixels, Samples, Still};
use crate::raw::{
    Cancel, RawAudio, RawClip, RawFacts, RawFrame, RawPixels, RawRequest, RawSource, Tier,
};
use crate::{MediaError, NativePicture, RawMosaic};

pub mod negative;

/// What the source is known by: the `read_by` of the media that it reads.
pub const ID: &str = "camera-raw";

/// Its name, as it is shown.
pub const NAME: &str = "Camera raw (LibRaw)";

/// The codec of its media, as the facts of the media name it.
pub const CODEC: &str = "camera_raw";

/// The name of the format, as it is shown.
pub const FORMAT: &str = "Camera raw";

/// The extensions of the raw files of cameras, in lowercase, that are read as stills by their
/// names (a DNG only where it is asked to be: see the head of this module).
pub const EXTENSIONS: [&str; 24] = [
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "erf", "iiq", "kdc", "mef", "mos", "mrw", "nef",
    "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

/// The rate of a still, as libav says that of a JPEG.
const STILL_RATE: Rate = Rate { num: 25, den: 1 };

/// Whether a path names a raw file of a camera by its extension; of a DNG, only where `dng` is
/// true.
#[must_use]
pub fn is_raw(path: &Path, dng: bool) -> bool {
    crate::raw::extension_of(path).is_some_and(|extension| {
        EXTENSIONS.contains(&extension.as_str())
            || (dng && extension == crate::cinema_dng::EXTENSION)
    })
}

/// A reading of `LibRaw` that failed, as media fails.
fn failed(error: LibRawError) -> MediaError {
    match error {
        LibRawError::Io(error) => MediaError::Io(error),
        // No raw file that LibRaw knows (`LIBRAW_FILE_UNSUPPORTED`).
        unknown @ LibRawError::Code { code: -2, .. } => {
            MediaError::Unsupported(format!("it is not a raw file that is read: {unknown}"))
        }
        unread @ (LibRawError::Code { .. } | LibRawError::Data(_)) => {
            MediaError::Decode(format!("the raw file cannot be read: {unread}"))
        }
        other => MediaError::Unsupported(format!("the raw file cannot be developed: {other}")),
    }
}

/// How a raw file is turned to be shown upright, as `LibRaw` says it: its turn clockwise in
/// degrees, and its orientation as EXIF numbers it (`flip` 3 is half a turn, 6 a quarter turn
/// clockwise, 5 a quarter turn counterclockwise; any other none).
#[must_use]
pub fn turn_of(flip: i32) -> (i16, u32) {
    match flip {
        3 => (180, 3),
        6 => (90, 6),
        5 => (270, 8),
        _ => (0, 1),
    }
}

/// The colour temperature of the white that a file was shot under, as `LibRaw` says it before
/// anything is unpacked; 0 where it cannot be told.
fn temperature_of(described: &Described) -> u32 {
    let Some(CameraColour::Calibrated(calibration)) = &described.colour else {
        return 0;
    };
    let neutral = described.as_shot.map(|gain| 1.0 / f64::from(gain));
    calibration
        .white_of(neutral)
        .map_or(0, |xy| colour::temperature_of(xy).round() as u32)
}

/// What a raw file holds as media, as this source says it, of what `LibRaw` says of it.
#[must_use]
pub fn facts_of(described: &Described) -> RawFacts {
    let (width, height) = described.size;
    let (rotation, _) = turn_of(described.flip);
    let facts = Facts {
        duration: Time {
            ticks: 1,
            scale: STILL_RATE.num,
        },
        video: Some(VideoFacts {
            still: true,
            width,
            height,
            rate: STILL_RATE,
            codec: CODEC.to_owned(),
            bits: described.bits,
            rotation,
            mirror: false,
            color: None,
        }),
        audio: None,
        timecode: None,
        reel: None,
        time_reference: None,
    };
    // The half tier is the superpixels: a third of the size behind X-Trans.
    let (half_width, half_height) =
        Demosaic::Superpixel.size_behind(described.cfa, width as usize, height as usize);
    let temperature = temperature_of(described);
    let mut metadata = BTreeMap::new();
    metadata.insert("decoder".to_owned(), "LibRaw 0.22.3".to_owned());
    metadata.insert("make".to_owned(), described.make.clone());
    metadata.insert("model".to_owned(), described.model.clone());
    if let Some(iso) = described.iso {
        metadata.insert("iso".to_owned(), iso.to_string());
    }
    if temperature > 0 {
        metadata.insert(
            "white_balance_temperature".to_owned(),
            temperature.to_string(),
        );
    }
    RawFacts {
        facts,
        source: ID.to_owned(),
        format: CODEC.to_owned(),
        frames: 1,
        sizes: vec![
            (Tier::Full, width, height),
            (Tier::Half, half_width as u32, half_height as u32),
        ],
        pixels: vec![RawPixels::RgbaF16],
        sound: None,
        metadata,
        settings: negative::specs(
            temperature,
            matches!(described.cfa, clavilux_raw::Cfa::XTrans(_)),
        ),
        camera: crate::prores_raw::camera(temperature),
        sidecar: None,
        targets: Vec::new(),
    }
}

/// What a raw file holds, as a still. Nothing of its samples is decoded. This blocks.
///
/// # Errors
/// It cannot be read; or `LibRaw` does not open it, or it is not a mosaic of red, green and
/// blue behind a Bayer pattern or an X-Trans one, or it is compressed in a way that is not
/// decoded.
pub fn probe(path: &Path) -> Result<RawFacts, MediaError> {
    crate::probe::checked(path)?;
    if path
        .extension()
        .and_then(|suffix| suffix.to_str())
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case("x3f"))
    {
        return Err(MediaError::Unsupported(
            "Foveon X3F images are not supported by this build".into(),
        ));
    }
    let described = clavilux_libraw::identify_file(path).map_err(failed)?;
    Ok(facts_of(&described))
}

/// A raw file read whole as a photograph: developed on the processor as its file says, with
/// Menon's demosaic, into linear light of BT.2020 (the primaries and the transfer of H.273 that
/// its codes say, 9 and 8), in floats, as it is stored, with its orientation and the EXIF of a
/// raw file that is a TIFF. This blocks, and takes a second or more of a large sensor.
///
/// # Errors
/// As [`probe`]; or its samples cannot be unpacked or developed.
pub fn decode(path: &Path) -> Result<Still, MediaError> {
    crate::probe::checked(path)?;
    let size = std::fs::metadata(path)?.len();
    if size > clavilux_libraw::MOST_FILE_BYTES {
        return Err(MediaError::Unsupported(format!(
            "the raw file is {size} bytes, more than a raw file is read with"
        )));
    }
    let bytes = std::fs::read(path)?;
    let exif = crate::photo::exif_of_raw(&bytes);
    let raw = clavilux_libraw::read(bytes).map_err(failed)?;
    let develop = Develop::as_shot(&raw.sensor, Demosaic::Menon).map_err(|error| {
        MediaError::Unsupported(format!("the raw file cannot be developed: {error}"))
    })?;
    let developed = clavilux_raw::develop(&raw.mosaic, &raw.sensor, &develop).map_err(|error| {
        MediaError::Unsupported(format!("the raw file cannot be developed: {error}"))
    })?;
    let (_, exif_orientation) = turn_of(raw.described.flip);
    let width = u32::try_from(developed.width)
        .map_err(|_| MediaError::Unsupported("the raw file is too large".into()))?;
    let height = u32::try_from(developed.height)
        .map_err(|_| MediaError::Unsupported("the raw file is too large".into()))?;
    // The pixels of three floats each, as one run of floats: the same memory, not a copy.
    let samples = developed.pixels.into_flattened();
    Ok(Still {
        format: Format::Raw,
        pixels: Pixels {
            width,
            height,
            channels: Channels::Rgb,
            samples: Samples::F32(samples),
        },
        bits: raw.described.bits,
        orientation: Orientation::from_exif(exif_orientation).unwrap_or(Orientation::UPRIGHT),
        icc: None,
        codes: Some(Codes {
            primaries: 9,
            transfer: 8,
        }),
        exif,
    })
}

/// The source of the process.
#[must_use]
pub fn source() -> Arc<dyn RawSource> {
    static SOURCE: OnceLock<Arc<dyn RawSource>> = OnceLock::new();
    Arc::clone(SOURCE.get_or_init(|| Arc::new(RawStill)))
}

/// The source.
#[derive(Clone, Copy, Debug, Default)]
pub struct RawStill;

impl RawSource for RawStill {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> Vec<String> {
        EXTENSIONS
            .iter()
            .map(|extension| (*extension).to_owned())
            .collect()
    }

    fn probe(&self, path: &Path) -> Result<RawFacts, MediaError> {
        probe(path)
    }

    fn open(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        Ok(Box::new(Clip {
            path: path.to_owned(),
            facts: probe(path)?,
            decoded: Mutex::new(None),
        }))
    }
}

/// A raw still, open: its picture decoded when it is first asked for, and kept.
struct Clip {
    path: PathBuf,
    facts: RawFacts,
    decoded: Mutex<Option<Decoded>>,
}

impl RawClip for Clip {
    fn facts(&self) -> &RawFacts {
        &self.facts
    }

    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError> {
        if self.facts.size(request.tier).is_none() {
            return Err(MediaError::Unsupported(format!(
                "the still is not developed at {}",
                request.tier.name()
            )));
        }
        if !self.facts.pixels.contains(&request.pixels) {
            return Err(MediaError::Unsupported(format!(
                "the still is not developed in {}",
                request.pixels.name()
            )));
        }
        if request.cancel.is_some_and(Cancel::is_cancelled) {
            return Err(MediaError::Cancelled);
        }
        let decoded = {
            let mut kept = self.decoded.lock().unwrap_or_else(PoisonError::into_inner);
            if kept.is_none() {
                *kept = Some(crate::cinema_dng::decode(&self.path)?);
            }
            kept.clone().ok_or(MediaError::NoVideo)?
        };
        let develop = crate::cinema_dng::develop_of(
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
        let _ = (start, frames, cancel);
        Err(MediaError::Unsupported("a still has no sound".into()))
    }
}
