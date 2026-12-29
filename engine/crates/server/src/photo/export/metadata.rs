//! What an exported photo says of itself besides its picture: the EXIF of its file, kept, with
//! what the export changed and what the photo was given by hand written over it; and XMP of its
//! title, caption, keywords and time.
//!
//! # EXIF
//!
//! The fields of the main picture of the original's EXIF ([`read`]) are written again
//! ([`tree`]), in its byte order, but for those that say how its pixels were stored (their
//! size, their samples, their strips and tiles, their compression), which the file that is
//! written says for itself; its thumbnail (the second picture of the EXIF), which would show
//! the photo as it was; its ICC profile and XMP, which the export writes its own of; and its
//! orientation, which is 1, as the pixels are written upright. The size of the picture in the
//! fields of Exif is that written, and its colour space sRGB (1) or uncalibrated (65535), as
//! the space written is, with the index of interoperability of DCF (`R98` of sRGB, `R03` of
//! Adobe RGB). The maker's note is kept as it is: a note whose own places count from the start
//! of the EXIF of the original (some makers' do) is not read rightly where the export puts it.
//!
//! What the photo was given by hand is written in place of what the file says: its caption (or
//! its title, where it has no caption) as the description of the picture, the time it was
//! taken as `DateTimeOriginal` (the clock of the place) and `OffsetTimeOriginal`, the place
//! where it was taken as the fields of GPS. Without its GPS (`strip_gps`), no field of GPS is
//! written, neither the file's nor the photo's.
//!
//! # How it was made
//!
//! Where the export is asked to mark retouched photos (`retouched_flag`, the export dialog's
//! "Mark as retouched", spec of 2026-11-27 §13.6.6), the XMP says how the version exported was
//! made, as the IPTC's vocabulary of digital source types says it ([`DigitalSource`],
//! `Iptc4xmpExt:DigitalSourceType`): edited with generative AI where the version is a picture
//! that a generative model made or shows a layer of pixels that one painted into, edited by hand
//! where it shows any other layer but the grade layer, and nothing where it shows none.

use std::fmt::Write as _;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use clavilux_media::photo::Space;
use clavilux_model::layers::LayerContent;
use clavilux_model::photo::{Location, Taken};
use clavilux_model::Look;
use exif::{Context, Field, In};

use super::ifd::{Entry, Order, Tree};

/// The name that an export writes as the software that made the file.
pub const SOFTWARE: &str = "Clavilux";

/// Tags of the main directory.
const IMAGE_DESCRIPTION: u16 = 270;
const ORIENTATION: u16 = 274;
const SOFTWARE_TAG: u16 = 305;
/// Tags of the directory of Exif.
const EXIF_VERSION: u16 = 36864;
const DATE_TIME_ORIGINAL: u16 = 36867;
const OFFSET_TIME_ORIGINAL: u16 = 36881;
const SUB_SEC_TIME_ORIGINAL: u16 = 37521;
const COLOR_SPACE: u16 = 40961;
const PIXEL_X_DIMENSION: u16 = 40962;
const PIXEL_Y_DIMENSION: u16 = 40963;
/// The tag of the index of interoperability.
const INTEROPERABILITY_INDEX: u16 = 1;

/// The tags of the main directory that say how the picture of the original was stored, or that
/// the export writes of its own: none is kept.
const NOT_KEPT_MAIN: [u16; 37] = [
    254, // NewSubfileType
    255, // SubfileType
    256, // ImageWidth
    257, // ImageLength
    258, // BitsPerSample
    259, // Compression
    262, // PhotometricInterpretation
    263, // Threshholding
    266, // FillOrder
    273, // StripOffsets
    ORIENTATION,
    277, // SamplesPerPixel
    278, // RowsPerStrip
    279, // StripByteCounts
    280, // MinSampleValue
    281, // MaxSampleValue
    284, // PlanarConfiguration
    SOFTWARE_TAG,
    317,   // Predictor
    320,   // ColorMap
    322,   // TileWidth
    323,   // TileLength
    324,   // TileOffsets
    325,   // TileByteCounts
    330,   // SubIFDs
    338,   // ExtraSamples
    339,   // SampleFormat
    513,   // JPEGInterchangeFormat
    514,   // JPEGInterchangeFormatLength
    529,   // YCbCrCoefficients
    530,   // YCbCrSubSampling
    531,   // YCbCrPositioning
    532,   // ReferenceBlackWhite
    700,   // XMP
    34377, // Photoshop's resources, which hold a thumbnail
    34675, // InterColorProfile
    40965, // a pointer of interoperability, out of its place
];

/// The tags of the directory of Exif that the export writes of its own.
const NOT_KEPT_EXIF: [u16; 3] = [COLOR_SPACE, PIXEL_X_DIMENSION, PIXEL_Y_DIMENSION];

