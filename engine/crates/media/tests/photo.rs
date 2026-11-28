//! Photographs read whole (`photo::decode`): every format at the depth of its file, the eight
//! orientations of EXIF, what EXIF says, ICC profiles made linear BT.2020 as Little CMS makes
//! them, HEIF and AVIF of one picture and of a grid of tiles, files that are broken; and the
//! orientation of a still as the facts of its media and its decoder have it.
//!
//! JPEG, PNG, TIFF and WebP are made here with the encoders of `image` and `tiff`, their EXIF and
//! ICC profiles put in by hand. HEIF and AVIF are put together here from pictures that the
//! `ffmpeg` of the command line codes (`support`), since it writes no HEIF, and no grid of AVIF.

#![allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::type_complexity,
    clippy::trivially_copy_pass_by_ref,
    reason = "files made by hand byte by byte, and what is read of them in turn"
)]

mod support;

use std::io::Cursor;
use std::path::{Path, PathBuf};

use columbina_media::photo::{self, Channels, Format, Orientation, Pixels, Samples, Still};
use columbina_media::{Hardware, MediaError, VideoDecoder};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ImageBuffer, ImageEncoder};
use support::{media, Sample, TILE_COLOURS};

// --- files ----------------------------------------------------------------------------------

/// Write `bytes` as `name` in `dir`.
fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Read a still made of `bytes`, named `name`.
fn read(bytes: &[u8], name: &str) -> Result<Still, MediaError> {
    let dir = tempfile::tempdir().unwrap();
    photo::decode(&write(dir.path(), name, bytes))
}

fn png(image: &DynamicImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn png_with_icc(image: &DynamicImage, icc: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = PngEncoder::new(&mut out);
    encoder.set_icc_profile(icc.to_vec()).unwrap();
    image.write_with_encoder(encoder).unwrap();
    out
}

fn jpeg(image: &DynamicImage) -> Vec<u8> {
    let mut out = Vec::new();
    image
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 100))
        .unwrap();
    out
}

fn webp(image: &DynamicImage) -> Vec<u8> {
    let mut out = Vec::new();
    image
        .write_with_encoder(WebPEncoder::new_lossless(&mut out))
        .unwrap();
    out
}

fn tiff(image: &DynamicImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Tiff).unwrap();
    out.into_inner()
}

/// A JPEG with EXIF (APP1) and an ICC profile (APP2) put after its first segment of JFIF.
fn jpeg_with(jpeg: &[u8], exif: Option<&[u8]>, icc: Option<&[u8]>) -> Vec<u8> {
    assert_eq!(jpeg[..2], [0xff, 0xd8]);
    let mut at = 2;
    if jpeg[2..4] == [0xff, 0xe0] {
        at += 2 + usize::from(u16::from_be_bytes([jpeg[4], jpeg[5]]));
    }
    let mut out = jpeg[..at].to_vec();
    let mut segment = |marker: u8, payload: &[u8]| {
        out.extend_from_slice(&[0xff, marker]);
        out.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
        out.extend_from_slice(payload);
    };
    if let Some(exif) = exif {
        segment(0xe1, &[b"Exif\0\0".as_slice(), exif].concat());
    }
    if let Some(icc) = icc {
        segment(0xe2, &[b"ICC_PROFILE\0\x01\x01".as_slice(), icc].concat());
    }
    out.extend_from_slice(&jpeg[at..]);
    out
}

/// The CRC of PNG.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A PNG with a chunk `eXIf` after its header.
fn png_with_exif(png: &[u8], exif: &[u8]) -> Vec<u8> {
    let at = 8 + 25;
    assert_eq!(&png[12..16], b"IHDR");
    let mut chunk = u32::try_from(exif.len()).unwrap().to_be_bytes().to_vec();
    let body = [b"eXIf".as_slice(), exif].concat();
    chunk.extend_from_slice(&body);
    chunk.extend_from_slice(&crc32(&body).to_be_bytes());
    [&png[..at], &chunk, &png[at..]].concat()
}

/// A WebP of the extended format: its picture (of a simple WebP) with a chunk `VP8X`, and an
/// ICC profile and EXIF where they are given.
fn webp_with(webp: &[u8], size: (u32, u32), exif: Option<&[u8]>, icc: Option<&[u8]>) -> Vec<u8> {
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    let riff = |kind: &[u8], data: &[u8]| {
        let mut chunk = kind.to_vec();
        chunk.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        chunk.extend_from_slice(data);
        if data.len() % 2 == 1 {
            chunk.push(0);
        }
        chunk
    };
    let mut flags = 0_u8;
    if icc.is_some() {
        flags |= 0x20;
    }
    if exif.is_some() {
        flags |= 0x08;
    }
    let mut header = vec![flags, 0, 0, 0];
    header.extend_from_slice(&(size.0 - 1).to_le_bytes()[..3]);
    header.extend_from_slice(&(size.1 - 1).to_le_bytes()[..3]);
    let mut body = b"WEBP".to_vec();
    body.extend(riff(b"VP8X", &header));
    if let Some(icc) = icc {
        body.extend(riff(b"ICCP", icc));
    }
    body.extend_from_slice(&webp[12..]);
    if let Some(exif) = exif {
        body.extend(riff(b"EXIF", exif));
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend(body);
    out
}

/// A TIFF of R'G'B' of 16 bits, with the tag of orientation and an ICC profile where they are
/// given.
fn tiff_with(
    width: u32,
    height: u32,
    rgb: &[u16],
    orientation: Option<u16>,
    icc: Option<&[u8]>,
) -> Vec<u8> {
    use tiff::encoder::{colortype, TiffEncoder};
    use tiff::tags::Tag;
    let mut out = Cursor::new(Vec::new());
    {
        let mut encoder = TiffEncoder::new(&mut out).unwrap();
        let mut image = encoder
            .new_image::<colortype::RGB16>(width, height)
            .unwrap();
        if let Some(orientation) = orientation {
            image
                .encoder()
                .write_tag(Tag::Orientation, orientation)
                .unwrap();
        }
        if let Some(icc) = icc {
            image.encoder().write_tag(Tag::IccProfile, icc).unwrap();
        }
        image.write_data(rgb).unwrap();
    }
    out.into_inner()
}

// --- EXIF -----------------------------------------------------------------------------------

/// An entry of a directory of TIFF: its tag, its type, how many values, and their bytes.
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    value: Vec<u8>,
}

fn short(tag: u16, value: u16) -> Entry {
    Entry {
        tag,
        kind: 3,
        count: 1,
        value: value.to_le_bytes().to_vec(),
    }
}

fn long(tag: u16, value: u32) -> Entry {
    Entry {
        tag,
        kind: 4,
        count: 1,
        value: value.to_le_bytes().to_vec(),
    }
}

fn byte(tag: u16, value: u8) -> Entry {
    Entry {
        tag,
        kind: 1,
        count: 1,
        value: vec![value],
    }
}

fn ascii(tag: u16, text: &str) -> Entry {
    let mut value = text.as_bytes().to_vec();
    value.push(0);
    Entry {
        tag,
        kind: 2,
        count: u32::try_from(value.len()).unwrap(),
        value,
    }
}

fn rationals(tag: u16, values: &[(u32, u32)]) -> Entry {
    let value = values
        .iter()
        .flat_map(|&(num, den)| [num.to_le_bytes(), den.to_le_bytes()].concat())
        .collect();
    Entry {
        tag,
        kind: 5,
        count: u32::try_from(values.len()).unwrap(),
        value,
    }
}

/// The bytes of a directory and its values, at `at` in the structure; the next directory at
/// `next` (0 for none).
fn directory(mut entries: Vec<Entry>, at: usize, next: u32) -> Vec<u8> {
    entries.sort_by_key(|entry| entry.tag);
    let mut out = u16::try_from(entries.len()).unwrap().to_le_bytes().to_vec();
    let mut values = Vec::new();
    let after = at + 2 + 12 * entries.len() + 4;
    for entry in &entries {
        out.extend_from_slice(&entry.tag.to_le_bytes());
        out.extend_from_slice(&entry.kind.to_le_bytes());
        out.extend_from_slice(&entry.count.to_le_bytes());
        if entry.value.len() <= 4 {
            let mut inline = entry.value.clone();
            inline.resize(4, 0);
            out.extend(inline);
        } else {
            out.extend_from_slice(&u32::try_from(after + values.len()).unwrap().to_le_bytes());
            values.extend_from_slice(&entry.value);
            if values.len() % 2 == 1 {
                values.push(0);
            }
        }
    }
    out.extend_from_slice(&next.to_le_bytes());
    out.extend(values);
    out
}

/// How many bytes a directory of these entries takes, with its values.
fn directory_size(entries: &[Entry]) -> usize {
    2 + 12 * entries.len()
        + 4
        + entries
            .iter()
            .filter(|entry| entry.value.len() > 4)
            .map(|entry| entry.value.len().next_multiple_of(2))
            .sum::<usize>()
}

