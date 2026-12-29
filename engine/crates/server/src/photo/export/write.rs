//! The file of an exported photo, written as its rows are made, none of it held whole: a JPEG
//! (`jpeg-encoder`), a PNG (`png`) or a TIFF (written here), each of 8 bits a sample or (PNG and
//! TIFF) 16, R'G'B' of the space that it is written in, with its ICC profile and its EXIF, and
//! its XMP where it has any.
//!
//! - JPEG: baseline, of the quality asked for (its chroma at half the width and height below
//!   90, whole from 90, as `jpeg-encoder` chooses); EXIF in APP1 (`Exif\0\0`), XMP in APP1
//!   (`http://ns.adobe.com/xap/1.0/\0`), the profile in APP2 (`ICC_PROFILE`). A segment holds
//!   at most 65533 bytes: EXIF larger than that is written without its maker's note, and
//!   without either where it is larger still; XMP larger than that is not written. Each that
//!   is left out is told (`maker_note_dropped`, `exif_dropped`, `xmp_dropped`).
//! - PNG: `iCCP`, `eXIf`, and `iTXt` of the XMP (`XML:com.adobe.xmp`), of the title (`Title`)
//!   and of the caption (`Description`); samples of 16 bits big-endian, as PNG has them.
//! - TIFF: baseline, uncompressed, in strips of about 64 KiB, in the byte order of the EXIF of
//!   the original (little-endian where it has none); the profile in tag 34675 and the XMP in
//!   tag 700, the fields of EXIF in the main directory and those it points at. A classic TIFF
//!   counts its places in 32 bits: a photo whose file would be larger than 4 GiB is refused
//!   (`too_large`).

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use clavilux_media::photo::{code16, code8, Converter};
use jpeg_encoder::{rgb_to_ycbcr, Encoder, ImageBuffer, JpegColorType};
use serde::Deserialize;
use serde_json::json;

use super::ifd::{self, Entry, Order, Tree};
use super::pixels::{cancelled, Pixels};
use crate::rpc::{self, Fault};

/// The most bytes of the data of a segment of a JPEG.
const SEGMENT: usize = 65533;

/// The mark of XMP in a segment APP1 of a JPEG.
const XMP_MARK: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// The format of an exported photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Jpeg,
    Png,
    Tiff,
}

impl Format {
    pub(super) fn protocol_name(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Tiff => "tiff",
        }
    }
    /// The extension of its files.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::Tiff => "tif",
        }
    }
}

/// How a photo's pixels are written.
pub struct Encoding<'c> {
    pub format: Format,
    /// Of a JPEG, from 1 to 100.
    pub quality: u8,
    /// Samples of 16 bits (PNG and TIFF), else of 8.
    pub sixteen: bool,
    pub converter: &'c Converter,
}

/// What a photo's file says besides its pixels.
pub struct Meta {
    /// The ICC profile of the space that it is written in.
    pub icc: Vec<u8>,
    /// Its EXIF, in `order`; and the same without the maker's note, for a JPEG whose EXIF
    /// would not fit in a segment.
    pub exif: Tree,
    pub lean: Tree,
    pub order: Order,
    pub xmp: Option<String>,
    pub title: String,
    pub caption: String,
}

/// The refusal of a file that cannot be written as it is made.
fn not_written(message: &dyn std::fmt::Display) -> Fault {
    Fault::new(
        rpc::REFUSED,
        format!("the file cannot be written: {message}"),
    )
    .with_data(json!({"reason": "write"}))
}

/// The refusal of a photo too large for its format.
#[must_use]
pub fn too_large(message: String) -> Fault {
    Fault::params(message).with_data(json!({"reason": "too_large"}))
}

/// `row` made the codes of the space of `converter`, from 0 to 1.
fn codes(converter: &Converter, row: &[f32]) -> Result<Vec<f32>, Fault> {
    let mut codes = vec![0.0; row.len()];
    converter
        .convert(row, &mut codes)
        .map_err(|error| crate::probe::drawing(&error.to_string()))?;
    Ok(codes)
}