/// The tags of the directory of interoperability that say what the export changes: the index
/// of DCF, and the size of the picture (`RelatedImageWidth`, `RelatedImageLength`).
const NOT_KEPT_INTEROP: [u16; 3] = [INTEROPERABILITY_INDEX, 4097, 4098];

/// The EXIF of a file: its byte order and the fields of its main picture.
#[derive(Clone, Debug)]
pub struct Original {
    pub order: Order,
    pub fields: Vec<Field>,
}

impl Original {
    /// The text of field `tag` of `context`, where it is one of ASCII.
    #[must_use]
    pub fn text(&self, context: Context, tag: u16) -> Option<String> {
        self.fields
            .iter()
            .find(|field| field.tag.context() == context && field.tag.number() == tag)
            .and_then(|field| {
                if let exif::Value::Ascii(texts) = &field.value {
                    texts
                        .first()
                        .map(|text| String::from_utf8_lossy(text).into_owned())
                } else {
                    None
                }
            })
    }
}

/// The EXIF of the file at `path`, as far as it can be read: none where it has none, or it
/// cannot be read at all, or it says more than a photo has (more entries, or more bytes of
/// values, than [`clavilux_media::photo::exif_bounded`] lets be made at once).
#[must_use]
pub fn read(path: &Path) -> Option<Original> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let exif = exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut reader)
        .or_else(|error| error.distill_partial_result(|_| {}))
        .ok()
        .or_else(|| clavilux_media::lens::facts::raw_exif(path))?;
    if !clavilux_media::photo::exif_bounded(&exif) {
        return None;
    }
    Some(Original {
        order: Order::of(exif.little_endian()),
        fields: exif
            .fields()
            .filter(|field| field.ifd_num == In::PRIMARY)
            .cloned()
            .collect(),
    })
}

/// What the photo was given by hand: written over what its file says.
#[derive(Clone, Debug, Default)]
pub struct Details {
    pub title: String,
    pub caption: String,
    pub keywords: Vec<String>,
    pub time: Option<Taken>,
    pub place: Option<Location>,
}

impl Details {
    /// The description of the picture: its caption, or its title where it has no caption.
    fn description(&self) -> Option<&str> {
        [self.caption.as_str(), self.title.as_str()]
            .into_iter()
            .find(|text| !text.is_empty())
    }
}

/// What the export writes that the EXIF says: the size of the picture, its space, and whether
/// its GPS is left out.
#[derive(Clone, Copy, Debug)]
pub struct Written {
    pub size: (u32, u32),
    pub space: Space,
    pub strip_gps: bool,
}

/// The directories of the EXIF that an export writes (see the module), in `order`.
#[must_use]
pub fn tree(
    original: Option<&Original>,
    details: &Details,
    written: &Written,
    order: Order,
    maker_note: bool,
) -> Tree {
    let mut tree = Tree::default();
    let gps_replaced = written.strip_gps || details.place.is_some();
    for field in original.map_or(&[][..], |original| original.fields.as_slice()) {
        let number = field.tag.number();
        let kept = match field.tag.context() {
            Context::Tiff => !NOT_KEPT_MAIN.contains(&number) && !(50706..=52000).contains(&number),
            Context::Exif => !NOT_KEPT_EXIF.contains(&number) && (maker_note || number != 37500),
            Context::Interop => !NOT_KEPT_INTEROP.contains(&number),
            Context::Gps => !gps_replaced,
            _ => false,
        };
        if !kept {
            continue;
        }
        if let (Some(entry), Some(directory)) =
            (Entry::of(order, field), tree.of(field.tag.context()))
        {
            directory.set(entry);
        }
    }
    tree.main.set(Entry::shorts(order, ORIENTATION, &[1]));
    tree.main.set(Entry::ascii(SOFTWARE_TAG, SOFTWARE));
    if let Some(description) = details.description() {
        tree.main.set(Entry::ascii(IMAGE_DESCRIPTION, description));
    }
    if !tree.exif.has(EXIF_VERSION) {
        tree.exif.set(Entry::bytes(EXIF_VERSION, b"0232", true));
    }
    tree.exif
        .set(Entry::longs(order, PIXEL_X_DIMENSION, &[written.size.0]));
    tree.exif
        .set(Entry::longs(order, PIXEL_Y_DIMENSION, &[written.size.1]));
    let srgb = written.space == Space::Srgb;
    tree.exif.set(Entry::shorts(
        order,
        COLOR_SPACE,
        &[if srgb { 1 } else { 0xffff }],
    ));
    match written.space {
        Space::Srgb => tree
            .interop
            .set(Entry::ascii(INTEROPERABILITY_INDEX, "R98")),
        Space::AdobeRgb => tree
            .interop
            .set(Entry::ascii(INTEROPERABILITY_INDEX, "R03")),
        Space::DisplayP3 => {}
    }
    if let Some((clock, offset)) = details.time.and_then(exif_time) {
        tree.exif.remove(SUB_SEC_TIME_ORIGINAL);
        tree.exif.set(Entry::ascii(DATE_TIME_ORIGINAL, &clock));
        if let Some(offset) = offset {
            tree.exif.set(Entry::ascii(OFFSET_TIME_ORIGINAL, &offset));
        } else {
            tree.exif.remove(OFFSET_TIME_ORIGINAL);
        }
    }
    if !written.strip_gps {
        if let Some(place) = details.place {
            for entry in gps(order, place) {
                tree.gps.set(entry);
            }
        }
    }
    tree
}

