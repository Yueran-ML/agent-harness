//! A multicam clip made of media through the real engine connection (`multicam.create`): laid
//! by timecode in one step to undo, with the media that could not be laid told; by sound as a
//! job that tells how far it is, reads what it kept of the files again, and makes nothing once
//! cancelled. A multicam clip cut into a timeline and cut to another angle is exported as the
//! timeline monitor shows it.
use std::sync::Arc;

use columbina_compose::{Compositor, Target};
use columbina_media::{Converter, Hardware, VideoDecoder};
use columbina_model::shared::shared;
use columbina_model::{Project, Timecode};
use serde_json::{json, Value};

use super::{
    clip, engine, phase4_export, project, project_dir, support, transport_engine_with, Client,
};

#[tokio::test]
async fn a_multicam_clip_is_made_by_timecode_in_one_step_and_media_without_one_is_told() {
    let dir = project_dir();
    let mut sample = Project::sample();
    sample.media[0].facts.timecode = Some(Timecode {
        frame: 90_050,
        drop_frame: false,
    });
    let mut second = sample.media[0].clone();
    second.id = "m50".into();
    second.path = "C:/media/second.mp4".into();
    second.name = "second.mp4".into();
    second.facts.timecode = Some(Timecode {
        frame: 90_000,
        drop_frame: false,
    });
    let mut third = second.clone();
    third.id = "m51".into();
    third.path = "C:/media/third.mp4".into();
    third.name = "third.mp4".into();
    third.facts.timecode = None;
    sample.media.extend([second, third]);
    sample.next_id = 60;
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    let made = client
        .result(
            "multicam.create",
            Some(json!({
                "revision": before["revision"],
                "media": ["m1", "m50", "m51"],
                "sync": "timecode",
                "name": "Interview",
                "angle_names": "name",
            })),
        )
        .await;
    assert_eq!(
        made["unsynced"],
        json!([{"media": "m51", "reason": "no_timecode"}])
    );
    let id = made["timeline"].as_str().unwrap().to_owned();
    let after = project(&mut client).await;
    let timelines = after["project"]["timelines"].as_array().unwrap();
    let container = timelines.iter().find(|t| t["id"] == id.as_str()).unwrap();
    assert_eq!(container["name"], "Interview");
    let names: Vec<&str> = container["multicam"]["angles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|angle| angle["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, [sample.media[0].name.as_str(), "second.mp4"]);
    // `m50` is the earliest: the multicam clip starts at its timecode, and `m1` two seconds in.
    assert_eq!(container["start_timecode"]["frame"], 90_000);
    let starts: Vec<(String, i64)> = container["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|track| track["kind"] == "video")
        .map(|track| {
            let clip = &track["clips"][0];
            let media = clip["source"]["media"].as_str().unwrap().to_owned();
            (media, clip["start"].as_i64().unwrap())
        })
        .collect();
    assert_eq!(starts, [("m1".to_owned(), 50), ("m50".to_owned(), 0)]);
    client.result("history.undo", None).await;
    let undone = project(&mut client).await;
    assert_eq!(
        undone["project"]["timelines"],
        before["project"]["timelines"]
    );
}

#[tokio::test]
async fn a_multicam_clip_of_media_that_none_can_be_laid_is_refused_and_nothing_changes() {
    let dir = project_dir();
    let sample = Project::sample();
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    let refused = client
        .error(
            "multicam.create",
            Some(json!({"media": ["m1"], "sync": "in"})),
        )
        .await;
    assert_eq!(refused["data"]["reason"], "unsynced");
    let missing = client
        .error(
            "multicam.create",
            Some(json!({"media": ["m9"], "sync": "timecode"})),
        )
        .await;
    assert_eq!(missing["data"]["reason"], "missing");
    let after = project(&mut client).await;
    assert_eq!(after["project"], before["project"]);
}

/// A sound of `seconds` seconds at 48 kHz that rises sharply here and there, as speech does:
/// bursts of a tone, each of its own length, between silences.
fn bursts(seconds: u32) -> Vec<f64> {
    let rate = 48_000_u32;
    let mut sound = vec![0.0; (seconds * rate) as usize];
    let mut at = rate / 10;
    let mut k: u32 = 1;
    while (at as usize) < sound.len() {
        let long = rate / 20 + (k * 7919) % (rate / 5);
        let pitch = f64::from(300 + k % 7 * 90);
        for (n, sample) in sound
            .iter_mut()
            .skip(at as usize)
            .take(long as usize)
            .enumerate()
        {
            let phase = f64::from(u32::try_from(n).unwrap()) * pitch / f64::from(rate);
            *sample = 0.5 * (phase * std::f64::consts::TAU).sin();
        }
        at += long + rate / 10 + (k * 104_729) % (rate / 3);
        k += 1;
    }
    sound
}

/// The sample's media `m1` as `id`, of sound alone, of `seconds` seconds in the file `path`.
fn recording(id: &str, path: &std::path::Path, seconds: i64) -> columbina_model::Media {
    let mut media = columbina_model::Media::clone(&Project::sample().media[0]);
    id.clone_into(&mut media.id);
    media.path = path.to_string_lossy().into_owned();
    media.name = format!("{id}.wav");
    media.facts.video = None;
    media.facts.timecode = None;
    media.facts.duration = columbina_model::Time {
        ticks: seconds * 48_000,
        scale: 48_000,
    };
    media
}

#[tokio::test]
async fn a_multicam_clip_by_sound_is_a_job_that_tells_how_far_it_is_and_reads_the_cache_again() {
    let dir = project_dir();
    // The second recording starts 3 s and 240 samples into the first; both last 20 s.
    let later = 3 * 48_000 + 240;
    let (first, second) = (dir.path().join("a.wav"), dir.path().join("b.wav"));
    let sound = bursts(24);
    super::sound::wav(&first, 1, 20 * 48_000, |n, _| sound[n as usize]);
    super::sound::wav(&second, 1, 20 * 48_000, |n, _| sound[(n + later) as usize]);
    let mut sample = Project::sample();
    // Beside the media of the sample, which its clips name.
    sample.media.extend(shared(vec![
        recording("m50", &first, 20),
        recording("m51", &second, 20),
    ]));
    sample.next_id = 60;
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let asked = json!({"media": ["m50", "m51"], "sync": "sound", "name": "By sound"});
    let started = client.result("multicam.create", Some(asked.clone())).await;
    let job = started["job"].clone();
    assert!(job.as_str().unwrap().starts_with("sync-"), "{started}");
    let (done, running) = super::sound::ended(&mut client, "sync.analysis", &job).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["method"], "multicam.create");
    assert_ne!(running, [] as [serde_json::Value; 0]);
    let last = running.last().unwrap();
    assert_eq!(
        (last["files"].as_u64(), last["pairs"].as_u64()),
        (Some(2), Some(1))
    );
    assert_eq!(done["unsynced"], json!([]));
    let offsets: Vec<(String, i64)> = done["alignments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            let offset = &one["offset"];
            let ticks = offset["ticks"].as_i64().unwrap();
            let scale = offset["scale"].as_i64().unwrap();
            (
                one["media"].as_str().unwrap().to_owned(),
                ticks * 48_000 / scale,
            )
        })
        .collect();
    // Bound (a guess until run): within a sample of 8 kHz, 6 samples of 48 kHz.
    assert_eq!(offsets[0], ("m50".to_owned(), 0));
    let off = offsets[1].1 - i64::from(later);
    assert_eq!(offsets[1].0, "m51");
    assert!(off.abs() <= 6, "{offsets:?}");
    let cached = dir.path().join("cache").join("sync");
    assert_eq!(std::fs::read_dir(&cached).unwrap().count(), 2);
    // The files are silence now: the second sync lays them by what was kept of them, and
    // makes a second multicam clip.
    super::sound::wav(&first, 1, 20 * 48_000, |_, _| 0.0);
    super::sound::wav(&second, 1, 20 * 48_000, |_, _| 0.0);
    let again = client.result("multicam.create", Some(asked)).await;
    let (redone, _) = super::sound::ended(&mut client, "sync.analysis", &again["job"]).await;
    assert_eq!(redone["state"], "done", "{redone}");
    assert_eq!(redone["unsynced"], json!([]));
}

