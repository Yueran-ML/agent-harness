//! A still that its EXIF turns, and mirrors, as the timeline shows it and as the media pool draws
//! its thumbnail: a JPEG of a camera held upright (EXIF 6) comes in upright, and one that is
//! mirrored as well (EXIF 7) comes in mirrored.

use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageBuffer};
use serde_json::{json, Value};

use super::{clip, engine, project_dir, thumbnail_pixels, Client};

/// How long a first frame of a new shader may take in a build for tests.
const SLOW: Duration = Duration::from_secs(300);

const RED: [f64; 3] = [1.0, 0.0, 0.0];
const LIME: [f64; 3] = [0.0, 1.0, 0.0];
const BLUE: [f64; 3] = [0.0, 0.0, 1.0];
const WHITE: [f64; 3] = [1.0, 1.0, 1.0];

/// A JPEG of 64 × 32, as it is stored, in quadrants of 32 × 16: red, lime; blue, white; whose
/// EXIF says the orientation `value`.
fn jpeg(value: u16) -> Vec<u8> {
    let picture = ImageBuffer::from_fn(64, 32, |x, y| {
        image::Rgb(match (x < 32, y < 16) {
            (true, true) => [255, 0, 0],
            (false, true) => [0, 255, 0],
            (true, false) => [0, 0, 255],
            (false, false) => [255, 255, 255],
        })
    });
    let mut coded = Vec::new();
    DynamicImage::ImageRgb8(picture)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut coded, 100))
        .unwrap();
    // EXIF of one entry, the orientation, little-endian; put after the segment of JFIF.
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    exif.extend_from_slice(&value.to_le_bytes());
    exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let at = 4 + usize::from(u16::from_be_bytes([coded[4], coded[5]]));
    assert_eq!(coded[2..4], [0xff, 0xe0], "a segment of JFIF first");
    let mut out = coded[..at].to_vec();
    out.extend_from_slice(&[0xff, 0xe1]);
    out.extend_from_slice(&u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
    out.extend(exif);
    out.extend_from_slice(&coded[at..]);
    out
}

/// The answer to a method that may be long in coming, keeping the notifications before it.
async fn slow(client: &mut Client, method: &str, params: Value) -> Value {
    use tokio::io::AsyncBufReadExt;
    let id = client.request(method, Some(params)).await;
    let deadline = Instant::now() + SLOW;
    loop {
        let mut line = String::new();
        tokio::time::timeout_at(deadline.into(), client.reader.read_line(&mut line))
            .await
            .expect("an answer in time")
            .unwrap();
        let message: Value = serde_json::from_str(&line).unwrap();
        if message.get("id").is_some() {
            assert_eq!(message["id"], id, "{message}");
            assert!(message.get("error").is_none(), "{message}");
            return message["result"].clone();
        }
        client.notifications.push(message);
    }
}

/// The middles of the quadrants of a frame that stands, of 32 × 64: top left, top right, bottom
/// left, bottom right.
const STANDING: [(f64, f64); 4] = [(8.5, 16.5), (24.5, 16.5), (8.5, 48.5), (24.5, 48.5)];

/// The middles of the quadrants of a frame that lies, of 64 × 32.
const LYING: [(f64, f64); 4] = [(16.5, 8.5), (48.5, 8.5), (16.5, 24.5), (48.5, 24.5)];

/// Wait until the timeline monitor shows `wanted` at the middle of each quadrant of a frame of
/// 32 × 64: top left, top right, bottom left, bottom right.
async fn shows(client: &mut Client, wanted: [[f64; 3]; 4]) {
    shows_at(client, STANDING, wanted).await;
}

