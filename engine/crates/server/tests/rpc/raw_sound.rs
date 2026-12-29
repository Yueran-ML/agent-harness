//! The sound of camera raw through the real engine and the fake plugin of the tests (plan R8):
//! media of a plugin is taken in with its sound, whose waveform and export are the tone that the
//! plugin reads, and whose mix plays; a plugin that reads no sound is still used for pictures,
//! and its sound is silent and told of with why; and a plugin that dies as its sound is read
//! is told of, and the engine goes on.
//!
//! The bounds of this file, each a guess until it is first run:
//!
//! | what | bound |
//! |---|---|
//! | a sample exported, against the tone of the plugin (a clip at 0 dB, its track at 0 dB) | 1e-5 |
//! | the peak level of the tone of 0.5 that the meters read as it plays, in dB | 0.1 |

use std::path::Path;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use clavilux_model::{Clip, Time, Timeline, Track, TrackAudio, TrackKind};
use serde_json::{json, Value};

use super::{project_dir, start_in, Client, Engine, Started, Stderr};

/// A sample exported, against the tone of the plugin.
const EXPORTED: f32 = 1e-5;
/// The peak level that the meters read as it plays, in dB.
const METERED: f64 = 0.1;
/// Samples a second of the sound of the fake plugin, and of the timelines.
const RATE: u32 = 48_000;

/// An engine with `args`, whose plugins are those of the folder `plugins`.
async fn engine_with(dir: &Path, plugins: &Path, args: &[&str]) -> Engine {
    match start_in(
        dir,
        args,
        Stderr::Read,
        &[("CLAVILUX_PLUGINS", plugins.as_os_str())],
    )
    .await
    {
        Started::Listening(engine) => *engine,
        Started::Ended { code, stderr } => panic!("the engine ended with {code}: {stderr}"),
    }
}

/// Install the fake plugin in a folder of plugins, as `fake-raw`, started with `args`.
fn install(plugins: &Path, args: &[&str]) {
    let dir = plugins.join("fake-raw");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_clavilux-fake-plugin"),
        dir.join("fake-raw.exe"),
    )
    .unwrap();
    let manifest = json!({
        "manifest": 1, "id": "fake-raw", "name": "Fake RAW", "version": "0.1.0",
        "executable": "fake-raw.exe", "args": args, "protocol": 1, "vendor": "Clavilux",
        "formats": [{"id": "fraw", "name": "Fake RAW", "extensions": ["fraw"]}],
    });
    std::fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
}

/// The sample `at` of channel `channel` of the sound of every clip of the fake plugin: a sine
/// of 440 Hz times the number of the channel from 1, at half scale (`fake-plugin/fake.rs`).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "as the fake plugin makes it"
)]
fn tone(at: i64, channel: u16) -> f32 {
    let turns = 440.0 * f64::from(channel + 1) * at as f64 / f64::from(RATE);
    ((turns * std::f64::consts::TAU).sin() * 0.5) as f32
}

/// The peaks of a waveform of the first `frames` samples of the tone in two channels: for each
/// bin of 480 samples, the least and the most of each channel, as signed bytes.
fn peaks(frames: i64) -> Vec<u8> {
    let mut peaks = Vec::new();
    for bin in (0..frames).step_by(480) {
        for channel in 0..2 {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "rounded to the range of a signed byte"
            )]
            let quantized: Vec<i8> = (bin..(bin + 480).min(frames))
                .map(|at| (tone(at, channel).clamp(-1.0, 1.0) * 127.0).round() as i8)
                .collect();
            peaks.push(quantized.iter().min().unwrap().cast_unsigned());
            peaks.push(quantized.iter().max().unwrap().cast_unsigned());
        }
    }
    peaks
}

/// The answer to `media.waveform` once its job has ended, its result or its error.
async fn waveform(client: &mut Client, params: Value) -> Value {
    let answer = client.call("media.waveform", Some(params.clone())).await;
    if answer["result"]["pending"] != true {
        return answer;
    }
    let ready = |note: &Value| {
        note["method"] == "media.waveform" && note["params"]["media"] == params["media"]
    };
    if !client.take_notifications().iter().any(ready) {
        tokio::time::timeout(Duration::from_secs(60), async {
            while !ready(&client.message().await) {}
        })
        .await
        .expect("the waveform is made");
    }
    client.call("media.waveform", Some(params)).await
}

/// A stereo track of sound `id`, its clips `clips`.
fn track(id: &str, clips: Vec<Clip>) -> Track {
    Track {
        color: None,
        id: id.into(),
        kind: TrackKind::Audio,
        name: id.into(),
        enabled: true,
        locked: false,
        clips: clavilux_model::shared::shared(clips),
        transitions: vec![],
        language: String::new(),
        cues: vec![],
        audio: TrackAudio::default(),
        caption_style: None,
        category: None,
    }
}