#[tokio::test]
async fn a_sync_by_sound_that_is_cancelled_makes_nothing() {
    let dir = project_dir();
    let mut media = Vec::new();
    // Four recordings of half a minute: long enough, it is hoped, to be cancelled while they
    // are read.
    let sound = bursts(34);
    for (n, id) in ["m50", "m51", "m52", "m53"].into_iter().enumerate() {
        let path = dir.path().join(format!("{id}.wav"));
        let skip = u32::try_from(n).unwrap() * 48_000;
        super::sound::wav(&path, 1, 30 * 48_000, |at, _| sound[(at + skip) as usize]);
        media.push(recording(id, &path, 30));
    }
    let mut sample = Project::sample();
    // Beside the media of the sample, which its clips name.
    sample.media.extend(shared(media));
    sample.next_id = 60;
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    let asked = json!({"media": ["m50", "m51", "m52", "m53"], "sync": "sound"});
    let started = client.result("multicam.create", Some(asked)).await;
    let job = started["job"].clone();
    let cancelled = client.call("sync.cancel", Some(json!({"job": job}))).await;
    let (ended, _) = super::sound::ended(&mut client, "sync.analysis", &job).await;
    // A job that ended before the cancel came is no longer there to cancel; one that was
    // cancelled ends so, and nothing is made.
    if cancelled.get("error").is_none() {
        assert_eq!(ended["state"], "cancelled", "{ended}");
        let after = project(&mut client).await;
        assert_eq!(
            after["project"]["timelines"],
            before["project"]["timelines"]
        );
    } else {
        assert_eq!(cancelled["error"]["data"]["reason"], "missing");
    }
    let missing = client
        .error("sync.cancel", Some(json!({"job": "sync-999"})))
        .await;
    assert_eq!(missing["data"]["reason"], "missing");
}

