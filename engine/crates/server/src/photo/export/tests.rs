//! The export of photos held to what it is: the sizes, the filter, the names, the EXIF, the XMP,
//! the directories of TIFF and how its paths are told without a card; and with one, a photo
//! exported in tiles is the photo exported whole, each size is written at its size, each format
//! is tagged with its profile and holds the colours drawn, the EXIF of the original is kept and
//! its GPS left out when asked, names do not collide, and an export of photos is a job of the
//! queue that tells of itself and is cancelled.
//!
//! The tests whose names end in `_on_the_card` need a graphics card (or the software adapter of
//! the system): without one they are skipped, as the compositor's are
//! (`columbina_compose::gpu_for_tests`).

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use columbina_media::photo::{Converter, Space};
use columbina_model::beauty::{Beauty, Reshape, Style};
use columbina_model::grade::{Composite, Grade};
use columbina_model::layers::{Affine, Hash, Layer, LayerContent};
use columbina_model::photo::{Location, Photo, Taken};
use columbina_model::{Look, Project};
use exif::{Context, In, Tag, Value as ExifValue};
use serde_json::{json, Value};

use super::super::tests::{drawer, framed, graded, grey_window_blurred, png, project};
use super::super::{Drawer, Library};
use super::ifd::{self, Entry, Order, Tree};
use super::metadata::{self, Details, DigitalSource, Written};
use super::names::{self, Facts, Names, Pattern, Piece};
use super::pixels::{taps, Resampler, Tiling};
use super::size::{shape, Shape, Size};
use super::{export_one, Exported, One, Plan, Request, Settings};
use crate::gpu::Graphics;
use crate::grading::LutPlaces;
use crate::render::Renders;
use crate::rpc;

// Sizes and the filter.

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn sizes_keep_the_proportions_with_the_side_asked_for_exactly() {
    let landscape = (6000, 4000);
    let at = |size, enlarge| shape(landscape, size, enlarge);
    assert_eq!(
        at(Size::Original, false),
        Shape {
            size: landscape,
            scale: 1.0,
            drawn: landscape
        }
    );
    // Made smaller by between a half and a quarter: drawn at a half, then filtered.
    assert_eq!(
        at(Size::LongEdge { pixels: 2048 }, false),
        Shape {
            size: (2048, 1365),
            scale: 0.5,
            drawn: (3000, 2000)
        }
    );
    assert_eq!(
        at(Size::ShortEdge { pixels: 1080 }, false).size,
        (1620, 1080)
    );
    assert_eq!(
        at(
            Size::Fit {
                width: 1920,
                height: 1920
            },
            false
        )
        .size,
        (1920, 1280)
    );
    // A quarter is drawn at a quarter, and not filtered.
    assert_eq!(
        at(Size::Percent { percent: 25.0 }, false),
        Shape {
            size: (1500, 1000),
            scale: 0.25,
            drawn: (1500, 1000)
        }
    );
    assert_eq!(
        shape((4000, 6000), Size::LongEdge { pixels: 2048 }, false).size,
        (1365, 2048)
    );
    assert_eq!(
        shape((4000, 6000), Size::ShortEdge { pixels: 1080 }, false).size,
        (1080, 1620)
    );
    // Larger than its own: its own, unless it is enlarged, which is drawn at its own size.
    assert_eq!(at(Size::LongEdge { pixels: 8000 }, false).size, landscape);
    assert_eq!(
        at(Size::LongEdge { pixels: 8000 }, true),
        Shape {
            size: (8000, 5333),
            scale: 1.0,
            drawn: landscape
        }
    );
    assert_eq!(at(Size::Percent { percent: 100.0 }, true).size, landscape);
    for bad in [
        Size::LongEdge { pixels: 0 },
        Size::ShortEdge { pixels: 70_000 },
        Size::Fit {
            width: 10,
            height: 0,
        },
        Size::Percent { percent: 0.0 },
        Size::Percent { percent: 2000.0 },
    ] {
        let error = bad.check().unwrap_err();
        assert_eq!(error.code, rpc::INVALID_PARAMS);
        assert_eq!(error.data, Some(json!({"reason": "size"})), "{bad:?}");
    }
    Size::Percent { percent: 0.5 }.check().unwrap();
}

#[test]
fn the_filter_weighs_each_sample_once_and_keeps_flat_rows_flat_and_ramps_straight() {
    for (from, to) in [(1000, 333), (10, 10), (7, 20), (4096, 2049)] {
        for taps in taps(from, to) {
            let sum: f32 = taps.weights.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "{from} to {to}: {sum}");
            assert!(taps.start + taps.weights.len() <= from as usize);
        }
    }
    // Of as many samples, each is itself.
    for (at, taps) in taps(10, 10).iter().enumerate() {
        for (offset, weight) in taps.weights.iter().enumerate() {
            let wanted = if taps.start + offset == at { 1.0 } else { 0.0 };
            assert!((weight - wanted).abs() < 1e-5, "{at}: {taps:?}");
        }
    }
    // A flat picture stays flat, and a ramp across stays a ramp away from its ends.
    let (from, to) = ((40, 30), (13, 9));
    let mut resampler = Resampler::new(from, to);
    let mut read = 0;
    for _ in 0..to.1 {
        let row = resampler
            .row(|| {
                read += 1;
                Ok((0..from.0)
                    .flat_map(|x| [0.25, 0.5, f32::from(u16::try_from(x).unwrap()) / 39.0])
                    .collect())
            })
            .unwrap();
        for pixel in row.as_chunks::<3>().0 {
            assert!((pixel[0] - 0.25).abs() < 1e-5 && (pixel[1] - 0.5).abs() < 1e-5);
        }
        // Pixels 3 to 9 of 13, whose filters reach no end of the row.
        for x in 3..10_u16 {
            // The centre of pixel x of 13 is at (x + 0.5) · 40 / 13 − 0.5 of 40.
            let centre = (f32::from(x) + 0.5) * 40.0 / 13.0 - 0.5;
            let made = row[usize::from(x) * 3 + 2];
            assert!((made - centre / 39.0).abs() < 5e-3, "{x}: {row:?}");
        }
    }
    assert_eq!(read, from.1, "each row is read once");
    assert!(resampler.row(|| Ok(vec![0.0; 120])).is_err());
}

// Names.

#[test]
fn a_pattern_of_names_is_read_and_makes_safe_names() {
    let pattern = Pattern::parse("{name}_{index} {date}{title}").unwrap();
    assert_eq!(
        pattern.0,
        vec![
            Piece::Name,
            Piece::Text("_".into()),
            Piece::Index,
            Piece::Text(" ".into()),
            Piece::Date,
            Piece::Title,
        ]
    );
    for bad in ["{nope}", "a{name", "a}b", "{}"] {
        let error = Pattern::parse(bad).unwrap_err();
        assert_eq!(error.data, Some(json!({"reason": "name"})), "{bad}");
    }
    let facts = Facts {
        name: "IMG_0042",
        photo: "p7",
        version: "Version 2",
        index: 7,
        count: 120,
        title: "Lake: at dawn?",
        date: Some("2024-05-01"),
    };
    assert_eq!(
        pattern.name(&facts),
        "IMG_0042_007 2024-05-01Lake_ at dawn_"
    );
    assert_eq!(Pattern::default().name(&facts), "IMG_0042");
    assert_eq!(
        Pattern::parse("{version}-{photo}").unwrap().name(&facts),
        "Version 2-p7"
    );
    // Nothing made: the photo's id.
    let blank = Facts {
        title: "",
        date: None,
        ..facts.clone()
    };
    assert_eq!(Pattern::parse("{title}{date}").unwrap().name(&blank), "p7");
    assert_eq!(names::safe("a/b\\c:d*e?f\"g<h>i|j"), "a_b_c_d_e_f_g_h_i_j");
    assert_eq!(names::safe("a\u{7}b"), "a_b");
    assert_eq!(names::safe("  photo. . "), "photo");
    assert_eq!(names::safe("CON"), "CON_");
    assert_eq!(names::safe("lpt9"), "lpt9_");
    assert_eq!(names::safe("console"), "console");
    assert_eq!(names::safe(&"x".repeat(300)).len(), 180);
}

