//! What the file of a photograph says of the camera and the lens that took it, as its EXIF says:
//! the camera's maker and model, the lens, its focal length (and the focal length that it is in
//! 35 mm film, which tells the crop factor of the camera), the aperture, and how far away it was
//! focused.
//!
//! EXIF is read by `kamadak-exif` from a JPEG, a PNG, a WebP, a HEIF or AVIF, and from a TIFF and
//! the raw files that are TIFFs (DNG, NEF, NRW, CR2, ARW, SR2, PEF, 3FR, ERF, MEF, IIQ…); and
//! here from the raw files that are a TIFF but for the first word of their header (Olympus's
//! ORF, Panasonic's RW2, read as TIFFs), and from the JPEG that Fujifilm's RAF holds.
//!
//! Of a raw file of a camera (every one that [`crate::raw_still::is_raw`] takes, a DNG too) whose
//! EXIF does not say its camera or its lens, as of Canon's CR3, which is not a TIFF, what it lacks
//! is taken from what `LibRaw` reads of the file ([`clavilux_libraw::metadata`]): the camera's
//! maker and model, the lens and its maker, the focal length, the focal length in 35 mm film and
//! the aperture. The distance is EXIF's alone. Of Sigma's X3F nothing is read, and everything is
//! missing: `LibRaw` is built without its library of X3F (`USE_X3FTOOLS`) and does not open it.

use std::io::{BufReader, Cursor, Read};
use std::path::Path;

use clavilux_libraw::Metadata;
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
pub fn exif_of(bytes: &[u8]) -> Option<exif::Exif> {
    let reader = exif::Reader::new();
    let head: Option<[u8; 4]> = bytes.get(..4).and_then(|head| head.try_into().ok());
    match head.as_ref() {
        // ORF and RW2: a TIFF but for their word after the order of bytes.
        Some(b"IIRO" | b"IIRS" | b"IIU\0") => {
            let mut bytes = bytes.to_vec();
            bytes[2..4].copy_from_slice(&[0x2A, 0x00]);
            reader.read_raw(bytes).ok()
        }
        Some(b"MMOR") => {
            let mut bytes = bytes.to_vec();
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
        _ if bytes.get(4..8) == Some(b"ftyp") && bytes.get(8..12) == Some(b"crx ") => {
            // Canon stores the primary TIFF and EXIF/GPS directories as
            // independent BMFF boxes. Reject bad box lengths before slicing.
            let directory = |name: &[u8; 4]| {
                let at = bytes.windows(4).position(|tag| tag == name)?;
                let first = at.checked_sub(4)?;
                let length = u32::from_be_bytes(bytes.get(first..at)?.try_into().ok()?) as usize;
                let body = bytes.get(at + 4..first.checked_add(length)?)?;
                exif::Reader::new().read_raw(body.to_vec()).ok()
            };
            let primary = directory(b"CMT1")?;
            if !crate::photo::exif_bounded(&primary) {
                return None;
            }
            let mut fields: Vec<_> = primary
                .fields()
                .filter(|f| f.ifd_num == In::PRIMARY)
                .cloned()
                .collect();
            for (name, context) in [
                (b"CMT2", exif::Context::Exif),
                (b"CMT4", exif::Context::Gps),
            ] {
                if let Some(extra) = directory(name).filter(crate::photo::exif_bounded) {
                    for source in extra.fields().filter(|f| f.ifd_num == In::PRIMARY) {
                        let mut field = source.clone();
                        field.tag = Tag(context, field.tag.number());
                        if !fields.iter().any(|old| old.tag == field.tag) {
                            fields.push(field);
                        }
                    }
                }
            }
            let mut writer = exif::experimental::Writer::new();
            for field in &fields {
                writer.push_field(field);
            }
            let mut out = Cursor::new(Vec::new());
            writer.write(&mut out, primary.little_endian()).ok()?;
            reader.read_raw(out.into_inner()).ok()
        }
        _ => reader.read_from_container(&mut Cursor::new(bytes)).ok(),
    }
}

/// What the file at `path` says of its camera and its lens; nothing where it cannot be read or
/// holds nothing that is read (see the head of this module): its EXIF, and of a raw file of a
/// camera what `LibRaw` reads of it where its EXIF does not say its camera or its lens.
#[must_use]
pub fn facts_of_file(path: &Path) -> Facts {
    let Ok(file) = std::fs::File::open(path) else {
        return Facts::default();
    };
    let mut bytes = Vec::new();
    if BufReader::new(file).read_to_end(&mut bytes).is_err() {
        return Facts::default();
    }
    facts_of_bytes(path, bytes, |bytes| clavilux_libraw::metadata(bytes).ok())
}

/// RAW formats whose metadata is outside standard TIFF containers.
#[must_use]
pub fn raw_exif(path: &Path) -> Option<exif::Exif> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(extension.as_str(), "orf" | "rw2" | "raf" | "cr3") {
        return None;
    }
    exif_of(&std::fs::read(path).ok()?)
}