#[tokio::test]
async fn a_recording_is_synced_with_its_picture_by_timecode_in_one_step_and_one_without_is_told() {
    let dir = synced_project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    let synced = client
        .result(
            "media.auto_sync_audio",
            Some(json!({
                "revision": before["revision"],
                "media": ["m1", "m50", "m51"],
                "by": "timecode",
                "audio": "replace",
            })),
        )
        .await;
    assert_eq!(synced["unsynced"], json!([]));
    let made = synced["synced"].as_array().unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(
        (made[0]["media"].as_str(), made[0]["audio"].as_str()),
        (Some("m1"), Some("m50"))
    );
    let id = made[0]["timeline"].as_str().unwrap().to_owned();
    let after = project(&mut client).await;
    let timelines = after["project"]["timelines"].as_array().unwrap();
    let container = timelines.iter().find(|t| t["id"] == id.as_str()).unwrap();
    assert_eq!(container["multicam"]["angles"].as_array().unwrap().len(), 1);
    // The recording started 5 s before the picture: it starts with it, 5 s into itself.
    let recorded = &container["tracks"][1]["clips"][0];
    assert_eq!(recorded["start"], 0);
    assert_eq!(recorded["source"]["media"], "m50");
    client.result("history.undo", None).await;
    let undone = project(&mut client).await;
    assert_eq!(
        undone["project"]["timelines"],
        before["project"]["timelines"]
    );
    // A recording alone has nothing to be synced with.
    let refused = client
        .error(
            "media.auto_sync_audio",
            Some(json!({"media": ["m50", "m51"], "by": "timecode"})),
        )
        .await;
    assert_eq!(refused["data"]["reason"], "media");
}

/// A project of the sample's media `m1` at 01:00:00:00 and two recordings: `m50` from 5 s
/// before it, by its time reference, and `m51` without one.
fn synced_project_dir() -> tempfile::TempDir {
    let dir = project_dir();
    let mut sample = Project::sample();
    sample.media[0].facts.timecode = Some(Timecode {
        frame: 90_000,
        drop_frame: false,
    });
    let mut first = recording("m50", &dir.path().join("a.wav"), 600);
    first.facts.time_reference = Some(columbina_model::Time {
        ticks: (3600 - 5) * 48_000,
        scale: 48_000,
    });
    let second = recording("m51", &dir.path().join("b.wav"), 600);
    sample.media.extend(shared([first, second]));
    sample.next_id = 60;
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    dir
}