/// A staged file of `names` holding `bytes`, ready to be put in its place.
fn staged(names: &Names, bytes: &[u8]) -> tempfile::TempPath {
    use std::io::Write as _;
    let mut file = names.staged().unwrap();
    file.write_all(bytes).unwrap();
    file.into_temp_path()
}

/// The names of the files in `folder`, sorted.
fn files_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn names_do_not_collide_and_nothing_is_written_over_unless_asked() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::write(folder.join("IMG.jpg"), b"there").unwrap();
    std::fs::write(folder.join("SRC.jpg"), b"source").unwrap();
    std::fs::create_dir(folder.join("DIR.jpg")).unwrap();
    let sources = [folder.join("SRC.jpg")];

    let mut keep = Names::new(folder.clone(), false, &sources);
    let first = keep
        .publish(staged(&keep, b"one"), "IMG", "", "jpg")
        .unwrap();
    assert_eq!(first, folder.join("IMG (2).jpg"));
    // A name that the export gave is not given again.
    let second = keep
        .publish(staged(&keep, b"two"), "IMG", "", "jpg")
        .unwrap();
    assert_eq!(second, folder.join("IMG (3).jpg"));
    assert_eq!(std::fs::read(folder.join("IMG.jpg")).unwrap(), b"there");
    let suffixed = keep
        .publish(staged(&keep, b"three"), "IMG", "-web", "jpg")
        .unwrap();
    assert_eq!(suffixed, folder.join("IMG-web.jpg"));

    let mut replace = Names::new(folder.clone(), true, &sources);
    let replaced = replace
        .publish(staged(&replace, b"new"), "IMG", "", "jpg")
        .unwrap();
    assert_eq!(replaced, folder.join("IMG.jpg"));
    assert_eq!(std::fs::read(&replaced).unwrap(), b"new");
    // Not twice in one export, never over the file of media, and never over a directory.
    let again = replace
        .publish(staged(&replace, b"newer"), "IMG", "", "jpg")
        .unwrap();
    assert_eq!(again, folder.join("IMG (2).jpg"));
    assert_eq!(std::fs::read(&again).unwrap(), b"newer");
    let beside = replace
        .publish(staged(&replace, b"not the source"), "SRC", "", "jpg")
        .unwrap();
    assert_eq!(beside, folder.join("SRC (2).jpg"));
    assert_eq!(std::fs::read(folder.join("SRC.jpg")).unwrap(), b"source");
    let beside = replace
        .publish(staged(&replace, b"not a directory"), "DIR", "", "jpg")
        .unwrap();
    assert_eq!(beside, folder.join("DIR (2).jpg"));

    // A staged file that is not put in its place is taken away, and none is left.
    drop(staged(&replace, b"cancelled"));
    assert!(
        !files_in(&folder)
            .iter()
            .any(|name| name.starts_with(".columbina-photo-")),
        "{:?}",
        files_in(&folder)
    );
    assert_eq!(
        files_in(&folder),
        [
            "DIR (2).jpg",
            "DIR.jpg",
            "IMG (2).jpg",
            "IMG (3).jpg",
            "IMG-web.jpg",
            "IMG.jpg",
            "SRC (2).jpg",
            "SRC.jpg",
        ]
    );
}

// EXIF, XMP and the directories of TIFF.

#[test]
fn the_clock_of_a_time_is_its_day_and_hour_where_it_was_taken() {
    let clock = |utc, offset| metadata::clock(Taken { utc, offset });
    assert_eq!(clock(0, None), (1970, 1, 1, 0, 0, 0));
    assert_eq!(clock(-1, None), (1969, 12, 31, 23, 59, 59));
    assert_eq!(clock(951_782_400, None), (2000, 2, 29, 0, 0, 0));
    assert_eq!(clock(1_700_000_000, Some(-300)), (2023, 11, 14, 17, 13, 20));
    assert_eq!(clock(1_700_000_000, Some(600)), (2023, 11, 15, 8, 13, 20));
    assert_eq!(
        clock(columbina_model::photo::EARLIEST_TIME, None),
        (1, 1, 1, 0, 0, 0)
    );
    assert_eq!(
        clock(columbina_model::photo::LATEST_TIME, None),
        (9999, 12, 31, 23, 59, 59)
    );
    assert_eq!(
        metadata::exif_time(Taken {
            utc: 1_700_000_000,
            offset: Some(-330)
        }),
        Some(("2023:11:14 16:43:20".to_owned(), Some("-05:30".to_owned())))
    );
    assert_eq!(
        metadata::exif_time(Taken {
            utc: 1_700_000_000,
            offset: None
        }),
        Some(("2023:11:14 22:13:20".to_owned(), None))
    );
}

#[test]
fn xmp_says_the_title_caption_keywords_and_time_escaped() {
    assert_eq!(metadata::xmp(&Details::default(), None), None);
    let details = Details {
        title: "Fish & <chips>".into(),
        caption: "\"Quoted\"\u{1}".into(),
        keywords: vec!["sea".into(), "湖".into()],
        time: Some(Taken {
            utc: 0,
            offset: Some(60),
        }),
        place: None,
    };
    let xmp = metadata::xmp(&details, None).unwrap();
    assert!(xmp.starts_with("<?xpacket begin=\"\u{feff}\""));
    assert!(xmp.ends_with("<?xpacket end=\"w\"?>"));
    assert!(xmp.contains(
        "<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Fish &amp; &lt;chips&gt;</rdf:li>"
    ));
    assert!(xmp.contains("<rdf:li xml:lang=\"x-default\">&quot;Quoted&quot;</rdf:li>"));
    assert!(xmp.contains("<rdf:Bag><rdf:li>sea</rdf:li><rdf:li>湖</rdf:li></rdf:Bag>"));
    assert!(
        xmp.contains("<photoshop:DateCreated>1970-01-01T01:00:00+01:00</photoshop:DateCreated>")
    );
    assert!(xmp.contains("<xmp:CreatorTool>Columbina</xmp:CreatorTool>"));
}

// How a version was made, as the XMP of a photo marked as retouched says it.

/// A layer `id` of `content`, opaque and Normal, shown where `visible`, with no mask.
fn layer(id: &str, content: LayerContent, visible: bool) -> Layer {
    Layer {
        id: id.into(),
        name: String::new(),
        content,
        opacity: 1.0,
        blend: Composite::Normal,
        visible,
        locked: false,
        mask: None,
    }
}

/// The Retouch layer `id`, painted by a generative model where `generated`.
fn painted(id: &str, generated: bool, visible: bool) -> Layer {
    layer(
        id,
        LayerContent::Pixel {
            pixels: Hash("a".repeat(64)),
            transform: Affine::IDENTITY,
            retouch: true,
            generated,
        },
        visible,
    )
}

/// A version with `layers` above its picture, a picture that a generative model made where
/// `generated`.
fn version(layers: Vec<Layer>, generated: bool) -> Look {
    Look {
        layers,
        generated,
        ..Look::new("Version 1")
    }
}