/// The timeline `id` at 25 frames a second of `tracks`, out to B1.
fn timeline(id: &str, tracks: Vec<Track>) -> Timeline {
    Timeline {
        id: id.into(),
        name: id.into(),
        rate: clavilux_model::Rate { num: 25, den: 1 },
        width: 64,
        height: 36,
        sample_rate: RATE,
        tracks: clavilux_model::shared::shared(tracks),
        grade: clavilux_model::Grade::default(),
        buses: vec![clavilux_model::Bus::first()],
        vcas: vec![],
        track_groups: vec![],
        audio: clavilux_model::TimelineAudio::default(),
        start_timecode: clavilux_model::Timecode::ZERO,
        markers: vec![],
        multicam: None,
    }
}

/// Take in a clip of the fake plugin that its file says as `said` does, as `m1`, and put
/// `frames` frames of it from its start on the track A1 of the timeline `tl`, as `c1`.
async fn on_a_timeline(client: &mut Client, dir: &Path, said: &Value, frames: i64) {
    let clip = dir.join("A001_C003.fraw");
    std::fs::write(&clip, said.to_string()).unwrap();
    let added = client
        .result("media.import", Some(json!({"paths": [clip]})))
        .await;
    assert_eq!(added["added"], json!(["m1"]));
    // A clip of media counts its place in the scale of the media's duration, which the plugin
    // says.
    let project = client.result("project.get", None).await;
    let scale = project["project"]["media"][0]["facts"]["duration"]["scale"]
        .as_u64()
        .and_then(|scale| u32::try_from(scale).ok())
        .unwrap();
    let from = Time { ticks: 0, scale };
    let a1 = track("A1", vec![Clip::of_media("c1", "m1", from, 0, frames)]);
    client
        .apply(json!([{"op": "add_timeline", "timeline": timeline("tl", vec![a1])}]))
        .await;
}

/// Export the timeline `tl` as sound alone, in floats, to `file`: what the job ended with.
async fn exported(client: &mut Client, file: &Path) -> Value {
    let job = client
        .result(
            "render.start",
            Some(json!({"timeline": "tl", "path": file, "video": null,
                "audio": {"codec": "pcm_f32le"}})),
        )
        .await["job"]
        .clone();
    super::sound::ended(client, "render.progress", &job).await.0
}

/// The state of the media `m1` in `raw.status`.
async fn status(client: &mut Client) -> Value {
    client.result("raw.status", None).await["media"][0].clone()
}

#[tokio::test]
async fn the_sound_of_camera_raw_is_taken_in_drawn_and_exported_as_its_plugin_reads_it() {
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path(), &[]);
    let dir = project_dir();
    let engine = engine_with(
        dir.path(),
        plugins.path(),
        &["--headless", "--no-proxies", "--sound", "null"],
    )
    .await;
    let mut client = engine.client("agent").await;
    // Two seconds of stereo: 48 frames at 24 a second.
    on_a_timeline(
        &mut client,
        dir.path(),
        &json!({"frames": 48, "num": 24}),
        25,
    )
    .await;
    // Its sound is in its facts as that of any media, one stream, so that its clips of sound
    // are made as those of any media are.
    let project = super::project(&mut client).await;
    let audio = &project["project"]["media"][0]["facts"]["audio"];
    assert_eq!(
        (&audio["rate"], &audio["channels"], &audio["codec"]),
        (&json!(48000), &json!(2), &json!("pcm_s24le")),
        "{audio}"
    );
    assert_eq!(
        audio["streams"].as_array().map(Vec::len),
        Some(1),
        "{audio}"
    );
    assert_eq!(
        (
            &audio["streams"][0]["index"],
            &audio["streams"][0]["channels"]
        ),
        (&json!(0), &json!(2))
    );

    // Its waveform is that of the tone that the plugin reads.
    let drawn = waveform(&mut client, json!({"media": "m1"})).await;
    let drawn = &drawn["result"];
    assert_eq!(drawn["channels"], 2, "{drawn}");
    assert_eq!(
        STANDARD.decode(drawn["peaks"].as_str().unwrap()).unwrap(),
        peaks(96_000)
    );

    // Exported, a second of it is that tone, sample for sample.
    let file = dir.path().join("sound-out.wav");
    let rendered = exported(&mut client, &file).await;
    assert_eq!(rendered["state"], "done", "{rendered}");
    let mut decoder = clavilux_media::AudioDecoder::open(&file, None).unwrap();
    let mut written = Vec::new();
    while let Some(run) = decoder.next().unwrap() {
        written.extend(run.data);
    }
    assert!(written.len() >= 48_000 * 2, "{} samples", written.len());
    for (at, pair) in written.as_chunks::<2>().0.iter().take(48_000).enumerate() {
        let at = i64::try_from(at).unwrap();
        for channel in 0..2_u16 {
            let (got, want) = (pair[usize::from(channel)], tone(at, channel));
            assert!(
                (got - want).abs() <= EXPORTED,
                "sample {at} of channel {channel}: {got} is not {want}"
            );
        }
    }
    // Read, it is not told of as silent.
    assert_eq!(status(&mut client).await.get("sound"), None);
}

