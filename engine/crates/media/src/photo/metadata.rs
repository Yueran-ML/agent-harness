//! What the EXIF of a photograph says: how it is turned, when and with what it was taken, and
//! where (kept apart, so that it can be left out of what is exported), with the small JPEG that
//! a camera puts in it to be shown at once.

use std::fmt::Write as _;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use exif::{In, Tag, Value};

use super::Orientation;
use crate::MediaError;

/// When a photograph was taken, as its camera's clock said: the date and the time of day, the
/// fraction of the second where the camera says it, and how far that clock was from UTC where
/// it says that (EXIF 2.31 and later; without it the time is of the camera's own zone, which is
/// not known).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Taken {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// The fraction of the second, in nanoseconds.
    pub nanosecond: Option<u32>,
    /// How far the clock was ahead of UTC, in minutes (east of Greenwich), as `+08:00` is 480.
    pub offset: Option<i16>,
}

impl Taken {
    /// It as RFC 3339 writes it, `2026-11-18T21:30:05.25+08:00`; without an offset, the time of
    /// the camera's own zone, `2026-11-18T21:30:05`.
    #[must_use]
    pub fn rfc3339(&self) -> String {
        let mut text = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        );
        if let Some(nanosecond) = self.nanosecond.filter(|&nanosecond| nanosecond > 0) {
            let fraction = format!("{nanosecond:09}");
            text.push('.');
            text.push_str(fraction.trim_end_matches('0'));
        }
        if let Some(offset) = self.offset {
            let sign = if offset < 0 { '-' } else { '+' };
            let minutes = offset.unsigned_abs();
            write!(text, "{sign}{:02}:{:02}", minutes / 60, minutes % 60)
                .expect("a string takes what is written into it");
        }
        text
    }
}

/// Where a photograph was taken, as its GPS says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gps {
    /// Degrees north of the equator; south below 0.
    pub latitude: f64,
    /// Degrees east of Greenwich; west below 0.
    pub longitude: f64,
    /// Metres above the level of the sea; below it below 0.
    pub altitude: Option<f64>,
}

/// What the EXIF of a photograph says, of what is shown of it. Each is none where the EXIF does
/// not say it, or says it in a way that cannot be read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    /// The orientation that the EXIF says (of HEIF and AVIF the file's own `irot` and `imir`
    /// count instead: [`super::Still::orientation`]).
    pub orientation: Option<Orientation>,
    /// When it was taken (`DateTimeOriginal`, with `SubSecTimeOriginal` and
    /// `OffsetTimeOriginal`).
    pub taken: Option<Taken>,
    /// Who made the camera, and its model.
    pub make: Option<String>,
    pub model: Option<String>,
    /// The lens (`LensModel`).
    pub lens: Option<String>,
    /// The sensitivity, as ISO (`PhotographicSensitivity`, or `ISOSpeed` where that is 65535 or
    /// more).
    pub iso: Option<u32>,
    /// How long it was exposed, in seconds, as a fraction: `[1, 250]` is 1/250 s.
    pub exposure: Option<[u32; 2]>,
    /// The aperture, as its f-number: 2.8 is f/2.8.
    pub aperture: Option<f64>,
    /// The focal length of the lens, in millimetres.
    pub focal_length: Option<f64>,
    /// Where it was taken. Kept apart from the rest, so that it can be left out of a copy.
    pub gps: Option<Gps>,
    /// The small JPEG that the EXIF holds to be shown before the photograph is read (its first
    /// thumbnail, IFD1), as its bytes.
    pub thumbnail: Option<Vec<u8>>,
}

/// Read what EXIF says: `exif` is a structure of TIFF from its header on, as
/// [`super::Still::exif`] holds it.
///
/// # Errors
/// [`MediaError::Decode`]: it is no EXIF, or is broken where its first directory is.
pub fn metadata(exif: &[u8]) -> Result<Metadata, MediaError> {
    let read = exif::Reader::new()
        .read_raw(exif.to_vec())
        .map_err(|error| MediaError::Decode(format!("its EXIF cannot be read: {error}")))?;
    Ok(of(&read))
}

/// What the EXIF of a still's file says, read from the file without its picture: of a JPEG its
/// segments up to that of EXIF, of a PNG and a WebP their chunks up to that of EXIF, of a HEIF
/// or an AVIF its item of EXIF, and of a TIFF the file whole, as `kamadak-exif` finds it in
/// them. None where the file holds no EXIF, or EXIF that cannot be read, or ends before it.
///
/// Of HEIF and AVIF the orientation that this says is that of their EXIF, which the picture
/// does not follow: its `irot` and `imir` count ([`super::Still::orientation`]).
///
/// # Errors
/// [`MediaError::Io`]: the file cannot be opened or read.
pub fn metadata_of_file(path: &Path) -> Result<Option<Metadata>, MediaError> {
    if let Some(read) = crate::lens::facts::raw_exif(path) {
        return Ok(Some(of(&read)));
    }
    let mut file = BufReader::new(std::fs::File::open(path)?);
    match exif::Reader::new().read_from_container(&mut file) {
        Ok(read) => Ok(Some(of(&read))),
        Err(exif::Error::Io(error)) if error.kind() != std::io::ErrorKind::UnexpectedEof => {
            Err(MediaError::Io(error))
        }
        Err(_) => Ok(None),
    }
}

