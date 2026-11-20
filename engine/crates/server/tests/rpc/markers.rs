//! What a project is exchanged with other editors by, over the protocol: the markers of a
//! timeline and of a clip, the timecode that a timeline starts at and a name of a clip's own,
//! set by transactions with names and taken back; and the timecode and the reel of a file,
//! read as it is taken in and given to media that was taken in before they were read.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use super::{clip, engine, media, project, project_dir, saved, support, Client};

/// A timeline of 25 frames a second with one track of picture, `$v`, that starts at one hour.
fn timeline(id: &str) -> Value {
    json!({
        "id": id, "name": "Cut", "rate": { "num": 25, "den": 1 }, "width": 1920, "height": 1080,
        "sample_rate": 48000,
        "tracks": [{ "id": "$v", "kind": "video", "name": "", "enabled": true, "locked": false,
                     "transitions": [], "clips": [] }],
        "start_timecode": { "frame": 90000 },
    })
}

/// The timeline `id` of the project, as `project.get` gives it.
async fn timeline_of(client: &mut Client, id: &str) -> Value {
    let project = project(client).await["project"].clone();
    project["timelines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|timeline| timeline["id"] == id)
        .unwrap_or_else(|| panic!("no timeline {id} in {project}"))
        .clone()
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
async fn markers_a_start_timecode_and_a_name_are_set_by_name_in_one_transaction_and_undone() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut agent = engine.client("agent").await;
    let mut desktop = engine.client("desktop").await;
    let applied = agent
        .apply(json!([
            { "op": "add_media", "media": media("$m", "a.mp4") },
            { "op": "add_timeline", "timeline": timeline("$t") },
            { "op": "insert_clip", "timeline": "$t", "track": "$v", "clip": clip("$c", "$m", 0, 50) },
            // A marker of the timeline and one of the clip, each named, and then named.
            { "op": "add_marker", "timeline": "$t",
              "marker": { "id": "$chapter", "at": 20, "color": "red", "name": "Chapter 1" } },
            { "op": "add_marker", "timeline": "$t", "clip": "$c", "marker": { "id": "$take", "at": 3072 } },
            { "op": "set_marker", "timeline": "$t", "id": "$chapter", "at": 10, "length": 25 },
            { "op": "set_marker", "timeline": "$t", "clip": "$c", "id": "$take", "note": "Smile" },
            { "op": "set_clip", "timeline": "$t", "id": "$c", "name": "Take 2" },
        ]))
        .await;
    let names = applied["names"].clone();
    let (timeline_id, clip_id) = (
        names["$t"].as_str().unwrap().to_owned(),
        names["$c"].as_str().unwrap().to_owned(),
    );
    let (chapter, take) = (names["$chapter"].clone(), names["$take"].clone());
    assert!(chapter.as_str().unwrap().starts_with('r'), "{names}");
    assert_ne!(chapter, take);
    // What was done names every thing by its id, and is told to the other client so.
    let done = applied["done"].as_array().unwrap();
    assert_eq!(
        done[3],
        json!({ "op": "add_marker", "timeline": timeline_id, "marker": {
            "id": chapter, "at": 20, "length": 0, "color": "red", "name": "Chapter 1", "note": "",
        } })
    );
    assert_eq!(
        done[6],
        json!({ "op": "set_marker", "timeline": timeline_id, "clip": clip_id, "id": take, "note": "Smile" })
    );
    let told = desktop.message().await;
    assert_eq!(told["method"], "project.changed");
    assert_eq!(told["params"]["done"], applied["done"]);

    let cut = timeline_of(&mut agent, &timeline_id).await;
    assert_eq!(
        cut["start_timecode"],
        json!({ "frame": 90000, "drop_frame": false })
    );
    assert_eq!(
        cut["markers"],
        json!([{ "id": chapter, "at": 10, "length": 25, "color": "red", "name": "Chapter 1", "note": "" }])
    );
    let placed = &cut["tracks"][0]["clips"][0];
    assert_eq!(placed["name"], "Take 2");
    assert_eq!(
        placed["markers"],
        json!([{ "id": take, "at": 3072, "length": 0, "color": "blue", "name": "", "note": "Smile" }])
    );

    // One place has one marker, and a rate that drops no frames takes no drop-frame timecode:
    // each is refused with its reason, and nothing changes.
    let revision = project(&mut agent).await["revision"].clone();
    let refused = agent
        .error(
            "transaction.apply",
            Some(json!({ "ops": [
                { "op": "add_marker", "timeline": timeline_id, "marker": { "id": "", "at": 30 } },
                { "op": "add_marker", "timeline": timeline_id, "marker": { "id": "", "at": 10 } },
            ] })),
        )
        .await;
    assert_eq!(refused["code"], -32001, "{refused}");
    assert_eq!(refused["data"]["index"], 1, "{refused}");
    assert_eq!(refused["data"]["reason"], "out_of_range", "{refused}");
    assert_eq!(refused["data"]["what"], "marker_place", "{refused}");
    let refused = agent
        .error(
            "transaction.apply",
            Some(json!({ "ops": [{ "op": "set_timeline", "id": timeline_id,
                                    "start_timecode": { "frame": 0, "drop_frame": true } }] })),
        )
        .await;
    assert_eq!(refused["data"]["reason"], "out_of_range", "{refused}");
    assert_eq!(refused["data"]["what"], "start_timecode", "{refused}");
    // A name of a transaction is given by `add_marker` only.
    let refused = agent
        .error(
            "transaction.apply",
            Some(
                json!({ "ops": [{ "op": "set_markers", "timeline": timeline_id,
                                    "markers": [{ "id": "$m", "at": 5 }] }] }),
            ),
        )
        .await;
    assert_eq!(refused["data"]["reason"], "dollar", "{refused}");
    assert_eq!(project(&mut agent).await["revision"], revision);

    // The blade gives each half its markers: the clip's marker is five frames in, and stays
    // with the first half.
    agent
        .apply(json!([
            { "edit": "blade", "timeline": timeline_id, "at": 25 },
            { "op": "set_markers", "timeline": timeline_id, "markers": [] },
        ]))
        .await;
    let cut = timeline_of(&mut agent, &timeline_id).await;
    let clips = cut["tracks"][0]["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0]["markers"][0]["id"], take);
    assert!(clips[1].get("markers").is_none(), "{}", clips[1]);
    assert_eq!(
        (&clips[0]["name"], &clips[1]["name"]),
        (&json!("Take 2"), &json!("Take 2"))
    );
    assert!(cut.get("markers").is_none(), "{cut}");

    // One undo takes the blade and Clear All back, another all the rest; and it is saved so.
    agent.result("history.undo", None).await;
    let cut = timeline_of(&mut agent, &timeline_id).await;
    assert_eq!(cut["tracks"][0]["clips"].as_array().unwrap().len(), 1);
    assert_eq!(cut["markers"][0]["id"], chapter);
    agent.result("history.undo", None).await;
    assert_eq!(project(&mut agent).await["project"]["timelines"], json!([]));
    agent.result("history.redo", None).await;
    drop((agent, desktop));
    assert_eq!(engine.ended().await, 0);
    let kept = saved(dir.path());
    assert_eq!(
        kept["timelines"][0]["start_timecode"],
        json!({ "frame": 90000, "drop_frame": false })
    );
    assert_eq!(kept["timelines"][0]["markers"][0]["name"], "Chapter 1");
    assert_eq!(
        kept["timelines"][0]["tracks"][0]["clips"][0]["name"],
        "Take 2"
    );
    // And the next engine opens it as it was saved.
    let engine = super::engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = engine.client("cli").await;
    assert_eq!(project(&mut client).await["project"], kept);
}

/// A second of a small picture in `QuickTime`, written with a timecode and the name of a reel.
/// None if there is no ffmpeg and it is not required: the test is then to be skipped.
fn timed(directory: &Path) -> Option<PathBuf> {
    let Some(program) = support::ffmpeg_program() else {
        assert!(
            std::env::var("COLUMBINA_REQUIRE_FFMPEG").as_deref() != Ok("1"),
            "COLUMBINA_REQUIRE_FFMPEG is 1, and there is no ffmpeg on PATH or in COLUMBINA_FFMPEG"
        );
        eprintln!("skipped: there is no ffmpeg on PATH or in COLUMBINA_FFMPEG");
        return None;
    };
    let path = directory.join("timed.mov");
    let output = Command::new(program)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("testsrc2=size=320x180:rate=30000/1001:duration=1")
        .args(["-c:v", "prores_ks", "-profile:v", "0"])
        .args([
            "-timecode",
            "01:00:00;00",
            "-metadata:s:v",
            "reel_name=A001",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(path)
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
async fn the_timecode_and_the_reel_of_a_file_are_read_and_given_to_media_taken_in_before() {
    let dir = project_dir();
    let files = tempfile::tempdir().unwrap();
    let Some(path) = timed(files.path()) else {
        return;
    };
    let engine = engine(dir.path(), &["--headless", "--no-proxies"]).await;
    let mut client = engine.client("desktop").await;
    // As it is taken in: an hour of the clock at 29.97, dropping frames, on reel A001.
    let timecode = json!({ "frame": 107_892, "drop_frame": true });
    let mut inspected = client
        .result("media.inspect", Some(json!({ "paths": [path] })))
        .await["media"][0]
        .clone();
    assert_eq!(inspected["facts"]["timecode"], timecode, "{inspected}");
    assert_eq!(inspected["facts"]["reel"], "A001");
    let imported = client
        .result("media.import", Some(json!({ "paths": [path] })))
        .await;
    let new = imported["added"][0].as_str().unwrap().to_owned();
    // And as a project of before kept it: with neither.
    inspected["id"] = json!("$old");
    for field in ["timecode", "reel"] {
        inspected["facts"].as_object_mut().unwrap().remove(field);
    }
    let old = client
        .apply(json!([{ "op": "add_media", "media": inspected }]))
        .await["names"]["$old"]
        .as_str()
        .unwrap()
        .to_owned();
    let facts = |project: &Value, id: &str| {
        project["project"]["media"]
            .as_array()
            .unwrap()
            .iter()
            .find(|media| media["id"] == id)
            .unwrap()["facts"]
            .clone()
    };
    let before = project(&mut client).await;
    assert_eq!(facts(&before, &new)["timecode"], timecode);
    assert_eq!(facts(&before, &new)["reel"], "A001");
    assert!(facts(&before, &old).get("timecode").is_none());
    assert!(facts(&before, &old).get("reel").is_none());

    // Read again, the old one gains them, as one step; the new one is as its file says.
    let refreshed = client
        .result("media.refresh", Some(json!({ "ids": [new, old] })))
        .await;
    assert_eq!(
        refreshed["refreshed"],
        json!([{ "id": old, "changed": { "timecode": timecode, "reel": "A001" } }]),
        "{refreshed}"
    );
    assert_eq!(refreshed["failed"], json!([]));
    assert_eq!(
        refreshed["revision"],
        before["revision"].as_u64().unwrap() + 1
    );
    let after = project(&mut client).await;
    assert_eq!(facts(&after, &old), facts(&after, &new));
    // Read again as they are: nothing is set, and no step is made.
    let again = client
        .result("media.refresh", Some(json!({ "ids": [old] })))
        .await;
    assert_eq!(again["refreshed"], json!([]));
    assert_eq!(again["revision"], refreshed["revision"]);
    // One undo takes them away again.
    client.result("history.undo", None).await;
    let undone = project(&mut client).await;
    assert!(facts(&undone, &old).get("timecode").is_none());
    assert!(facts(&undone, &old).get("reel").is_none());
}