#[tokio::test]
async fn the_sound_of_camera_raw_is_heard_in_the_mix_of_its_timeline_as_it_plays() {
    if !crate::plays_in_real_time(
        "the_sound_of_camera_raw_is_heard_in_the_mix_of_its_timeline_as_it_plays",
    ) {
        return;
    }
    if clavilux_compose::gpu_for_tests().is_none() {
        assert_ne!(
            std::env::var("CLAVILUX_REQUIRE_GPU").as_deref(),
            Ok("1"),
            "CLAVILUX_REQUIRE_GPU=1 and no graphics card"
        );
        return;
    }
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path(), &[]);
    let dir = project_dir();
    let engine = engine_with(
        dir.path(),
        plugins.path(),
        &["--no-proxies", "--sound", "null"],
    )
    .await;
    let mut client = engine.client("desktop").await;
    // Twelve seconds, of which ten are on the timeline.
    on_a_timeline(
        &mut client,
        dir.path(),
        &json!({"frames": 288, "num": 24}),
        250,
    )
    .await;
    client
        .result(
            "transport.load",
            Some(json!({"monitor": "timeline", "timeline": "tl"})),
        )
        .await;
    client
        .result(
            "transport.play",
            Some(json!({"monitor": "timeline", "speed": 1})),
        )
        .await;
    let started = std::time::Instant::now();
    let meters = loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let meters = client
            .result("audio.meters", Some(json!({"timeline": "tl"})))
            .await;
        if meters["loudness"]["seconds"].as_f64().unwrap_or(0.0) >= 2.0 {
            break meters;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{meters}");
    };
    // A sine at half scale on each side: -6.02 dBFS before the fader of A1.
    let strips = meters["strips"].as_array().unwrap();
    assert_eq!(strips[0]["owner"], json!({"track": "A1"}));
    let sides = strips[0]["pre"].as_array().unwrap();
    assert_eq!(sides.len(), 2, "{meters}");
    for (side, level) in sides.iter().enumerate() {
        let bar = level["bar"].as_f64().unwrap();
        assert!(
            (bar + 6.02).abs() <= METERED,
            "side {side}: {bar} dB, {meters}"
        );
    }
    assert_eq!(meters["lost"], 0);
    client
        .result("transport.pause", Some(json!({"monitor": "timeline"})))
        .await;
    assert_eq!(status(&mut client).await.get("sound"), None);
}

#[tokio::test]
async fn a_plugin_that_reads_no_sound_is_used_for_pictures_and_its_sound_is_silent_and_told_why() {
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path(), &["--no-audio"]);
    let dir = project_dir();
    let engine = engine_with(
        dir.path(),
        plugins.path(),
        &["--headless", "--no-proxies", "--sound", "null"],
    )
    .await;
    let mut client = engine.client("agent").await;
    on_a_timeline(
        &mut client,
        dir.path(),
        &json!({"frames": 48, "num": 24}),
        25,
    )
    .await;
    // The file holds sound, as the plugin says of it; and its pictures are the plugin's.
    let project = super::project(&mut client).await;
    assert_eq!(
        project["project"]["media"][0]["facts"]["audio"]["channels"],
        2
    );
    let got = client.result("raw.get", Some(json!({"media": "m1"}))).await;
    assert_eq!(got["state"]["state"], "available", "{got}");
    assert_eq!(got["said"]["frames"], 48);
    assert_eq!(status(&mut client).await.get("sound"), None, "not read yet");

    // Its waveform is refused with why, and so is it told of.
    let why = "the plugin of the clip reads no sound";
    let drawn = waveform(&mut client, json!({"media": "m1"})).await;
    assert_eq!(drawn["error"]["data"]["reason"], "unsupported", "{drawn}");
    assert_eq!(drawn["error"]["data"]["message"], why);
    assert_eq!(
        status(&mut client).await["sound"],
        json!({"state": "silent", "reason": "unsupported", "plugin": null, "message": why})
    );
    // An export of the clip, which is heard, is no silence in its place: it fails, saying why.
    let rendered = exported(&mut client, &dir.path().join("out.wav")).await;
    assert_eq!(rendered["state"], "failed", "{rendered}");
    assert!(
        rendered["message"]
            .as_str()
            .unwrap_or_default()
            .contains(why),
        "{rendered}"
    );
}