/// What `bytes`, the whole of the file at `path`, say of its camera and its lens: their EXIF,
/// and, of a raw file of a camera whose EXIF does not say its camera or its lens, what `libraw`
/// reads of the bytes ([`clavilux_libraw::metadata`]; a fake in the tests) in place of what the
/// EXIF lacks ([`completed`]).
fn facts_of_bytes(
    path: &Path,
    bytes: Vec<u8>,
    libraw: impl FnOnce(Vec<u8>) -> Option<Metadata>,
) -> Facts {
    let facts = exif_of(&bytes).map_or_else(Facts::default, |read| facts_of_exif(&read));
    let asked = (facts.maker.is_none() || facts.model.is_none() || facts.lens.is_none())
        && crate::raw_still::is_raw(path, true);
    if !asked {
        return facts;
    }
    if let Some(metadata) = libraw(bytes) {
        completed(facts, &metadata)
    } else {
        facts
    }
}

/// `facts` of EXIF, with what `LibRaw` read of the same file in place of what they lack: the
/// camera's maker and model (the model as its EXIF would write it, [`model_as_exif`]), the lens
/// and its maker, the focal length, the focal length in 35 mm film and the aperture. Nothing of
/// what the EXIF says is replaced, and the distance is EXIF's alone (`LibRaw` gives none).
fn completed(facts: Facts, metadata: &Metadata) -> Facts {
    let named = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    let positive = |value: Option<f32>| {
        value
            .map(f64::from)
            .filter(|value| value.is_finite() && *value > 0.0)
    };
    let maker = named(metadata.make.as_str());
    let model = named(metadata.model.as_str()).map(|model| model_as_exif(maker.as_deref(), model));
    Facts {
        maker: facts.maker.or(maker),
        model: facts.model.or(model),
        lens: facts.lens.or_else(|| metadata.lens.clone()),
        lens_maker: facts.lens_maker.or_else(|| metadata.lens_maker.clone()),
        focal_length: facts
            .focal_length
            .or_else(|| positive(metadata.focal_length)),
        focal_35: facts.focal_35.or_else(|| positive(metadata.focal_35)),
        aperture: facts.aperture.or_else(|| positive(metadata.aperture)),
        distance: facts.distance,
    }
}