/// The orientation that the EXIF of a still says: of a JPEG, a PNG, a WebP or a TIFF (its own
/// tag). None where the file has no EXIF, its EXIF says none or says another number, or it
/// cannot be read. Only what it takes is read of the file: of a TIFF its first directory,
/// wherever it lies; of a PNG and a WebP the headers of their chunks up to that of EXIF; of a
/// JPEG its segments up to its picture.
#[must_use]
pub fn orientation_of_file(path: &Path) -> Option<Orientation> {
    let mut file = BufReader::new(std::fs::File::open(path).ok()?);
    let mut head = [0; 12];
    file.read_exact(&mut head).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    if head[..4] == *b"II*\0" || head[..4] == *b"MM\0*" {
        return tiff_orientation(&mut file);
    }
    let exif = if head[..8] == *b"\x89PNG\r\n\x1a\n" {
        chunk(&mut file, 8, Chunks::Png)?
    } else if head[..4] == *b"RIFF" && head[8..] == *b"WEBP" {
        chunk(&mut file, 12, Chunks::Riff)?
    } else {
        return orientation(&exif::Reader::new().read_from_container(&mut file).ok()?);
    };
    let exif = match exif.strip_prefix(b"Exif\0\0") {
        Some(rest) => rest.to_vec(),
        None => exif,
    };
    orientation(&exif::Reader::new().read_raw(exif).ok()?)
}

/// How the chunks of a file are laid out: those of PNG (a length of 4 bytes big-endian, a type,
/// the data and a CRC), or those of RIFF, of WebP (a type, a length of 4 bytes little-endian and
/// the data, made even).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chunks {
    Png,
    Riff,
}

/// The data of the chunk of EXIF of a file whose chunks start at `start`, found by the headers
/// of the chunks before it, whose data is passed over unread. None where there is none, or the
/// file ends first.
fn chunk(file: &mut (impl Read + Seek), start: u64, chunks: Chunks) -> Option<Vec<u8>> {
    // Up to a megabyte of EXIF, and as many chunks as a file of pictures may have.
    const MOST: u32 = 1 << 20;
    let wanted = match chunks {
        Chunks::Png => *b"eXIf",
        Chunks::Riff => *b"EXIF",
    };
    file.seek(SeekFrom::Start(start)).ok()?;
    for _ in 0..1_000_000 {
        let mut header = [0; 8];
        file.read_exact(&mut header).ok()?;
        let (kind, length) = match chunks {
            Chunks::Png => (
                [header[4], header[5], header[6], header[7]],
                u32::from_be_bytes([header[0], header[1], header[2], header[3]]),
            ),
            Chunks::Riff => (
                [header[0], header[1], header[2], header[3]],
                u32::from_le_bytes([header[4], header[5], header[6], header[7]]),
            ),
        };
        if kind == wanted {
            if length > MOST {
                return None;
            }
            let mut data = vec![0; usize::try_from(length).ok()?];
            file.read_exact(&mut data).ok()?;
            return Some(data);
        }
        if chunks == Chunks::Png && kind == *b"IEND" {
            return None;
        }
        let after = match chunks {
            Chunks::Png => i64::from(length) + 4,
            Chunks::Riff => i64::from(length) + i64::from(length % 2),
        };
        file.seek(SeekFrom::Current(after)).ok()?;
    }
    None
}

/// The orientation that the first directory of a TIFF says, read from where its header says
/// that directory is, and no more of the file.
fn tiff_orientation(file: &mut (impl Read + Seek)) -> Option<Orientation> {
    let mut header = [0; 8];
    file.read_exact(&mut header).ok()?;
    let little = header[..2] == *b"II";
    let word = |bytes: [u8; 2]| {
        if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    };
    let long = |bytes: [u8; 4]| {
        if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    };
    let first = long([header[4], header[5], header[6], header[7]]);
    file.seek(SeekFrom::Start(u64::from(first))).ok()?;
    let mut count = [0; 2];
    file.read_exact(&mut count).ok()?;
    for _ in 0..word(count) {
        let mut entry = [0; 12];
        file.read_exact(&mut entry).ok()?;
        // The tag of orientation, a SHORT, one of it.
        if word([entry[0], entry[1]]) == 0x0112 && word([entry[2], entry[3]]) == 3 {
            return Orientation::from_exif(u32::from(word([entry[8], entry[9]])));
        }
    }
    None
}

/// The orientation that EXIF that is read says.
fn orientation(read: &exif::Exif) -> Option<Orientation> {
    let value = read
        .get_field(Tag::Orientation, In::PRIMARY)?
        .value
        .get_uint(0)?;
    Orientation::from_exif(value)
}

