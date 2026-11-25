//! The readers of pictures that are not the pool of the monitors, on camera raw through the real
//! engine, the fake plugin of the tests and the DNGs that the tests write
//! (`columbina_libraw::synthetic`): the source monitor loads, seeks and steps through media of a
//! plugin and a sequence of `CinemaDNG`, at the tier of the size of the first timeline, and
//! develops it anew when its settings change; the stabilizer measures such media; a wipe takes a
//! DNG for its still; and a thumbnail of media of a plugin is developed.
//!
//! None of these has run yet: they were written without a build (2026-11-25).

use std::path::Path;
use std::time::{Duration, Instant};

use columbina_media::columbina_libraw::synthetic::Dng;
use serde_json::{json, Value};

use super::{clip, project, project_dir, start_in, Client, Engine, Started, Stderr, WAIT};

/// An engine on `dir` with `args` (with `--no-proxies` and muted sound), not headless, whose
/// plugins are those of the folder `plugins`.
async fn engine_with(dir: &Path, plugins: &Path, args: &[&str]) -> Engine {
    let mut args = args.to_vec();
    args.extend(["--no-proxies", "--sound", "null"]);
    match start_in(
        dir,
        &args,
        Stderr::Read,
        &[("COLUMBINA_PLUGINS", plugins.as_os_str())],
    )
    .await
    {
        Started::Listening(engine) => *engine,
        Started::Ended { code, stderr } => panic!("the engine ended with {code}: {stderr}"),
    }
}

/// Install the fake plugin in a folder of plugins, as `fake-raw`.
fn install(plugins: &Path) {
    let dir = plugins.join("fake-raw");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_columbina-fake-plugin"),
        dir.join("fake-raw.exe"),
    )
    .unwrap();
    let manifest = json!({
        "manifest": 1, "id": "fake-raw", "name": "Fake RAW", "version": "0.1.0",
        "executable": "fake-raw.exe", "args": [], "protocol": 1, "vendor": "Columbina",
        "formats": [{"id": "fraw", "name": "Fake RAW", "extensions": ["fraw"]}],
    });
    std::fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
}

/// Take in a clip of the fake plugin of 128 × 72, 50 frames at 25 a second and no sound, as `m1`.
async fn fake_media(client: &mut Client, dir: &Path) {
    let file = dir.join("A001_C003.fraw");
    let said = json!({"width": 128, "height": 72, "frames": 50, "num": 25, "channels": 0});
    std::fs::write(&file, said.to_string()).unwrap();
    let added = client
        .result("media.import", Some(json!({"paths": [file]})))
        .await;
    assert_eq!(added["added"], json!(["m1"]), "{added}");
}

/// Write a sequence of `CinemaDNG` of `frames` frames of 32 × 24 sites at 25 a second in the
/// folder `A001` of `dir`, and take it in, as `m1`.
async fn dng_media(client: &mut Client, dir: &Path, frames: u64) {
    let folder = dir.join("A001");
    std::fs::create_dir(&folder).unwrap();
    let mut dng = Dng::plain(32, 24);
    dng.frame_rate = Some((25, 1));
    let bytes = dng.bytes();
    for number in 1..=frames {
        std::fs::write(folder.join(format!("A001_{number:06}.dng")), &bytes).unwrap();
    }
    let first = folder.join("A001_000001.dng");
    let added = client
        .result("media.import", Some(json!({"paths": [first]})))
        .await;
    assert_eq!(added["added"], json!(["m1"]), "{added}");
}