/// Write the photo whose rows `pixels` makes into `out` as `encoding` says, with `meta`,
/// telling `progress` how much is written (from 0 to 1) as it goes. Gives what was left out
/// (see the module).
///
/// # Errors
/// The export was cancelled, a row cannot be drawn, or the file cannot be written.
pub fn write(
    pixels: &mut Pixels,
    encoding: &Encoding,
    meta: &Meta,
    out: &mut dyn Write,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<&'static str>, Fault> {
    match encoding.format {
        Format::Jpeg => jpeg(pixels, encoding, meta, out, cancel, progress),
        Format::Png => png(pixels, encoding, meta, out, cancel, progress),
        Format::Tiff => tiff(pixels, encoding, meta, out, cancel, progress),
    }
}

/// What makes a writer fail once the rows cannot be made or the export is cancelled, so that
/// the encoder of JPEG, which cannot be told so, stops.
struct Stopping<'s> {
    out: &'s mut dyn Write,
    stop: &'s Cell<bool>,
    cancel: &'s AtomicBool,
}

impl Write for Stopping<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.stop.get() || self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::other("the export stopped"));
        }
        self.out.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The rows that the encoder of JPEG reads, made as it asks for them.
struct Pulled<'p, 'a> {
    width: u16,
    height: u16,
    pull: RefCell<Pull<'p, 'a>>,
}

struct Pull<'p, 'a> {
    pixels: &'p mut Pixels<'a>,
    converter: &'p Converter,
    /// The row that is made next.
    next: u32,
    /// The last row made, R'G'B' of 8 bits: what the encoder is given again for the rows that
    /// it reads below the photo (to fill its last blocks), and after a row could not be made.
    last: Vec<u8>,
    /// Why a row could not be made, where one could not.
    error: &'p RefCell<Option<Fault>>,
    stop: &'p Cell<bool>,
    progress: &'p mut dyn FnMut(f64),
}

impl ImageBuffer for Pulled<'_, '_> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }

    fn width(&self) -> u16 {
        self.width
    }

    fn height(&self) -> u16 {
        self.height
    }

    fn fill_buffers(&self, y: u16, buffers: &mut [Vec<u8>; 4]) {
        let mut pull = self.pull.borrow_mut();
        let pull = &mut *pull;
        let converter = pull.converter;
        while u32::from(y) >= pull.next && pull.error.borrow().is_none() {
            match pull.pixels.row().and_then(|row| codes(converter, &row)) {
                Ok(codes) => {
                    for (byte, code) in pull.last.iter_mut().zip(&codes) {
                        *byte = code8(*code);
                    }
                    pull.next += 1;
                    (pull.progress)(pull.pixels.done());
                }
                Err(error) => {
                    *pull.error.borrow_mut() = Some(error);
                    pull.stop.set(true);
                }
            }
        }
        for rgb in pull.last.as_chunks::<3>().0 {
            let (luma, blue, red) = rgb_to_ycbcr(rgb[0], rgb[1], rgb[2]);
            buffers[0].push(luma);
            buffers[1].push(blue);
            buffers[2].push(red);
        }
    }
}

/// The data of segment APP1 of `exif` (in `order`), where it fits in one.
fn exif_segment(exif: &Tree, order: Order) -> Option<Vec<u8>> {
    let bytes = ifd::exif_bytes(exif, order);
    // `Exif\0\0` goes before it.
    (bytes.len() + 6 <= SEGMENT).then_some(bytes)
}

