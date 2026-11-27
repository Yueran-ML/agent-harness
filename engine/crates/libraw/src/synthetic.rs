//! Small DNGs written in Rust, for the tests of this crate and of those that read raw files
//! through it (the frames of `CinemaDNG`, the raw files of photographs): a mosaic behind a Bayer
//! pattern (or another that a test writes in `pattern`, as X-Trans of six by six; or, where a
//! test asks for a linear DNG, three samples a pixel), uncompressed, in 16 bits, in the first
//! directory of a TIFF of Intel's order, with the tags of DNG that a test asks for, and a
//! directory of EXIF after the samples where a test says what it holds ([`Exif`]). No camera
//! wrote them, and they hold nothing that is not said here.
//!
//! `LibRaw` refuses a picture of less than 22 sites either way, so that a test's mosaic is at
//! least that.

/// A tag of TIFF, as it is written in a directory.
struct Tag {
    number: u16,
    kind: u16,
    count: u32,
    bytes: Vec<u8>,
}

/// The kinds of the values of a tag.
const BYTE: u16 = 1;
const ASCII: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;
const SRATIONAL: u16 = 10;

/// What a rational of a test is written over.
const DENOMINATOR: i32 = 10_000;

/// The tag of the first directory that points to the directory of EXIF (`ExifIFD`).
const EXIF_IFD: u16 = 34665;

/// What the directory of EXIF of a DNG says of the lens and of the shot, each where it is some;
/// no such directory is written where all are none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exif {
    /// `LensModel` (42036).
    pub lens: Option<String>,
    /// `LensMake` (42035).
    pub lens_make: Option<String>,
    /// `FocalLength` (37386), in millimetres.
    pub focal_length: Option<f64>,
    /// `FocalLengthIn35mmFilm` (41989), in millimetres.
    pub focal_35: Option<u16>,
    /// `FNumber` (33437).
    pub aperture: Option<f64>,
}

/// A DNG to be written: its mosaic and the tags that it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Dng {
    /// How many sites a row has (`ImageWidth`).
    pub width: u32,
    /// How many rows it has (`ImageLength`).
    pub height: u32,
    /// The colours of the four sites of its pattern, as `CFAPattern` writes them: 0 red, 1
    /// green, 2 blue; the two of the first row, then the two of the second.
    pub cfa: [u8; 4],
    /// The size of the pattern (`CFARepeatPatternDim`): two by two, but where a test says
    /// otherwise, and then `pattern` is written in place of `cfa`.
    pub pattern: Option<(u16, u16, Vec<u8>)>,
    /// Its samples, `width · height` of them, row after row.
    pub samples: Vec<u16>,
    /// `BlackLevel`, one for all.
    pub black: u32,
    /// `WhiteLevel`.
    pub white: u32,
    /// `ColorMatrix1` (rows of the camera, columns of XYZ) and `CalibrationIlluminant1`.
    pub matrix_1: Option<([[f64; 3]; 3], u16)>,
    /// `ColorMatrix2` and `CalibrationIlluminant2`.
    pub matrix_2: Option<([[f64; 3]; 3], u16)>,
    /// `ForwardMatrix1` (rows of XYZ, columns of the camera).
    pub forward_1: Option<[[f64; 3]; 3]>,
    /// `AsShotNeutral`.
    pub neutral: Option<[f64; 3]>,
    /// `BaselineExposure`, in stops.
    pub baseline_exposure: Option<f64>,
    /// `LinearizationTable`.
    pub linearization: Option<Vec<u16>>,
    /// `DefaultCropOrigin` and `DefaultCropSize`: left, top, width, height.
    pub default_crop: Option<[u32; 4]>,
    /// `Orientation`, as EXIF numbers it.
    pub orientation: u16,
    /// `FrameRate` of `CinemaDNG`: a numerator and a denominator.
    pub frame_rate: Option<(i32, i32)>,
    /// `TimeCodes` of `CinemaDNG`: one time code of SMPTE 12M, its eight bytes.
    pub time_code: Option<[u8; 8]>,
    /// `ReelName` of `CinemaDNG`.
    pub reel: Option<String>,
    /// `Make`.
    pub make: String,
    /// `Model`.
    pub model: String,
    /// Written as a linear DNG (`PhotometricInterpretation` 34892): three samples a pixel, red,
    /// green and blue, so `3 · width · height` samples, and no pattern (`cfa` and `pattern` are
    /// not written).
    pub linear: bool,
    /// What its directory of EXIF says.
    pub exif: Exif,
}