#[tokio::test]
async fn a_plugin_that_dies_as_its_sound_is_read_is_told_of_and_the_engine_goes_on() {
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path(), &["--crash-at-sample", "24000"]);
    let dir = project_dir();
    let engine = engine_with(
        dir.path(),
        plugins.path(),
        &["--headless", "--no-proxies", "--sound", "null"],
    )
    .await;
    let mut client = engine.client("agent").await;
    on_a_timeline(
        &mut client,
        dir.path(),
        &json!({"frames": 48, "num": 24}),
        25,
    )
    .await;
    // Its waveform reads its sound up to where the plugin dies, and is refused there.
    let drawn = waveform(&mut client, json!({"media": "m1"})).await;
    assert_eq!(drawn["error"]["data"]["reason"], "plugin", "{drawn}");
    let sound = status(&mut client).await["sound"].clone();
    assert_eq!(
        (&sound["state"], &sound["reason"], &sound["plugin"]),
        (&json!("silent"), &json!("plugin"), &json!("fake-raw")),
        "{sound}"
    );
    assert!(
        sound["message"]
            .as_str()
            .unwrap_or_default()
            .starts_with("the plugin fake-raw failed"),
        "{sound}"
    );
    // The crashed plugin backs off before restarting. Wait for the source to pass
    // inspection so that the export exercises a crash during reading, not a refusal
    // before the job starts.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let paths = json!({"paths": [dir.path().join("A001_C003.fraw")]});
    loop {
        let probe = client.call("media.inspect", Some(paths.clone())).await;
        if probe["result"]["media"][0]["facts"]["audio"].is_object() {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{probe}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // An export ends, as failed, naming the plugin; and the engine answers on.
    let rendered = exported(&mut client, &dir.path().join("out.wav")).await;
    assert_eq!(rendered["state"], "failed", "{rendered}");
    assert!(
        rendered["message"]
            .as_str()
            .unwrap_or_default()
            .contains("fake-raw"),
        "{rendered}"
    );
    assert_eq!(status(&mut client).await["id"], "m1");
}

#[tokio::test]
async fn a_plugin_that_dies_as_its_sound_plays_leaves_it_silent_and_told_of_and_the_timeline_plays_on(
) {
    if clavilux_compose::gpu_for_tests().is_none() {
        assert_ne!(
            std::env::var("CLAVILUX_REQUIRE_GPU").as_deref(),
            Ok("1"),
            "CLAVILUX_REQUIRE_GPU=1 and no graphics card"
        );
        return;
    }
    let plugins = tempfile::tempdir().unwrap();
    // It dies whenever samples of its sound are asked for, each time that it is started again.
    install(plugins.path(), &["--crash-at-sample", "-1"]);
    let dir = project_dir();
    let engine = engine_with(
        dir.path(),
        plugins.path(),
        &["--no-proxies", "--sound", "null"],
    )
    .await;
    let mut client = engine.client("desktop").await;
    on_a_timeline(
        &mut client,
        dir.path(),
        &json!({"frames": 288, "num": 24}),
        250,
    )
    .await;
    client
        .result(
            "transport.load",
            Some(json!({"monitor": "timeline", "timeline": "tl"})),
        )
        .await;
    client
        .result(
            "transport.play",
            Some(json!({"monitor": "timeline", "speed": 1})),
        )
        .await;
    // It plays on, in silence, and the engine answers as it does.
    let started = std::time::Instant::now();
    let meters = loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let meters = client
            .result("audio.meters", Some(json!({"timeline": "tl"})))
            .await;
        if meters["loudness"]["seconds"].as_f64().unwrap_or(0.0) >= 1.0 {
            break meters;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{meters}");
    };
    assert_eq!(meters["playing"], true, "{meters}");
    let sound = status(&mut client).await["sound"].clone();
    assert_eq!(
        (&sound["state"], &sound["reason"], &sound["plugin"]),
        (&json!("silent"), &json!("plugin"), &json!("fake-raw")),
        "{sound}"
    );
    // The clip that is silent is logged once.
    assert!(
        engine.stderr().contains("sound_failed"),
        "{}",
        engine.stderr()
    );
    client
        .result("transport.pause", Some(json!({"monitor": "timeline"})))
        .await;
}