/// Wait until the timeline monitor shows `wanted` at each of `places`.
async fn shows_at(client: &mut Client, places: [(f64, f64); 4], wanted: [[f64; 3]; 4]) {
    let deadline = Instant::now() + SLOW;
    loop {
        let mut seen = Vec::new();
        for (x, y) in places {
            let sampled = slow(
                client,
                "view.sample",
                json!({"monitor": "timeline", "x": x, "y": y, "size": 3}),
            )
            .await;
            seen.push([0, 1, 2].map(|at| sampled["rgb"][at].as_f64().unwrap()));
        }
        let close = seen
            .iter()
            .zip(wanted)
            .all(|(seen, wanted)| seen.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= 0.05));
        if close {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{seen:?} is shown, and {wanted:?} was wanted"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Import a still of `bytes`, and show it on a timeline of 32 × 64 that stands, as large as it
/// is: its facts and its media's id.
async fn shown(client: &mut Client, dir: &std::path::Path, name: &str, bytes: &[u8]) -> Value {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    let id = client
        .result("media.import", Some(json!({"paths": [path]})))
        .await["added"][0]
        .clone();
    let project = client.result("project.get", None).await;
    let media = project["project"]["media"]
        .as_array()
        .unwrap()
        .iter()
        .find(|media| media["id"] == id)
        .unwrap()
        .clone();
    let scale = media["facts"]["duration"]["scale"].as_i64().unwrap();
    let mut still = clip("$still", id.as_str().unwrap(), 0, 10);
    still["source"]["in"] = json!({"ticks": 0, "scale": scale});
    let names = client
        .apply(json!([{"op": "add_timeline", "timeline": {
            "id": "$timeline", "name": name, "width": 32, "height": 64,
            "rate": {"num": 25, "den": 1}, "sample_rate": 48000,
            "tracks": [{"id": "$v", "kind": "video", "name": "V1", "enabled": true,
                "locked": false, "clips": [still], "transitions": []}],
        }}]))
        .await["names"]
        .clone();
    slow(
        client,
        "transport.load",
        json!({"monitor": "timeline", "timeline": names["$timeline"]}),
    )
    .await;
    media
}

#[tokio::test]
async fn a_jpeg_that_its_exif_turns_comes_in_upright_and_one_that_it_mirrors_comes_in_mirrored() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = project_dir();
    let files = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
    let mut client = engine.client("desktop").await;

    // Turned a quarter clockwise (EXIF 6): stored 64 × 32, shown 32 × 64; the first row
    // (red, lime) on the right, the first column (red, blue) at the top.
    let media = shown(&mut client, files.path(), "upright.jpg", &jpeg(6)).await;
    let video = &media["facts"]["video"];
    assert_eq!(
        (video["width"].as_u64(), video["height"].as_u64()),
        (Some(64), Some(32))
    );
    assert_eq!(video["rotation"], 90, "{video}");
    assert!(video.get("mirror").is_none(), "{video}");
    shows(&mut client, [BLUE, RED, WHITE, LIME]).await;
    let thumbnail = client
        .result(
            "media.thumbnail",
            Some(json!({"media": media["id"], "frame": 0, "height": 64})),
        )
        .await;
    let (width, height, pixels) = thumbnail_pixels(&thumbnail);
    assert_eq!((width, height), (32, 64));
    let at = |x: u32, y: u32| {
        let start = ((y * width + x) * 4) as usize;
        [0, 1, 2].map(|channel| f64::from(pixels[start + channel]) / 255.0)
    };
    let near = |seen: [f64; 3], wanted: [f64; 3]| {
        seen.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= 0.08)
    };
    assert!(
        near(at(8, 16), BLUE) && near(at(24, 16), RED),
        "{:?} {:?}",
        at(8, 16),
        at(24, 16)
    );

    // Mirrored, then turned a quarter clockwise (EXIF 7): the first row on the right, the
    // first column at the bottom.
    let media = shown(&mut client, files.path(), "mirrored.jpg", &jpeg(7)).await;
    let video = &media["facts"]["video"];
    assert_eq!(
        (video["rotation"].as_i64(), video["mirror"].as_bool()),
        (Some(90), Some(true)),
        "{video}"
    );
    shows(&mut client, [WHITE, LIME, BLUE, RED]).await;
    let thumbnail = client
        .result(
            "media.thumbnail",
            Some(json!({"media": media["id"], "frame": 0, "height": 64})),
        )
        .await;
    let (width, height, pixels) = thumbnail_pixels(&thumbnail);
    assert_eq!((width, height), (32, 64));
    let at = |x: u32, y: u32| {
        let start = ((y * width + x) * 4) as usize;
        [0, 1, 2].map(|channel| f64::from(pixels[start + channel]) / 255.0)
    };
    assert!(
        near(at(8, 16), WHITE) && near(at(24, 48), RED),
        "{:?} {:?}",
        at(8, 16),
        at(24, 48)
    );
}