impl Dng {
    /// A DNG of `width` × `height` sites behind red and green over green and blue, every sample
    /// at the middle of 12 bits, black 0 and white 4095, a matrix from XYZ that is the identity
    /// under D65, and nothing else said.
    #[must_use]
    pub fn plain(width: u32, height: u32) -> Dng {
        Dng {
            width,
            height,
            cfa: [0, 1, 1, 2],
            pattern: None,
            samples: vec![2048; width as usize * height as usize],
            black: 0,
            white: 4095,
            matrix_1: Some(([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 21)),
            matrix_2: None,
            forward_1: None,
            neutral: None,
            baseline_exposure: None,
            linearization: None,
            default_crop: None,
            orientation: 1,
            frame_rate: None,
            time_code: None,
            reel: None,
            make: "Columbina".to_owned(),
            model: "Synthetic".to_owned(),
            linear: false,
            exif: Exif::default(),
        }
    }

    /// Its bytes: a TIFF of Intel's order whose first directory holds the tags and points to one
    /// strip of the samples, and, where its EXIF says anything, to a directory of EXIF after them.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        let mut tags = self.tags();
        tags.sort_by_key(|tag| tag.number);
        // The header, the directory, then the values of more than four bytes, then the strip,
        // then the directory of EXIF and its values.
        let directory = 8_u32;
        let after = directory + 2 + 12 * tags.len() as u32 + 4;
        let mut values = Vec::new();
        let mut entries = Vec::new();
        let mut strip_entry = None;
        let mut exif_entry = None;
        for (at, tag) in tags.iter().enumerate() {
            let mut entry = Vec::with_capacity(12);
            entry.extend_from_slice(&tag.number.to_le_bytes());
            entry.extend_from_slice(&tag.kind.to_le_bytes());
            entry.extend_from_slice(&tag.count.to_le_bytes());
            if tag.number == 273 {
                // StripOffsets: filled once the strip's place is known.
                strip_entry = Some(at);
                entry.extend_from_slice(&[0; 4]);
            } else if tag.number == EXIF_IFD {
                // Filled once the place of the directory of EXIF is known.
                exif_entry = Some(at);
                entry.extend_from_slice(&[0; 4]);
            } else if tag.bytes.len() <= 4 {
                let mut inline = tag.bytes.clone();
                inline.resize(4, 0);
                entry.extend_from_slice(&inline);
            } else {
                let offset = after + values.len() as u32;
                entry.extend_from_slice(&offset.to_le_bytes());
                values.extend_from_slice(&tag.bytes);
                if values.len() % 2 == 1 {
                    values.push(0);
                }
            }
            entries.push(entry);
        }
        let strip = after + values.len() as u32;
        if let Some(at) = strip_entry {
            entries[at][8..12].copy_from_slice(&strip.to_le_bytes());
        }
        // After the samples, which are of two bytes each: on a word, as TIFF wants a directory.
        let exif = strip + self.samples.len() as u32 * 2;
        if let Some(at) = exif_entry {
            entries[at][8..12].copy_from_slice(&exif.to_le_bytes());
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"II");
        out.extend_from_slice(&42_u16.to_le_bytes());
        out.extend_from_slice(&directory.to_le_bytes());
        out.extend_from_slice(&(tags.len() as u16).to_le_bytes());
        for entry in entries {
            out.extend_from_slice(&entry);
        }
        out.extend_from_slice(&0_u32.to_le_bytes());
        out.extend_from_slice(&values);
        for sample in &self.samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        if exif_entry.is_some() {
            out.extend_from_slice(&directory_of(&self.exif_tags(), exif));
        }
        out
    }

    /// The tags of its directory of EXIF, in their order; none where its EXIF says nothing.
    fn exif_tags(&self) -> Vec<Tag> {
        let exif = &self.exif;
        let mut tags = Vec::new();
        if let Some(number) = exif.aperture {
            tags.push(rational(33437, &[number]));
        }
        if let Some(millimetres) = exif.focal_length {
            tags.push(rational(37386, &[millimetres]));
        }
        if let Some(film) = exif.focal_35 {
            tags.push(short(41989, &[film]));
        }
        if let Some(maker) = &exif.lens_make {
            tags.push(ascii(42035, maker));
        }
        if let Some(lens) = &exif.lens {
            tags.push(ascii(42036, lens));
        }
        tags.sort_by_key(|tag| tag.number);
        tags
    }

