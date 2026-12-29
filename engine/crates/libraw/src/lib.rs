//! Camera raw read with `LibRaw` 0.22.3, in the engine: a file made the mosaic of its sensor and
//! what it says of it ([`Raw`]: a [`Mosaic`] and a [`Sensor`]), which the engine develops itself
//! (`clavilux_raw::develop`, and on the card `clavilux_raw::Developer`). `LibRaw`'s own
//! developing (`dcraw_process`) is never called.
//!
//! It reads the frames of `CinemaDNG` and the raw files of photographs (DNG, CR2, CR3, NEF, ARW,
//! ORF, RW2, PEF, RAF, and the other formats that `LibRaw` opens) whose sensor is behind a Bayer
//! pattern of red, green and blue repeating every two sites, or behind Fujifilm's X-Trans
//! pattern of six by six ([`Cfa::XTrans`]: the colours of the 36 sites from the first of the
//! visible area, as `LibRaw` says them, which a crop of the file then shifts). The other
//! patterns, the pictures of three colours a site (a linear DNG, Foveon), of floats, and of four
//! colours are refused, each with what it is ([`LibRawError`]).
//!
//! What a file says of the camera and the lens that took it ([`Metadata`], [`metadata`]) is read
//! of every file that `LibRaw` opens, whatever is behind its sensor: for the lens corrections of
//! photographs, of the raw files whose EXIF is not read otherwise (Canon's CR3, which is no TIFF).
//!
//! # Untrusted files, in the engine's process
//!
//! A file is read from its bytes in memory ([`read`], [`identify`]), never by its path, so that
//! no path of the system reaches `LibRaw`, and it is refused before any of it is given to
//! `LibRaw` where it is larger than [`MOST_FILE_BYTES`]. `LibRaw` is told to hold no more than
//! [`MOST_RAW_MEGABYTES`] of samples, and what it says of the size of the sensor is refused
//! before it unpacks anything where a side is more than [`MOST_SIDE`] sites or the whole more
//! than [`MOST_SITES`] (`check_size`). Every code that it gives back is read, and one that is
//! not success refuses the file; an error in the data that it reads past (it tells of it and
//! goes on) refuses it too ([`LibRawError::Data`]). Each read makes a `LibRaw` object of its
//! own, on the thread that reads, and closes it before it returns, whatever happened: nothing
//! of a file that failed is kept, and no object is shared between threads (`LibRaw` is not safe
//! so). The shim catches every exception of C++ (`src/shim.cpp`).
//!
//! # Without libjpeg and zlib
//!
//! `LibRaw` is built with no other library (`build.rs`), so that the DNGs whose samples are
//! compressed as lossy JPEG (34892, as Blackmagic's 3:1 and 4:1), as Deflate (8), as JPEG XL
//! (52546) or as VC-5 (9) are refused ([`LibRawError::Compression`]); uncompressed DNGs (1) and
//! those of lossless JPEG (7) are read, as are the formats of the cameras.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::float_cmp,
    reason = "sizes of sensors are counted in the integers that LibRaw gives them in and in \
              floats, the matrices that it gives in floats of 32 bits are worked out in 64, and \
              the tests tell values that floats hold exactly to the bit"
)]

#[allow(unsafe_code)]
mod ffi;
pub mod synthetic;

use std::path::Path;

use clavilux_raw::colour::{self, Calibration, Illuminant, Matrix};
use clavilux_raw::develop::gains_of_neutral;
use clavilux_raw::{
    Area, CameraColour, Cfa, Channel, Mosaic, RawError, Sensor, SensorLevels, XTrans,
};
use thiserror::Error;

pub use ffi::CBLACK_SIZE;

/// The most bytes of a file that is given to `LibRaw`: the raw files of the largest sensors are
/// a few hundred megabytes.
pub const MOST_FILE_BYTES: u64 = 1 << 30;

/// The most megabytes of samples that `LibRaw` may hold for a file (`max_raw_memory_mb`): a
/// sensor of [`MOST_SITES`] in 16 bits, and room.
pub const MOST_RAW_MEGABYTES: u32 = 1024;

/// The most sites of a side of a sensor.
pub const MOST_SIDE: u32 = 32_000;

/// The most sites of a sensor (250 million, more than any camera has).
pub const MOST_SITES: u64 = 250_000_000;

/// The bits of the flags of what a DNG says of a colour or of its levels, as `LibRaw` marks
/// what it parsed (`LibRaw_dng_fields_mark` of `libraw_const.h`). `LibRaw` marks them only
/// where its C interface does not show them, and the shim tells them by the values
/// (`color_fields` and `level_fields` of `shim.cpp`).
mod fields {
    pub const FORWARD_MATRIX: u32 = 1;
    pub const ILLUMINANT: u32 = 1 << 1;
    pub const COLOR_MATRIX: u32 = 1 << 2;
    pub const CALIBRATION: u32 = 1 << 3;
    pub const ANALOG_BALANCE: u32 = 1 << 4;
    pub const AS_SHOT_NEUTRAL: u32 = 1 << 12;
    pub const BASELINE_EXPOSURE: u32 = 1 << 13;
}

/// The flag of a decoder that `LibRaw` knows and cannot use (`LIBRAW_DECODER_UNSUPPORTED_FORMAT`).
const UNSUPPORTED_DECODER: u32 = 1 << 14;