/// EXIF, as a structure of TIFF (little-endian) from its header on: a first directory, the
/// directories of EXIF and of GPS where they have entries, and a thumbnail where one is given.
fn exif_of(
    mut first: Vec<Entry>,
    exif: Vec<Entry>,
    gps: Vec<Entry>,
    thumbnail: Option<&[u8]>,
) -> Vec<u8> {
    if !exif.is_empty() {
        first.push(long(0x8769, 0));
    }
    if !gps.is_empty() {
        first.push(long(0x8825, 0));
    }
    let first_at = 8;
    let exif_at = first_at + directory_size(&first);
    let gps_at = exif_at
        + if exif.is_empty() {
            0
        } else {
            directory_size(&exif)
        };
    let thumbnail_at = gps_at
        + if gps.is_empty() {
            0
        } else {
            directory_size(&gps)
        };
    let at = |value: usize| u32::try_from(value).unwrap();
    for entry in &mut first {
        match entry.tag {
            0x8769 => entry.value = at(exif_at).to_le_bytes().to_vec(),
            0x8825 => entry.value = at(gps_at).to_le_bytes().to_vec(),
            _ => {}
        }
    }
    let second = thumbnail.map(|jpeg| {
        let entries = || vec![long(0x0201, 0), long(0x0202, at(jpeg.len()))];
        let jpeg_at = thumbnail_at + directory_size(&entries());
        let mut entries = entries();
        entries[0] = long(0x0201, at(jpeg_at));
        (entries, jpeg)
    });
    let mut out = b"II*\0".to_vec();
    out.extend_from_slice(&8_u32.to_le_bytes());
    let next = if second.is_some() {
        at(thumbnail_at)
    } else {
        0
    };
    out.extend(directory(first, first_at, next));
    if !exif.is_empty() {
        out.extend(directory(exif, exif_at, 0));
    }
    if !gps.is_empty() {
        out.extend(directory(gps, gps_at, 0));
    }
    if let Some((entries, jpeg)) = second {
        out.extend(directory(entries, thumbnail_at, 0));
        out.extend_from_slice(jpeg);
    }
    out
}

/// EXIF that says an orientation alone.
fn oriented(value: u16) -> Vec<u8> {
    exif_of(vec![short(0x0112, value)], Vec::new(), Vec::new(), None)
}

// --- pictures -------------------------------------------------------------------------------

/// A picture of 3 × 2 of grey of 8 bits whose pixels are numbered 10, 20, … row by row.
fn numbered() -> DynamicImage {
    DynamicImage::ImageLuma8(ImageBuffer::from_raw(3, 2, vec![10, 20, 30, 40, 50, 60]).unwrap())
}

/// A picture of 64 × 32 in quadrants of 32 × 16: red, lime; blue, white.
fn quadrants() -> DynamicImage {
    let image = ImageBuffer::from_fn(64, 32, |x, y| {
        image::Rgb(match (x < 32, y < 16) {
            (true, true) => [255, 0, 0],
            (false, true) => [0, 255, 0],
            (true, false) => [0, 0, 255],
            (false, false) => [255, 255, 255],
        })
    });
    DynamicImage::ImageRgb8(image)
}

/// The samples of a pixel, from 0 to 1.
fn pixel(pixels: &Pixels, x: u32, y: u32) -> Vec<f32> {
    let channels = pixels.channels.count();
    let at = (y as usize * pixels.width as usize + x as usize) * channels;
    (at..at + channels)
        .map(|at| pixels.samples.unit(at))
        .collect()
}

fn near(seen: &[f32], wanted: &[f32], within: f32) -> bool {
    seen.len() == wanted.len()
        && seen
            .iter()
            .zip(wanted)
            .all(|(a, b)| (a - b).abs() <= within)
}

// --- formats and depths ---------------------------------------------------------------------

#[test]
fn png_tiff_and_webp_are_read_at_the_depth_of_their_files_sample_for_sample() {
    let rgb8: Vec<u8> = (0..4 * 3 * 3)
        .map(|at| u8::try_from(at * 7 % 256).unwrap())
        .collect();
    let rgb16: Vec<u16> = (0..4 * 3 * 3)
        .map(|at: u32| u16::try_from(at * 1811 % 65536).unwrap())
        .collect();
    let rgba16: Vec<u16> = (0..4 * 3 * 4)
        .map(|at: u32| u16::try_from(at * 1531 % 65536).unwrap())
        .collect();
    let gray16: Vec<u16> = (0..4 * 3)
        .map(|at: u32| u16::try_from(at * 5003 % 65536).unwrap())
        .collect();
    let gray_alpha8: Vec<u8> = (0..4 * 3 * 2)
        .map(|at| u8::try_from(at * 11 % 256).unwrap())
        .collect();
    let floats: Vec<f32> = (0..4 * 3 * 3)
        .map(|at: u16| f32::from(at) / 9.0 - 0.5)
        .collect();
    let rgb8_image = DynamicImage::ImageRgb8(ImageBuffer::from_raw(4, 3, rgb8.clone()).unwrap());
    let rgba8: Vec<u8> = (0..4 * 3 * 4)
        .map(|at| u8::try_from(at * 13 % 256).unwrap())
        .collect();
    let cases: Vec<(&str, Vec<u8>, Format, Channels, Samples, u8)> = vec![
        (
            "rgb8.png",
            png(&rgb8_image),
            Format::Png,
            Channels::Rgb,
            Samples::U8(rgb8.clone()),
            8,
        ),
        (
            "rgb16.png",
            png(&DynamicImage::ImageRgb16(
                ImageBuffer::from_raw(4, 3, rgb16.clone()).unwrap(),
            )),
            Format::Png,
            Channels::Rgb,
            Samples::U16(rgb16.clone()),
            16,
        ),
        (
            "rgba16.png",
            png(&DynamicImage::ImageRgba16(
                ImageBuffer::from_raw(4, 3, rgba16.clone()).unwrap(),
            )),
            Format::Png,
            Channels::Rgba,
            Samples::U16(rgba16.clone()),
            16,
        ),
        (
            "gray16.png",
            png(&DynamicImage::ImageLuma16(
                ImageBuffer::from_raw(4, 3, gray16.clone()).unwrap(),
            )),
            Format::Png,
            Channels::Gray,
            Samples::U16(gray16.clone()),
            16,
        ),
        (
            "gray-alpha8.png",
            png(&DynamicImage::ImageLumaA8(
                ImageBuffer::from_raw(4, 3, gray_alpha8.clone()).unwrap(),
            )),
            Format::Png,
            Channels::GrayAlpha,
            Samples::U8(gray_alpha8),
            8,
        ),
        (
            "rgb8.tiff",
            tiff(&rgb8_image),
            Format::Tiff,
            Channels::Rgb,
            Samples::U8(rgb8.clone()),
            8,
        ),
        (
            "rgb16.tiff",
            tiff(&DynamicImage::ImageRgb16(
                ImageBuffer::from_raw(4, 3, rgb16.clone()).unwrap(),
            )),
            Format::Tiff,
            Channels::Rgb,
            Samples::U16(rgb16),
            16,
        ),
        (
            "float.tiff",
            tiff(&DynamicImage::ImageRgb32F(
                ImageBuffer::from_raw(4, 3, floats.clone()).unwrap(),
            )),
            Format::Tiff,
            Channels::Rgb,
            Samples::F32(floats),
            32,
        ),
        (
            "gray16.tiff",
            tiff(&DynamicImage::ImageLuma16(
                ImageBuffer::from_raw(4, 3, gray16.clone()).unwrap(),
            )),
            Format::Tiff,
            Channels::Gray,
            Samples::U16(gray16),
            16,
        ),
        (
            "rgb8.webp",
            webp(&rgb8_image),
            Format::Webp,
            Channels::Rgb,
            Samples::U8(rgb8),
            8,
        ),
        (
            "rgba8.webp",
            webp(&DynamicImage::ImageRgba8(
                ImageBuffer::from_raw(4, 3, rgba8.clone()).unwrap(),
            )),
            Format::Webp,
            Channels::Rgba,
            Samples::U8(rgba8),
            8,
        ),
    ];
    for (name, bytes, format, channels, samples, bits) in cases {
        let still = read(&bytes, name).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(still.format, format, "{name}");
        assert_eq!((still.pixels.width, still.pixels.height), (4, 3), "{name}");
        assert_eq!(still.pixels.channels, channels, "{name}");
        assert_eq!(still.pixels.samples, samples, "{name}");
        assert_eq!(still.bits, bits, "{name}");
        assert_eq!(still.orientation, Orientation::UPRIGHT, "{name}");
        assert_eq!(
            (still.icc.as_ref(), still.exif.as_ref(), still.codes),
            (None, None, None),
            "{name}"
        );
    }
}