#[test]
fn a_version_is_made_by_a_generative_model_by_hand_or_neither_as_what_it_shows_says() {
    let grade = |visible| layer("grade", LayerContent::Grade, visible);
    let adjust = |visible| {
        layer(
            "y2",
            LayerContent::Adjust {
                grade: Grade::default(),
            },
            visible,
        )
    };
    let of = |layers, generated| DigitalSource::of(&version(layers, generated));
    // No layers, or the grade layer alone, shown or hidden: graded and framed, not retouched.
    assert_eq!(of(vec![], false), None);
    assert_eq!(of(vec![grade(true)], false), None);
    assert_eq!(of(vec![grade(false)], false), None);
    // Any other layer shown is an edit by hand, a hidden one none.
    assert_eq!(
        of(vec![adjust(true), grade(true)], false),
        Some(DigitalSource::Human)
    );
    assert_eq!(of(vec![adjust(false), grade(true)], false), None);
    assert_eq!(
        of(vec![painted("y3", false, true), grade(true)], false),
        Some(DigitalSource::Human)
    );
    let beauty = layer(
        "y4",
        LayerContent::Beauty(Box::new(Beauty::styled(Style::Natural, 1.0))),
        true,
    );
    let reshape = layer(
        "y5",
        LayerContent::Reshape(Box::new(Reshape::styled(Style::Refined, 0.5))),
        true,
    );
    assert_eq!(
        of(vec![beauty, reshape, grade(true)], false),
        Some(DigitalSource::Human)
    );
    // Pixels that a generative model painted, shown, or a picture that one made, are edited with
    // generative AI, whatever else the version shows.
    assert_eq!(
        of(vec![painted("y3", true, true), grade(true)], false),
        Some(DigitalSource::Generative)
    );
    assert_eq!(
        of(
            vec![adjust(true), grade(true), painted("y6", true, true)],
            false
        ),
        Some(DigitalSource::Generative)
    );
    assert_eq!(
        of(
            vec![painted("y3", true, false), adjust(true), grade(true)],
            false
        ),
        Some(DigitalSource::Human)
    );
    assert_eq!(of(vec![], true), Some(DigitalSource::Generative));
    assert_eq!(
        of(vec![adjust(false), grade(false)], true),
        Some(DigitalSource::Generative)
    );
}

#[test]
fn xmp_says_how_the_version_was_made_only_where_it_is_given_and_is_as_before_otherwise() {
    let none = Details::default();
    let titled = Details {
        title: "Tower".into(),
        ..Details::default()
    };
    let plain = metadata::xmp(&titled, None).unwrap();
    assert!(!plain.contains("Iptc4xmpExt"), "{plain}");
    let namespace = "\n xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\"";
    for (source, code) in [
        (
            DigitalSource::Human,
            "http://cv.iptc.org/newscodes/digitalsourcetype/humanEdits",
        ),
        (
            DigitalSource::Generative,
            "http://cv.iptc.org/newscodes/digitalsourcetype/compositeWithTrainedAlgorithmicMedia",
        ),
    ] {
        assert_eq!(source.uri(), code);
        let element =
            format!(" <Iptc4xmpExt:DigitalSourceType>{code}</Iptc4xmpExt:DigitalSourceType>\n");
        // A photo given nothing by hand has a packet that says this alone.
        for given in [&none, &titled] {
            let xmp = metadata::xmp(given, Some(source)).unwrap();
            assert!(xmp.contains(&format!("{namespace}>\n")), "{xmp}");
            assert!(xmp.contains(&element), "{xmp}");
            assert!(xmp.ends_with("<?xpacket end=\"w\"?>"), "{xmp}");
        }
        // The rest of the packet is what it is without it.
        let marked = metadata::xmp(&titled, Some(source)).unwrap();
        assert_eq!(marked.replace(namespace, "").replace(&element, ""), plain);
    }
}

#[test]
fn an_export_says_how_a_photo_was_made_only_where_it_is_asked_to() {
    let folder = Path::new("/");
    assert!(
        !Settings::of(&asked(folder, &json!({})))
            .unwrap()
            .retouched_flag
    );
    assert!(
        Settings::of(&asked(folder, &json!({"retouched_flag": true})))
            .unwrap()
            .retouched_flag
    );
    assert!(serde_json::from_value::<Request>(json!({
        "photos": ["p1"], "folder": folder, "format": "png", "retouched_flag": "yes"
    }))
    .is_err());
}

/// The EXIF of `bytes`, a TIFF of EXIF, as `kamadak-exif` reads it.
fn parsed(bytes: Vec<u8>) -> exif::Exif {
    exif::Reader::new().read_raw(bytes).unwrap()
}

/// The text of `tag` in `exif`.
fn text(exif: &exif::Exif, tag: Tag) -> Option<String> {
    if let ExifValue::Ascii(texts) = &exif.get_field(tag, In::PRIMARY)?.value {
        Some(String::from_utf8_lossy(&texts[0]).into_owned())
    } else {
        None
    }
}

/// The number of `tag` in `exif`.
fn number(exif: &exif::Exif, tag: Tag) -> Option<u32> {
    exif.get_field(tag, In::PRIMARY)?.value.get_uint(0)
}

/// Degrees of a latitude or a longitude of GPS in `exif`, south and west below 0.
fn degrees(exif: &exif::Exif, tag: Tag, reference: Tag) -> Option<f64> {
    let ExifValue::Rational(parts) = &exif.get_field(tag, In::PRIMARY)?.value else {
        return None;
    };
    let value = parts[0].to_f64() + parts[1].to_f64() / 60.0 + parts[2].to_f64() / 3600.0;
    let sign = if matches!(text(exif, reference)?.as_str(), "S" | "W") {
        -1.0
    } else {
        1.0
    };
    Some(sign * value)
}

/// Whether `exif` has any field of GPS.
fn has_gps(exif: &exif::Exif) -> bool {
    exif.fields()
        .any(|field| field.tag.context() == Context::Gps)
}

