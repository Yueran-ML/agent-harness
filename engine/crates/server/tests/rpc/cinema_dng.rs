//! `CinemaDNG` and the raw files of cameras through the real engine, read with `LibRaw`, of DNGs
//! that the tests write (`columbina_libraw::synthetic`): a folder of frames taken in as one
//! media, a sequence that says no rate taken in only with the rate given, a single DNG refused
//! as a clip and taken in as a still where stills are asked for, their sources told of, a
//! thumbnail that an older engine cached not shown, and a sequence with gaps told of them at
//! import, with the WAV beside its frames as its sound.
//!
//! None of these has run yet: they were written without a build (2026-11-24, the last
//! 2026-11-27).

use std::path::Path;

use columbina_media::columbina_libraw::synthetic::Dng;
use serde_json::{json, Value};

use super::{project_dir, start, thumbnail_pixels, Engine, Started};

/// An engine on `dir` that makes no proxies.
async fn engine_on(dir: &Path) -> Engine {
    match start(dir, &["--no-proxies"]).await {
        Started::Listening(engine) => *engine,
        Started::Ended { code, stderr } => panic!("the engine ended with {code}: {stderr}"),
    }
}

/// Write the frames `numbers` of a clip of 32 × 24 sites, `A001_` and six digits, in `folder`,
/// each saying `rate` where it is given.
fn frames(folder: &Path, rate: Option<(i32, i32)>, numbers: &[u64]) {
    let mut dng = Dng::plain(32, 24);
    dng.frame_rate = rate;
    let bytes = dng.bytes();
    for number in numbers {
        std::fs::write(folder.join(format!("A001_{number:06}.dng")), &bytes).unwrap();
    }
}