#[test]
fn a_jpeg_is_read_in_bytes_of_its_colours_or_of_grey() {
    let still = read(&jpeg(&quadrants()), "quadrants.jpg").unwrap();
    assert_eq!(still.format, Format::Jpeg);
    assert_eq!(
        (still.pixels.width, still.pixels.height, still.bits),
        (64, 32, 8)
    );
    assert_eq!(still.pixels.channels, Channels::Rgb);
    assert!(matches!(still.pixels.samples, Samples::U8(_)));
    for ((x, y), wanted) in [
        ((8, 4), [1.0, 0.0, 0.0]),
        ((56, 4), [0.0, 1.0, 0.0]),
        ((8, 28), [0.0, 0.0, 1.0]),
        ((56, 28), [1.0, 1.0, 1.0]),
    ] {
        let seen = pixel(&still.pixels, x, y);
        assert!(near(&seen, &wanted, 0.03), "({x}, {y}): {seen:?}");
    }
    let grey = DynamicImage::ImageLuma8(ImageBuffer::from_pixel(16, 16, image::Luma([90])));
    let still = read(&jpeg(&grey), "grey.jpg").unwrap();
    assert_eq!(still.pixels.channels, Channels::Gray);
    assert!(near(
        &pixel(&still.pixels, 8, 8),
        &[90.0 / 255.0],
        2.0 / 255.0
    ));
}

#[test]
fn a_tiff_that_is_camera_raw_is_refused_as_a_still() {
    // A TIFF whose first directory says DNGVersion (50706), as a DNG does.
    let mut out = Cursor::new(Vec::new());
    {
        use tiff::encoder::{colortype, TiffEncoder};
        use tiff::tags::Tag;
        let mut encoder = TiffEncoder::new(&mut out).unwrap();
        let mut image = encoder.new_image::<colortype::RGB8>(2, 2).unwrap();
        image
            .encoder()
            .write_tag(Tag::Unknown(50706), &[1_u8, 4, 0, 0][..])
            .unwrap();
        image.write_data(&[0_u8; 12]).unwrap();
    }
    let error = read(&out.into_inner(), "raw.dng").unwrap_err();
    assert!(matches!(error, MediaError::Unsupported(_)), "{error}");
}

// --- orientation ----------------------------------------------------------------------------

#[test]
fn every_orientation_of_exif_is_read_from_a_png_and_put_upright() {
    // As stored:  10 20 30
    //             40 50 60
    let shown: [(u32, (u32, u32), [u8; 6]); 8] = [
        (1, (3, 2), [10, 20, 30, 40, 50, 60]),
        (2, (3, 2), [30, 20, 10, 60, 50, 40]),
        (3, (3, 2), [60, 50, 40, 30, 20, 10]),
        (4, (3, 2), [40, 50, 60, 10, 20, 30]),
        (5, (2, 3), [10, 40, 20, 50, 30, 60]),
        (6, (2, 3), [40, 10, 50, 20, 60, 30]),
        (7, (2, 3), [60, 30, 50, 20, 40, 10]),
        (8, (2, 3), [30, 60, 20, 50, 10, 40]),
    ];
    for (value, size, samples) in shown {
        let exif = oriented(u16::try_from(value).unwrap());
        let still = read(&png_with_exif(&png(&numbered()), &exif), "numbered.png").unwrap();
        assert_eq!(
            still.orientation,
            Orientation::from_exif(value).unwrap(),
            "{value}"
        );
        assert_eq!(still.exif.as_deref(), Some(exif.as_slice()), "{value}");
        assert_eq!(still.shown_size(), size, "{value}");
        let upright = still.orientation.apply(&still.pixels);
        assert_eq!((upright.width, upright.height), size, "{value}");
        assert_eq!(upright.samples, Samples::U8(samples.to_vec()), "{value}");
    }
}

#[test]
fn the_orientation_of_a_jpeg_a_webp_and_a_tiff_is_read_from_where_each_keeps_it() {
    for value in 1..=8_u16 {
        let bytes = jpeg_with(&jpeg(&quadrants()), Some(&oriented(value)), None);
        let still = read(&bytes, "oriented.jpg").unwrap();
        assert_eq!(still.orientation.exif(), value);
        assert_eq!(still.exif.as_deref(), Some(oriented(value).as_slice()));
    }
    let rgb = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(5, 3, image::Rgb([1, 2, 3])));
    let still = read(
        &webp_with(&webp(&rgb), (5, 3), Some(&oriented(6)), None),
        "oriented.webp",
    )
    .unwrap();
    assert_eq!(still.orientation.exif(), 6);
    assert_eq!(still.shown_size(), (3, 5));
    let still = read(
        &tiff_with(5, 3, &[1000; 45], Some(8), None),
        "oriented.tiff",
    )
    .unwrap();
    assert_eq!(still.orientation.exif(), 8);
    assert_eq!(still.pixels.samples, Samples::U16(vec![1000; 45]));
    // A number that is no orientation is taken as none.
    let still = read(&png_with_exif(&png(&numbered()), &oriented(9)), "nine.png").unwrap();
    assert_eq!(still.orientation, Orientation::UPRIGHT);
}

// --- metadata -------------------------------------------------------------------------------

#[test]
fn what_exif_says_is_read_with_the_place_apart_and_its_thumbnail() {
    let thumbnail = jpeg(&DynamicImage::ImageRgb8(ImageBuffer::from_pixel(
        8,
        8,
        image::Rgb([9, 99, 199]),
    )));
    let exif = exif_of(
        vec![
            ascii(0x010f, "Columbina Optics"),
            ascii(0x0110, "Model One"),
            short(0x0112, 6),
        ],
        vec![
            rationals(0x829a, &[(1, 250)]),
            rationals(0x829d, &[(28, 10)]),
            short(0x8827, 400),
            ascii(0x9003, "2026:11:18 21:30:05"),
            ascii(0x9011, "+08:00"),
            ascii(0x9291, "25"),
            rationals(0x920a, &[(35, 1)]),
            ascii(0xa434, "35mm F1.4"),
        ],
        vec![
            ascii(0x0001, "N"),
            rationals(0x0002, &[(31, 1), (14, 1), (2400, 100)]),
            ascii(0x0003, "E"),
            rationals(0x0004, &[(121, 1), (28, 1), (1800, 100)]),
            byte(0x0005, 1),
            rationals(0x0006, &[(125, 10)]),
        ],
        Some(&thumbnail),
    );
    let still = read(
        &jpeg_with(&jpeg(&quadrants()), Some(&exif), None),
        "taken.jpg",
    )
    .unwrap();
    let read = photo::metadata(still.exif.as_deref().unwrap()).unwrap();
    assert_eq!(read.orientation, Orientation::from_exif(6));
    assert_eq!(read.make.as_deref(), Some("Columbina Optics"));
    assert_eq!(read.model.as_deref(), Some("Model One"));
    assert_eq!(read.lens.as_deref(), Some("35mm F1.4"));
    assert_eq!(read.iso, Some(400));
    assert_eq!(read.exposure, Some([1, 250]));
    assert_eq!(read.aperture, Some(2.8));
    assert_eq!(read.focal_length, Some(35.0));
    let taken = read.taken.unwrap();
    assert_eq!(
        (
            taken.year,
            taken.month,
            taken.day,
            taken.hour,
            taken.minute,
            taken.second
        ),
        (2026, 11, 18, 21, 30, 5)
    );
    assert_eq!(taken.nanosecond, Some(250_000_000));
    assert_eq!(taken.offset, Some(480));
    assert_eq!(taken.rfc3339(), "2026-11-18T21:30:05.25+08:00");
    let gps = read.gps.unwrap();
    assert!(
        (gps.latitude - (31.0 + 14.0 / 60.0 + 24.0 / 3600.0)).abs() < 1e-9,
        "{gps:?}"
    );
    assert!(
        (gps.longitude - (121.0 + 28.0 / 60.0 + 18.0 / 3600.0)).abs() < 1e-9,
        "{gps:?}"
    );
    assert_eq!(gps.altitude, Some(-12.5));
    assert_eq!(read.thumbnail.as_deref(), Some(thumbnail.as_slice()));
    // The thumbnail is a JPEG that can be read.
    let small = read_thumbnail(read.thumbnail.as_deref().unwrap());
    assert_eq!((small.pixels.width, small.pixels.height), (8, 8));

    // Without an offset the time is the camera's own; south and west are below 0; without a
    // thumbnail there is none.
    let exif = exif_of(
        Vec::new(),
        vec![ascii(0x9003, "2001:02:03 04:05:06")],
        vec![
            ascii(0x0001, "S"),
            rationals(0x0002, &[(10, 1), (30, 1), (0, 1)]),
            ascii(0x0003, "W"),
            rationals(0x0004, &[(20, 1), (0, 1), (0, 1)]),
        ],
        None,
    );
    let read = photo::metadata(&exif).unwrap();
    assert_eq!(read.taken.unwrap().rfc3339(), "2001-02-03T04:05:06");
    let gps = read.gps.unwrap();
    assert_eq!(
        (gps.latitude, gps.longitude, gps.altitude),
        (-10.5, -20.0, None)
    );
    assert_eq!(read.thumbnail, None);
    assert_eq!((read.make, read.iso, read.orientation), (None, None, None));
    // Bytes that are no EXIF.
    assert!(matches!(
        photo::metadata(b"not exif"),
        Err(MediaError::Decode(_))
    ));
}

