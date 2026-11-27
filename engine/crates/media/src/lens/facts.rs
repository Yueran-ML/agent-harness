//! What the file of a photograph says of the camera and the lens that took it, as its EXIF says:
//! the camera's maker and model, the lens, its focal length (and the focal length that it is in
//! 35 mm film, which tells the crop factor of the camera), the aperture, and how far away it was
//! focused.
//!
//! EXIF is read by `kamadak-exif` from a JPEG, a PNG, a WebP, a HEIF or AVIF, and from a TIFF and
//! the raw files that are TIFFs (DNG, NEF, NRW, CR2, ARW, SR2, PEF, 3FR, ERF, MEF, IIQ…); and
//! here from the raw files that are a TIFF but for the first word of their header (Olympus's
//! ORF, Panasonic's RW2, read as TIFFs), and from the JPEG that Fujifilm's RAF holds. Of the
//! others (Canon's CR3, which is not a TIFF, Sigma's X3F) nothing is read, and everything is
//! missing.

use std::io::{BufReader, Cursor, Read};
use std::path::Path;

use exif::{In, Tag, Value};

/// What the file of a photograph says of its camera and its lens; each none where it does not
/// say it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// The maker of the camera, and its model (`Make`, `Model`).
    pub maker: Option<String>,
    pub model: Option<String>,
    /// The lens (`LensModel`), and its maker (`LensMake`).
    pub lens: Option<String>,
    pub lens_maker: Option<String>,
    /// The focal length, in millimetres (`FocalLength`).
    pub focal_length: Option<f64>,
    /// The focal length that it is in 35 mm film (`FocalLengthIn35mmFilm`).
    pub focal_35: Option<f64>,
    /// The aperture, as its f-number (`FNumber`).
    pub aperture: Option<f64>,
    /// How far away it was focused, in metres (`SubjectDistance`; infinity as 10 km).
    pub distance: Option<f64>,
}

/// What the file says of the distance where it says infinity.
pub const INFINITY_METRES: f64 = 10_000.0;

impl Facts {
    /// What it does not say, of the camera, the lens, the focal length, the aperture and the
    /// distance, by those names.
    #[must_use]
    pub fn missing(&self) -> Vec<&'static str> {
        [
            ("camera", self.maker.is_some() && self.model.is_some()),
            ("lens", self.lens.is_some()),
            ("focal_length", self.focal_length.is_some()),
            ("aperture", self.aperture.is_some()),
            ("distance", self.distance.is_some()),
        ]
        .into_iter()
        .filter(|(_, said)| !said)
        .map(|(name, _)| name)
        .collect()
    }

    /// The crop factor of the camera, as the focal length in 35 mm film says it.
    #[must_use]
    pub fn crop_factor(&self) -> Option<f64> {
        match (self.focal_35, self.focal_length) {
            (Some(equivalent), Some(focal)) if focal > 0.0 && equivalent > 0.0 => {
                Some(equivalent / focal)
            }
            _ => None,
        }
    }
}

/// The first string of an ASCII value, trimmed of NULs and spaces; none where it is empty.
fn ascii(value: &Value) -> Option<String> {
    let Value::Ascii(strings) = value else {
        return None;
    };
    let text = String::from_utf8_lossy(strings.first()?);
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!text.is_empty()).then(|| text.to_owned())
}

/// The first number of a rational or whole value.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Rational(values) => values
            .first()
            .filter(|value| value.denom != 0)
            .map(exif::Rational::to_f64),
        Value::SRational(values) => values
            .first()
            .filter(|value| value.denom != 0)
            .map(exif::SRational::to_f64),
        _ => value.get_uint(0).map(f64::from),
    }
}

/// What read EXIF says.
#[must_use]
pub fn facts_of_exif(read: &exif::Exif) -> Facts {
    let field = |tag: Tag| read.get_field(tag, In::PRIMARY).map(|field| &field.value);
    let text = |tag: Tag| field(tag).and_then(ascii);
    let positive = |tag: Tag| {
        field(tag)
            .and_then(number)
            .filter(|value| value.is_finite() && *value > 0.0)
    };
    let distance = match field(Tag::SubjectDistance) {
        Some(Value::Rational(values)) => values.first().and_then(|value| {
            if value.num == u32::MAX {
                Some(INFINITY_METRES)
            } else if value.denom == 0 || value.num == 0 {
                None
            } else {
                Some(value.to_f64())
            }
        }),
        Some(other) => number(other).filter(|value| *value > 0.0),
        None => None,
    };
    Facts {
        maker: text(Tag::Make),
        model: text(Tag::Model),
        lens: text(Tag::LensModel),
        lens_maker: text(Tag::LensMake),
        focal_length: positive(Tag::FocalLength),
        focal_35: positive(Tag::FocalLengthIn35mmFilm),
        aperture: positive(Tag::FNumber),
        distance,
    }
}