/// What EXIF that is read says.
fn of(read: &exif::Exif) -> Metadata {
    let field = |tag: Tag| read.get_field(tag, In::PRIMARY).map(|field| &field.value);
    let text = |tag: Tag| field(tag).and_then(ascii);
    let iso = field(Tag::PhotographicSensitivity)
        .and_then(|value| value.get_uint(0))
        .and_then(|iso| {
            if iso >= 65535 {
                field(Tag::ISOSpeed)
                    .and_then(|value| value.get_uint(0))
                    .or(Some(iso))
            } else {
                Some(iso)
            }
        })
        .filter(|&iso| iso > 0);
    Metadata {
        orientation: orientation(read),
        taken: taken(read),
        make: text(Tag::Make),
        model: text(Tag::Model),
        lens: text(Tag::LensModel),
        iso,
        exposure: field(Tag::ExposureTime)
            .and_then(fraction)
            .filter(|v| v[0] != 0 && v[1] != 0),
        aperture: field(Tag::FNumber).and_then(real).filter(|v| *v > 0.0),
        focal_length: field(Tag::FocalLength).and_then(real).filter(|v| *v > 0.0),
        gps: gps(read),
        thumbnail: thumbnail(read),
    }
}

/// The first string of an ASCII value, without the NULs and spaces that pad it; none where it
/// is empty, or not ASCII.
fn ascii(value: &Value) -> Option<String> {
    let Value::Ascii(strings) = value else {
        return None;
    };
    let first = strings.first()?;
    let text = String::from_utf8_lossy(first);
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!text.is_empty()).then(|| text.to_owned())
}

/// The first rational of a value, as a fraction whose denominator is not 0.
fn fraction(value: &Value) -> Option<[u32; 2]> {
    match value {
        Value::Rational(rationals) => rationals
            .first()
            .filter(|rational| rational.denom != 0)
            .map(|rational| [rational.num, rational.denom]),
        _ => None,
    }
}

/// The first rational of a value as a number.
fn real(value: &Value) -> Option<f64> {
    fraction(value).map(|[num, den]| f64::from(num) / f64::from(den))
}

/// When it was taken: `DateTimeOriginal`, with its fraction and its offset where they are said.
fn taken(read: &exif::Exif) -> Option<Taken> {
    let bytes = |tag: Tag| match read.get_field(tag, In::PRIMARY).map(|field| &field.value) {
        Some(Value::Ascii(strings)) => strings.first().cloned(),
        _ => None,
    };
    let mut time = exif::DateTime::from_ascii(&bytes(Tag::DateTimeOriginal)?).ok()?;
    if let Some(fraction) = bytes(Tag::SubSecTimeOriginal) {
        let _ = time.parse_subsec(&fraction);
    }
    if let Some(offset) = bytes(Tag::OffsetTimeOriginal) {
        let _ = time.parse_offset(&offset);
    }
    let valid = (1..=12).contains(&time.month)
        && (1..=31).contains(&time.day)
        && time.hour < 24
        && time.minute < 60
        && time.second < 61;
    valid.then_some(Taken {
        year: time.year,
        month: time.month,
        day: time.day,
        hour: time.hour,
        minute: time.minute,
        second: time.second,
        nanosecond: time.nanosecond,
        offset: time.offset,
    })
}

/// Where it was taken, where the GPS says its latitude and its longitude, each with the side of
/// the world it is on.
fn gps(read: &exif::Exif) -> Option<Gps> {
    let field = |tag: Tag| read.get_field(tag, In::PRIMARY).map(|field| &field.value);
    let degrees = |tag: Tag| match field(tag)? {
        Value::Rational(parts) if parts.len() >= 3 && parts.iter().all(|part| part.denom != 0) => {
            Some(parts[0].to_f64() + parts[1].to_f64() / 60.0 + parts[2].to_f64() / 3600.0)
        }
        _ => None,
    };
    let side = |tag: Tag| field(tag).and_then(ascii);
    let latitude = degrees(Tag::GPSLatitude)?;
    let longitude = degrees(Tag::GPSLongitude)?;
    let latitude = match side(Tag::GPSLatitudeRef)?.as_str() {
        "N" => latitude,
        "S" => -latitude,
        _ => return None,
    };
    let longitude = match side(Tag::GPSLongitudeRef)?.as_str() {
        "E" => longitude,
        "W" => -longitude,
        _ => return None,
    };
    let below = field(Tag::GPSAltitudeRef).and_then(|value| value.get_uint(0)) == Some(1);
    let altitude = field(Tag::GPSAltitude)
        .and_then(real)
        .map(|metres| if below { -metres } else { metres });
    Some(Gps {
        latitude,
        longitude,
        altitude,
    })
}

/// The JPEG of the first thumbnail, where it lies within the EXIF and is a JPEG.
fn thumbnail(read: &exif::Exif) -> Option<Vec<u8>> {
    let number = |tag: Tag| {
        read.get_field(tag, In::THUMBNAIL)
            .and_then(|field| field.value.get_uint(0))
            .and_then(|value| usize::try_from(value).ok())
    };
    let start = number(Tag::JPEGInterchangeFormat)?;
    let length = number(Tag::JPEGInterchangeFormatLength)?;
    let bytes = read.buf().get(start..start.checked_add(length)?)?;
    bytes.starts_with(&[0xff, 0xd8]).then(|| bytes.to_vec())
}