/// The EXIF of a camera: its make and model, turned (6), when it was taken, a maker's note,
/// where (by GPS), a profile and the size and samples of a picture, in `order`.
fn camera(order: Order) -> Tree {
    let mut tree = Tree::default();
    tree.main.set(Entry::ascii(271, "TestCam"));
    tree.main.set(Entry::ascii(272, "T1"));
    tree.main.set(Entry::shorts(order, 274, &[6]));
    tree.main.set(Entry::longs(order, 256, &[640]));
    tree.main.set(Entry::shorts(order, 258, &[8, 8, 8]));
    tree.main.set(Entry::rationals(order, 282, &[(300, 1)]));
    tree.main.set(Entry::bytes(34675, b"an old profile", true));
    tree.exif.set(Entry::ascii(36867, "2020:01:02 03:04:05"));
    tree.exif.set(Entry::ascii(37521, "12"));
    tree.exif
        .set(Entry::bytes(37500, b"the maker's own bytes", true));
    tree.exif.set(Entry::longs(order, 40962, &[640]));
    tree.exif.set(Entry::shorts(order, 40961, &[1]));
    tree.interop.set(Entry::ascii(1, "R98"));
    for entry in metadata::gps(
        order,
        Location {
            latitude: 48.858_4,
            longitude: 2.294_5,
            altitude: Some(35.0),
        },
    ) {
        tree.gps.set(entry);
    }
    tree
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn directories_of_tiff_are_read_back_as_they_were_written_in_either_order() {
    for order in [Order::Little, Order::Big] {
        let mut tree = camera(order);
        tree.exif.set(Entry {
            tag: 37377,
            kind: ifd::kind::SRATIONAL,
            count: 1,
            data: [
                order.u32(u32::from_ne_bytes((-3_i32).to_ne_bytes())),
                order.u32(2),
            ]
            .concat(),
        });
        tree.exif.set(Entry {
            tag: 42240,
            kind: ifd::kind::DOUBLE,
            count: 1,
            data: order.u64(2.5_f64.to_bits()).to_vec(),
        });
        let exif = parsed(ifd::exif_bytes(&tree, order));
        assert_eq!(exif.little_endian(), order == Order::Little);
        assert_eq!(text(&exif, Tag::Make).as_deref(), Some("TestCam"));
        assert_eq!(number(&exif, Tag::Orientation), Some(6));
        assert_eq!(number(&exif, Tag::PixelXDimension), Some(640));
        assert_eq!(
            text(&exif, Tag::InteroperabilityIndex).as_deref(),
            Some("R98")
        );
        let latitude = degrees(&exif, Tag::GPSLatitude, Tag::GPSLatitudeRef).unwrap();
        assert!((latitude - 48.858_4).abs() < 1e-6, "{latitude}");
        match &exif.get_field(Tag::MakerNote, In::PRIMARY).unwrap().value {
            ExifValue::Undefined(bytes, _) => assert_eq!(bytes, b"the maker's own bytes"),
            other => panic!("{other:?}"),
        }
        match &exif
            .get_field(Tag(Context::Exif, 37377), In::PRIMARY)
            .unwrap()
            .value
        {
            ExifValue::SRational(values) => {
                assert_eq!((values[0].num, values[0].denom), (-3, 2));
            }
            other => panic!("{other:?}"),
        }
        match &exif
            .get_field(Tag(Context::Exif, 42240), In::PRIMARY)
            .unwrap()
            .value
        {
            ExifValue::Double(values) => assert_eq!(values[0].to_bits(), 2.5_f64.to_bits()),
            other => panic!("{other:?}"),
        }
        // Written again from what was read, it is the same.
        let original = metadata::Original {
            order,
            fields: exif.fields().cloned().collect(),
        };
        let mut again = Tree::default();
        for field in &original.fields {
            if let (Some(entry), Some(directory)) =
                (Entry::of(order, field), again.of(field.tag.context()))
            {
                directory.set(entry);
            }
        }
        assert_eq!(
            parsed(ifd::exif_bytes(&again, order))
                .fields()
                .filter(|field| field.tag.number() != 34665
                    && field.tag.number() != 34853
                    && field.tag.number() != 40965)
                .count(),
            exif.fields()
                .filter(|field| field.tag.number() != 34665
                    && field.tag.number() != 34853
                    && field.tag.number() != 40965)
                .count()
        );
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn the_exif_written_keeps_the_originals_but_what_the_export_changes_and_the_photo_was_given() {
    let order = Order::Big;
    let exif = parsed(ifd::exif_bytes(&camera(order), order));
    let original = metadata::Original {
        order,
        fields: exif.fields().cloned().collect(),
    };
    let details = Details {
        title: "Lake".into(),
        caption: "Lake & <sky>".into(),
        keywords: vec![],
        time: Some(Taken {
            utc: 1_700_000_000,
            offset: Some(60),
        }),
        place: None,
    };
    let written = Written {
        size: (100, 50),
        space: Space::AdobeRgb,
        strip_gps: false,
    };
    let made = parsed(ifd::exif_bytes(
        &metadata::tree(Some(&original), &details, &written, order, true),
        order,
    ));
    assert_eq!(text(&made, Tag::Make).as_deref(), Some("TestCam"));
    assert_eq!(text(&made, Tag::Model).as_deref(), Some("T1"));
    assert!(made.get_field(Tag::XResolution, In::PRIMARY).is_some());
    assert_eq!(number(&made, Tag::Orientation), Some(1));
    assert_eq!(text(&made, Tag::Software).as_deref(), Some("Columbina"));
    assert_eq!(
        text(&made, Tag::ImageDescription).as_deref(),
        Some("Lake & <sky>")
    );
    assert!(made.get_field(Tag::ImageWidth, In::PRIMARY).is_none());
    assert!(made.get_field(Tag::BitsPerSample, In::PRIMARY).is_none());
    assert!(made
        .get_field(Tag(Context::Tiff, 34675), In::PRIMARY)
        .is_none());
    assert_eq!(number(&made, Tag::PixelXDimension), Some(100));
    assert_eq!(number(&made, Tag::PixelYDimension), Some(50));
    assert_eq!(number(&made, Tag::ColorSpace), Some(0xffff));
    assert_eq!(
        text(&made, Tag::InteroperabilityIndex).as_deref(),
        Some("R03")
    );
    assert_eq!(
        text(&made, Tag::DateTimeOriginal).as_deref(),
        Some("2023:11:14 23:13:20")
    );
    assert_eq!(
        text(&made, Tag::OffsetTimeOriginal).as_deref(),
        Some("+01:00")
    );
    assert!(made
        .get_field(Tag::SubSecTimeOriginal, In::PRIMARY)
        .is_none());
    assert!(made.get_field(Tag::MakerNote, In::PRIMARY).is_some());
    assert!(has_gps(&made));
    assert!(made.get_field(Tag::ExifVersion, In::PRIMARY).is_some());

    // Without the maker's note; without GPS; with the place the photo was given.
    let lean = parsed(ifd::exif_bytes(
        &metadata::tree(Some(&original), &details, &written, order, false),
        order,
    ));
    assert!(lean.get_field(Tag::MakerNote, In::PRIMARY).is_none());
    assert_eq!(text(&lean, Tag::Make).as_deref(), Some("TestCam"));
    let stripped = Written {
        strip_gps: true,
        ..written
    };
    let placed = Details {
        place: Some(Location {
            latitude: -33.856_8,
            longitude: -151.215_3,
            altitude: Some(-5.25),
        }),
        ..details.clone()
    };
    let without = parsed(ifd::exif_bytes(
        &metadata::tree(Some(&original), &placed, &stripped, order, true),
        order,
    ));
    assert!(!has_gps(&without));
    let moved = parsed(ifd::exif_bytes(
        &metadata::tree(Some(&original), &placed, &written, order, true),
        order,
    ));
    let latitude = degrees(&moved, Tag::GPSLatitude, Tag::GPSLatitudeRef).unwrap();
    let longitude = degrees(&moved, Tag::GPSLongitude, Tag::GPSLongitudeRef).unwrap();
    assert!((latitude + 33.856_8).abs() < 1e-6, "{latitude}");
    assert!((longitude + 151.215_3).abs() < 1e-6, "{longitude}");
    assert_eq!(number(&moved, Tag::GPSAltitudeRef), Some(1));

    // Of a photo whose file has no EXIF: what the export and the photo say.
    let bare = parsed(ifd::exif_bytes(
        &metadata::tree(None, &placed, &written, Order::Little, true),
        Order::Little,
    ));
    assert_eq!(number(&bare, Tag::Orientation), Some(1));
    assert_eq!(number(&bare, Tag::PixelXDimension), Some(100));
    assert!(has_gps(&bare));
    // sRGB says so; Display P3 is uncalibrated and has no index of DCF.
    for (space, colour, index) in [
        (Space::Srgb, 1, Some("R98")),
        (Space::DisplayP3, 0xffff, None),
    ] {
        let tagged = parsed(ifd::exif_bytes(
            &metadata::tree(
                Some(&original),
                &Details::default(),
                &Written { space, ..written },
                order,
                true,
            ),
            order,
        ));
        assert_eq!(number(&tagged, Tag::ColorSpace), Some(colour));
        assert_eq!(text(&tagged, Tag::InteroperabilityIndex).as_deref(), index);
        // No caption or title: the original's description is kept (it had none).
        assert!(tagged
            .get_field(Tag::ImageDescription, In::PRIMARY)
            .is_none());
    }
    assert_eq!(
        metadata::date(None, Some(&original)).as_deref(),
        Some("2020-01-02")
    );
    assert_eq!(
        metadata::date(details.time, Some(&original)).as_deref(),
        Some("2023-11-14")
    );
}

/// A JPEG of `width` × `height` pixels of `rgb` at `path`, with `exif` where it is given.
fn jpeg(path: &Path, (width, height): (u16, u16), rgb: [u8; 3], exif: Option<&[u8]>) {
    let mut encoder = jpeg_encoder::Encoder::new_file(path, 95).unwrap();
    if let Some(exif) = exif {
        encoder.add_exif_metadata(exif).unwrap();
    }
    let pixels: Vec<u8> = (0..usize::from(width) * usize::from(height))
        .flat_map(|_| rgb)
        .collect();
    encoder
        .encode(&pixels, width, height, jpeg_encoder::ColorType::Rgb)
        .unwrap();
}

#[test]
fn the_exif_of_a_file_is_read_from_its_container() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("camera.jpg");
    let order = Order::Little;
    jpeg(
        &path,
        (16, 8),
        [10, 20, 30],
        Some(ifd::exif_bytes(&camera(order), order).as_slice()),
    );
    let original = metadata::read(&path).unwrap();
    assert_eq!(original.order, order);
    assert_eq!(
        original.text(Context::Tiff, 271).as_deref(),
        Some("TestCam")
    );
    let plain = dir.path().join("plain.jpg");
    jpeg(&plain, (16, 8), [10, 20, 30], None);
    assert!(metadata::read(&plain).is_none());
    assert!(metadata::read(&dir.path().join("not there.jpg")).is_none());
    // A TIFF of 8 KiB whose 4000 entries each say that their value is the 4 KiB at its start:
    // its values are never made (16 MiB here; tens of gigabytes of a file of a megabyte).
    let crafted = dir.path().join("crafted.tif");
    std::fs::write(&crafted, crafted_tiff()).unwrap();
    assert!(metadata::read(&crafted).is_none());
}

/// A little-endian TIFF of 8 KiB with one directory of 4000 entries, each of 1024 words that
/// lie at the start of the file.
fn crafted_tiff() -> Vec<u8> {
    let entries: u16 = 4000;
    let mut bytes = b"II*\0".to_vec();
    bytes.extend_from_slice(&8_u32.to_le_bytes());
    bytes.extend_from_slice(&entries.to_le_bytes());
    for index in 0..entries {
        bytes.extend_from_slice(&(0x2000 + index).to_le_bytes());
        bytes.extend_from_slice(&4_u16.to_le_bytes());
        bytes.extend_from_slice(&1024_u32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
    }
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.resize(bytes.len().max(8 * 1024), 0);
    bytes
}

// What photo.export is asked.

/// The params of `photo.export` of photo `p1` into `folder`, with `more`.
fn asked(folder: &Path, more: &Value) -> Request {
    let mut params = json!({"photos": ["p1"], "folder": folder, "format": "png"});
    for (key, value) in more.as_object().unwrap() {
        params[key] = value.clone();
    }
    serde_json::from_value(params).unwrap()
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn what_an_export_of_photos_is_asked_is_checked_before_it_starts() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let reason = |more: Value| {
        Settings::of(&asked(folder, &more))
            .unwrap_err()
            .data
            .unwrap()["reason"]
            .clone()
    };
    assert_eq!(reason(json!({"format": "jpeg", "quality": 0})), "quality");
    assert_eq!(reason(json!({"format": "jpeg", "quality": 101})), "quality");
    assert_eq!(reason(json!({"format": "png", "quality": 90})), "quality");
    assert_eq!(reason(json!({"format": "jpeg", "bits": 16})), "bits");
    assert_eq!(reason(json!({"format": "tiff", "bits": 12})), "bits");
    assert_eq!(
        reason(json!({"size": {"mode": "long_edge", "pixels": 0}})),
        "size"
    );
    assert_eq!(reason(json!({"name": "{nope}"})), "name");
    assert_eq!(reason(json!({"suffix": "a/b"})), "name");
    let settings = Settings::of(&asked(folder, &json!({"format": "jpeg"}))).unwrap();
    assert_eq!((settings.quality, settings.sixteen), (90, false));
    assert_eq!(settings.space, Space::Srgb);
    let settings = Settings::of(&asked(
        folder,
        &json!({"format": "tiff", "bits": 16, "space": "display_p3",
            "size": {"mode": "fit", "width": 800, "height": 600}, "suffix": " (web)"}),
    ))
    .unwrap();
    assert!(settings.sixteen);
    assert_eq!(settings.space, Space::DisplayP3);
    assert_eq!(
        settings.size,
        Size::Fit {
            width: 800,
            height: 600
        }
    );
    // Unknown fields, formats and spaces are refused by what reads the params.
    for bad in [
        json!({"photos": ["p1"], "folder": folder, "format": "heif"}),
        json!({"photos": ["p1"], "folder": folder, "format": "png", "space": "rec2020"}),
        json!({"photos": ["p1"], "folder": folder, "format": "png", "colour": "srgb"}),
        json!({"photos": ["p1"], "folder": folder, "format": "png", "size": {"mode": "huge"}}),
    ] {
        assert!(
            serde_json::from_value::<Request>(bad.clone()).is_err(),
            "{bad}"
        );
    }

    let mut project = Project::sample();
    let media = project.media[0].id.clone();
    project.photos.push(Photo::new("p1", media).into());
    let project_dir = tempfile::tempdir().unwrap();
    let cache = project_dir.path().join("cache");
    std::fs::create_dir(&cache).unwrap();
    let plan = |request: &Request| Plan::new(&project, request, project_dir.path());
    let refused = |request: Request| plan(&request).err().unwrap();
    let error = refused(Request {
        photos: vec![],
        ..asked(folder, &json!({}))
    });
    assert_eq!((error.code, error.data), (rpc::INVALID_PARAMS, None));
    let error = refused(Request {
        photos: vec!["p1".into(), "p404".into()],
        ..asked(folder, &json!({}))
    });
    assert_eq!(
        error.data,
        Some(json!({"reason": "missing", "photo": "p404"}))
    );
    for bad in [
        PathBuf::from("relative"),
        folder.join("not there"),
        cache.clone(),
        cache.join("."),
    ] {
        let error = refused(asked(&bad, &json!({})));
        assert_eq!(error.data, Some(json!({"reason": "folder"})), "{bad:?}");
    }
    std::fs::write(folder.join("a file"), b"").unwrap();
    let error = refused(asked(&folder.join("a file"), &json!({})));
    assert_eq!(error.data, Some(json!({"reason": "folder"})));
    let plan = plan(&asked(folder, &json!({}))).unwrap();
    assert_eq!(plan.folder, std::fs::canonicalize(folder).unwrap());
    assert!(plan
        .sources
        .contains(&PathBuf::from(&project.media[0].path)));
}

#[test]
fn the_example_of_the_protocol_is_what_photo_export_takes() {
    let protocol =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../PROTOCOL.md"))
            .unwrap();
    let section = &protocol[protocol.find("### Exporting photos").unwrap()..];
    let start = section.find("```json\n").unwrap() + "```json\n".len();
    let example = &section[start..start + section[start..].find("```").unwrap()];
    let request: Request = serde_json::from_str(example).unwrap();
    assert_eq!(request.format, super::Format::Jpeg);
    Settings::of(&request).unwrap();
}

// On the card.

/// The settings of an export with `more` (see [`asked`]), in tiles of `tiling`.
fn settings(more: &Value, tiling: Tiling) -> Settings {
    Settings {
        tiling,
        ..Settings::of(&asked(Path::new("/"), more)).unwrap()
    }
}

/// Export photo `photo` of `project` into `folder` as `settings` say, named by `names`.
fn export(
    drawer: &mut Drawer,
    project: &Project,
    settings: &Settings,
    names: &mut Names,
    photo: &str,
) -> Exported {
    let cancel = AtomicBool::new(false);
    let one = One {
        project,
        settings,
        graphics: None,
        cancel: &cancel,
        index: 1,
        count: 1,
    };
    let mut parts = Vec::new();
    let exported = export_one(&one, drawer, names, photo, &mut |part| parts.push(part)).unwrap();
    assert!(
        parts.windows(2).all(|two| two[0] <= two[1]),
        "progress goes on: {parts:?}"
    );
    assert!(parts.last().is_some_and(|last| (last - 1.0).abs() < 1e-9));
    exported
}

/// The names of an export into `folder`.
fn names_in(folder: &Path, overwrite: bool) -> Names {
    Names::new(std::fs::canonicalize(folder).unwrap(), overwrite, &[])
}

/// The samples of the RGB of 16 bits of the file at `path`, and its size.
fn samples(path: &Path) -> (Vec<u16>, (u32, u32)) {
    let image = image::open(path).unwrap();
    let size = (image.width(), image.height());
    (image.to_rgb16().into_raw(), size)
}

/// The largest difference and the mean difference of two pictures of samples, from 0 to 1.
#[allow(clippy::cast_precision_loss, reason = "a measure")]
fn differences(one: &[u16], other: &[u16]) -> (f64, f64) {
    assert_eq!(one.len(), other.len());
    let each: Vec<f64> = one
        .iter()
        .zip(other)
        .map(|(a, b)| f64::from(a.abs_diff(*b)) / 65535.0)
        .collect();
    (
        each.iter().copied().fold(0.0, f64::max),
        each.iter().sum::<f64>() / each.len() as f64,
    )
}

/// The ICC profile in the file at `path`, as `image` reads it.
fn icc_of(path: &Path) -> Option<Vec<u8>> {
    use image::ImageDecoder as _;
    let reader = BufReader::new(File::open(path).unwrap());
    match path.extension().unwrap().to_str().unwrap() {
        "jpg" => image::codecs::jpeg::JpegDecoder::new(reader)
            .unwrap()
            .icc_profile()
            .unwrap(),
        "png" => image::codecs::png::PngDecoder::new(reader)
            .unwrap()
            .icc_profile()
            .unwrap(),
        "tif" => image::codecs::tiff::TiffDecoder::new(reader)
            .unwrap()
            .icc_profile()
            .unwrap(),
        other => panic!("{other}"),
    }
}

/// The EXIF of the file at `path`.
fn exif_of(path: &Path) -> exif::Exif {
    exif::Reader::new()
        .read_from_container(&mut BufReader::new(File::open(path).unwrap()))
        .unwrap()
}

/// A gradient of 300 × 200 at `path`, and a project of a photo `p1` of it, turned, flipped,
/// straightened, cropped, and graded with a window and a blur whose neighbourhoods reach
/// across the tiles.
fn gradient_photo(path: &Path) -> Project {
    png(path, 300, 200, |x, y| {
        [
            u8::try_from(x * 255 / 299).unwrap(),
            u8::try_from(y * 255 / 199).unwrap(),
            128,
        ]
    });
    graded(
        &framed(
            &project(path, (300, 200), 0, false),
            columbina_model::photo::Frame {
                crop: Some(columbina_model::photo::Rect {
                    x: 10.0,
                    y: 20.0,
                    width: 170.0,
                    height: 260.0,
                }),
                angle: 7.5,
                turns: 1,
                flip_horizontal: true,
                flip_vertical: false,
            },
        ),
        grey_window_blurred(),
    )
}

#[test]
fn a_photo_exported_in_tiles_is_the_photo_exported_whole_on_the_card() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let project = gradient_photo(&dir.path().join("still.png"));
    let mut drawer = drawer(gpu, dir.path());
    // At its own size (170 × 260), and made smaller by the filter across the bands.
    for size in [
        json!({"mode": "original"}),
        json!({"mode": "long_edge", "pixels": 150}),
    ] {
        let out = tempfile::tempdir().unwrap();
        let mut names = names_in(out.path(), false);
        let more = json!({"format": "png", "bits": 16, "size": size});
        let whole = export(
            &mut drawer,
            &project,
            &settings(
                &more,
                Tiling {
                    width: 4096,
                    rows: 4096,
                },
            ),
            &mut names,
            "p1",
        );
        let tiled = export(
            &mut drawer,
            &project,
            &settings(
                &more,
                Tiling {
                    width: 64,
                    rows: 48,
                },
            ),
            &mut names,
            "p1",
        );
        assert_ne!(whole.path, tiled.path);
        assert_eq!(whole.size, tiled.size);
        let (whole, size) = samples(&whole.path);
        let (tiled, tiled_size) = samples(&tiled.path);
        assert_eq!(size, tiled_size);
        let (worst, mean) = differences(&whole, &tiled);
        assert!(
            worst < 0.01 && mean < 1e-3,
            "{size:?}: tiles differ by {worst} at worst, {mean} on average"
        );
    }
    assert_eq!(drawer.gpu().uncaught_errors().0, 0);
}

#[test]
fn each_size_is_written_at_its_size_on_the_card() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 300, 200, |x, _| {
        [u8::try_from(x % 256).unwrap(), 90, 30]
    });
    let project = project(&path, (300, 200), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let out = tempfile::tempdir().unwrap();
    let mut names = names_in(out.path(), false);
    for (size, enlarge, wanted) in [
        (json!({"mode": "original"}), false, (300, 200)),
        (
            json!({"mode": "long_edge", "pixels": 150}),
            false,
            (150, 100),
        ),
        (json!({"mode": "short_edge", "pixels": 50}), false, (75, 50)),
        (
            json!({"mode": "fit", "width": 100, "height": 100}),
            false,
            (100, 67),
        ),
        (json!({"mode": "percent", "percent": 40}), false, (120, 80)),
        (
            json!({"mode": "long_edge", "pixels": 600}),
            false,
            (300, 200),
        ),
        (
            json!({"mode": "long_edge", "pixels": 600}),
            true,
            (600, 400),
        ),
    ] {
        let settings = settings(
            &json!({"format": "jpeg", "size": size, "enlarge": enlarge}),
            Tiling::default(),
        );
        let exported = export(&mut drawer, &project, &settings, &mut names, "p1");
        assert_eq!(exported.size, wanted, "{size}");
        let image = image::open(&exported.path).unwrap();
        assert_eq!((image.width(), image.height()), wanted, "{size}");
        let exif = exif_of(&exported.path);
        assert_eq!(number(&exif, Tag::PixelXDimension), Some(wanted.0));
        assert_eq!(number(&exif, Tag::PixelYDimension), Some(wanted.1));
    }
}

/// Linear BT.2020 of a colour of sRGB of 8 bits.
fn working_of(rgb: [u8; 3]) -> [f32; 3] {
    let linear = rgb.map(|code| {
        let unit = f32::from(code) / 255.0;
        if unit <= 0.040_45 {
            unit / 12.92
        } else {
            ((unit + 0.055) / 1.055).powf(2.4)
        }
    });
    // BT.709 into BT.2020 (ITU-R BT.2087).
    let matrix = [
        [0.627_404, 0.329_283, 0.043_313],
        [0.069_097, 0.919_540, 0.011_362],
        [0.016_391, 0.088_013, 0.895_595],
    ];
    matrix.map(|row| row[0] * linear[0] + row[1] * linear[1] + row[2] * linear[2])
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn each_format_is_tagged_with_its_profile_and_holds_the_colours_drawn_on_the_card() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    let colour = [200, 120, 40];
    png(&path, 64, 48, |_, _| colour);
    let project = project(&path, (64, 48), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let out = tempfile::tempdir().unwrap();
    let mut names = names_in(out.path(), false);
    for space in ["srgb", "display_p3", "adobe_rgb"] {
        for (format, bits, within) in [
            ("jpeg", 8, 0.02),
            ("png", 8, 0.008),
            ("png", 16, 0.006),
            ("tiff", 8, 0.008),
            ("tiff", 16, 0.006),
        ] {
            let mut more = json!({"format": format, "space": space, "bits": bits});
            if format == "jpeg" {
                more["quality"] = json!(95);
            }
            let settings = settings(&more, Tiling::default());
            let exported = export(&mut drawer, &project, &settings, &mut names, "p1");
            let case = format!("{format} of {bits} bits in {space}");
            assert_eq!(
                icc_of(&exported.path),
                Some(settings.space.icc().unwrap()),
                "{case}"
            );
            let image = image::open(&exported.path).unwrap();
            assert_eq!((image.width(), image.height()), (64, 48), "{case}");
            assert_eq!(
                matches!(
                    image,
                    image::DynamicImage::ImageRgb16(_) | image::DynamicImage::ImageRgba16(_)
                ),
                bits == 16,
                "{case}"
            );
            let mut wanted = [0.0_f32; 3];
            Converter::new(settings.space)
                .unwrap()
                .convert(&working_of(colour), &mut wanted)
                .unwrap();
            let middle = image.to_rgb16().get_pixel(32, 24).0;
            for (made, wanted) in middle.iter().zip(wanted) {
                let made = f32::from(*made) / 65535.0;
                assert!(
                    (made - wanted).abs() <= within,
                    "{case}: {middle:?} {wanted}"
                );
            }
            let exif = exif_of(&exported.path);
            assert_eq!(number(&exif, Tag::Orientation), Some(1), "{case}");
            assert_eq!(
                number(&exif, Tag::ColorSpace),
                Some(if space == "srgb" { 1 } else { 0xffff }),
                "{case}"
            );
        }
    }
    let files = files_in(out.path());
    assert_eq!(files.len(), 15, "{files:?}");
    for (extension, count) in [("jpg", 3), ("png", 6), ("tif", 6)] {
        assert_eq!(
            files
                .iter()
                .filter(|name| name.ends_with(extension))
                .count(),
            count,
            "{files:?}"
        );
    }
    assert!(
        files.iter().any(|name| name == "still (6).tif"),
        "{files:?}"
    );
}

/// Whether `bytes` hold `needle`.
fn holds(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|at| at == needle)
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn the_exif_of_the_original_is_kept_and_its_gps_left_out_when_asked_on_the_card() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("camera.jpg");
    let mut tree = camera(Order::Big);
    // Upright as it is, so that the photo is not turned.
    tree.main.set(Entry::shorts(Order::Big, 274, &[1]));
    tree.main.remove(256);
    tree.main.remove(258);
    tree.exif.remove(40962);
    jpeg(
        &path,
        (64, 48),
        [90, 140, 200],
        Some(ifd::exif_bytes(&tree, Order::Big).as_slice()),
    );
    let mut project = project(&path, (64, 48), 0, false);
    project.photos[0].title = "Tower".into();
    project.photos[0].caption = "Paris, from the river".into();
    project.photos[0].keywords = vec!["city".into(), "night".into()];
    let mut drawer = drawer(gpu, dir.path());
    let out = tempfile::tempdir().unwrap();
    let mut names = names_in(out.path(), false);
    for format in ["jpeg", "png", "tiff"] {
        let kept = export(
            &mut drawer,
            &project,
            &settings(&json!({"format": format}), Tiling::default()),
            &mut names,
            "p1",
        );
        let exif = exif_of(&kept.path);
        assert_eq!(
            text(&exif, Tag::Make).as_deref(),
            Some("TestCam"),
            "{format}"
        );
        assert_eq!(
            text(&exif, Tag::DateTimeOriginal).as_deref(),
            Some("2020:01:02 03:04:05"),
            "{format}"
        );
        assert!(
            exif.get_field(Tag::MakerNote, In::PRIMARY).is_some(),
            "{format}"
        );
        assert_eq!(
            text(&exif, Tag::ImageDescription).as_deref(),
            Some("Paris, from the river"),
            "{format}"
        );
        let latitude = degrees(&exif, Tag::GPSLatitude, Tag::GPSLatitudeRef).unwrap();
        assert!((latitude - 48.858_4).abs() < 1e-6, "{format}: {latitude}");
        assert!(!exif.little_endian(), "the order of the original, {format}");
        let bytes = std::fs::read(&kept.path).unwrap();
        assert!(
            holds(&bytes, b"<rdf:li>night</rdf:li>"),
            "the XMP of {format}"
        );
        if format == "png" {
            assert!(
                holds(&bytes, b"XML:com.adobe.xmp") && holds(&bytes, b"Title"),
                "{format}"
            );
        }

        let stripped = export(
            &mut drawer,
            &project,
            &settings(
                &json!({"format": format, "strip_gps": true}),
                Tiling::default(),
            ),
            &mut names,
            "p1",
        );
        let exif = exif_of(&stripped.path);
        assert!(!has_gps(&exif), "{format}");
        assert_eq!(
            text(&exif, Tag::Make).as_deref(),
            Some("TestCam"),
            "{format}"
        );
    }
    // The place and time that the photo was given are written in place of the file's, and
    // left out with its GPS.
    project.photos[0].place = Some(Location {
        latitude: 35.658_6,
        longitude: 139.745_4,
        altitude: None,
    });
    project.photos[0].time = Some(Taken {
        utc: 1_700_000_000,
        offset: Some(540),
    });
    let placed = export(
        &mut drawer,
        &project,
        &settings(&json!({"format": "jpeg"}), Tiling::default()),
        &mut names,
        "p1",
    );
    let exif = exif_of(&placed.path);
    let latitude = degrees(&exif, Tag::GPSLatitude, Tag::GPSLatitudeRef).unwrap();
    assert!((latitude - 35.658_6).abs() < 1e-6, "{latitude}");
    assert_eq!(
        text(&exif, Tag::DateTimeOriginal).as_deref(),
        Some("2023:11:15 07:13:20")
    );
    let stripped = export(
        &mut drawer,
        &project,
        &settings(
            &json!({"format": "jpeg", "strip_gps": true}),
            Tiling::default(),
        ),
        &mut names,
        "p1",
    );
    assert!(!has_gps(&exif_of(&stripped.path)));
}

#[test]
fn a_photo_marked_as_retouched_says_in_its_xmp_how_it_was_made_on_the_card() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 32, 24, |_, _| [120, 80, 40]);
    let mut project = project(&path, (32, 24), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let out = tempfile::tempdir().unwrap();
    let mut names = names_in(out.path(), false);
    let mut written = |project: &Project, format: &str, flag: bool| {
        let more = json!({"format": format, "retouched_flag": flag});
        let exported = export(
            &mut drawer,
            project,
            &settings(&more, Tiling::default()),
            &mut names,
            "p1",
        );
        std::fs::read(&exported.path).unwrap()
    };
    // A version of no layers is graded and framed, not retouched: nothing is said of it, asked
    // or not.
    for format in ["jpeg", "png", "tiff"] {
        for flag in [false, true] {
            let bytes = written(&project, format, flag);
            assert!(!holds(&bytes, b"DigitalSourceType"), "{format}, {flag}");
        }
    }
    // A picture that a generative model made is said to be one where it is asked to be, in
    // every format, and nothing is said where it is not asked.
    project.photos[0].current_mut().unwrap().generated = true;
    let code = DigitalSource::Generative.uri().as_bytes();
    for format in ["jpeg", "png", "tiff"] {
        let marked = written(&project, format, true);
        assert!(holds(&marked, code), "{format}");
        assert!(holds(&marked, b"Iptc4xmpExt"), "{format}");
        let plain = written(&project, format, false);
        assert!(!holds(&plain, b"DigitalSourceType"), "{format}");
    }
}