/// The fields of GPS of `place` (Exif 2.32, 4.6.6): version 2.3, latitude and longitude in
/// degrees, minutes and seconds to a thousandth of a second, and the altitude to a centimetre,
/// above or below the level of the sea.
#[must_use]
pub fn gps(order: Order, place: Location) -> Vec<Entry> {
    let mut entries = vec![
        Entry::bytes(0, &[2, 3, 0, 0], false),
        Entry::ascii(1, if place.latitude < 0.0 { "S" } else { "N" }),
        Entry::rationals(order, 2, &dms(place.latitude)),
        Entry::ascii(3, if place.longitude < 0.0 { "W" } else { "E" }),
        Entry::rationals(order, 4, &dms(place.longitude)),
    ];
    if let Some(altitude) = place.altitude {
        entries.push(Entry::bytes(5, &[u8::from(altitude < 0.0)], false));
        entries.push(Entry::rationals(
            order,
            6,
            &[(rounded(altitude.abs() * 100.0), 100)],
        ));
    }
    entries
}

/// `degrees`, either way, as degrees, minutes and thousandths of seconds.
fn dms(degrees: f64) -> [(u32, u32); 3] {
    let thousandths = rounded(degrees.abs() * 3_600_000.0);
    [
        (thousandths / 3_600_000, 1),
        (thousandths % 3_600_000 / 60_000, 1),
        (thousandths % 60_000, 1000),
    ]
}