/// The value of `filters` of a sensor of X-Trans.
const XTRANS: u32 = 9;

/// Why a file is not read.
#[derive(Debug, Error)]
pub enum LibRawError {
    /// It cannot be read from the disk.
    #[error("it cannot be read: {0}")]
    Io(#[from] std::io::Error),
    /// It is larger than [`MOST_FILE_BYTES`].
    #[error("it is {bytes} bytes, more than the {most} that a raw file is read with")]
    TooLarge {
        /// Its size.
        bytes: u64,
        /// The most.
        most: u64,
    },
    /// `LibRaw` gave a code that is not success.
    #[error("LibRaw cannot {what} it: {}", message_of(*code))]
    Code {
        /// What it was asked to do: `open`, `unpack` or `read`.
        what: &'static str,
        /// Its code (`LibRaw_errors`, or one of the shim's).
        code: i32,
    },
    /// What it says of the size of its sensor is too large, or too small.
    #[error("its sensor of {width}×{height} sites is {why}")]
    Size {
        /// Its width, in sites.
        width: u32,
        /// Its height, in sites.
        height: u32,
        /// What is wrong with it.
        why: &'static str,
    },
    /// Its sensor is not behind a pattern that the engine develops.
    #[error(
        "its sensor is {0}, which is not developed yet: only a Bayer pattern of red, green \
             and blue that repeats every two sites and the X-Trans pattern of six by six are"
    )]
    Pattern(&'static str),
    /// Its picture is not a mosaic of one sample a site.
    #[error("its picture is {0}, and not a mosaic of one sample a site")]
    NotMosaic(&'static str),
    /// Its samples are compressed in a way that this build of `LibRaw` does not decode.
    #[error("its samples are compressed in a way that is not decoded ({0})")]
    Compression(String),
    /// The file and camera table supplied no colour calibration.
    #[error("no colour calibration was supplied for {0}")]
    NoColour(String),
    /// `LibRaw` read past errors in its data.
    #[error("its data has errors ({0} of them), which LibRaw read past")]
    Data(u32),
    /// What it says of its sensor cannot be developed.
    #[error("{0}")]
    Sensor(#[from] RawError),
}

/// What a code of `LibRaw` (or of the shim) means.
#[must_use]
pub fn message_of(code: i32) -> &'static str {
    match code {
        -1 => "an error that it does not name",
        -2 => "it is no raw file that it knows",
        -3 => "it holds no such picture",
        -4 => "it was asked in the wrong order",
        -7 => "its input was closed",
        -8 => "it is not done",
        -100_007 => "there is not memory enough",
        -100_008 => "its data is broken",
        -100_009 => "it cannot be read",
        -100_010 => "it was cancelled",
        -100_011 => "its crop is wrong",
        -100_012 => "it is too large",
        -100_013 => "it says more than LibRaw keeps of it",
        ffi::NO_HANDLE => "LibRaw could not be started",
        -200_001 => "LibRaw failed (an exception was caught)",
        -200_002 => "the shim was given what it does not take",
        -200_003 => "no mosaic was unpacked",
        -200_004 => "its visible area is beyond its samples",
        ffi::LAYOUT => "the shim and the engine lay out what LibRaw read differently",
        code if code > 0 => "the system refused it",
        _ => "an error of an unknown code",
    }
}

/// What a raw file says of itself beside its sensor: for the facts of media and of photos.
#[derive(Clone, Debug, PartialEq)]
pub struct Described {
    /// The maker of the camera.
    pub make: String,
    /// The model of the camera.
    pub model: String,
    /// The version of DNG (as `LibRaw` gives it, a byte a part: 1.4.0.0 is `0x0104_0000`); 0
    /// of any other format.
    pub dng_version: u32,
    /// How the picture is turned to be shown upright, as `LibRaw` says it (`flip`: 0 none, 3
    /// half a turn, 5 a quarter turn counterclockwise, 6 a quarter turn clockwise).
    pub flip: i32,
    /// The width and the height of the picture that is developed (of the area of the sensor
    /// that holds it), before it is turned.
    pub size: (u32, u32),
    /// The bits of its samples.
    pub bits: u8,
    /// The pattern of its filters.
    pub cfa: Cfa,
    /// Its sensitivity, where it says one.
    pub iso: Option<f32>,
    /// Its exposure, in seconds, where it says one.
    pub shutter: Option<f32>,
    /// Its f-number, where it says one.
    pub aperture: Option<f32>,
    /// Its focal length, in millimetres, where it says one.
    pub focal_length: Option<f32>,
    /// The lens that took it, where it names one: the name that its EXIF gives it (`LensModel`),
    /// else the one of its maker's notes.
    pub lens: Option<String>,
    /// The maker of the lens, where it names one (`LensMake` of EXIF).
    pub lens_maker: Option<String>,
    /// The focal length that it is in 35 mm film, where it says one: that of its EXIF
    /// (`FocalLengthIn35mmFilm`), else that of its maker's notes.
    pub focal_35: Option<f32>,
    /// When it was taken, in seconds since 1970, where it says it.
    pub taken: Option<i64>,
    /// The name of the decoder of `LibRaw` that unpacks it.
    pub decoder: String,
    /// The white balance that it was taken with ([`Sensor::as_shot`]), as it is said before
    /// anything is unpacked.
    pub as_shot: [f32; 3],
    /// The colours of its camera ([`Sensor::colour`]); none where they cannot be told.
    pub colour: Option<CameraColour>,
}

/// A raw file read: the mosaic of its sensor, what it says of it, and of itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    /// The samples of the visible area of its sensor, as `LibRaw` gives them (a table of
    /// linearization applied already).
    pub mosaic: Mosaic,
    /// What it says of its sensor and its colours.
    pub sensor: Sensor,
    /// What it says of itself.
    pub described: Described,
}