#[test]
fn what_exif_says_is_read_from_a_file_without_its_picture() {
    let dir = tempfile::tempdir().unwrap();
    let exif = exif_of(
        vec![ascii(0x010f, "Columbina Optics"), short(0x0112, 8)],
        vec![
            ascii(0x9003, "2026:11:18 21:30:05"),
            ascii(0x9011, "-05:30"),
            short(0x8827, 100),
        ],
        vec![
            ascii(0x0001, "N"),
            rationals(0x0002, &[(1, 1), (30, 1), (0, 1)]),
            ascii(0x0003, "W"),
            rationals(0x0004, &[(2, 1), (15, 1), (0, 1)]),
        ],
        None,
    );
    // As the picture of the file read whole has it, of a JPEG, a PNG and a WebP alike.
    let picture = quadrants();
    let files = [
        ("taken.jpg", jpeg_with(&jpeg(&picture), Some(&exif), None)),
        ("taken.png", png_with_exif(&png(&picture), &exif)),
        (
            "taken.webp",
            webp_with(&webp(&picture), (64, 32), Some(&exif), None),
        ),
    ];
    for (name, bytes) in files {
        let path = write(dir.path(), name, &bytes);
        let read = photo::metadata_of_file(&path).unwrap().unwrap();
        let whole = photo::decode(&path).unwrap();
        assert_eq!(
            read,
            photo::metadata(whole.exif.as_deref().unwrap()).unwrap(),
            "{name}"
        );
        assert_eq!(read.make.as_deref(), Some("Columbina Optics"), "{name}");
        assert_eq!(read.orientation, Orientation::from_exif(8), "{name}");
        assert_eq!(read.iso, Some(100), "{name}");
        assert_eq!(
            read.taken.unwrap().rfc3339(),
            "2026-11-18T21:30:05-05:30",
            "{name}"
        );
        let gps = read.gps.unwrap();
        assert_eq!((gps.latitude, gps.longitude), (1.5, -2.25), "{name}");
    }
    // A file without EXIF says nothing, and one that is not there cannot be read.
    let plain = write(dir.path(), "plain.png", &png(&picture));
    assert_eq!(photo::metadata_of_file(&plain).unwrap(), None);
    let gone = dir.path().join("gone.jpg");
    assert!(matches!(
        photo::metadata_of_file(&gone),
        Err(MediaError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound
    ));
}

fn read_thumbnail(jpeg: &[u8]) -> Still {
    read(jpeg, "thumbnail.jpg").unwrap()
}

// --- colour ---------------------------------------------------------------------------------

/// How far a value of linear light made by `moxcms` may be from what Little CMS makes of the
/// same pixel: a thousandth of white.
const FROM_LITTLE_CMS: f32 = 1e-3;

/// How far a code of an export made by `moxcms` may be from what Little CMS makes of the same
/// pixel: less than half a step of 8 bits, so that both round to the same code or to its neighbour.
const HALF_A_CODE: f32 = 0.5 / 255.0;

/// D65, as `xyY`.
fn d65() -> lcms2::CIExyY {
    lcms2::CIExyY {
        x: 0.3127,
        y: 0.3290,
        Y: 1.0,
    }
}

/// A profile of RGB of Little CMS: these primaries (x and y of red, green and blue), the white of
/// D65, and one curve for all three.
fn rgb_profile(primaries: [[f64; 2]; 3], curve: &lcms2::ToneCurve) -> lcms2::Profile {
    let xy = |[x, y]: [f64; 2]| lcms2::CIExyY { x, y, Y: 1.0 };
    let primaries = lcms2::CIExyYTRIPLE {
        Red: xy(primaries[0]),
        Green: xy(primaries[1]),
        Blue: xy(primaries[2]),
    };
    lcms2::Profile::new_rgb(&d65(), &primaries, &[curve, curve, curve]).unwrap()
}

/// The curve of sRGB, as Little CMS makes a parametric curve of type 4.
fn srgb_curve() -> lcms2::ToneCurve {
    lcms2::ToneCurve::new_parametric(4, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045])
        .unwrap()
}

