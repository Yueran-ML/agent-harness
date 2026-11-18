//! `media.metadata` through the real engine connection: what the EXIF of the file of a still says,
//! its place apart and no thumbnail; a still with no EXIF; and media that is not there, that is
//! no still, or whose file is gone, refused as the other methods of media refuse them.

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageBuffer};
use serde_json::{json, Value};

use super::{engine, project_dir, Client};

/// An entry of a directory of TIFF (little-endian): its tag, its type, how many values, and their
/// bytes.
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
    Entry {
        tag,
        kind: 5,
        count: u32::try_from(values.len()).unwrap(),
        value: values
            .iter()
            .flat_map(|&(num, den)| [num.to_le_bytes(), den.to_le_bytes()].concat())
            .collect(),
    }
}

/// How many bytes a directory of these entries takes, with its values.
fn size(entries: &[Entry]) -> usize {
    2 + 12 * entries.len()
        + 4
        + entries
            .iter()
            .filter(|entry| entry.value.len() > 4)
            .map(|entry| entry.value.len().next_multiple_of(2))
            .sum::<usize>()
}

/// The bytes of a directory and its values, at `at` in the structure, with no directory after it.
fn directory(mut entries: Vec<Entry>, at: usize) -> Vec<u8> {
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
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend(values);
    out
}

/// EXIF, as a structure of TIFF from its header on: a first directory, and the directories of
/// EXIF and of GPS that it points to.
fn exif(mut first: Vec<Entry>, exif: Vec<Entry>, gps: Vec<Entry>) -> Vec<u8> {
    first.push(long(0x8769, 0));
    first.push(long(0x8825, 0));
    let exif_at = 8 + size(&first);
    let gps_at = exif_at + size(&exif);
    for entry in &mut first {
        match entry.tag {
            0x8769 => entry.value = u32::try_from(exif_at).unwrap().to_le_bytes().to_vec(),
            0x8825 => entry.value = u32::try_from(gps_at).unwrap().to_le_bytes().to_vec(),
            _ => {}
        }
    }
    let mut out = b"II*\0".to_vec();
    out.extend_from_slice(&8_u32.to_le_bytes());
    out.extend(directory(first, 8));
    out.extend(directory(exif, exif_at));
    out.extend(directory(gps, gps_at));
    out
}

/// A JPEG of 64 × 32, with `exif` put after its segment of JFIF where it is given.
fn jpeg(exif: Option<&[u8]>) -> Vec<u8> {
    let picture = ImageBuffer::from_fn(64, 32, |x, _| {
        image::Rgb([u8::try_from(x * 4).unwrap(), 90, 160])
    });
    let mut coded = Vec::new();
    DynamicImage::ImageRgb8(picture)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut coded, 90))
        .unwrap();
    let Some(exif) = exif else {
        return coded;
    };
    assert_eq!(coded[2..4], [0xff, 0xe0], "a segment of JFIF first");
    let at = 4 + usize::from(u16::from_be_bytes([coded[4], coded[5]]));
    let payload = [b"Exif\0\0".as_slice(), exif].concat();
    let mut out = coded[..at].to_vec();
    out.extend_from_slice(&[0xff, 0xe1]);
    out.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
    out.extend(payload);
    out.extend_from_slice(&coded[at..]);
    out
}