/// What a raw file says of the camera and the lens that took it, as `LibRaw` reads it when it opens
/// the file ([`metadata`]): of every file that it opens, also of those whose sensor is not
/// developed (Foveon, a linear DNG, another pattern) or whose samples are not decoded, since
/// nothing of them is unpacked. Each is none, or empty, where the file does not say it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    /// The maker of the camera, as `LibRaw` names it: one name a maker (`Nikon`), which may be
    /// shorter than what its EXIF says (`NIKON CORPORATION`).
    pub make: String,
    /// The model of the camera, as `LibRaw` names it, which may be without the maker's name that
    /// its EXIF has in front of it (`EOS R5` of `Canon EOS R5`).
    pub model: String,
    /// The lens: the name that its EXIF gives it (`LensModel`), else the one of its maker's notes.
    pub lens: Option<String>,
    /// The maker of the lens (`LensMake` of EXIF).
    pub lens_maker: Option<String>,
    /// The focal length, in millimetres.
    pub focal_length: Option<f32>,
    /// The focal length that it is in 35 mm film: that of its EXIF (`FocalLengthIn35mmFilm`),
    /// else that of its maker's notes.
    pub focal_35: Option<f32>,
    /// The aperture, as its f-number.
    pub aperture: Option<f32>,
}

/// Read a raw file from its path: [`read`] of its bytes, after its size is checked.
///
/// # Errors
/// [`LibRawError::Io`], [`LibRawError::TooLarge`]; or as [`read`].
pub fn read_file(path: &Path) -> Result<Raw, LibRawError> {
    read(bytes_of(path)?)
}

/// What a raw file at a path says of itself, without its samples: [`identify`] of its bytes.
///
/// # Errors
/// As [`read_file`], but nothing of its samples is decoded.
pub fn identify_file(path: &Path) -> Result<Described, LibRawError> {
    identify(bytes_of(path)?)
}

/// The bytes of a file no larger than [`MOST_FILE_BYTES`].
fn bytes_of(path: &Path) -> Result<Vec<u8>, LibRawError> {
    let bytes = std::fs::metadata(path)?.len();
    if bytes > MOST_FILE_BYTES {
        return Err(LibRawError::TooLarge {
            bytes,
            most: MOST_FILE_BYTES,
        });
    }
    Ok(std::fs::read(path)?)
}

/// What a raw file at a path says of its camera and its lens: [`metadata`] of its bytes.
///
/// # Errors
/// [`LibRawError::Io`], [`LibRawError::TooLarge`]; or as [`metadata`].
pub fn metadata_file(path: &Path) -> Result<Metadata, LibRawError> {
    metadata(bytes_of(path)?)
}

/// What a raw file says of its camera and its lens ([`Metadata`]), from its bytes: it is opened,
/// and read as far as `LibRaw` reads it when it opens it. Nothing is unpacked, and unlike
/// [`identify`] it is not refused for its sensor, its pattern or the compression of its samples.
///
/// # Errors
/// [`LibRawError::TooLarge`]; [`LibRawError::Code`]: `LibRaw` cannot open it (it is no raw file
/// that `LibRaw` knows, or it is broken).
pub fn metadata(bytes: Vec<u8>) -> Result<Metadata, LibRawError> {
    let (_handle, info) = open(bytes)?;
    Ok(metadata_of(&info))
}

/// Open the bytes of a file with a `LibRaw` of its own, and read what it says when it opens it.
fn open(bytes: Vec<u8>) -> Result<(ffi::Handle, Box<ffi::Info>), LibRawError> {
    let size = bytes.len() as u64;
    if size > MOST_FILE_BYTES {
        return Err(LibRawError::TooLarge {
            bytes: size,
            most: MOST_FILE_BYTES,
        });
    }
    let mut handle = ffi::Handle::open(bytes, MOST_RAW_MEGABYTES)
        .map_err(|code| LibRawError::Code { what: "open", code })?;
    let info = handle
        .info()
        .map_err(|code| LibRawError::Code { what: "read", code })?;
    Ok((handle, info))
}

/// [`open`] the bytes of a file, and check what it says before anything is unpacked: its size,
/// its pattern, its decoder.
fn opened(bytes: Vec<u8>) -> Result<(ffi::Handle, Box<ffi::Info>), LibRawError> {
    let (handle, info) = open(bytes)?;
    check_size(&info)?;
    cfa_of(&info)?;
    check_decoder(&info)?;
    Ok((handle, info))
}