#[tokio::test]
async fn a_still_whose_facts_were_read_before_stills_were_turned_is_shown_as_it_was() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = project_dir();
    let files = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
    let mut client = engine.client("desktop").await;
    // A JPEG that its EXIF mirrors and turns (5, across its diagonal), whose facts are as a
    // project of before kept them: no turn, and no word of a mirror.
    let path = files.path().join("old.jpg");
    std::fs::write(&path, jpeg(5)).unwrap();
    let mut media = client
        .result("media.inspect", Some(json!({"paths": [path]})))
        .await["media"][0]
        .clone();
    assert_eq!(media["facts"]["video"]["rotation"], 270, "{media}");
    assert_eq!(media["facts"]["video"]["mirror"], true, "{media}");
    media["id"] = json!("$old");
    media["facts"]["video"]["rotation"] = json!(0);
    media["facts"]["video"]
        .as_object_mut()
        .unwrap()
        .remove("mirror");
    let scale = media["facts"]["duration"]["scale"].as_i64().unwrap();
    let mut still = clip("$still", "$old", 0, 10);
    still["source"]["in"] = json!({"ticks": 0, "scale": scale});
    let names = client
        .apply(json!([
            {"op": "add_media", "media": media},
            {"op": "add_timeline", "timeline": {
                "id": "$timeline", "name": "Old", "width": 64, "height": 32,
                "rate": {"num": 25, "den": 1}, "sample_rate": 48000,
                "tracks": [{"id": "$v", "kind": "video", "name": "V1", "enabled": true,
                    "locked": false, "clips": [still], "transitions": []}],
            }},
        ]))
        .await["names"]
        .clone();
    slow(
        &mut client,
        "transport.load",
        json!({"monitor": "timeline", "timeline": names["$timeline"]}),
    )
    .await;
    // As it is stored, neither turned nor mirrored, as it was shown before.
    shows_at(&mut client, LYING, [RED, LIME, BLUE, WHITE]).await;

    // Read again when the user asks: mirrored across its diagonal, it stands now, and its clip
    // is laid out by that, fitted in the middle of the frame that lies (16 × 32 from x = 24):
    // the first row (red, lime) down the left, the first column (red, blue) along the top.
    let refreshed = client
        .result("media.refresh", Some(json!({"ids": [names["$old"]]})))
        .await;
    assert_eq!(
        refreshed["refreshed"][0]["changed"],
        json!({"rotation": 270, "mirror": true}),
        "{refreshed}"
    );
    let standing = [(28.5, 8.5), (36.5, 8.5), (28.5, 24.5), (36.5, 24.5)];
    shows_at(&mut client, standing, [RED, BLUE, LIME, WHITE]).await;
}

/// Media of the JPEG at `path` as a project of before kept it: as `media.inspect` reads it, with
/// no turn and no word of a mirror, added with the name `$old`.
async fn added_as_before(client: &mut Client, path: &std::path::Path) -> String {
    let mut media = client
        .result("media.inspect", Some(json!({"paths": [path]})))
        .await["media"][0]
        .clone();
    media["id"] = json!("$old");
    media["facts"]["video"]["rotation"] = json!(0);
    media["facts"]["video"]
        .as_object_mut()
        .unwrap()
        .remove("mirror");
    let names = client
        .apply(json!([{"op": "add_media", "media": media}]))
        .await["names"]
        .clone();
    names["$old"].as_str().unwrap().to_owned()
}

/// The facts of the picture of media `id` of the project.
async fn picture_of(client: &mut Client, id: &str) -> Value {
    let project = client.result("project.get", None).await;
    project["project"]["media"]
        .as_array()
        .unwrap()
        .iter()
        .find(|media| media["id"] == id)
        .unwrap()["facts"]["video"]
        .clone()
}