/// A multicam clip cut into a timeline and cut to its second angle halfway (`cut_angle`, as a
/// click on the Multicam Viewer does) is exported as the timeline monitor shows it. Its two
/// angles are tracks of the same media from pictures 0 and 30, whose every picture carries its
/// number at its top left, so a frame of the wrong angle is beyond the loss of the codec: once
/// the second part is switched back to the first angle, the monitor no longer shows what the
/// film holds there.
#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "a multicam clip made and cut, shown, exported and compared frame by frame"
)]
async fn a_multicam_clip_cut_to_another_angle_is_exported_as_the_timeline_monitor_shows_it() {
    /// Of the first angle: 5, 17 and 29, the last before the cut. Of the second: 30, the first,
    /// 31, 44 and 59, the last.
    const FRAMES: [i64; 7] = [5, 17, 29, 30, 31, 44, 59];
    let Some(gpu) = columbina_compose::gpu_for_tests() else {
        return;
    };
    let Some((codec, leaf, tolerance)) = phase4_export::codec("multicam") else {
        return;
    };
    let dir = project_dir();
    let output = project_dir();
    let Some((_engine, mut client)) = transport_engine_with(
        dir.path(),
        &[support::Sample::Fhd],
        &["--sound", "null", "--test-hooks"],
    )
    .await
    else {
        return;
    };
    let scale = project(&mut client).await["project"]["media"][0]["facts"]["duration"]["scale"]
        .as_i64()
        .unwrap();
    let from = |id: &str, picture: i64| {
        let mut made = clip(id, "m1", 0, 60);
        made["source"]["in"] = json!({"ticks": picture * scale / 25, "scale": scale});
        made
    };
    let track = |id: &str, clips: Vec<Value>| {
        json!({"id": id, "kind": "video", "name": id, "enabled": true, "locked": false,
            "clips": clips, "transitions": []})
    };
    let timeline = |id: &str, name: &str, tracks: Vec<Value>| {
        json!({"id": id, "name": name, "width": 320, "height": 180,
            "rate": {"num": 25, "den": 1}, "sample_rate": 48000, "tracks": tracks})
    };
    let mut container = timeline(
        "mc",
        "Multicam",
        vec![
            track("mcv0", vec![from("$a", 0)]),
            track("mcv1", vec![from("$b", 30)]),
        ],
    );
    container["multicam"] = json!({"angles": [{"name": "Cam A", "video": "mcv0"},
        {"name": "Cam B", "video": "mcv1"}], "sync": "timecode", "bin": null});
    // A clip of a track of another timeline counts its `in` in ticks of 1/1024 of a frame of it.
    let mut cut = clip("$cut", "unused", 0, 60);
    cut["source"] = json!({"kind": "nested", "timeline": "mc", "track": "mcv0",
        "in": {"ticks": 0, "scale": 25 * 1024}});
    let names = client
        .apply(json!([
            {"op": "add_timeline", "timeline": container},
            {"op": "add_timeline", "timeline": timeline("$t", "Edit", vec![track("$e1", vec![cut])])},
        ]))
        .await["names"]
        .clone();
    let edit = names["$t"].clone();
    client
        .apply(
            json!([{"edit": "cut_angle", "timeline": edit, "clips": [names["$cut"]],
            "at": 30, "angle": 1}]),
        )
        .await;
    let made = project(&mut client).await;
    let clips = made["project"]["timelines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|each| each["id"] == edit)
        .unwrap()["tracks"][0]["clips"]
        .clone();
    assert_eq!(clips[1]["start"], 30, "{clips}");
    assert_eq!(clips[1]["source"]["track"], "mcv1", "{clips}");
    let second = clips[1]["id"].clone();
    client
        .result(
            "transport.load",
            Some(json!({"monitor": "timeline", "timeline": edit})),
        )
        .await;
    let gallery = dir.path().join("gallery");
    let mut monitor = Vec::new();
    for frame in FRAMES {
        monitor.push(phase4_export::shown(&mut client, &gallery, frame).await);
    }

    let path = output.path().join(leaf);
    let done = phase4_export::rendered(
        &mut client,
        json!({"timeline": edit, "path": path, "codec": codec, "quality": "high"}),
    )
    .await;
    assert_eq!(done["state"], "done", "{done}");
    let mut decoder = VideoDecoder::open(&path, Hardware::Off).unwrap();
    let mut converter = Converter::new();
    let mut compose = Compositor::new(Arc::clone(&gpu));
    let target = Target::preview(&gpu, 320, 180).unwrap();
    let mut exported = Vec::new();
    for (frame, seen) in FRAMES.into_iter().zip(&monitor) {
        let picture = converter
            .native(&decoder.decoded_at(frame).unwrap())
            .unwrap();
        let film = phase4_export::Shown::of_film(picture, &mut compose, &target);
        let far = phase4_export::distance(seen, &film);
        eprintln!("frame {frame} of the {codec} film of the multicam clip: {far:?}");
        assert!(
            far.within(tolerance),
            "frame {frame} of the film is {far:?} from the monitor's, beyond {tolerance:?}"
        );
        exported.push(film);
    }

    // The second part switched back to the first angle: frame 44 shows picture 44, not 74.
    client
        .apply(
            json!([{"edit": "switch_angle", "timeline": edit, "clips": [second],
            "angle": 0}]),
        )
        .await;
    let wrong = phase4_export::shown(&mut client, &gallery, 44).await;
    let far = phase4_export::distance(&wrong, &exported[5]);
    eprintln!("frame 44 of the first angle against the film: {far:?}");
    assert!(
        !far.within(tolerance),
        "frame 44 of the first angle is within {tolerance:?} of the film of the second: {far:?}"
    );
}