/// What a raw file says of itself, from its bytes, without its samples.
///
/// # Errors
/// As [`read`], but of what is found before anything is unpacked.
pub fn identify(bytes: Vec<u8>) -> Result<Described, LibRawError> {
    let (_handle, info) = opened(bytes)?;
    required_colour(&info)?;
    described_of(&info)
}

fn required_colour(info: &ffi::Info) -> Result<CameraColour, LibRawError> {
    colour_of(info).map_err(|error| {
        if info.cam_xyz.iter().flatten().all(|&v| v == 0.0)
            && info
                .colormatrix
                .iter()
                .flatten()
                .flatten()
                .all(|&v| v == 0.0)
        {
            let camera = format!("{} {}", text_of(&info.make), text_of(&info.model));
            LibRawError::NoColour(if camera.trim().is_empty() {
                "this camera".into()
            } else {
                camera.trim().into()
            })
        } else {
            error
        }
    })
}

/// Read a raw file from its bytes: its mosaic, its sensor and what it says of itself.
///
/// # Errors
/// - [`LibRawError::TooLarge`], [`LibRawError::Size`]: it, or its sensor, is too large.
/// - [`LibRawError::Code`]: `LibRaw` cannot open it (it is no raw file that `LibRaw` knows, or
///   it is broken) or cannot unpack it.
/// - [`LibRawError::Pattern`], [`LibRawError::NotMosaic`]: it is not a mosaic behind a Bayer
///   pattern of red, green and blue or behind X-Trans (a linear DNG, Foveon, floats, other
///   patterns).
/// - [`LibRawError::Compression`]: its samples are compressed in a way that is not decoded.
/// - [`LibRawError::Data`]: its data has errors.
/// - [`LibRawError::Sensor`]: what it says of its sensor cannot be developed.
pub fn read(bytes: Vec<u8>) -> Result<Raw, LibRawError> {
    let (mut handle, _) = opened(bytes)?;
    handle.unpack().map_err(|code| LibRawError::Code {
        what: "unpack",
        code,
    })?;
    // What it says after unpacking: some formats say their black only then (from the margins
    // of their sensor that no light falls on).
    let info = handle
        .info()
        .map_err(|code| LibRawError::Code { what: "read", code })?;
    if info.data_errors > 0 {
        return Err(LibRawError::Data(info.data_errors));
    }
    if info.has_mosaic == 0 {
        return Err(LibRawError::NotMosaic(if info.has_other == 0 {
            "of nothing that was unpacked"
        } else {
            "of three or four colours a site, or of floats"
        }));
    }
    check_size(&info)?;
    let cfa = cfa_of(&info)?;
    let (width, height) = (info.width, info.height);
    let mut samples = vec![0_u16; width as usize * height as usize];
    handle
        .copy(&mut samples)
        .map_err(|code| LibRawError::Code { what: "read", code })?;
    drop(handle);
    let (levels, excess) = levels_of(&info);
    if let Some(excess) = &excess {
        excess.take_from(&mut samples, width as usize, levels.white);
    }
    let bits = bits_of(&info);
    let mosaic = Mosaic {
        width,
        height,
        cfa,
        bits,
        samples,
    };
    mosaic.check()?;
    let sensor = Sensor {
        levels,
        linearization: None,
        area: area_of(&info),
        as_shot: as_shot_of(&info),
        colour: required_colour(&info)?,
        gain: gain_of(&info),
    };
    clavilux_raw::develop::area_of(&mosaic, &sensor)?;
    Ok(Raw {
        mosaic,
        sensor,
        described: described_of(&info)?,
    })
}

/// The refusal of a sensor whose sides or whole are beyond [`MOST_SIDE`] or [`MOST_SITES`], or
/// whose visible area is less than a period of its pattern or beyond its samples.
///
/// # Errors
/// [`LibRawError::Size`].
pub(crate) fn check_size(info: &ffi::Info) -> Result<(), LibRawError> {
    let (width, height) = (info.raw_width, info.raw_height);
    let refused = |why| Err(LibRawError::Size { width, height, why });
    if width > MOST_SIDE || height > MOST_SIDE {
        return refused("wider or higher than a sensor is");
    }
    if u64::from(width) * u64::from(height) > MOST_SITES {
        return refused("of more sites than a sensor has");
    }
    if info.width < 2 || info.height < 2 {
        return refused("of a visible area of less than two sites either way");
    }
    let beyond = u64::from(info.left_margin) + u64::from(info.width) > u64::from(width)
        || u64::from(info.top_margin) + u64::from(info.height) > u64::from(height);
    if beyond {
        return refused("of a visible area beyond its sites");
    }
    Ok(())
}

/// The refusal of a file whose decoder `LibRaw` cannot use, or that this build has without
/// what it needs: lossy JPEG (which it would leave empty without libjpeg), Deflate, JPEG XL,
/// VC-5.
fn check_decoder(info: &ffi::Info) -> Result<(), LibRawError> {
    let decoder = text_of(&info.decoder);
    let compression = match decoder.as_str() {
        "lossy_dng_load_raw()" => Some("lossy JPEG"),
        "deflate_dng_load_raw()" => Some("Deflate"),
        "jxl_dng_load_raw_placeholder()" => Some("JPEG XL"),
        "vc5_dng_load_raw_placeholder()" => Some("VC-5"),
        _ => None,
    };
    if let Some(compression) = compression {
        return Err(LibRawError::Compression(compression.to_owned()));
    }
    if info.decoder_flags & UNSUPPORTED_DECODER != 0 {
        let name = match decoder.as_str() {
            "nikon_he_load_raw()" => "Nikon High Efficiency",
            _ => "unsupported camera compression",
        };
        return Err(LibRawError::Compression(name.to_owned()));
    }
    Ok(())
}