#[tokio::test]
async fn media_refresh_reads_the_turn_of_a_still_again_as_one_step_to_undo() {
    let dir = project_dir();
    let files = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("desktop").await;
    let path = files.path().join("old.jpg");
    std::fs::write(&path, jpeg(5)).unwrap();
    let id = added_as_before(&mut client, &path).await;
    let thumbnail = |result: &Value| {
        let (width, height, _) = thumbnail_pixels(result);
        (width, height)
    };
    let before = client
        .result(
            "media.thumbnail",
            Some(json!({"media": id, "frame": 0, "height": 64})),
        )
        .await;
    assert_eq!(thumbnail(&before), (128, 64), "as it is stored");
    let revision = client.result("project.get", None).await["revision"].clone();

    // Read again: turned three quarters and mirrored (EXIF 5), one change, told.
    let refreshed = client
        .result("media.refresh", Some(json!({"ids": [id]})))
        .await;
    assert_eq!(
        refreshed["refreshed"],
        json!([{"id": id, "changed": {"rotation": 270, "mirror": true}}]),
        "{refreshed}"
    );
    assert_eq!(refreshed["failed"], json!([]));
    assert_eq!(refreshed["revision"], revision.as_u64().unwrap() + 1);
    let video = picture_of(&mut client, &id).await;
    assert_eq!(
        (video["rotation"].clone(), video["mirror"].clone()),
        (json!(270), json!(true))
    );
    // Its thumbnail is drawn as it is shown now, not as it was kept.
    let after = client
        .result(
            "media.thumbnail",
            Some(json!({"media": id, "frame": 0, "height": 64})),
        )
        .await;
    assert_eq!(thumbnail(&after), (32, 64));

    // Read again as it is: nothing is set, and no step is made.
    let again = client
        .result("media.refresh", Some(json!({"ids": [id]})))
        .await;
    assert_eq!(again["refreshed"], json!([]), "{again}");
    assert_eq!(again["failed"], json!([]));
    assert_eq!(again["revision"], refreshed["revision"]);

    // One undo puts it back as it was kept.
    client.result("history.undo", None).await;
    let video = picture_of(&mut client, &id).await;
    assert_eq!(video["rotation"], 0, "{video}");
    assert!(video.get("mirror").is_none(), "{video}");
    // And its thumbnail with it: the one cached of the turned picture is not shown.
    let undone = client
        .result(
            "media.thumbnail",
            Some(json!({"media": id, "frame": 0, "height": 64})),
        )
        .await;
    assert_eq!(thumbnail(&undone), (128, 64), "as it is stored again");
}

#[tokio::test]
async fn media_refresh_tells_of_each_that_it_cannot_read_and_sets_the_others() {
    let dir = project_dir();
    let files = tempfile::tempdir().unwrap();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("desktop").await;
    let gone = files.path().join("gone.jpg");
    std::fs::write(&gone, jpeg(6)).unwrap();
    let gone_id = added_as_before(&mut client, &gone).await;
    std::fs::remove_file(&gone).unwrap();
    let kept = files.path().join("kept.jpg");
    std::fs::write(&kept, jpeg(6)).unwrap();
    let kept_id = added_as_before(&mut client, &kept).await;
    let refreshed = client
        .result(
            "media.refresh",
            Some(json!({"ids": [gone_id, "m999", kept_id]})),
        )
        .await;
    let failed = refreshed["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 2, "{refreshed}");
    assert_eq!(
        (failed[0]["id"].clone(), failed[0]["reason"].clone()),
        (json!(gone_id), json!("not_found"))
    );
    assert_eq!(
        (failed[1]["id"].clone(), failed[1]["reason"].clone()),
        (json!("m999"), json!("missing"))
    );
    assert_eq!(
        refreshed["refreshed"],
        json!([{"id": kept_id, "changed": {"rotation": 90}}])
    );
    // A file whose media cannot be read is left as it was.
    assert_eq!(picture_of(&mut client, &gone_id).await["rotation"], 0);
    // Ids that name nothing, or one twice, are refused whole.
    let error = client
        .error("media.refresh", Some(json!({"ids": []})))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    let error = client
        .error("media.refresh", Some(json!({"ids": [kept_id, kept_id]})))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
}