/// What the engine logged last of `event`, once it has logged it `count` times.
async fn logged(engine: &Engine, event: &str, count: usize) -> Value {
    let deadline = Instant::now() + WAIT;
    let wanted = format!(r#""event":"{event}""#);
    loop {
        let stderr = engine.stderr();
        let lines: Vec<&str> = stderr
            .lines()
            .filter(|line| line.contains(&wanted))
            .collect();
        if lines.len() >= count {
            return serde_json::from_str(lines[count - 1]).unwrap();
        }
        assert!(Instant::now() < deadline, "no {event} {count}: {stderr}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Load `m1` in the source monitor, and give what is told of it.
async fn load(client: &mut Client) -> Value {
    client
        .result(
            "transport.load",
            Some(json!({"monitor": "source", "media": "m1"})),
        )
        .await
}

/// Seek the source monitor to `frame`, and wait until that frame is shown as it is.
async fn seek(client: &mut Client, frame: i64) {
    client.take_notifications();
    client
        .result(
            "transport.seek",
            Some(json!({"monitor": "source", "frame": frame})),
        )
        .await;
    client
        .until_state("the frame sought", |state| {
            state["monitor"] == "source" && state["shown"] == frame && state["exact"] == true
        })
        .await;
}

/// What the source monitor shows, drawn on the card and digested.
async fn source_digest(client: &mut Client) -> Value {
    client
        .result("transport.frame_digest", Some(json!({"monitor": "source"})))
        .await
}

/// A timeline `$timeline` of `width` × `height` at 25 frames a second, of `clips` on one track.
async fn timeline(client: &mut Client, width: u32, height: u32, clips: Vec<Value>) -> Value {
    client
        .apply(json!([{"op": "add_timeline", "timeline": {
            "id": "$timeline", "name": "Raw", "width": width, "height": height,
            "rate": {"num": 25, "den": 1}, "sample_rate": 48000,
            "tracks": [{"id": "$v", "kind": "video", "name": "V1", "enabled": true,
                "locked": false, "clips": clips, "transitions": []}],
        }}]))
        .await["names"]
        .clone()
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one engine and one clip, loaded, sought, shown smaller and set anew"
)]
async fn the_source_monitor_shows_camera_raw_of_a_plugin_through_it_and_develops_it_anew_when_set()
{
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path());
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path(), &["--test-hooks"]).await;
    let mut client = engine.client("desktop").await;
    fake_media(&mut client, dir.path()).await;
    client.take_notifications();

    // Loaded, its first frame is shown as it is, of every frame that its plugin says.
    let loaded = load(&mut client).await;
    assert_eq!(
        (&loaded["media"], &loaded["shown"], &loaded["last"]),
        (&json!("m1"), &json!(0), &json!(49)),
        "{loaded}"
    );
    assert_eq!(loaded["exact"], true, "{loaded}");
    assert_eq!(loaded["source"], "original", "{loaded}");
    // Through its source, at its whole size where the project has no timeline.
    let opened = logged(&engine, "transport_loaded", 1).await;
    assert_eq!(opened["decoder"], "camera_raw", "{opened}");
    assert_eq!(opened["tier"], "full", "{opened}");

    // Any frame is a key frame: sought, it is shown at once as it is; stepped, the next.
    seek(&mut client, 17).await;
    client
        .result(
            "transport.step",
            Some(json!({"monitor": "source", "frames": 1})),
        )
        .await;
    client
        .until_state("the frame stepped to", |state| {
            state["monitor"] == "source" && state["shown"] == 18 && state["exact"] == true
        })
        .await;
    // Its last frame is shown as it is.
    seek(&mut client, 49).await;

    // A first timeline of half its size has it developed at half its size.
    timeline(&mut client, 64, 36, vec![]).await;
    load(&mut client).await;
    let smaller = logged(&engine, "transport_loaded", 2).await;
    assert_eq!(smaller["tier"], "half", "{smaller}");

    // Its settings set anew develop the frame shown anew, with them.
    seek(&mut client, 5).await;
    let before = if columbina_compose::gpu_for_tests().is_some() {
        Some(source_digest(&mut client).await)
    } else {
        None
    };
    client
        .apply(json!([{"op": "set_media_raw", "id": "m1", "raw": {"exposure": 1}}]))
        .await;
    let set = logged(&engine, "transport_raw", 1).await;
    assert_eq!(set["media"], "m1", "{set}");
    assert_eq!(set["raw"], json!({"exposure": 1.0}), "{set}");
    let state = client
        .result("transport.state", Some(json!({"monitor": "source"})))
        .await;
    assert_eq!(
        (&state["frame"], &state["media"]),
        (&json!(5), &json!("m1"))
    );
    if let Some(before) = before {
        let after = source_digest(&mut client).await;
        assert_eq!(after["frame"], before["frame"], "{after}");
        assert_ne!(after["hash"], before["hash"], "a brighter picture: {after}");
    }
}

#[tokio::test]
async fn the_source_monitor_shows_a_sequence_of_cinema_dng_read_by_libraw() {
    let plugins = tempfile::tempdir().unwrap();
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path(), &[]).await;
    let mut client = engine.client("desktop").await;
    dng_media(&mut client, dir.path(), 4).await;
    client.take_notifications();
    let loaded = load(&mut client).await;
    assert_eq!(
        (&loaded["shown"], &loaded["last"], &loaded["exact"]),
        (&json!(0), &json!(3), &json!(true)),
        "{loaded}"
    );
    let opened = logged(&engine, "transport_loaded", 1).await;
    assert_eq!(opened["decoder"], "camera_raw", "{opened}");
    seek(&mut client, 2).await;
    seek(&mut client, 3).await;
}