/// A string of C in a field of a fixed size: up to its first NUL, as UTF-8 where it is (and
/// with what is not replaced).
fn text_of(field: &[u8]) -> String {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).trim().to_owned()
}

/// The colour of a filter, of its index into the letters of the colours of a sensor (`cdesc`).
///
/// # Errors
/// [`LibRawError::Pattern`]: it is of none of red, green and blue.
fn channel_of(info: &ffi::Info, index: i32) -> Result<Channel, LibRawError> {
    let letter = usize::try_from(index)
        .ok()
        .and_then(|at| info.cdesc.get(at).copied())
        .unwrap_or(0);
    match letter {
        b'R' => Ok(Channel::Red),
        b'G' => Ok(Channel::Green),
        b'B' => Ok(Channel::Blue),
        _ => Err(LibRawError::Pattern(
            "behind filters of other colours than red, green and blue",
        )),
    }
}

/// The X-Trans pattern of the visible area of a sensor whose `filters` say X-Trans: its 36
/// sites as `LibRaw` gives their colours from the first site of the visible area (`xtrans` of
/// the info, `COLOR` of `LibRaw`, which reads its `xtrans` there).
///
/// # Errors
/// [`LibRawError::Pattern`]: a colour is of none of red, green and blue, or some three by
/// three sites of it lack one of them ([`XTrans::new`]).
fn xtrans_of(info: &ffi::Info) -> Result<Cfa, LibRawError> {
    let mut rows = [[Channel::Green; 6]; 6];
    for (row, colours) in rows.iter_mut().enumerate() {
        for (column, colour) in colours.iter_mut().enumerate() {
            *colour = channel_of(info, info.xtrans[row][column])?;
        }
    }
    XTrans::new(rows)
        .map(Cfa::XTrans)
        .ok_or(LibRawError::Pattern(
            "behind a pattern of six by six sites that is not X-Trans: some three by three \
             sites of it lack a colour",
        ))
}

/// The pattern of the filters of the visible area of a sensor: refused where it is not one of
/// the four Bayer patterns of red, green and blue, or an X-Trans pattern ([`xtrans_of`]).
///
/// # Errors
/// [`LibRawError::Pattern`], [`LibRawError::NotMosaic`].
pub(crate) fn cfa_of(info: &ffi::Info) -> Result<Cfa, LibRawError> {
    if info.is_foveon != 0 {
        return Err(LibRawError::NotMosaic(
            "of a Foveon sensor, three colours a site",
        ));
    }
    if info.filters == 0 && info.colors == 1 {
        return Err(LibRawError::NotMosaic(
            "from a monochrome sensor without colour filters, which is not developed yet",
        ));
    }
    if info.filters == 0 {
        return Err(LibRawError::NotMosaic(
            "of three colours a site (a linear DNG, or one already demosaiced)",
        ));
    }
    if info.filters == XTRANS {
        return xtrans_of(info);
    }
    if info.filters < 1000 {
        return Err(LibRawError::Pattern(
            "behind a pattern of more than two by two sites",
        ));
    }
    let colour = |index: i32| channel_of(info, index);
    for (row, colours) in info.pattern.iter().enumerate().skip(2) {
        for (column, index) in colours.iter().enumerate() {
            if colour(*index)? != colour(info.pattern[row % 2][column])? {
                return Err(LibRawError::Pattern(
                    "behind a pattern that does not repeat every two rows",
                ));
            }
        }
    }
    let sites = [
        colour(info.pattern[0][0])?,
        colour(info.pattern[0][1])?,
        colour(info.pattern[1][0])?,
        colour(info.pattern[1][1])?,
    ];
    Cfa::ALL
        .into_iter()
        .find(|cfa| cfa.sites() == sites)
        .ok_or(LibRawError::Pattern(
            "behind a pattern of two by two sites that is not one of Bayer's",
        ))
}

/// What of a pattern of black (`BlackLevelRepeatDim` of DNG, or a pattern of a camera) is more
/// than the least of it, where the pattern does not fit the period of two by two sites that
/// [`SensorLevels`] holds: taken from each sample (the least is in the levels).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excess {
    /// The rows of the pattern.
    pub rows: usize,
    /// The columns of the pattern.
    pub columns: usize,
    /// What each place of the pattern is above its least, row after row.
    pub values: Vec<u32>,
}

impl Excess {
    /// Take it from the samples of a mosaic of `width` sites a row (cut at 0).
    pub fn take_from(&self, samples: &mut [u16], width: usize, white: f32) {
        if width == 0 || self.rows == 0 || self.columns == 0 {
            return;
        }
        for (at, sample) in samples.iter_mut().enumerate() {
            if f32::from(*sample) >= white {
                continue;
            }
            let (y, x) = (at / width, at % width);
            let excess = self.values[(y % self.rows) * self.columns + x % self.columns];
            *sample = sample.saturating_sub(u16::try_from(excess).unwrap_or(u16::MAX));
        }
    }
}