    /// The tags that it says, in no order.
    fn tags(&self) -> Vec<Tag> {
        let strip_bytes = self.samples.len() as u32 * 2;
        // A linear DNG: red, green and blue at each pixel; else a mosaic, one sample a site.
        let bits: &[u16] = if self.linear { &[16, 16, 16] } else { &[16] };
        let (photometric, samples): (u16, u16) = if self.linear { (34892, 3) } else { (32803, 1) };
        let mut tags = vec![
            long(254, &[0]),
            long(256, &[self.width]),
            long(257, &[self.height]),
            short(258, bits),
            short(259, &[1]),
            short(262, &[photometric]),
            ascii(271, &self.make),
            ascii(272, &self.model),
            long(273, &[0]),
            short(274, &[self.orientation]),
            short(277, &[samples]),
            long(278, &[self.height]),
            long(279, &[strip_bytes]),
            short(284, &[1]),
            byte(50706, &[1, 4, 0, 0]),
            byte(50707, &[1, 1, 0, 0]),
            ascii(50708, &format!("{} {}", self.make, self.model)),
            long(50714, &[self.black]),
            long(50717, &[self.white]),
        ];
        // A linear DNG has no pattern of filters.
        if !self.linear {
            if let Some((rows, columns, colours)) = &self.pattern {
                tags.push(short(33421, &[*rows, *columns]));
                tags.push(byte(33422, colours));
            } else {
                tags.push(short(33421, &[2, 2]));
                tags.push(byte(33422, &self.cfa));
            }
        }
        if self.exif != Exif::default() {
            tags.push(long(EXIF_IFD, &[0]));
        }
        if let Some((matrix, illuminant)) = &self.matrix_1 {
            tags.push(srational(50721, &matrix.concat()));
            tags.push(short(50778, &[*illuminant]));
        }
        if let Some((matrix, illuminant)) = &self.matrix_2 {
            tags.push(srational(50722, &matrix.concat()));
            tags.push(short(50779, &[*illuminant]));
        }
        if let Some(matrix) = &self.forward_1 {
            tags.push(srational(50964, &matrix.concat()));
        }
        if let Some(neutral) = &self.neutral {
            tags.push(rational(50728, neutral));
        }
        if let Some(stops) = self.baseline_exposure {
            tags.push(srational(50730, &[stops]));
        }
        if let Some(table) = &self.linearization {
            tags.push(short(50712, table));
        }
        if let Some([left, top, width, height]) = self.default_crop {
            tags.push(long(50719, &[left, top]));
            tags.push(long(50720, &[width, height]));
        }
        if let Some(code) = &self.time_code {
            tags.push(byte(51043, code));
        }
        if let Some((num, den)) = self.frame_rate {
            let mut bytes = Vec::with_capacity(8);
            bytes.extend_from_slice(&num.to_le_bytes());
            bytes.extend_from_slice(&den.to_le_bytes());
            tags.push(Tag {
                number: 51044,
                kind: SRATIONAL,
                count: 1,
                bytes,
            });
        }
        if let Some(reel) = &self.reel {
            tags.push(ascii(51081, reel));
        }
        tags
    }
}

/// A directory of TIFF that begins at `at` of the file: its count, its entries in the order given,
/// the offset of no next one, then the values of more than four bytes that its entries point to,
/// each begun on a word.
fn directory_of(tags: &[Tag], at: u32) -> Vec<u8> {
    let after = at + 2 + 12 * tags.len() as u32 + 4;
    let mut values = Vec::new();
    let mut out = Vec::new();
    out.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    for tag in tags {
        out.extend_from_slice(&tag.number.to_le_bytes());
        out.extend_from_slice(&tag.kind.to_le_bytes());
        out.extend_from_slice(&tag.count.to_le_bytes());
        if tag.bytes.len() <= 4 {
            let mut inline = tag.bytes.clone();
            inline.resize(4, 0);
            out.extend_from_slice(&inline);
        } else {
            let offset = after + values.len() as u32;
            out.extend_from_slice(&offset.to_le_bytes());
            values.extend_from_slice(&tag.bytes);
            if values.len() % 2 == 1 {
                values.push(0);
            }
        }
    }
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&values);
    out
}

fn byte(number: u16, values: &[u8]) -> Tag {
    Tag {
        number,
        kind: BYTE,
        count: values.len() as u32,
        bytes: values.to_vec(),
    }
}

fn ascii(number: u16, text: &str) -> Tag {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    Tag {
        number,
        kind: ASCII,
        count: bytes.len() as u32,
        bytes,
    }
}

fn short(number: u16, values: &[u16]) -> Tag {
    Tag {
        number,
        kind: SHORT,
        count: values.len() as u32,
        bytes: values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
    }
}

fn long(number: u16, values: &[u32]) -> Tag {
    Tag {
        number,
        kind: LONG,
        count: values.len() as u32,
        bytes: values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
    }
}

fn rational(number: u16, values: &[f64]) -> Tag {
    let mut bytes = Vec::with_capacity(values.len() * 8);
    for value in values {
        let num = (value * f64::from(DENOMINATOR)).round() as u32;
        bytes.extend_from_slice(&num.to_le_bytes());
        bytes.extend_from_slice(&(DENOMINATOR as u32).to_le_bytes());
    }
    Tag {
        number,
        kind: RATIONAL,
        count: values.len() as u32,
        bytes,
    }
}

fn srational(number: u16, values: &[f64]) -> Tag {
    let mut bytes = Vec::with_capacity(values.len() * 8);
    for value in values {
        let num = (value * f64::from(DENOMINATOR)).round() as i32;
        bytes.extend_from_slice(&num.to_le_bytes());
        bytes.extend_from_slice(&DENOMINATOR.to_le_bytes());
    }
    Tag {
        number,
        kind: SRATIONAL,
        count: values.len() as u32,
        bytes,
    }
}