/// The media of the project, by their ids.
async fn media_of(client: &mut super::Client) -> Vec<Value> {
    client.result("project.get", None).await["project"]["media"]
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
async fn a_folder_of_dng_frames_is_one_media_and_one_that_says_no_rate_needs_the_rate_given() {
    let dir = project_dir();
    let engine = engine_on(dir.path()).await;
    let mut desktop = engine.client("desktop").await;
    let clip = dir.path().join("A001");
    std::fs::create_dir(&clip).unwrap();
    frames(&clip, None, &[1, 2, 3, 4]);
    let first = clip.join("A001_000001.dng");
    let refused = desktop
        .error("media.import", Some(json!({ "paths": [first] })))
        .await;
    assert_eq!(refused["code"], -32002, "{refused}");
    assert_eq!(refused["data"]["reason"], "needs_rate", "{refused}");
    assert_eq!(media_of(&mut desktop).await, [] as [Value; 0]);
    // Two frames of one sequence are one media, of the rate given.
    let added = desktop
        .result(
            "media.import",
            Some(json!({
                "paths": [clip.join("A001_000003.dng"), first],
                "rate": {"num": 25, "den": 1},
            })),
        )
        .await;
    assert_eq!(added["added"], json!(["m1"]));
    let media = media_of(&mut desktop).await;
    assert_eq!(media.len(), 1);
    let one = &media[0];
    assert_eq!(one["name"], "A001_[000001-000004].dng");
    assert!(
        one["path"].as_str().unwrap().ends_with("A001_000001.dng"),
        "{one}"
    );
    assert_eq!(one["read_by"], "cinema-dng");
    assert_eq!(one["facts"]["video"]["codec"], "cinemadng");
    assert_eq!(one["facts"]["video"]["rate"], json!({"num": 25, "den": 1}));
    assert_eq!(one["facts"]["duration"], json!({"ticks": 4, "scale": 25}));
    assert_eq!(one["facts"]["reel"], "A001");
    // Its source tells of it as camera raw that can be read.
    let status = desktop.result("raw.status", None).await;
    assert_eq!(status["media"][0]["id"], "m1", "{status}");
    assert_eq!(status["media"][0]["state"], "available", "{status}");
}

#[tokio::test]
async fn a_folder_is_its_sequence_and_a_rate_that_the_frames_say_is_kept() {
    let dir = project_dir();
    let engine = engine_on(dir.path()).await;
    let mut desktop = engine.client("desktop").await;
    let clip = dir.path().join("A002");
    std::fs::create_dir(&clip).unwrap();
    frames(&clip, Some((24000, 1001)), &[10, 11, 12]);
    let inspected = desktop
        .result("media.inspect", Some(json!({ "paths": [clip] })))
        .await;
    let media = &inspected["media"][0];
    assert_eq!(
        media["facts"]["video"]["rate"],
        json!({"num": 24000, "den": 1001}),
        "{media}"
    );
    assert_eq!(media["name"], "A001_[000010-000012].dng");
    assert_eq!(media["facts"]["video"]["width"], 32);
}

#[tokio::test]
async fn a_single_dng_is_no_clip_and_is_a_still_where_stills_are_asked_for() {
    let dir = project_dir();
    let engine = engine_on(dir.path()).await;
    let mut desktop = engine.client("desktop").await;
    let still = dir.path().join("IMG_0001.dng");
    std::fs::write(&still, Dng::plain(40, 30).bytes()).unwrap();
    let refused = desktop
        .error("media.import", Some(json!({ "paths": [still] })))
        .await;
    assert_eq!(refused["data"]["reason"], "unsupported", "{refused}");
    let added = desktop
        .result(
            "media.import",
            Some(json!({ "paths": [still], "stills": true })),
        )
        .await;
    assert_eq!(added["added"], json!(["m1"]));
    let media = media_of(&mut desktop).await;
    assert_eq!(media[0]["read_by"], "camera-raw");
    assert_eq!(media[0]["facts"]["video"]["still"], true);
    assert_eq!(media[0]["facts"]["video"]["codec"], "camera_raw");
    // A thumbnail of it is developed from its mosaic.
    let thumbnail = desktop
        .result(
            "media.thumbnail",
            Some(json!({ "media": "m1", "height": 30 })),
        )
        .await;
    assert_eq!(thumbnail["height"], 30, "{thumbnail}");
    // The sources of LibRaw are listed beside the plugins.
    let listed = desktop.result("plugins.list", None).await;
    let ids: Vec<&str> = listed["builtin"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|source| source["id"].as_str())
        .collect();
    assert_eq!(ids, ["prores-raw", "cinema-dng", "camera-raw"]);
}

/// A PNG of 32 × 24 pixels as thumbnails are cached (R'G'B'A of 8 bits), every byte of them 0:
/// transparent, as no thumbnail that the engine draws is.
fn transparent() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 32, 24);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&[0; 32 * 24 * 4]))
        .unwrap();
    bytes
}