/// The black of each of the four sites of the period and the white of a sensor, as `LibRaw`
/// keeps them (`black`, a black a colour in `cblack[0..4]`, and a pattern of `cblack[4]` rows
/// and `cblack[5]` columns from `cblack[6]`, counted from the first site of the visible area);
/// and, where the pattern does not repeat every two sites both ways, what of it is taken from
/// the samples themselves ([`Excess`]).
#[must_use]
pub(crate) fn levels_of(info: &ffi::Info) -> (SensorLevels, Option<Excess>) {
    if info.filters == XTRANS {
        return xtrans_levels_of(info);
    }
    let cblack = &info.cblack;
    let colour_of_site = |row: usize, column: usize| -> usize {
        usize::try_from(info.pattern[row][column])
            .ok()
            .filter(|index| *index < 4)
            .unwrap_or(0)
    };
    let (rows, columns) = (cblack[4] as usize, cblack[5] as usize);
    let patterned = rows > 0 && columns > 0 && rows * columns <= CBLACK_SIZE - 6;
    let fits = patterned && rows <= 2 && columns <= 2;
    let pattern_at = |row: usize, column: usize| -> f32 {
        if patterned {
            cblack[6 + (row % rows) * columns + column % columns] as f32
        } else {
            0.0
        }
    };
    // The least of a pattern that does not fit goes into the levels; the rest into the samples.
    let least = if patterned && !fits {
        cblack[6..6 + rows * columns]
            .iter()
            .copied()
            .min()
            .unwrap_or(0)
    } else {
        0
    };
    let mut black = [0.0_f32; 4];
    for (site, value) in black.iter_mut().enumerate() {
        let (row, column) = (site / 2, site % 2);
        let mut sum = info.black as f32 + cblack[colour_of_site(row, column)] as f32;
        if fits {
            sum += pattern_at(row, column);
        } else {
            sum += least as f32;
        }
        *value = sum;
    }
    let excess = (patterned && !fits).then(|| Excess {
        rows,
        columns,
        values: cblack[6..6 + rows * columns]
            .iter()
            .map(|value| value - least)
            .collect(),
    });
    (
        SensorLevels {
            black,
            white: info.maximum as f32,
        },
        excess,
    )
}

/// The greatest common divisor of two counts.
fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The black of a sensor behind X-Trans, whose colours do not keep to the period of two by two
/// sites that [`SensorLevels`] holds: the black of each site is `black`, and the black of its
/// colour in the X-Trans pattern (`cblack[0..4]`), and that of its place in a pattern of
/// `cblack[4]` rows and `cblack[5]` columns from `cblack[6]`, which together repeat every six
/// sites (or every so many as both do). Their least is in the levels, the same for the four
/// sites; what each place is above it is taken from the samples ([`Excess`]), where any is.
#[must_use]
pub(crate) fn xtrans_levels_of(info: &ffi::Info) -> (SensorLevels, Option<Excess>) {
    let cblack = &info.cblack;
    let (rows, columns) = (cblack[4] as usize, cblack[5] as usize);
    let patterned = rows > 0 && columns > 0 && rows * columns <= CBLACK_SIZE - 6;
    let (period_rows, period_columns) = if patterned {
        (6 / gcd(6, rows) * rows, 6 / gcd(6, columns) * columns)
    } else {
        (6, 6)
    };
    let colour_of_site = |row: usize, column: usize| -> usize {
        usize::try_from(info.xtrans[row % 6][column % 6])
            .ok()
            .filter(|index| *index < 4)
            .unwrap_or(0)
    };
    let mut values = Vec::with_capacity(period_rows * period_columns);
    for row in 0..period_rows {
        for column in 0..period_columns {
            let mut black = cblack[colour_of_site(row, column)];
            if patterned {
                black = black.saturating_add(cblack[6 + (row % rows) * columns + column % columns]);
            }
            values.push(black);
        }
    }
    let least = values.iter().copied().min().unwrap_or(0);
    let levels = SensorLevels::uniform(info.black as f32 + least as f32, info.maximum as f32);
    let excess = values.iter().any(|value| *value > least).then(|| Excess {
        rows: period_rows,
        columns: period_columns,
        values: values.iter().map(|value| value - least).collect(),
    });
    (levels, excess)
}

/// The bits of the samples of a sensor, as `LibRaw` says them (`raw_bps`); 16 where it says
/// none that a sample may be.
fn bits_of(info: &ffi::Info) -> u8 {
    u8::try_from(info.raw_bps)
        .ok()
        .filter(|bits| (1..=16).contains(bits))
        .unwrap_or(16)
}

/// The area of the visible area of a sensor that holds the picture: the crop that the file says
/// (the default crop of DNG, or that of a camera; `LibRaw` counts it from the first site of the
/// whole sensor), where it is within the visible area and is at least two sites either way;
/// none else (the whole visible area).
#[must_use]
pub(crate) fn area_of(info: &ffi::Info) -> Option<Area> {
    const NONE: u32 = 0xffff;
    if info.crop_left == NONE
        || info.crop_top == NONE
        || info.crop_width < 2
        || info.crop_height < 2
    {
        return None;
    }
    let left = info.crop_left.checked_sub(info.left_margin)?;
    let top = info.crop_top.checked_sub(info.top_margin)?;
    let within = left.checked_add(info.crop_width)? <= info.width
        && top.checked_add(info.crop_height)? <= info.height;
    let whole =
        left == 0 && top == 0 && info.crop_width == info.width && info.crop_height == info.height;
    (within && !whole).then_some(Area {
        left,
        top,
        width: info.crop_width,
        height: info.crop_height,
    })
}