/// The model of a camera as `LibRaw` names it, as its EXIF writes it, by which the database of
/// Lensfun knows it: `LibRaw` takes the name of the maker off the front of a model that begins
/// with it (`EOS R5` of a Canon whose EXIF says `Canon EOS R5`), so it is put back in front where
/// the model does not begin with it. Of a maker whose EXIF writes no such name (Sony's
/// `ILCE-7RM3`) the model is then not as its EXIF writes it; such files say their camera in an
/// EXIF that is read, and are not asked of `LibRaw` for it.
fn model_as_exif(maker: Option<&str>, model: String) -> String {
    let Some(maker) = maker else {
        return model;
    };
    let (lower, maker_lower) = (model.to_lowercase(), maker.to_lowercase());
    let begins = lower
        .strip_prefix(maker_lower.as_str())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    if begins {
        model
    } else {
        format!("{maker} {model}")
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use exif::experimental::Writer;
    use exif::{Field, Rational};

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
        let facts = exif_of(&bytes).map(|read| facts_of_exif(&read));
        let facts = facts.expect("read");
        assert_eq!(facts.maker.as_deref(), Some("Olympus"));
        assert_eq!(facts.model.as_deref(), Some("E-M1"));
        let mut orf = bytes;
        orf[2..4].copy_from_slice(b"RO");
        let facts = exif_of(&orf)
            .map(|read| facts_of_exif(&read))
            .expect("read");
        assert_eq!(facts.maker.as_deref(), Some("Olympus"));
    }

    /// A TIFF of Intel's order that holds `fields`: those of TIFF in its first directory, those
    /// of EXIF in its directory of EXIF.
    fn tiff_of(fields: &[Field]) -> Vec<u8> {
        let mut writer = Writer::new();
        for field in fields {
            writer.push_field(field);
        }
        let mut written = Cursor::new(Vec::new());
        writer.write(&mut written, true).expect("written");
        written.into_inner()
    }

    /// A field of the primary picture.
    fn field(tag: Tag, value: Value) -> Field {
        Field {
            tag,
            ifd_num: In::PRIMARY,
            value,
        }
    }

    /// A field of ASCII of the primary picture.
    fn text(tag: Tag, value: &str) -> Field {
        field(tag, Value::Ascii(vec![value.as_bytes().to_vec()]))
    }

    /// What a fake `LibRaw` reads of a CR3 of a Canon: its camera as `LibRaw` names it, its lens,
    /// its focal length and its aperture.
    fn canon() -> Metadata {
        Metadata {
            make: "Canon".to_owned(),
            model: "EOS R5".to_owned(),
            lens: Some("RF24-105mm F4 L IS USM".to_owned()),
            lens_maker: None,
            focal_length: Some(50.0),
            focal_35: None,
            aperture: Some(4.0),
        }
    }

    #[test]
    fn a_raw_file_whose_exif_is_not_read_says_what_libraw_reads_of_its_camera_and_its_lens() {
        let asked = Cell::new(0);
        let cr3 = b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom".to_vec();
        let facts = facts_of_bytes(Path::new("IMG_0001.CR3"), cr3, |_| {
            asked.set(asked.get() + 1);
            Some(canon())
        });
        assert_eq!(asked.get(), 1);
        assert_eq!(
            facts,
            Facts {
                maker: Some("Canon".to_owned()),
                // As its EXIF would write it, and as the database of Lensfun names it.
                model: Some("Canon EOS R5".to_owned()),
                lens: Some("RF24-105mm F4 L IS USM".to_owned()),
                lens_maker: None,
                focal_length: Some(50.0),
                focal_35: None,
                aperture: Some(4.0),
                distance: None,
            }
        );
        // Nothing, where LibRaw cannot read it either.
        let unread = facts_of_bytes(Path::new("IMG_0002.cr3"), Vec::new(), |_| None);
        assert_eq!(unread, Facts::default());
    }

    #[test]
    fn what_the_exif_of_a_raw_file_says_is_kept_and_what_it_lacks_is_taken_from_libraw() {
        let bytes = tiff_of(&[
            text(Tag::Make, "NIKON CORPORATION"),
            text(Tag::Model, "NIKON D850"),
            field(
                Tag::FocalLength,
                Value::Rational(vec![Rational { num: 35, denom: 1 }]),
            ),
        ]);
        let nikon = Metadata {
            make: "Nikon".to_owned(),
            model: "D850".to_owned(),
            lens: Some("AF-S Nikkor 35mm f/1.8G ED".to_owned()),
            lens_maker: Some("Nikon".to_owned()),
            focal_length: Some(36.0),
            focal_35: Some(52.0),
            aperture: Some(2.0),
        };
        let facts = facts_of_bytes(Path::new("DSC_0001.NEF"), bytes, |_| Some(nikon));
        assert_eq!(
            facts,
            Facts {
                maker: Some("NIKON CORPORATION".to_owned()),
                model: Some("NIKON D850".to_owned()),
                lens: Some("AF-S Nikkor 35mm f/1.8G ED".to_owned()),
                lens_maker: Some("Nikon".to_owned()),
                focal_length: Some(35.0),
                focal_35: Some(52.0),
                aperture: Some(2.0),
                distance: None,
            }
        );
    }

    #[test]
    fn libraw_is_not_asked_where_the_exif_says_the_camera_and_the_lens_or_of_what_is_no_raw_file() {
        let asked = Cell::new(false);
        let bytes = tiff_of(&[
            text(Tag::Make, "Canon"),
            text(Tag::Model, "Canon EOS 5D Mark IV"),
            text(Tag::LensModel, "EF24-105mm f/4L IS USM"),
        ]);
        let facts = facts_of_bytes(Path::new("IMG_0001.CR2"), bytes, |_| {
            asked.set(true);
            Some(canon())
        });
        assert!(!asked.get());
        assert_eq!(facts.model.as_deref(), Some("Canon EOS 5D Mark IV"));
        assert_eq!(facts.lens.as_deref(), Some("EF24-105mm f/4L IS USM"));
        // A JPEG says what its EXIF says, whatever that lacks.
        let facts = facts_of_bytes(Path::new("photo.jpg"), b"no EXIF at all".to_vec(), |_| {
            asked.set(true);
            Some(canon())
        });
        assert!(!asked.get());
        assert_eq!(facts, Facts::default());
    }

    #[test]
    fn a_model_that_libraw_names_without_its_maker_is_given_with_it_as_the_exif_writes_it() {
        assert_eq!(
            model_as_exif(Some("Canon"), "EOS R5".to_owned()),
            "Canon EOS R5"
        );
        assert_eq!(
            model_as_exif(Some("Canon"), "Canon EOS R5".to_owned()),
            "Canon EOS R5"
        );
        assert_eq!(
            model_as_exif(Some("LEICA"), "Leica M10".to_owned()),
            "Leica M10"
        );
        assert_eq!(
            model_as_exif(Some("Canon"), "Canonet QL17".to_owned()),
            "Canon Canonet QL17"
        );
        assert_eq!(model_as_exif(None, "EOS R5".to_owned()), "EOS R5");
    }
}