/// The stabilizer of a clip of all of `m1` of `frames` frames on a timeline of `width` ×
/// `height` measured to its end: the end that it was told.
async fn stabilized(client: &mut Client, frames: i64, width: u32, height: u32) -> Value {
    let scale = project(client).await["project"]["media"][0]["facts"]["duration"]["scale"]
        .as_i64()
        .unwrap();
    let mut whole = clip("$clip", "m1", 0, frames);
    whole["source"]["in"] = json!({"ticks": 0, "scale": scale});
    let names = timeline(client, width, height, vec![whole]).await;
    let controls = json!({"method": "translation", "camera_lock": true, "zoom": false,
        "cropping_ratio": 0.5, "smooth": 0.25, "strength": 1.0});
    client
        .apply(
            json!([{"op": "set_stabilize", "timeline": names["$timeline"],
            "clip": names["$clip"], "value": controls}]),
        )
        .await;
    let revision = project(client).await["revision"].clone();
    client.take_notifications();
    let started = client
        .result(
            "track.stabilize",
            Some(
                json!({"timeline": names["$timeline"], "clip": names["$clip"],
                "revision": revision}),
            ),
        )
        .await;
    let job = started["job"].clone();
    let deadline = Instant::now() + WAIT * 4;
    let mut seen = client.take_notifications();
    loop {
        if let Some(end) = seen
            .iter()
            .find(|m| m["method"] == "track.state" && m["params"]["job"] == job)
        {
            return end["params"].clone();
        }
        assert!(Instant::now() < deadline, "no end of {job}");
        seen.push(client.message().await);
    }
}

#[tokio::test]
async fn the_stabilizer_measures_every_frame_of_camera_raw_of_a_plugin_and_of_cinema_dng() {
    // Of a plugin.
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path());
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path(), &[]).await;
    let mut client = engine.client("agent").await;
    fake_media(&mut client, dir.path()).await;
    let end = stabilized(&mut client, 20, 128, 72).await;
    assert_eq!(end["phase"], "done", "{end}");
    assert_eq!(end["frames"], 20, "{end}");
    assert_eq!(end["analysed"], json!([0, 19]), "{end}");
    drop(client);
    drop(engine);

    // Of CinemaDNG.
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path(), &[]).await;
    let mut client = engine.client("agent").await;
    dng_media(&mut client, dir.path(), 6).await;
    let end = stabilized(&mut client, 6, 32, 24).await;
    assert_eq!(end["phase"], "done", "{end}");
    assert_eq!(end["frames"], 6, "{end}");
}

#[tokio::test]
async fn a_thumbnail_of_camera_raw_of_a_plugin_is_developed_through_it() {
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path());
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path(), &["--headless"]).await;
    let mut client = engine.client("agent").await;
    fake_media(&mut client, dir.path()).await;
    let thumbnail = client
        .result(
            "media.thumbnail",
            Some(json!({"media": "m1", "frame": 3, "height": 36})),
        )
        .await;
    assert_eq!(
        (&thumbnail["width"], &thumbnail["height"]),
        (&json!(64), &json!(36)),
        "{thumbnail}"
    );
}

#[tokio::test]
async fn a_wipe_takes_a_dng_for_its_still_developed_as_its_file_says() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let plugins = tempfile::tempdir().unwrap();
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path(), &["--test-hooks"]).await;
    let mut client = engine.client("desktop").await;
    let mut red = clip("$red", "unused", 0, 10);
    red["source"] = json!({"kind": "color", "color": "#ff0000ff"});
    let names = timeline(&mut client, 64, 36, vec![red]).await;
    client
        .result(
            "transport.load",
            Some(json!({"monitor": "timeline", "timeline": names["$timeline"]})),
        )
        .await;
    let still = dir.path().join("IMG_0001.dng");
    std::fs::write(&still, Dng::plain(40, 30).bytes()).unwrap();
    let path = still.to_str().unwrap();
    let wiped = client
        .result(
            "viewer.wipe",
            Some(json!({"style": "box", "position": 0,
                "reference": {"kind": "still", "path": path}})),
        )
        .await;
    assert_eq!(wiped["mode"], "wipe", "{wiped}");
    // All of the picture is the still: none of it is the red of the frame.
    let shown = client
        .result(
            "transport.frame_digest",
            Some(json!({"monitor": "timeline"})),
        )
        .await;
    for pixel in shown["pixels"].as_array().unwrap() {
        assert_ne!(*pixel, json!([255, 0, 0, 255]), "{shown}");
    }
}