/// The gains of the white balance that a file was taken with: of DNG, those of its
/// `AsShotNeutral` ([`gains_of_neutral`]); else those that `LibRaw` gives (`cam_mul`), over
/// green; else its multipliers of daylight (`pre_mul`); else none (1, 1, 1).
#[must_use]
pub(crate) fn as_shot_of(info: &ffi::Info) -> [f32; 3] {
    let positive = |values: [f32; 3]| values.iter().all(|value| value.is_finite() && *value > 0.0);
    let neutral = [
        info.asshotneutral[0],
        info.asshotneutral[1],
        info.asshotneutral[2],
    ];
    if info.dng_level_fields & fields::AS_SHOT_NEUTRAL != 0 && positive(neutral) {
        return gains_of_neutral(neutral);
    }
    for multipliers in [info.cam_mul, info.pre_mul] {
        let three = [multipliers[0], multipliers[1], multipliers[2]];
        if positive(three) {
            return [three[0] / three[1], 1.0, three[2] / three[1]];
        }
    }
    [1.0; 3]
}

/// What a file multiplies its developed picture by: 2 to the power of the `BaselineExposure` of
/// a DNG; 1 of any other.
#[must_use]
pub(crate) fn gain_of(info: &ffi::Info) -> f32 {
    if info.dng_level_fields & fields::BASELINE_EXPOSURE != 0 && info.baseline_exposure.is_finite()
    {
        2_f32.powf(info.baseline_exposure.clamp(-10.0, 10.0))
    } else {
        1.0
    }
}

/// The colour temperature, in kelvins, of an illuminant of a calibration of DNG, as EXIF numbers
/// them (`CalibrationIlluminant1`, `CalibrationIlluminant2`); none of one that is unknown or
/// other (0, 255).
///
/// The standard illuminants and the D series are of their own temperatures; the others (the
/// daylights, the fluorescents, tungsten, the weathers) of the middle of the range that their
/// names give, as the DNG SDK takes them.
#[must_use]
pub fn temperature_of_illuminant(code: u32) -> Option<f64> {
    Some(match code {
        // Daylight, flash, fine weather, standard light B, D55.
        1 | 4 | 9 | 18 | 20 => 5500.0,
        // Tungsten, standard light A.
        3 | 17 => 2850.0,
        // Fluorescent, cool white fluorescent (3900–4500 K).
        2 | 14 => 4200.0,
        // Cloudy weather, standard light C, D65.
        10 | 19 | 21 => 6500.0,
        // Shade, D75.
        11 | 22 => 7500.0,
        // Daylight fluorescent (5700–7100 K).
        12 => 6400.0,
        // Day white fluorescent (4600–5400 K), D50.
        13 | 23 => 5000.0,
        // White fluorescent (3200–3700 K).
        15 => 3450.0,
        // Warm white fluorescent (2600–3250 K).
        16 => 2925.0,
        // ISO studio tungsten.
        24 => 3200.0,
        _ => return None,
    })
}

/// The first three rows and columns of a matrix of `LibRaw`'s, in floats of 64 bits.
fn three<const ROWS: usize, const COLUMNS: usize>(rows: &[[f32; COLUMNS]; ROWS]) -> Matrix {
    let mut out = [[0.0; 3]; 3];
    for (row, values) in out.iter_mut().zip(rows) {
        for (value, given) in row.iter_mut().zip(values) {
            *value = f64::from(*given);
        }
    }
    out
}

/// Whether a matrix is a diagonal: nothing off it but noise.
fn is_diagonal(matrix: &Matrix) -> bool {
    (0..3).all(|row| (0..3).all(|column| row == column || matrix[row][column].abs() < 1e-6))
}