#[tokio::test]
async fn a_thumbnail_of_cinema_dng_cached_by_an_older_engine_is_not_shown_and_both_are_cleaned() {
    let dir = project_dir();
    let engine = engine_on(dir.path()).await;
    let mut desktop = engine.client("desktop").await;
    let clip = dir.path().join("A001");
    std::fs::create_dir(&clip).unwrap();
    frames(&clip, Some((24, 1)), &[1, 2, 3]);
    desktop
        .result("media.import", Some(json!({ "paths": [clip] })))
        .await;
    let media = media_of(&mut desktop).await;
    let digest = &media[0]["identity"]["digest"].as_str().unwrap()[..12];
    // Cached under the name that had no mark of what the engine develops.
    let thumbs = dir.path().join("cache").join("thumbs");
    std::fs::create_dir_all(&thumbs).unwrap();
    let old = format!("m1-{digest}-0-24.png");
    std::fs::write(thumbs.join(&old), transparent()).unwrap();
    let asked = json!({ "media": "m1", "frame": 0, "height": 24 });
    let drawn = desktop.result("media.thumbnail", Some(asked.clone())).await;
    let (width, height, pixels) = thumbnail_pixels(&drawn);
    assert_eq!((width, height), (32, 24));
    let opaque = |pixel: &[u8; 4]| pixel[3] == 255;
    assert!(pixels.as_chunks::<4>().0.iter().all(opaque));
    // It is cached beside the old one, under its own name, and read from there.
    let listed = || {
        let mut names: Vec<String> = std::fs::read_dir(&thumbs)
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    assert_eq!(listed(), [format!("m1-{digest}-0-24-dev1.png"), old]);
    let again = desktop.result("media.thumbnail", Some(asked)).await;
    assert_eq!(again, drawn);
    let cleaned = desktop
        .result("cache.clean", Some(json!({ "what": "analysis" })))
        .await;
    assert_eq!(cleaned["used"]["thumbnails"], 0, "{cleaned}");
    assert_eq!(listed(), [] as [String; 0]);
}

/// Write a WAV of `samples` samples of mono 16-bit PCM at 48 kHz, silent, as `path`.
fn wav(path: &Path, samples: u32) {
    let mut format = 1_u16.to_le_bytes().to_vec();
    format.extend_from_slice(&1_u16.to_le_bytes());
    format.extend_from_slice(&48000_u32.to_le_bytes());
    format.extend_from_slice(&96000_u32.to_le_bytes());
    format.extend_from_slice(&2_u16.to_le_bytes());
    format.extend_from_slice(&16_u16.to_le_bytes());
    let data = vec![0_u8; usize::try_from(samples).unwrap() * 2];
    let chunk = |name: &[u8; 4], bytes: &[u8]| {
        let mut chunk = name.to_vec();
        chunk.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
        chunk.extend_from_slice(bytes);
        chunk
    };
    let mut chunks = b"WAVE".to_vec();
    chunks.extend(chunk(b"fmt ", &format));
    chunks.extend(chunk(b"data", &data));
    std::fs::write(path, chunk(b"RIFF", &chunks)).unwrap();
}

#[tokio::test]
async fn a_sequence_with_gaps_is_told_at_import_and_the_wav_beside_it_is_its_sound() {
    let dir = project_dir();
    let engine = engine_on(dir.path()).await;
    let mut desktop = engine.client("desktop").await;
    let clip = dir.path().join("A003");
    std::fs::create_dir(&clip).unwrap();
    frames(&clip, Some((24, 1)), &[1, 2, 4, 5, 6, 9, 10]);
    wav(&clip.join("A001.wav"), 48000);
    let added = desktop
        .result("media.import", Some(json!({ "paths": [clip] })))
        .await;
    assert_eq!(added["added"], json!(["m1"]));
    assert_eq!(
        added["gaps"],
        json!([{
            "media": "m1",
            "name": "A001_[000001-000010].dng",
            "missing": 3,
            "ranges": [[3, 3], [7, 8]],
        }]),
        "{added}"
    );
    let media = media_of(&mut desktop).await;
    let audio = &media[0]["facts"]["audio"];
    assert_eq!(audio["rate"], 48000, "{audio}");
    assert_eq!(audio["channels"], 1, "{audio}");
    assert_eq!(audio["streams"][0]["index"], 0, "{audio}");
    assert_eq!(audio["streams"][0]["channels"], 1, "{audio}");
    let got = desktop
        .result("raw.get", Some(json!({ "media": "m1" })))
        .await;
    let said = &got["said"]["metadata"];
    assert_eq!(said["missing_count"], "3", "{got}");
    assert_eq!(said["missing_frames"], "3, 7-8", "{got}");
    assert_eq!(said["sound_file"], "A001.wav", "{got}");
    // A sequence without gaps is told nothing of them.
    let whole = dir.path().join("A004");
    std::fs::create_dir(&whole).unwrap();
    frames(&whole, Some((24, 1)), &[1, 2, 3]);
    let added = desktop
        .result("media.import", Some(json!({ "paths": [whole] })))
        .await;
    assert_eq!(added.get("gaps"), None, "{added}");
    assert_eq!(
        media_of(&mut desktop).await[1]["facts"]["audio"],
        Value::Null
    );
}