fn jpeg(
    pixels: &mut Pixels,
    encoding: &Encoding,
    meta: &Meta,
    out: &mut dyn Write,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<&'static str>, Fault> {
    let (width, height) = pixels.size();
    let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(too_large(format!(
            "a JPEG is at most 65535 pixels a side, not {width}×{height}"
        )));
    };
    let stop = Cell::new(false);
    let mut encoder = Encoder::new(
        Stopping {
            out,
            stop: &stop,
            cancel,
        },
        encoding.quality.clamp(1, 100),
    );
    let mut left_out = Vec::new();
    let exif = exif_segment(&meta.exif, meta.order).or_else(|| {
        let lean = exif_segment(&meta.lean, meta.order);
        left_out.push(if lean.is_some() {
            "maker_note_dropped"
        } else {
            "exif_dropped"
        });
        lean
    });
    if let Some(exif) = exif {
        encoder
            .add_exif_metadata(&exif)
            .map_err(|error| not_written(&error))?;
    }
    if let Some(xmp) = &meta.xmp {
        let mut segment = XMP_MARK.to_vec();
        segment.extend(xmp.as_bytes());
        if segment.len() <= SEGMENT {
            encoder
                .add_app_segment(1, segment)
                .map_err(|error| not_written(&error))?;
        } else {
            left_out.push("xmp_dropped");
        }
    }
    encoder
        .add_icc_profile(&meta.icc)
        .map_err(|error| not_written(&error))?;
    let failure = RefCell::new(None);
    let pulled = Pulled {
        width,
        height,
        pull: RefCell::new(Pull {
            pixels,
            converter: encoding.converter,
            next: 0,
            last: vec![0; usize::from(width) * 3],
            error: &failure,
            stop: &stop,
            progress,
        }),
    };
    let written = encoder.encode_image(pulled);
    if let Some(error) = failure.into_inner() {
        return Err(error);
    }
    if cancel.load(Ordering::Acquire) {
        return Err(cancelled());
    }
    written.map_err(|error| not_written(&error))?;
    Ok(left_out)
}

fn png(
    pixels: &mut Pixels,
    encoding: &Encoding,
    meta: &Meta,
    out: &mut dyn Write,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<&'static str>, Fault> {
    let (width, height) = pixels.size();
    let mut info = png::Info::with_size(width, height);
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = if encoding.sixteen {
        png::BitDepth::Sixteen
    } else {
        png::BitDepth::Eight
    };
    info.icc_profile = Some(Cow::Borrowed(meta.icc.as_slice()));
    info.exif_metadata = Some(Cow::Owned(ifd::exif_bytes(&meta.exif, meta.order)));
    let mut encoder = png::Encoder::with_info(out, info).map_err(|error| not_written(&error))?;
    let texts = [
        ("XML:com.adobe.xmp", meta.xmp.clone().unwrap_or_default()),
        ("Title", meta.title.clone()),
        ("Description", meta.caption.clone()),
    ];
    for (keyword, text) in texts {
        if !text.is_empty() {
            encoder
                .add_itxt_chunk(keyword.to_owned(), text)
                .map_err(|error| not_written(&error))?;
        }
    }
    let mut writer = encoder
        .write_header()
        .map_err(|error| not_written(&error))?;
    let mut stream = writer
        .stream_writer()
        .map_err(|error| not_written(&error))?;
    let samples = if encoding.sixteen { 2 } else { 1 };
    let mut bytes = Vec::with_capacity(width as usize * 3 * samples);
    for _ in 0..height {
        if cancel.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        let codes = codes(encoding.converter, &pixels.row()?)?;
        bytes.clear();
        if encoding.sixteen {
            bytes.extend(codes.iter().flat_map(|code| code16(*code).to_be_bytes()));
        } else {
            bytes.extend(codes.iter().map(|code| code8(*code)));
        }
        stream
            .write_all(&bytes)
            .map_err(|error| not_written(&error))?;
        progress(pixels.done());
    }
    stream.finish().map_err(|error| not_written(&error))?;
    writer.finish().map_err(|error| not_written(&error))?;
    Ok(Vec::new())
}

