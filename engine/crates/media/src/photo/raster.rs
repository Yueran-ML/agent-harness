//! JPEG, PNG, TIFF and WebP, read with the crate `image`: their pixels at the depth of the file,
//! their ICC profile, their EXIF and its orientation.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits};

use super::exif_bound::bounded;
use super::{Channels, Format, Orientation, Pixels, Samples, Still, MOST_BYTES};
use crate::MediaError;

/// Read a still of `format` from its bytes (see [`super::decode`]).
pub(super) fn decode(bytes: &[u8], format: Format) -> Result<Still, MediaError> {
    let kind = match format {
        Format::Jpeg => ImageFormat::Jpeg,
        Format::Png => ImageFormat::Png,
        Format::Tiff => ImageFormat::Tiff,
        Format::Webp => ImageFormat::WebP,
        Format::Heif | Format::Avif => {
            return Err(MediaError::Unsupported(
                "HEIF and AVIF are read with libav".into(),
            ))
        }
        Format::Raw => {
            return Err(MediaError::Unsupported(
                "camera raw is read with LibRaw".into(),
            ))
        }
    };
    // Of a TIFF, its first directory and those it points to hold its EXIF. EXIF that says more
    // than a photo has is not read at all (`exif_bound`).
    let read = if format == Format::Tiff {
        exif::Reader::new()
            .read_from_container(&mut Cursor::new(bytes))
            .ok()
    } else {
        None
    };
    let refused = read.as_ref().is_some_and(|read| !bounded(read));
    let container = read.filter(|_| !refused);
    if container.as_ref().is_some_and(is_dng) {
        return Err(MediaError::Unsupported(
            "it is camera raw (DNG), which is not read as a still".into(),
        ));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), kind);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(failed)?;
    let icc = decoder.icc_profile().map_err(failed)?;
    let exif = match &container {
        Some(read) => exif_of_tiff(read),
        None if refused => None,
        None => decoder.exif_metadata().map_err(failed)?.map(without_prefix),
    }
    .filter(|exif| !exif.is_empty());
    let original = decoder.original_color_type();
    let image = DynamicImage::from_decoder(decoder).map_err(failed)?;
    let orientation = exif
        .as_deref()
        .and_then(|exif| super::metadata(exif).ok())
        .and_then(|metadata| metadata.orientation)
        .unwrap_or(Orientation::UPRIGHT);
    let bits = u8::try_from(original.bits_per_pixel() / u16::from(original.channel_count().max(1)))
        .unwrap_or(8);
    Ok(Still {
        format,
        pixels: pixels(image),
        bits,
        orientation,
        icc: icc.filter(|icc| !icc.is_empty()),
        codes: None,
        exif,
    })
}

/// EXIF as a structure of TIFF from its header on: some writers of WebP keep the `Exif\0\0` that
/// comes before it in a JPEG, which is taken away.
fn without_prefix(exif: Vec<u8>) -> Vec<u8> {
    match exif.strip_prefix(b"Exif\0\0") {
        Some(rest) => rest.to_vec(),
        None => exif,
    }
}

/// The tags of the first directory of a TIFF that are of the photograph, not of its pixels or of
/// how large it is printed (as EXIF 2.32 lists those of the first directory of a JPEG): the
/// description, the camera, the orientation, the software, the time, the artist and the
/// copyright.
const TIFF_TAGS: [u16; 8] = [
    0x010e, 0x010f, 0x0110, 0x0112, 0x0131, 0x0132, 0x013b, 0x8298,
];

/// The EXIF of a TIFF, written as a structure of TIFF of its own: the tags of its first
/// directory that are of the photograph ([`TIFF_TAGS`]), and its directories of EXIF, of GPS
/// and of interoperability, without the tags of its pixels, its ICC profile (which is read
/// apart) or anything else of the file. None where it has none of them, or says more than a
/// photo has ([`bounded`]).
fn exif_of_tiff(read: &exif::Exif) -> Option<Vec<u8>> {
    if !bounded(read) {
        return None;
    }
    let kept: Vec<&exif::Field> = read
        .fields()
        .filter(|field| field.ifd_num == exif::In::PRIMARY)
        .filter(|field| match field.tag.context() {
            exif::Context::Tiff => TIFF_TAGS.contains(&field.tag.number()),
            exif::Context::Exif | exif::Context::Gps | exif::Context::Interop => true,
            _ => false,
        })
        .collect();
    if kept.is_empty() {
        return None;
    }
    let mut writer = exif::experimental::Writer::new();
    for field in &kept {
        writer.push_field(field);
    }
    let mut out = Cursor::new(Vec::new());
    writer.write(&mut out, read.little_endian()).ok()?;
    Some(out.into_inner())
}

/// The EXIF of the raw file of a camera that is a TIFF (DNG, CR2, NEF, ARW, PEF and the others
/// of TIFF), as [`exif_of_tiff`] writes that of a TIFF; none of one that is not a TIFF, or that
/// has none.
pub(crate) fn exif_of_raw(bytes: &[u8]) -> Option<Vec<u8>> {
    let read = exif::Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .ok()?;
    exif_of_tiff(&read).filter(|exif| !exif.is_empty())
}

/// Whether the EXIF of a TIFF says that it is camera raw: DNG, whose first directory may be a
/// small picture before the raw one. Only EXIF that is [`bounded`] is looked at whole.
fn is_dng(read: &exif::Exif) -> bool {
    bounded(read) && read.fields().any(|field| field.tag.number() == 0xc612)
}

/// The pixels of a picture that `image` read, at its depth.
fn pixels(image: DynamicImage) -> Pixels {
    let (width, height) = (image.width(), image.height());
    let (channels, samples) = match image {
        DynamicImage::ImageLuma8(image) => (Channels::Gray, Samples::U8(image.into_raw())),
        DynamicImage::ImageLumaA8(image) => (Channels::GrayAlpha, Samples::U8(image.into_raw())),
        DynamicImage::ImageRgb8(image) => (Channels::Rgb, Samples::U8(image.into_raw())),
        DynamicImage::ImageRgba8(image) => (Channels::Rgba, Samples::U8(image.into_raw())),
        DynamicImage::ImageLuma16(image) => (Channels::Gray, Samples::U16(image.into_raw())),
        DynamicImage::ImageLumaA16(image) => (Channels::GrayAlpha, Samples::U16(image.into_raw())),
        DynamicImage::ImageRgb16(image) => (Channels::Rgb, Samples::U16(image.into_raw())),
        DynamicImage::ImageRgba16(image) => (Channels::Rgba, Samples::U16(image.into_raw())),
        DynamicImage::ImageRgb32F(image) => (Channels::Rgb, Samples::F32(image.into_raw())),
        DynamicImage::ImageRgba32F(image) => (Channels::Rgba, Samples::F32(image.into_raw())),
        // Any other that a later `image` may give, as floats, nothing of it lost.
        other => (
            Channels::Rgba,
            Samples::F32(other.into_rgba32f().into_raw()),
        ),
    };
    Pixels {
        width,
        height,
        channels,
        samples,
    }
}

/// What a failure of `image` is, for the engine.
fn failed(error: ImageError) -> MediaError {
    match error {
        ImageError::Limits(_) => {
            MediaError::Unsupported("its picture is larger than a still may be".into())
        }
        ImageError::Unsupported(error) => MediaError::Unsupported(error.to_string()),
        ImageError::IoError(error) => {
            MediaError::Decode(format!("it ends before its picture does: {error}"))
        }
        other => MediaError::Decode(other.to_string()),
    }
}