/// The EXIF of `bytes`, the head of a file, as the kinds of files above hold it.
fn exif_of(bytes: Vec<u8>) -> Option<exif::Exif> {
    let reader = exif::Reader::new();
    let head: Option<[u8; 4]> = bytes.get(..4).and_then(|head| head.try_into().ok());
    match head.as_ref() {
        // ORF and RW2: a TIFF but for their word after the order of bytes.
        Some(b"IIRO" | b"IIRS" | b"IIU\0") => {
            let mut bytes = bytes;
            bytes[2..4].copy_from_slice(&[0x2A, 0x00]);
            reader.read_raw(bytes).ok()
        }
        Some(b"MMOR") => {
            let mut bytes = bytes;
            bytes[2..4].copy_from_slice(&[0x00, 0x2A]);
            reader.read_raw(bytes).ok()
        }
        _ if bytes.starts_with(b"FUJIFILM") => {
            // Its JPEG: where it starts and how long it is, at 84 and 88, big-endian.
            let word = |at: usize| -> Option<usize> {
                let four: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
                usize::try_from(u32::from_be_bytes(four)).ok()
            };
            let (start, length) = (word(84)?, word(88)?);
            let jpeg = bytes.get(start..start.checked_add(length)?)?;
            reader.read_from_container(&mut Cursor::new(jpeg)).ok()
        }
        _ => reader.read_from_container(&mut Cursor::new(bytes)).ok(),
    }
}

/// What the file at `path` says of its camera and its lens; nothing where it cannot be read or
/// holds no EXIF that is read (see the head of this module).
#[must_use]
pub fn facts_of_file(path: &Path) -> Facts {
    let Ok(file) = std::fs::File::open(path) else {
        return Facts::default();
    };
    let mut bytes = Vec::new();
    if BufReader::new(file).read_to_end(&mut bytes).is_err() {
        return Facts::default();
    }
    exif_of(bytes).map_or_else(Facts::default, |read| facts_of_exif(&read))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TIFF of one directory, little-endian, of the entries given (tag, type, count, value or
    /// offset), its values beyond it in `extra` at offset `8 + 2 + 12·n + 4`.
    fn tiff(entries: &[(u16, u16, u32, u32)], extra: &[u8]) -> Vec<u8> {
        let mut bytes = b"II*\0".to_vec();
        bytes.extend_from_slice(&8_u32.to_le_bytes());
        bytes.extend_from_slice(&u16::try_from(entries.len()).expect("few").to_le_bytes());
        for (tag, kind, count, value) in entries {
            bytes.extend_from_slice(&tag.to_le_bytes());
            bytes.extend_from_slice(&kind.to_le_bytes());
            bytes.extend_from_slice(&count.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(extra);
        bytes
    }

    #[test]
    fn a_file_that_says_nothing_misses_everything() {
        let facts = Facts::default();
        assert_eq!(
            facts.missing(),
            ["camera", "lens", "focal_length", "aperture", "distance"]
        );
        assert_eq!(facts.crop_factor(), None);
    }

    #[test]
    fn the_crop_factor_is_the_focal_length_in_film_over_the_focal_length() {
        let facts = Facts {
            focal_length: Some(20.0),
            focal_35: Some(30.0),
            ..Facts::default()
        };
        assert_eq!(facts.crop_factor(), Some(1.5));
    }

    #[test]
    fn the_make_and_model_of_a_tiff_are_read_and_an_orf_is_read_as_a_tiff() {
        // Two entries: Make "Olympus" (8 bytes with its NUL, at offset 38) and Model "E-M1"
        // (5 bytes, in the entry).
        let offset = 8 + 2 + 12 * 2 + 4;
        let mut model = [0_u8; 4];
        model.copy_from_slice(b"E-M1");
        let entries = [
            (0x010F, 2, 8, offset),
            (0x0110, 2, 4, u32::from_le_bytes(model)),
        ];
        let bytes = tiff(&entries, b"Olympus\0");
        let facts = exif_of(bytes.clone()).map(|read| facts_of_exif(&read));
        let facts = facts.expect("read");
        assert_eq!(facts.maker.as_deref(), Some("Olympus"));
        assert_eq!(facts.model.as_deref(), Some("E-M1"));
        let mut orf = bytes;
        orf[2..4].copy_from_slice(b"RO");
        let facts = exif_of(orf).map(|read| facts_of_exif(&read)).expect("read");
        assert_eq!(facts.maker.as_deref(), Some("Olympus"));
    }
}