/// Import the file `name` of `bytes`, and give the id of its media.
async fn import(client: &mut Client, dir: &std::path::Path, name: &str, bytes: &[u8]) -> String {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    client
        .result("media.import", Some(json!({"paths": [path]})))
        .await["added"][0]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn what_the_exif_of_a_still_says_is_told_with_its_place_apart_and_no_thumbnail() {
    let dir = project_dir();
    let files = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), &["--headless", "--no-proxies"]).await;
    let mut client = engine.client("desktop").await;

    let said = exif(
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
    );
    let taken = import(&mut client, files.path(), "taken.jpg", &jpeg(Some(&said))).await;
    let answer = client
        .result("media.metadata", Some(json!({"id": taken})))
        .await;
    let gps = answer["gps"].clone();
    let latitude = gps["latitude"].as_f64().unwrap();
    let longitude = gps["longitude"].as_f64().unwrap();
    assert!(
        (latitude - (31.0 + 14.0 / 60.0 + 24.0 / 3600.0)).abs() < 1e-9,
        "{gps}"
    );
    assert!(
        (longitude - (121.0 + 28.0 / 60.0 + 18.0 / 3600.0)).abs() < 1e-9,
        "{gps}"
    );
    assert_eq!(gps["altitude"], -12.5, "{gps}");
    let mut rest = answer.clone();
    rest.as_object_mut().unwrap().remove("gps");
    assert_eq!(
        rest,
        json!({
            "id": taken, "exif": true, "orientation": 6,
            // 21:30:05.25 at UTC+08:00 is 13:30:05 UTC of 2026-11-18, day 20775 since 1970.
            "taken": {"date": "2026-11-18T21:30:05.25", "offset": 480, "utc": 20_775_i64 * 86_400 + 13 * 3_600 + 30 * 60 + 5},
            "make": "Columbina Optics", "model": "Model One", "lens": "35mm F1.4",
            "iso": 400, "exposure": [1, 250], "aperture": 2.8, "focal_length": 35.0,
        })
    );
    assert!(answer.get("thumbnail").is_none(), "{answer}");

    // A still with no EXIF: every one of them null. Reading it changes nothing of the project.
    let plain = import(&mut client, files.path(), "plain.jpg", &jpeg(None)).await;
    let before = client.result("project.get", None).await["revision"].clone();
    let answer = client
        .result("media.metadata", Some(json!({"id": plain})))
        .await;
    assert_eq!(
        answer,
        json!({
            "id": plain, "exif": false, "orientation": null, "taken": null, "make": null, "model": null,
            "lens": null, "iso": null, "exposure": null, "aperture": null, "focal_length": null, "gps": null,
        })
    );
    assert_eq!(client.result("project.get", None).await["revision"], before);
}

#[tokio::test]
async fn media_that_is_not_there_no_still_or_whose_file_is_gone_is_refused() {
    let dir = project_dir();
    let files = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), &["--headless", "--no-proxies"]).await;
    let mut client = engine.client("desktop").await;

    let error = client
        .error("media.metadata", Some(json!({"id": "m404"})))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    assert_eq!(error["data"], json!({"reason": "missing", "media": "m404"}));

    // Params that are not those of the method.
    for params in [json!({"media": "m1"}), json!({}), json!({"id": 7})] {
        let error = client.error("media.metadata", Some(params)).await;
        assert_eq!(error["code"], -32602, "{error}");
    }

    // A film is media, and no still.
    let names = client
        .apply(json!([{ "op": "add_media", "media": {
            "id": "$film", "name": "film.mp4", "path": "C:/media/film.mp4", "bin": null,
            "mark_in": null, "mark_out": null,
            "identity": { "size": 1000, "modified_us": 1_790_000_000_000_000_i64, "digest": "0".repeat(64) },
            "facts": {
                "duration": { "ticks": 250, "scale": 25 },
                "video": { "width": 1920, "height": 1080, "rate": { "num": 25, "den": 1 },
                           "codec": "h264", "bits": 8, "rotation": 0 },
            },
        } }]))
        .await["names"]
        .clone();
    let film = names["$film"].clone();
    let error = client
        .error("media.metadata", Some(json!({"id": film})))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    assert_eq!(error["data"], json!({"reason": "not_still", "media": film}));

    // A still whose file was taken away after it was imported.
    let gone = import(&mut client, files.path(), "gone.jpg", &jpeg(None)).await;
    std::fs::remove_file(files.path().join("gone.jpg")).unwrap();
    let error: Value = client
        .error("media.metadata", Some(json!({"id": gone})))
        .await;
    assert_eq!(error["code"], -32002, "{error}");
    assert_eq!(error["data"]["reason"], "not_found", "{error}");
    assert!(
        error["data"]["path"]
            .as_str()
            .unwrap()
            .ends_with("gone.jpg"),
        "{error}"
    );
}