/// Linear BT.2020, as Little CMS has it: what the values are held to.
fn linear_rec2020() -> lcms2::Profile {
    rgb_profile(
        [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
        &lcms2::ToneCurve::new(1.0),
    )
}

/// What Little CMS makes of R'G'B' from 0 to 1 in the profile of `icc`, in linear BT.2020: the
/// profile read back from the bytes that the PNG holds, as `moxcms` reads it, so that both read
/// its curves as they are written (a power of 2.2 in 8.8 bits is 563/256).
fn little_cms(icc: &[u8], rgb: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let profile = lcms2::Profile::new_icc(icc).unwrap();
    let transform: lcms2::Transform<[f32; 3], [f32; 3]> = lcms2::Transform::new(
        &profile,
        lcms2::PixelFormat::RGB_FLT,
        &linear_rec2020(),
        lcms2::PixelFormat::RGB_FLT,
        lcms2::Intent::Perceptual,
    )
    .unwrap();
    let mut out = vec![[0.0; 3]; rgb.len()];
    transform.transform_pixels(rgb, &mut out);
    out
}

/// The R'G'B' of 16 bits that the tests of colour convert: every code of a grid of 6 steps a
/// sample, from black to white, and a ramp of grey.
fn test_colours() -> Vec<[u16; 3]> {
    let steps = [0_u16, 4096, 13107, 32768, 52428, 65535];
    let mut colours = Vec::new();
    for r in steps {
        for g in steps {
            for b in steps {
                colours.push([r, g, b]);
            }
        }
    }
    colours.extend((0..=64).map(|at: u32| [u16::try_from(at * 1023).unwrap(); 3]));
    colours
}

/// A PNG of 16 bits of `colours`, one pixel each, in a row, with `icc` where it is given.
fn colour_png(colours: &[[u16; 3]], icc: Option<&[u8]>) -> Vec<u8> {
    let samples: Vec<u16> = colours.iter().flatten().copied().collect();
    let width = u32::try_from(colours.len()).unwrap();
    let image = DynamicImage::ImageRgb16(ImageBuffer::from_raw(width, 1, samples).unwrap());
    match icc {
        Some(icc) => png_with_icc(&image, icc),
        None => png(&image),
    }
}

/// The largest difference between what [`photo::working`] made and what Little CMS made.
fn largest_difference(made: &Pixels, wanted: &[[f32; 3]]) -> f32 {
    let Samples::F32(samples) = &made.samples else {
        panic!("not floats")
    };
    assert_eq!(made.channels, Channels::Rgba);
    samples
        .as_chunks::<4>()
        .0
        .iter()
        .zip(wanted)
        .map(|(pixel, wanted)| {
            assert_eq!(pixel[3], 1.0);
            (0..3)
                .map(|at| (pixel[at] - wanted[at]).abs())
                .fold(0.0, f32::max)
        })
        .fold(0.0, f32::max)
}

#[test]
fn icc_profiles_of_rgb_are_made_linear_bt2020_as_little_cms_makes_them() {
    let colours = test_colours();
    let unit: Vec<[f32; 3]> = colours
        .iter()
        .map(|rgb| rgb.map(|code| f32::from(code) / 65535.0))
        .collect();
    let profiles = [
        ("sRGB", lcms2::Profile::new_srgb()),
        (
            "Display P3",
            rgb_profile(
                [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
                &srgb_curve(),
            ),
        ),
        (
            "Adobe RGB (1998)",
            rgb_profile(
                [[0.64, 0.33], [0.21, 0.71], [0.15, 0.06]],
                &lcms2::ToneCurve::new(563.0 / 256.0),
            ),
        ),
    ];
    for (name, profile) in profiles {
        let icc = profile.icc().unwrap();
        let still = read(&colour_png(&colours, Some(&icc)), "tagged.png").unwrap();
        assert_eq!(still.icc.as_deref(), Some(icc.as_slice()), "{name}");
        let made = photo::working(&still).unwrap();
        let difference = largest_difference(&made, &little_cms(&icc, &unit));
        assert!(difference <= FROM_LITTLE_CMS, "{name}: {difference}");
    }
}

/// The profile that an export embeds is the same bytes whenever it is written: its header is dated
/// once and for all, not at the moment of the export.
#[test]
fn the_profile_of_an_export_is_the_same_bytes_whenever_it_is_written() {
    for space in [
        photo::Space::Srgb,
        photo::Space::DisplayP3,
        photo::Space::AdobeRgb,
    ] {
        let icc = space.icc().unwrap();
        assert_eq!(
            icc[24..36],
            [0x07, 0xea, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0],
            "{space:?}"
        );
    }
}

/// The colours of an export made the codes of sRGB, Display P3 and Adobe RGB as Little CMS makes
/// them from linear BT.2020 through the profile that the file embeds: what reads the file reads
/// the colours that were drawn.
#[test]
fn the_colours_of_an_export_are_made_the_codes_of_its_space_as_little_cms_makes_them() {
    // Linear BT.2020 within the gamut of sRGB (so within those of the other two): the test
    // colours of sRGB made linear BT.2020 by Little CMS.
    let srgb = lcms2::Profile::new_srgb();
    let into_working: lcms2::Transform<[f32; 3], [f32; 3]> = lcms2::Transform::new(
        &srgb,
        lcms2::PixelFormat::RGB_FLT,
        &linear_rec2020(),
        lcms2::PixelFormat::RGB_FLT,
        lcms2::Intent::RelativeColorimetric,
    )
    .unwrap();
    let unit: Vec<[f32; 3]> = test_colours()
        .iter()
        .map(|rgb| rgb.map(|code| f32::from(code) / 65535.0))
        .collect();
    let mut working = vec![[0.0; 3]; unit.len()];
    into_working.transform_pixels(&unit, &mut working);
    for space in [
        photo::Space::Srgb,
        photo::Space::DisplayP3,
        photo::Space::AdobeRgb,
    ] {
        let icc = space.icc().unwrap();
        let embedded = lcms2::Profile::new_icc(&icc).unwrap();
        let out_of_working: lcms2::Transform<[f32; 3], [f32; 3]> = lcms2::Transform::new(
            &linear_rec2020(),
            lcms2::PixelFormat::RGB_FLT,
            &embedded,
            lcms2::PixelFormat::RGB_FLT,
            lcms2::Intent::RelativeColorimetric,
        )
        .unwrap();
        let mut wanted = vec![[0.0; 3]; working.len()];
        out_of_working.transform_pixels(&working, &mut wanted);
        let flat: Vec<f32> = working.iter().flatten().copied().collect();
        let mut made = vec![0.0; flat.len()];
        photo::Converter::new(space)
            .unwrap()
            .convert(&flat, &mut made)
            .unwrap();
        // What reads the file reads the colours that were drawn: the codes made, read back through
        // the profile that the file embeds, are the linear BT.2020 that was converted. (Compared
        // as codes, the curve of a space so steep near black, as Adobe RGB's power, would make a
        // hundred-thousandth of white a whole code apart.)
        let back: lcms2::Transform<[f32; 3], [f32; 3]> = lcms2::Transform::new(
            &embedded,
            lcms2::PixelFormat::RGB_FLT,
            &linear_rec2020(),
            lcms2::PixelFormat::RGB_FLT,
            lcms2::Intent::RelativeColorimetric,
        )
        .unwrap();
        let codes: Vec<[f32; 3]> = made.as_chunks::<3>().0.to_vec();
        let mut read = vec![[0.0; 3]; codes.len()];
        back.transform_pixels(&codes, &mut read);
        let (worst, at) = read
            .iter()
            .zip(&working)
            .map(|(read, drawn)| {
                (0..3)
                    .map(|at| (read[at] - drawn[at]).abs())
                    .fold(0.0, f32::max)
            })
            .enumerate()
            .fold((0.0, 0), |(worst, at), (here, apart)| {
                if apart > worst {
                    (apart, here)
                } else {
                    (worst, at)
                }
            });
        assert!(
            worst <= FROM_LITTLE_CMS,
            "{space:?}: {worst} at {:?} drawn as {:?}, made {:?} and read as {:?} where Little CMS makes {:?}",
            unit[at],
            working[at],
            codes[at],
            read[at],
            wanted[at]
        );
        // And sRGB is the codes that it started from, within a step of 8 bits: the way in is
        // Little CMS's and the way out moxcms's, and a saturated colour may round to a neighbour.
        if space == photo::Space::Srgb {
            for (made, unit) in made.as_chunks::<3>().0.iter().zip(&unit) {
                for at in 0..3 {
                    assert!(
                        (made[at] - unit[at]).abs() <= 2.0 * HALF_A_CODE,
                        "{made:?} {unit:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_grey_icc_profile_is_made_linear_bt2020_as_little_cms_makes_it() {
    let codes: Vec<u16> = (0..=256)
        .map(|at: u32| u16::try_from((at * 256).min(65535)).unwrap())
        .collect();
    let profile = lcms2::Profile::new_gray(&d65(), &lcms2::ToneCurve::new(2.2)).unwrap();
    let icc = profile.icc().unwrap();
    let width = u32::try_from(codes.len()).unwrap();
    let image = DynamicImage::ImageLuma16(ImageBuffer::from_raw(width, 1, codes.clone()).unwrap());
    let still = read(&png_with_icc(&image, &icc), "grey.png").unwrap();
    assert_eq!(still.pixels.channels, Channels::Gray);
    let made = photo::working(&still).unwrap();
    let profile = lcms2::Profile::new_icc(&icc).unwrap();
    let transform: lcms2::Transform<f32, [f32; 3]> = lcms2::Transform::new(
        &profile,
        lcms2::PixelFormat::GRAY_FLT,
        &linear_rec2020(),
        lcms2::PixelFormat::RGB_FLT,
        lcms2::Intent::Perceptual,
    )
    .unwrap();
    let grey: Vec<f32> = codes
        .iter()
        .map(|&code| f32::from(code) / 65535.0)
        .collect();
    let mut wanted = vec![[0.0; 3]; grey.len()];
    transform.transform_pixels(&grey, &mut wanted);
    let difference = largest_difference(&made, &wanted);
    assert!(difference <= FROM_LITTLE_CMS, "grey: {difference}");
}

#[test]
fn a_still_that_says_nothing_of_its_colours_is_srgb() {
    let colours = test_colours();
    let untagged =
        photo::working(&read(&colour_png(&colours, None), "untagged.png").unwrap()).unwrap();
    let srgb = lcms2::Profile::new_srgb().icc().unwrap();
    let tagged =
        photo::working(&read(&colour_png(&colours, Some(&srgb)), "srgb.png").unwrap()).unwrap();
    let unit: Vec<[f32; 3]> = colours
        .iter()
        .map(|rgb| rgb.map(|code| f32::from(code) / 65535.0))
        .collect();
    let difference = largest_difference(&untagged, &little_cms(&srgb, &unit));
    assert!(difference <= FROM_LITTLE_CMS, "{difference}");
    let Samples::F32(tagged) = tagged.samples else {
        unreachable!()
    };
    let Samples::F32(samples) = &untagged.samples else {
        unreachable!()
    };
    let apart = samples
        .iter()
        .zip(&tagged)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(apart <= FROM_LITTLE_CMS, "{apart}");
    // Red of sRGB in linear BT.2020, as BT.2087 makes it: the first column of its matrix.
    let red = photo::working(
        &read(
            &colour_png(&[[65535, 0, 0], [65535, 65535, 65535]], None),
            "red.png",
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        near(&pixel(&red, 0, 0), &[0.6274, 0.0691, 0.0164, 1.0], 1e-3),
        "{:?}",
        pixel(&red, 0, 0)
    );
    assert!(
        near(&pixel(&red, 1, 0), &[1.0, 1.0, 1.0, 1.0], 1e-3),
        "{:?}",
        pixel(&red, 1, 0)
    );
    // A JPEG that says nothing is sRGB too, and its alpha is 1; alpha of a PNG is kept.
    let alpha = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(
        2,
        1,
        image::Rgba([255, 255, 255, 51]),
    ));
    let made = photo::working(&read(&png(&alpha), "alpha.png").unwrap()).unwrap();
    assert!(near(&pixel(&made, 1, 0), &[1.0, 1.0, 1.0, 0.2], 1e-3));
}

// --- HEIF and AVIF --------------------------------------------------------------------------

/// What a file of HEIF or AVIF is put together from.
#[derive(Default)]
struct Heif {
    /// AV1 rather than HEVC.
    av1: bool,
    /// The coded pictures, as raw HEVC (Annex B) or raw AV1 (OBUs), one each.
    tiles: Vec<Vec<u8>>,
    /// The size of each.
    tile: (u32, u32),
    /// Rows, columns, width and height of a grid of them; none for a file of one picture.
    grid: Option<(u8, u8, u16, u16)>,
    /// A `colr` of type `nclx`: primaries, transfer, matrix, and whether of full range.
    nclx: Option<([u16; 3], bool)>,
    icc: Option<Vec<u8>>,
    irot: Option<u8>,
    imir: Option<u8>,
    /// EXIF, as a structure of TIFF, in an item of its own.
    exif: Option<Vec<u8>>,
}

fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(8 + payload.len())
        .unwrap()
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn full(kind: &[u8; 4], version: u8, payload: &[u8]) -> Vec<u8> {
    bx(kind, &[&[version, 0, 0, 0][..], payload].concat())
}

/// The units of a stream of HEVC of Annex B, without their start codes.
fn nal_units(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at + 3 <= stream.len() {
        if stream[at..at + 3] == [0, 0, 1] {
            starts.push(at + 3);
            at += 3;
        } else {
            at += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(index, &start)| {
            let end = starts.get(index + 1).map_or(stream.len(), |&next| next - 3);
            let mut unit = &stream[start..end];
            while unit.last() == Some(&0) {
                unit = &unit[..unit.len() - 1];
            }
            unit
        })
        .collect()
}

/// The OBUs of a stream of AV1, each whole, with its type.
fn obus(stream: &[u8]) -> Vec<(u8, &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < stream.len() {
        let header = stream[at];
        let kind = (header >> 3) & 15;
        let mut next = at + 1 + usize::from((header >> 2) & 1);
        let (mut size, mut shift) = (0_usize, 0);
        loop {
            let byte = stream[next];
            next += 1;
            size |= usize::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
        found.push((kind, &stream[at..next + size]));
        at = next + size;
    }
    found
}

/// A file of HEIF (or AVIF) as `spec` says.
fn heif(spec: &Heif) -> Vec<u8> {
    // The configuration of the decoder, and the data of each picture.
    let (config, tiles): (Vec<u8>, Vec<Vec<u8>>) = if spec.av1 {
        let sequence = obus(&spec.tiles[0])
            .into_iter()
            .find(|(kind, _)| *kind == 1)
            .unwrap()
            .1
            .to_vec();
        let data = spec
            .tiles
            .iter()
            .map(|tile| {
                obus(tile)
                    .into_iter()
                    .filter(|(kind, _)| *kind != 2)
                    .flat_map(|(_, obu)| obu.to_vec())
                    .collect()
            })
            .collect();
        (
            bx(
                b"av1C",
                &[&[0x81_u8, 0x00, 0x0c, 0x00][..], sequence.as_slice()].concat(),
            ),
            data,
        )
    } else {
        let units = nal_units(&spec.tiles[0]);
        let kind = |unit: &[u8]| (unit[0] >> 1) & 0x3f;
        let mut arrays = Vec::new();
        for wanted in [32, 33, 34] {
            let of: Vec<&&[u8]> = units.iter().filter(|unit| kind(unit) == wanted).collect();
            arrays.push(0x80 | wanted);
            arrays.extend_from_slice(&u16::try_from(of.len()).unwrap().to_be_bytes());
            for unit in of {
                arrays.extend_from_slice(&u16::try_from(unit.len()).unwrap().to_be_bytes());
                arrays.extend_from_slice(unit);
            }
        }
        let mut record = vec![
            1, 0x01, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0x5d, 0xf0, 0, 0xfc, 0xfd, 0xf8, 0xf8, 0,
            0, 0x0f, 3,
        ];
        record.extend(arrays);
        let data = spec
            .tiles
            .iter()
            .map(|tile| {
                nal_units(tile)
                    .into_iter()
                    .filter(|unit| kind(unit) < 32)
                    .flat_map(|unit| {
                        [&u32::try_from(unit.len()).unwrap().to_be_bytes()[..], unit].concat()
                    })
                    .collect()
            })
            .collect();
        (bx(b"hvcC", &record), data)
    };
    let codec = if spec.av1 { *b"av01" } else { *b"hvc1" };
    // The items: the pictures, then the grid, then the EXIF.
    let mut items: Vec<(u16, [u8; 4], Vec<u8>)> = Vec::new();
    for (index, data) in tiles.into_iter().enumerate() {
        items.push((u16::try_from(index + 1).unwrap(), codec, data));
    }
    let count = u16::try_from(items.len()).unwrap();
    let primary = if let Some((rows, columns, width, height)) = spec.grid {
        let mut data = vec![0, 0, rows - 1, columns - 1];
        data.extend_from_slice(&width.to_be_bytes());
        data.extend_from_slice(&height.to_be_bytes());
        items.push((count + 1, *b"grid", data));
        count + 1
    } else {
        1
    };
    let exif_item = spec.exif.as_ref().map(|exif| {
        let id = u16::try_from(items.len() + 1).unwrap();
        items.push((id, *b"Exif", [&[0_u8; 4][..], exif.as_slice()].concat()));
        id
    });
    // The properties, numbered from 1: the configuration, the size of a picture, the size
    // shown, then those of colour and of turning.
    let size = |width: u32, height: u32| {
        full(
            b"ispe",
            0,
            &[width.to_be_bytes(), height.to_be_bytes()].concat(),
        )
    };
    let mut properties = vec![config, size(spec.tile.0, spec.tile.1)];
    properties.push(match spec.grid {
        Some((_, _, width, height)) => size(u32::from(width), u32::from(height)),
        None => size(spec.tile.0, spec.tile.1),
    });
    let mut shown = Vec::new();
    if let Some((codes, full_range)) = spec.nclx {
        let mut colr = b"nclx".to_vec();
        for code in codes {
            colr.extend_from_slice(&code.to_be_bytes());
        }
        colr.push(if full_range { 0x80 } else { 0 });
        properties.push(bx(b"colr", &colr));
        shown.push(u8::try_from(properties.len()).unwrap());
    }
    if let Some(icc) = &spec.icc {
        properties.push(bx(b"colr", &[b"prof".as_slice(), icc].concat()));
        shown.push(u8::try_from(properties.len()).unwrap());
    }
    if let Some(irot) = spec.irot {
        properties.push(bx(b"irot", &[irot]));
        shown.push(u8::try_from(properties.len()).unwrap());
    }
    if let Some(imir) = spec.imir {
        properties.push(bx(b"imir", &[imir]));
        shown.push(u8::try_from(properties.len()).unwrap());
    }
    let mut associations = Vec::new();
    let mut associated = 0_u32;
    for id in 1..=count {
        let mut which = vec![0x81, 2];
        if spec.grid.is_none() {
            which.extend_from_slice(&shown);
        }
        associations.extend_from_slice(&id.to_be_bytes());
        associations.push(u8::try_from(which.len()).unwrap());
        associations.extend(which);
        associated += 1;
    }
    if spec.grid.is_some() {
        let mut which = vec![3];
        which.extend_from_slice(&shown);
        associations.extend_from_slice(&primary.to_be_bytes());
        associations.push(u8::try_from(which.len()).unwrap());
        associations.extend(which);
        associated += 1;
    }
    let ipma = full(
        b"ipma",
        0,
        &[&associated.to_be_bytes()[..], &associations].concat(),
    );
    let iprp = bx(b"iprp", &[bx(b"ipco", &properties.concat()), ipma].concat());
    let hdlr = full(b"hdlr", 0, &[&[0_u8; 4][..], b"pict", &[0; 13]].concat());
    let pitm = full(b"pitm", 0, &primary.to_be_bytes());
    let infe: Vec<u8> = items
        .iter()
        .flat_map(|(id, kind, _)| {
            full(
                b"infe",
                2,
                &[&id.to_be_bytes()[..], &[0, 0], kind, &[0]].concat(),
            )
        })
        .collect();
    let iinf = full(
        b"iinf",
        0,
        &[
            &u16::try_from(items.len()).unwrap().to_be_bytes()[..],
            &infe,
        ]
        .concat(),
    );
    let mut references = Vec::new();
    if spec.grid.is_some() {
        let mut dimg = primary.to_be_bytes().to_vec();
        dimg.extend_from_slice(&count.to_be_bytes());
        for id in 1..=count {
            dimg.extend_from_slice(&id.to_be_bytes());
        }
        references.extend(bx(b"dimg", &dimg));
    }
    if let Some(id) = exif_item {
        references.extend(bx(
            b"cdsc",
            &[id.to_be_bytes(), 1_u16.to_be_bytes(), primary.to_be_bytes()].concat(),
        ));
    }
    let iref = if references.is_empty() {
        Vec::new()
    } else {
        full(b"iref", 0, &references)
    };
    let iloc = |base: usize| {
        let mut entries = vec![0x44, 0x00];
        entries.extend_from_slice(&u16::try_from(items.len()).unwrap().to_be_bytes());
        let mut offset = base;
        for (id, _, data) in &items {
            entries.extend_from_slice(&id.to_be_bytes());
            entries.extend_from_slice(&[0, 0, 0, 1]);
            entries.extend_from_slice(&u32::try_from(offset).unwrap().to_be_bytes());
            entries.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
            offset += data.len();
        }
        full(b"iloc", 0, &entries)
    };
    let brands: &[u8] = if spec.av1 {
        b"avif\0\0\0\0mif1avifmiaf"
    } else {
        b"heic\0\0\0\0mif1heic"
    };
    let ftyp = bx(b"ftyp", brands);
    let meta = |base| {
        full(
            b"meta",
            0,
            &[
                hdlr.clone(),
                pitm.clone(),
                iloc(base),
                iinf.clone(),
                iref.clone(),
                iprp.clone(),
            ]
            .concat(),
        )
    };
    let base = ftyp.len() + meta(0).len() + 8;
    let mdat = bx(
        b"mdat",
        &items
            .iter()
            .flat_map(|(_, _, data)| data.clone())
            .collect::<Vec<u8>>(),
    );
    [ftyp, meta(base), mdat].concat()
}

/// The raw stream of a tile that `ffmpeg` codes, or none where it cannot.
fn tile(sample: Sample) -> Option<Vec<u8>> {
    Some(std::fs::read(media(sample)?.path).unwrap())
}

/// The colour of a tile, as words of 16 bits.
fn tile_colour(index: usize) -> Vec<f32> {
    TILE_COLOURS[index]
        .1
        .iter()
        .map(|&code| f32::from(code) / 255.0)
        .collect()
}

#[test]
fn a_heic_of_one_picture_is_read_with_what_it_says_of_its_colours() {
    let Some(red) = tile(Sample::HevcTile(0)) else {
        return;
    };
    // Display P3 and sRGB's curve, BT.601, of limited range, as the tile is coded.
    let bytes = heif(&Heif {
        tiles: vec![red],
        tile: (64, 64),
        nclx: Some(([12, 13, 6], false)),
        ..Heif::default()
    });
    let still = read(&bytes, "red.heic").unwrap();
    assert_eq!(still.format, Format::Heif);
    assert_eq!(
        (still.pixels.width, still.pixels.height, still.bits),
        (64, 64, 8)
    );
    assert_eq!(still.pixels.channels, Channels::Rgb);
    assert!(matches!(still.pixels.samples, Samples::U16(_)));
    assert_eq!(
        still.codes,
        Some(photo::Codes {
            primaries: 12,
            transfer: 13
        })
    );
    assert_eq!(
        (still.icc.as_ref(), still.orientation),
        (None, Orientation::UPRIGHT)
    );
    for (x, y) in [(0, 0), (32, 32), (63, 63)] {
        let seen = pixel(&still.pixels, x, y);
        assert!(near(&seen, &tile_colour(0), 0.02), "({x}, {y}): {seen:?}");
    }
    // Of 10 bits.
    let Some(ten) = tile(Sample::HevcTile10) else {
        return;
    };
    let still = read(
        &heif(&Heif {
            tiles: vec![ten],
            tile: (64, 64),
            ..Heif::default()
        }),
        "ten.heic",
    )
    .unwrap();
    assert_eq!(still.bits, 10);
    let seen = pixel(&still.pixels, 20, 20);
    assert!(
        near(&seen, &[64.0 / 255.0, 128.0 / 255.0, 192.0 / 255.0], 0.01),
        "{seen:?}"
    );
}

#[test]
fn the_tiles_of_a_grid_of_heif_are_put_together_and_cut_to_its_size() {
    let tiles: Option<Vec<Vec<u8>>> = (0..4).map(|index| tile(Sample::HevcTile(index))).collect();
    let Some(tiles) = tiles else { return };
    // 2 × 2 tiles of 64 make 128 × 128, of which 120 × 100 is shown.
    let bytes = heif(&Heif {
        tiles,
        tile: (64, 64),
        grid: Some((2, 2, 120, 100)),
        ..Heif::default()
    });
    let still = read(&bytes, "grid.heic").unwrap();
    assert_eq!((still.pixels.width, still.pixels.height), (120, 100));
    for ((x, y), index) in [
        ((0, 0), 0),
        ((63, 63), 0),
        ((64, 0), 1),
        ((119, 63), 1),
        ((0, 64), 2),
        ((63, 99), 2),
        ((64, 64), 3),
        ((119, 99), 3),
    ] {
        let seen = pixel(&still.pixels, x, y);
        assert!(
            near(&seen, &tile_colour(index), 0.02),
            "({x}, {y}): {seen:?}"
        );
    }
}

#[test]
fn a_heic_says_its_turn_its_mirror_its_icc_profile_and_its_exif() {
    let tiles: Option<Vec<Vec<u8>>> = (0..4).map(|index| tile(Sample::HevcTile(index))).collect();
    let Some(tiles) = tiles else { return };
    let icc = lcms2::Profile::new_srgb().icc().unwrap();
    let exif = exif_of(
        vec![ascii(0x010f, "Columbina Optics"), short(0x0112, 1)],
        Vec::new(),
        Vec::new(),
        None,
    );
    // A quarter turn counterclockwise (`irot` 1), as libav reads it: EXIF 8.
    let bytes = heif(&Heif {
        tiles: tiles.clone(),
        tile: (64, 64),
        grid: Some((2, 2, 128, 96)),
        icc: Some(icc.clone()),
        irot: Some(1),
        exif: Some(exif),
        ..Heif::default()
    });
    let still = read(&bytes, "turned.heic").unwrap();
    assert_eq!(still.orientation, Orientation::from_exif(8).unwrap());
    assert_eq!(still.shown_size(), (96, 128));
    assert_eq!(still.icc.as_deref(), Some(icc.as_slice()));
    let read_exif = photo::metadata(still.exif.as_deref().unwrap()).unwrap();
    assert_eq!(read_exif.make.as_deref(), Some("Columbina Optics"));
    // Mirrored by `imir`: about the vertical axis (1), left to right; about the horizontal one
    // (0), upside down, as libav reads them.
    for (axis, value) in [(1, 2), (0, 4)] {
        let bytes = heif(&Heif {
            tiles: vec![tiles[0].clone()],
            tile: (64, 64),
            imir: Some(axis),
            ..Heif::default()
        });
        let still = read(&bytes, "mirrored.heic").unwrap();
        assert_eq!(still.orientation.exif(), value, "imir {axis}");
    }
}

#[test]
fn an_avif_of_one_picture_and_of_a_grid_is_read() {
    let Some(quadrants) = media(Sample::AvifQuadrants) else {
        return;
    };
    let still = photo::decode(&quadrants.path).unwrap();
    assert_eq!(still.format, Format::Avif);
    assert_eq!(
        (still.pixels.width, still.pixels.height, still.bits),
        (64, 48, 8)
    );
    for ((x, y), wanted) in [
        ((8, 6), [1.0, 0.0, 0.0]),
        ((56, 6), [0.0, 1.0, 0.0]),
        ((8, 40), [0.0, 0.0, 1.0]),
        ((56, 40), [1.0, 1.0, 1.0]),
    ] {
        let seen = pixel(&still.pixels, x, y);
        assert!(near(&seen, &wanted, 0.02), "({x}, {y}): {seen:?}");
    }
    let Some(ten) = media(Sample::Avif10) else {
        return;
    };
    let still = photo::decode(&ten.path).unwrap();
    assert_eq!(still.bits, 10);
    let seen = pixel(&still.pixels, 32, 24);
    assert!(
        near(&seen, &[64.0 / 255.0, 128.0 / 255.0, 192.0 / 255.0], 0.03),
        "{seen:?}"
    );
    let tiles: Option<Vec<Vec<u8>>> = (0..4).map(|index| tile(Sample::Av1Tile(index))).collect();
    let Some(tiles) = tiles else { return };
    let bytes = heif(&Heif {
        av1: true,
        tiles,
        tile: (64, 64),
        grid: Some((2, 2, 100, 120)),
        ..Heif::default()
    });
    let still = read(&bytes, "grid.avif").unwrap();
    assert_eq!(still.format, Format::Avif);
    assert_eq!((still.pixels.width, still.pixels.height), (100, 120));
    for ((x, y), index) in [((20, 20), 0), ((90, 20), 1), ((20, 100), 2), ((90, 100), 3)] {
        let seen = pixel(&still.pixels, x, y);
        assert!(
            near(&seen, &tile_colour(index), 0.04),
            "({x}, {y}): {seen:?}"
        );
    }
}

// --- broken files ---------------------------------------------------------------------------

#[test]
fn broken_files_are_errors_that_say_why_and_nothing_panics() {
    let png_bytes = png(&quadrants());
    let jpeg_bytes = jpeg(&quadrants());
    let tiff_bytes = tiff(&quadrants());
    let webp_bytes = webp(&quadrants());
    let start_of_scan = jpeg_bytes
        .windows(2)
        .position(|pair| pair == [0xff, 0xda])
        .unwrap();
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty.png", Vec::new()),
        ("text.jpg", b"this is not a picture".to_vec()),
        ("cut.png", png_bytes[..png_bytes.len() / 2].to_vec()),
        ("header.png", png_bytes[..20].to_vec()),
        ("cut.jpg", jpeg_bytes[..start_of_scan].to_vec()),
        ("cut.tiff", tiff_bytes[..tiff_bytes.len() / 3].to_vec()),
        ("cut.webp", webp_bytes[..webp_bytes.len() / 2].to_vec()),
        ("noise.png", [&png_bytes[..8], &[0x5a; 64][..]].concat()),
        ("noise.webp", [&webp_bytes[..16], &[0x5a; 64][..]].concat()),
    ];
    let mut heic = None;
    if let Some(red) = tile(Sample::HevcTile(0)) {
        let whole = heif(&Heif {
            tiles: vec![red],
            tile: (64, 64),
            ..Heif::default()
        });
        cases.push(("box.heic", whole[..40].to_vec()));
        cases.push(("meta.heic", whole[..100].to_vec()));
        heic = Some(whole);
    }
    for (name, bytes) in cases {
        let error = read(&bytes, name).expect_err(name);
        assert!(
            matches!(
                error,
                MediaError::Open(_)
                    | MediaError::Decode(_)
                    | MediaError::Read(_)
                    | MediaError::Unsupported(_)
                    | MediaError::NoVideo
            ),
            "{name}: {error:?}"
        );
        assert!(!error.to_string().is_empty(), "{name}");
    }
    // A JPEG or a HEIC cut in its picture may be read with what it lacks made up, as their
    // decoders make it up; it is never a panic.
    let cut = &jpeg_bytes[..start_of_scan + (jpeg_bytes.len() - start_of_scan) / 2];
    if let Ok(still) = read(cut, "half.jpg") {
        assert_eq!((still.pixels.width, still.pixels.height), (64, 32));
    }
    if let Some(whole) = heic {
        if let Ok(still) = read(&whole[..whole.len() * 3 / 4], "half.heic") {
            assert_eq!((still.pixels.width, still.pixels.height), (64, 64));
        }
    }
    // A file that is not there.
    let missing = photo::decode(Path::new("there/is/no/such.jpg")).unwrap_err();
    assert_eq!(missing.reason(), "not_found");
}

// --- stills of the timeline -----------------------------------------------------------------

#[test]
fn numbered_stills_and_literal_patterns_decode_only_the_named_file() {
    let image = quadrants();
    for (extension, bytes) in [
        ("jpg", jpeg(&image)),
        ("png", png(&image)),
        ("tiff", tiff(&image)),
        ("webp", webp(&image)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &format!("2.{extension}"), &bytes);
        for name in [
            format!("1.{extension}"),
            format!("%d.{extension}"),
            "disguised.bin".to_owned(),
        ] {
            let path = write(dir.path(), &name, &bytes);
            let facts = columbina_media::probe(&path).unwrap();
            let video = facts.video.unwrap();
            assert!(video.still, "{extension}: {name}");
            assert_eq!((video.width, video.height), (64, 32));
            let mut decoder = VideoDecoder::open(&path, Hardware::Off).unwrap();
            assert!(decoder.next_decoded().unwrap().is_some(), "{name}");
            assert!(decoder.next_decoded().unwrap().is_none(), "{name}");
        }
        let pattern = dir.path().join(format!("%02d.{extension}"));
        assert!(columbina_media::probe(&pattern).is_err());
        assert!(VideoDecoder::open(&pattern, Hardware::Off).is_err());
    }
}

#[test]
fn a_still_is_turned_and_mirrored_as_its_exif_says_in_its_facts_and_its_pictures() {
    let dir = tempfile::tempdir().unwrap();
    for (value, rotation, mirror) in [
        (1, 0, false),
        (6, 90, false),
        (3, 180, false),
        (8, 270, false),
        (2, 0, true),
        (7, 90, true),
        (4, 180, true),
        (5, 270, true),
    ] {
        let path = write(
            dir.path(),
            &format!("{value}.jpg"),
            &jpeg_with(&jpeg(&quadrants()), Some(&oriented(value)), None),
        );
        let facts = columbina_media::probe(&path).unwrap();
        let video = facts.video.unwrap();
        assert!(video.still);
        assert_eq!((video.width, video.height), (64, 32), "as it is stored");
        assert_eq!(
            (video.rotation, video.mirror),
            (rotation, mirror),
            "{value}"
        );
        // The pictures of its decoder are mirrored as the facts say, and only as they say: a
        // decoder that is told nothing (as of facts read before stills were mirrored, which say
        // no mirror) marks none, whatever the EXIF of the file says.
        let mut decoder = VideoDecoder::open(&path, Hardware::Off).unwrap();
        let mut converter = columbina_media::Converter::new();
        let untold = converter.native(&decoder.decoded_at(0).unwrap()).unwrap();
        assert!(!untold.mirrored, "{value}");
        decoder.set_mirrored(video.mirror);
        let told = converter.native(&decoder.decoded_at(0).unwrap()).unwrap();
        assert_eq!(told.mirrored, mirror, "{value}");
        // As the decoder holds it before it is asked: told as it is opened.
        let mut decoder = VideoDecoder::open(&path, Hardware::Off).unwrap();
        decoder.set_mirrored(video.mirror);
        let first = converter.native(&decoder.decoded_at(0).unwrap()).unwrap();
        assert_eq!(first.mirrored, mirror, "{value}");
    }
    // A PNG and a WebP that say so, the same.
    let path = write(
        dir.path(),
        "7.png",
        &png_with_exif(&png(&numbered()), &oriented(7)),
    );
    let video = columbina_media::probe(&path).unwrap().video.unwrap();
    assert_eq!((video.rotation, video.mirror), (90, true));
    let rgb = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(5, 3, image::Rgb([1, 2, 3])));
    let path = write(
        dir.path(),
        "6.webp",
        &webp_with(&webp(&rgb), (5, 3), Some(&oriented(6)), None),
    );
    let video = columbina_media::probe(&path).unwrap().video.unwrap();
    assert_eq!((video.rotation, video.mirror), (90, false));
    // A TIFF, whose directory comes after its pixels, by its own tag.
    let path = write(
        dir.path(),
        "8.tiff",
        &tiff_with(5, 3, &[1000; 45], Some(8), None),
    );
    let video = columbina_media::probe(&path).unwrap().video.unwrap();
    assert!(video.still);
    assert_eq!((video.rotation, video.mirror), (270, false));
}

#[test]
fn an_image_of_heif_is_a_still_of_all_of_its_grid_as_the_timeline_reads_it() {
    let tiles: Option<Vec<Vec<u8>>> = (0..4).map(|index| tile(Sample::HevcTile(index))).collect();
    let Some(tiles) = tiles else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // A grid of 2 × 2 tiles of 64, of which 120 × 100 is shown, turned a quarter
    // counterclockwise (`irot` 1) and mirrored upside down (`imir` 0).
    let path = write(
        dir.path(),
        "grid.heic",
        &heif(&Heif {
            tiles,
            tile: (64, 64),
            grid: Some((2, 2, 120, 100)),
            irot: Some(1),
            imir: Some(0),
            ..Heif::default()
        }),
    );
    // Its facts: a still of the size of all of the grid, as it is stored, turned and mirrored
    // as its display matrix says.
    let video = columbina_media::probe(&path).unwrap().video.unwrap();
    assert!(video.still);
    assert_eq!((video.width, video.height), (120, 100));
    let read = photo::decode(&path).unwrap();
    assert_eq!(
        (video.rotation, video.mirror),
        (read.orientation.rotation(), read.orientation.mirror())
    );
    assert!(video.mirror, "{video:?}");
    // Its one picture, frame 0, is all of the grid put together, as R'G'B' of words; there is
    // no other frame.
    let mut decoder = VideoDecoder::open(&path, Hardware::Auto).unwrap();
    assert_eq!(decoder.shape().0, 120);
    decoder.set_mirrored(video.mirror);
    let picture = columbina_media::Converter::new()
        .native(&decoder.decoded_at(0).unwrap())
        .unwrap();
    assert_eq!(
        (picture.width, picture.height, picture.format),
        (120, 100, columbina_media::PictureFormat::Rgba64)
    );
    assert!(picture.mirrored);
    for ((x, y), index) in [((10, 10), 0), ((100, 10), 1), ((10, 90), 2), ((100, 90), 3)] {
        let seen: Vec<f32> = picture.rgba(x, y)[..3]
            .iter()
            .map(|&word| f32::from(word) / 65535.0)
            .collect();
        assert!(
            near(&seen, &tile_colour(index), 0.02),
            "({x}, {y}): {seen:?}"
        );
    }
    // Asked again, the same; a later frame is none.
    let again = columbina_media::Converter::new()
        .native(&decoder.decoded_at(0).unwrap())
        .unwrap();
    assert_eq!(again.luma, picture.luma);
    assert!(matches!(
        decoder.decoded_at(1),
        Err(MediaError::OutOfRange { frame: 1, .. })
    ));
    // An AVIF of one picture, the same way.
    let Some(quadrants) = media(Sample::AvifQuadrants) else {
        return;
    };
    let video = columbina_media::probe(&quadrants.path)
        .unwrap()
        .video
        .unwrap();
    assert!(video.still);
    assert_eq!((video.width, video.height), (64, 48));
}

#[test]
fn a_video_keeps_its_turn_alone_and_its_pictures_are_not_mirrored() {
    let Some(made) = media(Sample::Portrait) else {
        return;
    };
    let video = columbina_media::probe(&made.path).unwrap().video.unwrap();
    assert_eq!(
        (video.still, video.rotation, video.mirror),
        (false, 270, false)
    );
    let mut decoder = VideoDecoder::open(&made.path, Hardware::Off).unwrap();
    let picture = columbina_media::Converter::new()
        .native(&decoder.decoded_at(0).unwrap())
        .unwrap();
    assert!(!picture.mirrored);
    // The JSON of facts of a picture that is not mirrored says nothing of it, as before.
    let json = serde_json::to_value(&video).unwrap();
    assert!(json.get("mirror").is_none(), "{json}");
}