/// What a file says of the colours of its camera.
///
/// Of a DNG: a [`Calibration`] of its one or two illuminants that have a `ColorMatrix`, each
/// matrix from XYZ the product `AnalogBalance · CameraCalibration · ColorMatrix` (those that the
/// file has), its temperature that of its `CalibrationIlluminant`
/// ([`temperature_of_illuminant`]; an illuminant that says none is taken as D65 where it is
/// alone, and left out where the other says one), and its `ForwardMatrix` where it has one and
/// its `CameraCalibration` is a diagonal (as the model of `clavilux_raw::colour` has it).
///
/// Of any other file, and of a DNG that says no matrix: one illuminant, D65, of the matrix from
/// XYZ that `LibRaw` gives (`cam_xyz`, of its tables, which are those of the DNGs of Adobe's
/// converter under D65).
///
/// # Errors
/// [`LibRawError::Sensor`] of [`RawError::Singular`]: no matrix is said, or one has no inverse.
pub(crate) fn colour_of(info: &ffi::Info) -> Result<CameraColour, LibRawError> {
    let analog = if info.dng_level_fields & fields::ANALOG_BALANCE != 0 {
        let balance = info.analogbalance.map(f64::from);
        if balance[..3]
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
        {
            colour::diagonal([balance[0], balance[1], balance[2]])
        } else {
            colour::IDENTITY
        }
    } else {
        colour::IDENTITY
    };
    let mut illuminants: Vec<(Option<f64>, Illuminant)> = Vec::new();
    for (which, &marks) in info.dng_color_fields.iter().enumerate() {
        if marks & fields::COLOR_MATRIX == 0 {
            continue;
        }
        let matrix = three(&info.colormatrix[which]);
        let calibration = if marks & fields::CALIBRATION != 0 {
            three(&info.calibration[which])
        } else {
            colour::IDENTITY
        };
        let from_xyz = colour::product(&analog, &colour::product(&calibration, &matrix));
        let forward = (marks & fields::FORWARD_MATRIX != 0 && is_diagonal(&calibration))
            .then(|| three(&info.forwardmatrix[which]))
            .filter(|forward| colour::inverse(forward).is_some());
        let temperature = if marks & fields::ILLUMINANT == 0 {
            None
        } else {
            temperature_of_illuminant(info.illuminant[which])
        };
        if colour::inverse(&from_xyz).is_none() {
            return Err(RawError::Singular.into());
        }
        illuminants.push((
            temperature,
            Illuminant {
                temperature: temperature.unwrap_or(6504.0),
                from_xyz,
                forward,
            },
        ));
    }
    if illuminants.len() == 2 && illuminants.iter().any(|(said, _)| said.is_none()) {
        // An illuminant that says no temperature is left out beside one that says one; of two
        // that say none, the second is kept (`ColorMatrix2`, of D65 in the files of Adobe's
        // converter), as D65.
        let keep = illuminants
            .iter()
            .position(|(said, _)| said.is_some())
            .unwrap_or(1);
        let kept = illuminants.swap_remove(keep);
        illuminants = vec![kept];
    }
    let mut chosen = illuminants.into_iter().map(|(_, illuminant)| illuminant);
    if let Some(first) = chosen.next() {
        return Ok(CameraColour::Calibrated(Calibration {
            first,
            second: chosen.next(),
        }));
    }
    let from_xyz = three(&info.cam_xyz);
    if from_xyz.iter().flatten().all(|value| *value == 0.0) || colour::inverse(&from_xyz).is_none()
    {
        return Err(RawError::Singular.into());
    }
    Ok(CameraColour::Calibrated(Calibration {
        first: Illuminant {
            temperature: 6504.0,
            from_xyz,
            forward: None,
        },
        second: None,
    }))
}

/// A value that a file says: none where it is 0, below it or not a number, as `LibRaw` leaves
/// what a file does not say.
fn positive(value: f32) -> Option<f32> {
    (value.is_finite() && value > 0.0).then_some(value)
}

/// A string of C in a field of a fixed size, as [`text_of`] reads it; none where it is empty.
fn said_text(field: &[u8]) -> Option<String> {
    Some(text_of(field)).filter(|text| !text.is_empty())
}

/// The lens that a file names: the name that its EXIF gives it, else the one of its maker's
/// notes.
fn lens_of(info: &ffi::Info) -> Option<String> {
    said_text(&info.lens).or_else(|| said_text(&info.makernotes_lens))
}

/// The focal length in 35 mm film that a file says: that of its EXIF (a whole number of
/// millimetres), else that of its maker's notes.
fn focal_35_of(info: &ffi::Info) -> Option<f32> {
    let exif = (info.focal_35 > 0).then_some(info.focal_35 as f32);
    exif.or_else(|| positive(info.makernotes_focal_35))
}

/// What a file says of its camera and its lens, of what `LibRaw` read when it opened it, whatever
/// is behind its sensor.
#[must_use]
pub(crate) fn metadata_of(info: &ffi::Info) -> Metadata {
    Metadata {
        make: text_of(&info.make),
        model: text_of(&info.model),
        lens: lens_of(info),
        lens_maker: said_text(&info.lens_make),
        focal_length: positive(info.focal_len),
        focal_35: focal_35_of(info),
        aperture: positive(info.aperture),
    }
}

/// What a file says of itself beside its sensor.
///
/// # Errors
/// [`LibRawError::Pattern`] and the others of [`cfa_of`].
pub(crate) fn described_of(info: &ffi::Info) -> Result<Described, LibRawError> {
    let cfa = cfa_of(info)?;
    let size = area_of(info).map_or((info.width, info.height), |area| (area.width, area.height));
    Ok(Described {
        make: text_of(&info.make),
        model: text_of(&info.model),
        dng_version: info.dng_version,
        flip: info.flip,
        size,
        bits: bits_of(info),
        cfa,
        iso: positive(info.iso_speed),
        shutter: positive(info.shutter),
        aperture: positive(info.aperture),
        focal_length: positive(info.focal_len),
        lens: lens_of(info),
        lens_maker: said_text(&info.lens_make),
        focal_35: focal_35_of(info),
        taken: (info.timestamp > 0).then_some(info.timestamp),
        decoder: text_of(&info.decoder),
        as_shot: as_shot_of(info),
        colour: colour_of(info).ok(),
    })
}

#[cfg(test)]
mod tests;