/// The directories of a TIFF of `width` × `height` pixels of `sixteen` bits or 8, in strips of
/// `rows` rows each `strip` bytes long (the last shorter) from place 8, with `meta`.
fn tiff_tree(
    meta: &Meta,
    (width, height): (u32, u32),
    sixteen: bool,
    rows: u32,
    strip: u64,
) -> Tree {
    let order = meta.order;
    let mut tree = meta.exif.clone();
    let bits = if sixteen { 16 } else { 8 };
    let row_bytes = strip / u64::from(rows);
    let strips = height.div_ceil(rows);
    let offsets: Vec<u32> = (0..strips)
        .map(|at| u32::try_from(8 + u64::from(at) * strip).unwrap_or(u32::MAX))
        .collect();
    let counts: Vec<u32> = (0..strips)
        .map(|at| {
            let rows_in = rows.min(height - at * rows);
            u32::try_from(u64::from(rows_in) * row_bytes).unwrap_or(u32::MAX)
        })
        .collect();
    let main = &mut tree.main;
    main.set(Entry::longs(order, 256, &[width]));
    main.set(Entry::longs(order, 257, &[height]));
    main.set(Entry::shorts(order, 258, &[bits, bits, bits]));
    main.set(Entry::shorts(order, 259, &[1]));
    main.set(Entry::shorts(order, 262, &[2]));
    main.set(Entry::longs(order, 273, &offsets));
    main.set(Entry::shorts(order, 277, &[3]));
    main.set(Entry::longs(order, 278, &[rows]));
    main.set(Entry::longs(order, 279, &counts));
    main.set(Entry::shorts(order, 284, &[1]));
    if !main.has(282) || !main.has(283) || !main.has(296) {
        main.set(Entry::rationals(order, 282, &[(72, 1)]));
        main.set(Entry::rationals(order, 283, &[(72, 1)]));
        main.set(Entry::shorts(order, 296, &[2]));
    }
    main.set(Entry::bytes(34675, &meta.icc, true));
    if let Some(xmp) = &meta.xmp {
        main.set(Entry::bytes(700, xmp.as_bytes(), false));
    }
    tree
}

fn tiff(
    pixels: &mut Pixels,
    encoding: &Encoding,
    meta: &Meta,
    out: &mut dyn Write,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<&'static str>, Fault> {
    let (width, height) = pixels.size();
    let order = meta.order;
    let samples: u64 = if encoding.sixteen { 2 } else { 1 };
    let row_bytes = u64::from(width) * 3 * samples;
    let rows =
        u32::try_from((65_536 / row_bytes.max(1)).clamp(1, u64::from(height.max(1)))).unwrap_or(1);
    let strip = row_bytes * u64::from(rows);
    let image = row_bytes * u64::from(height);
    let directories_at = 8 + image + image % 2;
    let tree = tiff_tree(meta, (width, height), encoding.sixteen, rows, strip);
    let within = u32::try_from(directories_at)
        .ok()
        .filter(|at| u32::try_from(u64::from(*at) + tree.size()).is_ok());
    let Some(at) = within else {
        return Err(too_large(format!(
            "a TIFF of {width}×{height} pixels would be larger than the 4 GiB that a TIFF holds"
        )));
    };
    out.write_all(&order.header())
        .map_err(|error| not_written(&error))?;
    out.write_all(&order.u32(at))
        .map_err(|error| not_written(&error))?;
    let mut bytes = Vec::with_capacity(usize::try_from(row_bytes).unwrap_or(0));
    for _ in 0..height {
        if cancel.load(Ordering::Acquire) {
            return Err(cancelled());
        }
        let codes = codes(encoding.converter, &pixels.row()?)?;
        bytes.clear();
        if encoding.sixteen {
            bytes.extend(codes.iter().flat_map(|code| order.u16(code16(*code))));
        } else {
            bytes.extend(codes.iter().map(|code| code8(*code)));
        }
        out.write_all(&bytes).map_err(|error| not_written(&error))?;
        progress(pixels.done());
    }
    if image % 2 == 1 {
        out.write_all(&[0]).map_err(|error| not_written(&error))?;
    }
    out.write_all(&tree.write(order, at))
        .map_err(|error| not_written(&error))?;
    out.flush().map_err(|error| not_written(&error))?;
    Ok(Vec::new())
}