/// `value`, 0 or more, the nearest whole number, held to `u32`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held to 0..=u32::MAX before it is made a whole number"
)]
fn rounded(value: f64) -> u32 {
    if value.is_finite() {
        value.round().clamp(0.0, f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

/// The clock of the place of `time` (UTC where its offset is not known): its year, month, day,
/// hour, minute and second.
#[must_use]
pub fn clock(time: Taken) -> (i64, u32, u32, u32, u32, u32) {
    let local = time.utc + i64::from(time.offset.unwrap_or(0)) * 60;
    let days = local.div_euclid(86_400);
    let second = local.rem_euclid(86_400);
    // Howard Hinnant's days from civil, the other way: the year starts in March.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let small = |value: i64| u32::try_from(value).unwrap_or(0);
    (
        year,
        small(month),
        small(day),
        small(second / 3600),
        small(second % 3600 / 60),
        small(second % 60),
    )
}

/// `time` as EXIF writes it: `DateTimeOriginal`, `YYYY:MM:DD HH:MM:SS` of the clock of the
/// place, and `OffsetTimeOriginal`, `+HH:MM`, where it is known; none for a year that is not
/// of four figures.
#[must_use]
pub fn exif_time(time: Taken) -> Option<(String, Option<String>)> {
    let (year, month, day, hour, minute, second) = clock(time);
    if !(0..=9999).contains(&year) {
        return None;
    }
    Some((
        format!("{year:04}:{month:02}:{day:02} {hour:02}:{minute:02}:{second:02}"),
        time.offset.map(offset_text),
    ))
}

/// An offset of `minutes` east of UTC as `+HH:MM`.
fn offset_text(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let minutes = minutes.unsigned_abs();
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The day that the photo was taken, `YYYY-MM-DD`: of the time it was given by hand, else of
/// `DateTimeOriginal` of its EXIF; none where neither says one.
#[must_use]
pub fn date(time: Option<Taken>, original: Option<&Original>) -> Option<String> {
    if let Some(time) = time {
        let (year, month, day, ..) = clock(time);
        return (0..=9999)
            .contains(&year)
            .then(|| format!("{year:04}-{month:02}-{day:02}"));
    }
    let text = original?.text(Context::Exif, DATE_TIME_ORIGINAL)?;
    let day = text.get(..10)?;
    let parts: Vec<&str> = day.split(':').collect();
    let all_figures = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (parts.len() == 3 && parts.iter().copied().all(all_figures) && parts[0] != "0000")
        .then(|| parts.join("-"))
}

/// Text written within XML: `&`, `<`, `>` and `"` escaped, and what XML 1.0 holds no character
/// of left out (the controls but tab, line feed and carriage return).
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c.is_control() || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// The namespace of the IPTC Extension of XMP, whose `DigitalSourceType` says how a picture was
/// made.
const IPTC_EXTENSION: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";

/// How the picture of an exported photo was made, as the vocabulary of digital source types of
/// the IPTC (cv.iptc.org/newscodes/digitalsourcetype) names it: what the XMP of a photo exported
/// with `retouched_flag` says (`Iptc4xmpExt:DigitalSourceType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigitalSource {
    /// "Edited using Generative AI" (`compositeWithTrainedAlgorithmicMedia`): the version is a
    /// picture that a generative model made (Super Resolution), or shows a layer of pixels that
    /// one painted into (AI remove).
    Generative,
    /// "Human edits" (`humanEdits`): the version shows a layer that is not the grade layer, and
    /// nothing that a generative model made.
    Human,
}

impl DigitalSource {
    /// The code of the vocabulary that the XMP writes.
    #[must_use]
    pub fn uri(self) -> &'static str {
        match self {
            DigitalSource::Generative => {
                "http://cv.iptc.org/newscodes/digitalsourcetype/compositeWithTrainedAlgorithmicMedia"
            }
            DigitalSource::Human => "http://cv.iptc.org/newscodes/digitalsourcetype/humanEdits",
        }
    }

    /// How `look`, the version exported, was made: by a generative model where it is
    /// `generated` or shows a pixel layer that is `generated`; else by hand where it shows any
    /// layer but the grade layer; else none is said (a version of no layers, or of the grade
    /// layer alone, is graded and framed, not retouched).
    #[must_use]
    pub fn of(look: &Look) -> Option<DigitalSource> {
        let shown = || look.layers.iter().filter(|layer| layer.visible);
        let painted = shown().any(|layer| {
            matches!(
                layer.content,
                LayerContent::Pixel {
                    generated: true,
                    ..
                }
            )
        });
        if look.generated || painted {
            Some(DigitalSource::Generative)
        } else if shown().any(|layer| !matches!(layer.content, LayerContent::Grade)) {
            Some(DigitalSource::Human)
        } else {
            None
        }
    }
}

/// The XMP packet of what the photo was given by hand: its title (`dc:title`), its caption
/// (`dc:description`), its keywords (`dc:subject`), when it was taken
/// (`photoshop:DateCreated`), and the software that wrote the file (`xmp:CreatorTool`); and how
/// its picture was made (`Iptc4xmpExt:DigitalSourceType`), where `source` says it. None where it
/// was given none of the first four and no `source`; without a `source`, the packet is as it
/// was before the source was written.
#[must_use]
pub fn xmp(details: &Details, source: Option<DigitalSource>) -> Option<String> {
    let time = details.time.and_then(|time| {
        let (year, month, day, hour, minute, second) = clock(time);
        (0..=9999).contains(&year).then(|| {
            let offset = time.offset.map_or_else(String::new, offset_text);
            format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{offset}")
        })
    });
    if details.title.is_empty()
        && details.caption.is_empty()
        && details.keywords.is_empty()
        && time.is_none()
        && source.is_none()
    {
        return None;
    }
    let mut out = String::from(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         <rdf:Description rdf:about=\"\"\n \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n \
         xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n \
         xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"",
    );
    if source.is_some() {
        out.push_str("\n xmlns:Iptc4xmpExt=\"");
        out.push_str(IPTC_EXTENSION);
        out.push('"');
    }
    out.push_str(">\n");
    let _ = writeln!(
        out,
        " <xmp:CreatorTool>{}</xmp:CreatorTool>",
        escaped(SOFTWARE)
    );
    for (name, text) in [
        ("dc:title", &details.title),
        ("dc:description", &details.caption),
    ] {
        if !text.is_empty() {
            let _ = writeln!(
                out,
                " <{name}><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></{name}>",
                escaped(text)
            );
        }
    }
    if !details.keywords.is_empty() {
        out.push_str(" <dc:subject><rdf:Bag>");
        for keyword in &details.keywords {
            let _ = write!(out, "<rdf:li>{}</rdf:li>", escaped(keyword));
        }
        out.push_str("</rdf:Bag></dc:subject>\n");
    }
    if let Some(time) = time {
        let _ = writeln!(
            out,
            " <photoshop:DateCreated>{time}</photoshop:DateCreated>"
        );
    }
    if let Some(source) = source {
        let _ = writeln!(
            out,
            " <Iptc4xmpExt:DigitalSourceType>{}</Iptc4xmpExt:DigitalSourceType>",
            source.uri()
        );
    }
    out.push_str("</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>");
    Some(out)
}
