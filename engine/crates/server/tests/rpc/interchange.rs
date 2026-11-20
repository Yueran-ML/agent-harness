//! A timeline exchanged with other editors over the protocol: written as OTIO, FCPXML, an EDL,
//! the EDL of its markers and the CDLs of its clips, as text and to a file; and read back from
//! a file as one transaction, with what the project has found and what it has not left out.

use serde_json::{json, Value};

use super::{clip, engine, media, project, project_dir};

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

/// What `timeline.export` answers of the timeline `cut` as `format`, with `more` of its params.
async fn exported(client: &mut super::Client, cut: &str, format: &str, more: Value) -> Value {
    let mut params = json!({ "timeline": cut, "format": format });
    for (name, value) in more.as_object().unwrap() {
        params[name] = value.clone();
    }
    client.result("timeline.export", Some(params)).await
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one story, told in order")]
async fn a_timeline_is_written_as_the_files_of_other_editors_and_read_back_in_one_step() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut agent = engine.client("agent").await;
    let mut desktop = engine.client("desktop").await;
    let applied = agent
        .apply(json!([
            { "op": "add_media", "media": media("$m", "a.mp4") },
            { "op": "add_timeline", "timeline": timeline("$t") },
            { "op": "insert_clip", "timeline": "$t", "track": "$v", "clip": clip("$c", "$m", 10, 50) },
            { "op": "add_marker", "timeline": "$t", "marker": { "id": "", "at": 20, "name": "Chapter 1" } },
        ]))
        .await;
    let cut = applied["names"]["$t"].as_str().unwrap().to_owned();
    let file_id = applied["names"]["$m"].clone();
    assert_eq!(desktop.message().await["method"], "project.changed");
    let revision = project(&mut agent).await["revision"].clone();

    // Each format is answered as text, with what it does not carry; nothing changes.
    let otio = exported(&mut agent, &cut, "otio", json!({})).await;
    let text = otio["text"].as_str().unwrap();
    assert!(text.contains("\"OTIO_SCHEMA\": \"Timeline.1\""), "{text}");
    assert!(
        otio["notes"].is_array() && otio["beyond"].is_array(),
        "{otio}"
    );
    let edl = exported(&mut agent, &cut, "edl", json!({ "cdl": "comments" })).await;
    let text = edl["text"].as_str().unwrap();
    assert!(
        text.starts_with("TITLE: Cut\nFCM: NON-DROP FRAME\n"),
        "{text}"
    );
    // The clip from frame 10 for 50 frames of a timeline that starts at one hour, with the
    // CDL of a clip that is not graded.
    assert!(text.contains(" 01:00:00:10 01:00:02:10\n"), "{text}");
    assert!(text.contains("*ASC_SAT 1.000000"), "{text}");
    let named = exported(&mut agent, &cut, "edl", json!({ "cdl": "reference" }));
    let text = named.await["text"].as_str().unwrap().to_owned();
    assert!(text.contains("*ASC_CC_XML Cut.001"), "{text}");
    let collection = exported(&mut agent, &cut, "ccc", json!({})).await;
    let text = collection["text"].as_str().unwrap();
    assert!(text.contains("<ColorCorrection id=\"Cut.001\">"), "{text}");
    let markers = exported(&mut agent, &cut, "marker_edl", json!({})).await;
    let text = markers["text"].as_str().unwrap();
    assert!(text.contains("|M:Chapter 1"), "{text}");
    let fcpxml = exported(&mut agent, &cut, "fcpxml", json!({})).await;
    let text = fcpxml["text"].as_str().unwrap();
    assert!(text.contains("<fcpxml version=\"1.10\">"), "{text}");
    assert!(
        text.contains("<chapter-marker") && text.contains("value=\"Chapter 1\""),
        "{text}"
    );
    assert_eq!(project(&mut agent).await["revision"], revision);

    // Written to a file, which is not written over unless it is asked for.
    let file = dir.path().join("cut.otio");
    let to_file = json!({ "path": file });
    let written = exported(&mut agent, &cut, "otio", to_file.clone()).await;
    assert_eq!(written["path"], json!(file));
    assert!(written.get("text").is_none(), "{written}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        otio["text"].as_str().unwrap()
    );
    let again = json!({ "timeline": cut, "format": "otio", "path": file });
    let refused = agent.error("timeline.export", Some(again)).await;
    assert_eq!(refused["code"], -32001, "{refused}");
    assert_eq!(refused["data"]["reason"], "exists", "{refused}");
    exported(
        &mut agent,
        &cut,
        "otio",
        json!({ "path": file, "replace": true }),
    )
    .await;
    let relative = json!({ "timeline": cut, "format": "otio", "path": "cut.otio" });
    let refused = agent.error("timeline.export", Some(relative)).await;
    assert_eq!(refused["code"], -32602, "{refused}");
    assert_eq!(refused["data"]["reason"], "relative", "{refused}");
    let missing = json!({ "timeline": "t999", "format": "otio" });
    let refused = agent.error("timeline.export", Some(missing)).await;
    assert_eq!(refused["data"]["reason"], "timeline", "{refused}");

    // The file read back: its media is the project's, so the timeline alone is added, in one
    // transaction, which every client is told of.
    let imported = agent
        .result("timeline.import", Some(json!({ "path": file })))
        .await;
    let added = imported["timeline"].as_str().unwrap().to_owned();
    assert_ne!(added, cut);
    assert_eq!(imported["names"]["$timeline"], json!(added), "{imported}");
    let done = imported["done"].as_array().unwrap();
    assert_eq!(done.len(), 1, "{imported}");
    assert_eq!(done[0]["op"], "add_timeline");
    assert_eq!(imported["beside"], json!({ "offline": [], "left_out": [] }));
    let told = desktop.message().await;
    assert_eq!(told["method"], "project.changed");
    assert_eq!(told["params"]["done"], imported["done"]);
    let now = project(&mut agent).await["project"].clone();
    let timelines = now["timelines"].as_array().unwrap();
    assert_eq!(timelines.len(), 2, "{now}");
    let read = timelines.iter().find(|t| t["id"] == json!(added)).unwrap();
    assert_eq!(read["name"], "Cut");
    assert_eq!(
        read["start_timecode"],
        json!({ "frame": 90000, "drop_frame": false })
    );
    assert_eq!(read["markers"][0]["at"], 20);
    assert_eq!(read["markers"][0]["name"], "Chapter 1");
    let placed = &read["tracks"][0]["clips"][0];
    assert_eq!(
        (&placed["start"], &placed["length"]),
        (&json!(10), &json!(50))
    );
    assert_eq!(placed["source"]["media"], file_id);
    assert_eq!(now["media"].as_array().unwrap().len(), 1);
    // One undo takes the whole import back.
    agent.result("history.undo", None).await;
    let now = project(&mut agent).await["project"].clone();
    assert_eq!(now["timelines"].as_array().unwrap().len(), 1, "{now}");
    desktop.message().await;

    // An EDL, which says neither its rate nor its start: a clip of the file that the project
    // has, by its name, and one of a file that is not there, which is left out.
    let list = dir.path().join("other.edl");
    std::fs::write(
        &list,
        "TITLE: Other\nFCM: NON-DROP FRAME\n\n\
         001  AX       V     C        00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00\n\
         * FROM CLIP NAME: a.mp4\n\
         002  AX       V     C        00:00:00:00 00:00:01:00 01:00:02:00 01:00:03:00\n\
         * FROM CLIP NAME: gone.mov\n\
         * SOURCE FILE: Z:/nowhere/gone.mov\n",
    )
    .unwrap();
    let params = json!({ "path": list, "rate": { "num": 25, "den": 1 } });
    let imported = agent.result("timeline.import", Some(params)).await;
    let added = imported["timeline"].clone();
    let offline = imported["beside"]["offline"].as_array().unwrap();
    assert_eq!(offline.len(), 1, "{imported}");
    assert_eq!(offline[0]["name"], "gone.mov");
    let left_out = imported["beside"]["left_out"].as_array().unwrap();
    assert_eq!(left_out.len(), 1, "{imported}");
    assert_eq!(
        (&left_out[0]["at"], &left_out[0]["length"]),
        (&json!(50), &json!(25))
    );
    let kinds: Vec<&str> = imported["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|note| note["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"offline"), "{imported}");
    let now = project(&mut agent).await["project"].clone();
    let read = now["timelines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == added)
        .unwrap()
        .clone();
    assert_eq!(read["name"], "Other");
    assert_eq!(read["rate"], json!({ "num": 25, "den": 1 }));
    assert_eq!(read["start_timecode"]["frame"], 90000);
    let clips = read["tracks"][0]["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 1, "{read}");
    assert_eq!(
        (&clips[0]["start"], &clips[0]["length"]),
        (&json!(0), &json!(50))
    );
    assert_eq!(clips[0]["source"]["media"], file_id);
    // No file was added for the one that is not there.
    assert_eq!(now["media"].as_array().unwrap().len(), 1);

    // What is no timeline, and a file that says not what it is, are refused.
    let wrong = dir.path().join("wrong.otio");
    std::fs::write(&wrong, "not a timeline").unwrap();
    let refused = agent
        .error("timeline.import", Some(json!({ "path": wrong })))
        .await;
    assert_eq!(refused["code"], -32002, "{refused}");
    assert_eq!(refused["data"]["reason"], "not_a_timeline", "{refused}");
    let unnamed = dir.path().join("cut.txt");
    std::fs::write(&unnamed, "TITLE: X\n").unwrap();
    let refused = agent
        .error("timeline.import", Some(json!({ "path": unnamed })))
        .await;
    assert_eq!(refused["code"], -32602, "{refused}");
    assert_eq!(refused["data"]["reason"], "format", "{refused}");
}