#[test]
fn names_of_an_export_come_from_the_original_and_do_not_collide_on_the_card() {
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("IMG_0042.png");
    png(&path, 32, 24, |_, _| [10, 200, 30]);
    let project = project(&path, (32, 24), 0, false);
    let mut drawer = drawer(gpu, dir.path());
    let out = tempfile::tempdir().unwrap();
    let plain = settings(&json!({"format": "jpeg"}), Tiling::default());
    let mut names = names_in(out.path(), false);
    let first = export(&mut drawer, &project, &plain, &mut names, "p1");
    let second = export(&mut drawer, &project, &plain, &mut names, "p1");
    assert_eq!(first.path.file_name().unwrap(), "IMG_0042.jpg");
    assert_eq!(second.path.file_name().unwrap(), "IMG_0042 (2).jpg");
    // Another export, without overwrite: the next name; with it, the file is replaced.
    let third = export(
        &mut drawer,
        &project,
        &plain,
        &mut names_in(out.path(), false),
        "p1",
    );
    assert_eq!(third.path.file_name().unwrap(), "IMG_0042 (3).jpg");
    let replaced = export(
        &mut drawer,
        &project,
        &settings(
            &json!({"format": "jpeg", "overwrite": true}),
            Tiling::default(),
        ),
        &mut names_in(out.path(), true),
        "p1",
    );
    assert_eq!(replaced.path.file_name().unwrap(), "IMG_0042.jpg");
    let patterned = export(
        &mut drawer,
        &project,
        &settings(
            &json!({"format": "png", "name": "{photo}-{version}", "suffix": "-web"}),
            Tiling::default(),
        ),
        &mut names,
        "p1",
    );
    assert_eq!(patterned.path.file_name().unwrap(), "p1-Version 1-web.png");
    assert_eq!(files_in(out.path()).len(), 4, "{:?}", files_in(out.path()));
}

/// The notes of `render.progress` that `renders` told, kept.
fn told() -> (Arc<Mutex<Vec<Value>>>, crate::play::Notify) {
    let notes = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&notes);
    let notify: crate::play::Notify = Arc::new(move |note: &Value| {
        kept.lock().unwrap().push(note.clone());
    });
    (notes, notify)
}

/// The last note of job `job`, once it has ended: waited for at most a minute.
fn ended(notes: &Mutex<Vec<Value>>, job: &str) -> Value {
    let since = Instant::now();
    loop {
        if let Some(note) = notes
            .lock()
            .unwrap()
            .iter()
            .find(|note| note["job"] == job && note["state"] != "running")
        {
            return note.clone();
        }
        assert!(
            since.elapsed() < Duration::from_secs(60),
            "job {job} did not end"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_paths_that_an_export_tells_are_written_as_other_programs_write_them() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    // On Windows this is `\\?\C:\…`, which Explorer does not open.
    let canonical = std::fs::canonicalize(out.path()).unwrap();
    let folder = crate::paths::plain(canonical.clone());
    assert!(!folder.to_string_lossy().starts_with(r"\\?\"));

    // Its folder: the file of its photo is not there, so that it needs no card, and fails.
    let project = project(&dir.path().join("still.png"), (120, 80), 0, false);
    let (notes, notify) = told();
    let renders = Renders::new(
        dir.path(),
        Graphics::new(),
        LutPlaces::with_library(dir.path(), vec![]),
        notify,
    );
    let request = asked(out.path(), &json!({}));
    let launch = renders
        .prepare_photos(project, &request, Library::default())
        .unwrap();
    let job = launch.job.clone();
    launch.start();
    let last = ended(&notes, &job);
    assert_eq!(last["state"], "failed", "{last}");
    let all = notes.lock().unwrap().clone();
    for note in &all {
        assert_eq!(note["path"], json!(folder), "{note}");
    }
    renders.stop();

    // A file that it wrote, and one that it could not write.
    let path = canonical.join("IMG_0042.png");
    let file = folder.join("IMG_0042.png");
    let exported = Exported {
        path: path.clone(),
        size: (120, 80),
        left_out: vec![],
    };
    assert_eq!(exported.json("p1")["path"], json!(file));
    let fault = names::write_failed(&path, &std::io::Error::other("no room"));
    assert_eq!(
        fault.message,
        format!("{} cannot be written: no room", file.display())
    );
    assert_eq!(fault.data, Some(json!({"reason": "write", "path": file})));

    // And one that it could not make, in a folder that is gone: the reason of the system is
    // told, and not the path of the file, which `tempfile` says after it.
    let gone = Names::new(canonical.join("gone"), false, &[]);
    let fault = gone.staged().unwrap_err();
    let message = &fault.message;
    assert!(message.contains("(os error "), "{message}");
    assert!(!message.contains(".columbina-photo-"), "{message}");
    assert!(!message.contains(r"\\?\"), "{message}");
    let path = folder.join("gone");
    assert_eq!(fault.data, Some(json!({"reason": "write", "path": path})));
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn an_export_of_photos_is_a_job_of_the_queue_that_tells_of_itself_and_is_cancelled_on_the_card() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    png(&path, 120, 80, |x, y| {
        [u8::try_from(x).unwrap(), u8::try_from(y).unwrap(), 60]
    });
    let mut project = project(&path, (120, 80), 0, false);
    project.photos.push(Photo::new("p2", "m9").into());
    let out = tempfile::tempdir().unwrap();
    let (notes, notify) = told();
    let renders = Renders::new(
        dir.path(),
        Graphics::new(),
        LutPlaces::with_library(dir.path(), vec![]),
        notify,
    );
    let request: Request = serde_json::from_value(json!({
        "photos": ["p1", "p2", "p404"], "folder": out.path(), "format": "png",
    }))
    .unwrap();
    // A photo that is not there is refused before a job is made.
    let error = renders
        .prepare_photos(project.clone(), &request, Library::default())
        .err()
        .unwrap();
    assert_eq!(error.data.unwrap()["reason"], "missing");
    let request = Request {
        photos: vec!["p1".into(), "p2".into()],
        ..request
    };
    let launch = renders
        .prepare_photos(project.clone(), &request, Library::default())
        .unwrap();
    let job = launch.job.clone();
    assert!(job.starts_with("render-"), "{job}");
    launch.start();
    let last = ended(&notes, &job);
    assert_eq!(last["state"], "done", "{last}");
    assert_eq!(last["kind"], "photos");
    assert_eq!(
        (last["frame"].clone(), last["frames"].clone()),
        (json!(2), json!(2))
    );
    assert_eq!(last["failed"], 0);
    let files = last["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for (file, photo) in files.iter().zip(["p1", "p2"]) {
        assert_eq!(file["photo"], photo);
        assert_eq!(
            (file["width"].clone(), file["height"].clone()),
            (json!(120), json!(80))
        );
        assert!(
            Path::new(file["path"].as_str().unwrap()).is_file(),
            "{file}"
        );
    }
    let running: Vec<Value> = notes
        .lock()
        .unwrap()
        .iter()
        .filter(|note| note["state"] == "running")
        .cloned()
        .collect();
    assert_ne!(running, Vec::<Value>::new());
    for note in &running {
        assert_eq!(note["kind"], "photos");
        assert_eq!(note["frames"], 2);
        assert!(
            note["photo"].is_string() && note["part"].is_number(),
            "{note}"
        );
        assert!(note.get("files").is_none(), "{note}");
    }

    // A long export is busy while it runs, cancelled, and leaves what it wrote whole.
    let many = Request {
        photos: vec!["p1".into(); 300],
        ..request.clone()
    };
    let launch = renders
        .prepare_photos(project.clone(), &many, Library::default())
        .unwrap();
    let long = launch.job.clone();
    launch.start();
    let error = renders
        .prepare_photos(project.clone(), &request, Library::default())
        .err()
        .unwrap();
    assert_eq!(
        (error.code, error.data),
        (rpc::REFUSED, Some(json!({"reason": "busy"})))
    );
    renders.cancel(&long).unwrap();
    let last = ended(&notes, &long);
    assert_eq!(last["state"], "cancelled", "{last}");
    let written = last["files"].as_array().unwrap();
    assert!(written.len() < 300, "{}", written.len());
    for file in written {
        assert!(
            Path::new(file["path"].as_str().unwrap()).is_file(),
            "{file}"
        );
    }
    let files = files_in(out.path());
    assert_eq!(files.len(), 2 + written.len(), "{files:?}");
    assert!(
        !files
            .iter()
            .any(|name| name.starts_with(".columbina-photo-")),
        "{files:?}"
    );
    // Cancelling a job that has ended does nothing; one that is not there is refused.
    renders.cancel(&long).unwrap();
    assert_eq!(
        renders.cancel("render-999").unwrap_err().code,
        rpc::INVALID_PARAMS
    );
    renders.stop();
}
