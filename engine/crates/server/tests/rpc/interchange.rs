//! A timeline exchanged with other editors over the protocol: written as OTIO, FCPXML, an EDL,
//! the EDL of its markers and the CDLs of its clips, as text and to a file; and read back from
//! a file as one transaction, with what the project has found and what it has not left out.

use std::path::Path;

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

#[tokio::test]
async fn an_import_opens_no_file_on_another_computer_and_leaves_its_media_offline() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut agent = engine.client("agent").await;
    // Two files on a share of another computer, written two ways, and one of this computer
    // that is not there.
    let list = dir.path().join("far.edl");
    std::fs::write(
        &list,
        "TITLE: Far\nFCM: NON-DROP FRAME\n\n\
         001  AX       V     C        00:00:00:00 00:00:01:00 01:00:00:00 01:00:01:00\n\
         * FROM CLIP NAME: far.mov\n\
         * SOURCE FILE: \\\\far.invalid\\films\\far.mov\n\
         002  AX       V     C        00:00:00:00 00:00:01:00 01:00:01:00 01:00:02:00\n\
         * FROM CLIP NAME: verbatim.mov\n\
         * SOURCE FILE: \\\\?\\UNC\\far.invalid\\films\\verbatim.mov\n\
         003  AX       V     C        00:00:00:00 00:00:01:00 01:00:02:00 01:00:03:00\n\
         * FROM CLIP NAME: near.mov\n\
         * SOURCE FILE: Z:/nowhere/near.mov\n",
    )
    .unwrap();
    let params = json!({ "path": list, "rate": { "num": 25, "den": 1 } });
    // Asked first, the files that the import would read are those of this computer alone.
    let mut dry = params.clone();
    dry["dry"] = json!(true);
    let would = agent.result("timeline.import", Some(dry)).await;
    assert_eq!(would["media"], json!(["Z:/nowhere/near.mov"]), "{would}");
    // Each is offline, with its clips left out, and the notes say which were not opened.
    let imported = agent.result("timeline.import", Some(params)).await;
    let offline = imported["beside"]["offline"].as_array().unwrap();
    assert_eq!(offline.len(), 3, "{imported}");
    assert_eq!(
        imported["beside"]["left_out"].as_array().unwrap().len(),
        3,
        "{imported}"
    );
    let notes = imported["notes"].as_array().unwrap();
    for media in offline {
        let note = notes
            .iter()
            .find(|note| note["kind"] == "offline" && note["place"]["media"] == media["id"])
            .unwrap_or_else(|| panic!("no note of {media}: {imported}"));
        let reason = note["reason"].as_str().unwrap();
        let far = media["name"] != "near.mov";
        assert_eq!(reason.contains("on another computer"), far, "{reason}");
        assert_eq!(reason.contains("is not there"), !far, "{reason}");
    }
    let now = project(&mut agent).await["project"].clone();
    assert_eq!(now["media"].as_array().unwrap().len(), 0, "{now}");
}

/// The names of what is in the folder `dir`, in their order.
fn listed(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn an_export_replaces_a_file_whole_but_never_media_and_its_luts_stay_in_their_folder() {
    let dir = project_dir();
    let output = project_dir();
    let film = output.path().join("a.mp4");
    std::fs::write(&film, "a film").unwrap();
    let luts = output.path().join("luts");
    std::fs::create_dir(&luts).unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut agent = engine.client("agent").await;
    // A graded clip of an id that, as it is, leads out of a folder: an id may be any text.
    let id = "x/../../look";
    let applied = agent
        .apply(json!([
            { "op": "add_media", "media": media("$m", film.to_str().unwrap()) },
            { "op": "add_timeline", "timeline": timeline("$t") },
            { "op": "insert_clip", "timeline": "$t", "track": "$v", "clip": clip(id, "$m", 0, 50) },
        ]))
        .await;
    let names = &applied["names"];
    let cut = names["$t"].as_str().unwrap().to_owned();
    let grade = json!({ "level": "clip", "timeline": cut, "clip": id });
    let node = serde_json::to_value(columbina_model::Node::corrector("$node")).unwrap();
    agent
        .apply(
            json!([{ "op": "add_node", "grade": grade, "node": node, "links": [
            { "from": "source", "to": "$node", "kind": "rgb", "input": 0 },
            { "from": "$node", "to": "output", "kind": "rgb", "input": 0 }] }]),
        )
        .await;
    let text = exported(&mut agent, &cut, "otio", json!({})).await["text"].clone();

    // The media of the project is refused, with `replace` too, before a LUT is written.
    for replace in [false, true] {
        let params = json!({
            "timeline": cut, "format": "otio", "path": film, "replace": replace,
            "luts": { "folder": luts },
        });
        let refused = agent.error("timeline.export", Some(params)).await;
        assert_eq!(refused["code"], -32001, "{refused}");
        let source = json!({ "reason": "source", "path": film, "media": names["$m"] });
        assert_eq!(refused["data"], source, "{refused}");
    }
    assert_eq!(listed(&luts), [] as [String; 0]);
    // It is not written over by a path that Windows would end at its NUL either.
    let cut_short = format!("{}\0.otio", film.display());
    let params = json!({ "timeline": cut, "format": "otio", "path": cut_short, "replace": true });
    let refused = agent.error("timeline.export", Some(params)).await;
    assert_eq!(refused["code"], -32002, "{refused}");
    assert_eq!(refused["data"]["reason"], "write", "{refused}");
    assert_eq!(std::fs::read_to_string(&film).unwrap(), "a film");

    // Nor is a LUT written where another file is there and is not to be replaced.
    let target = output.path().join("cut.otio");
    std::fs::write(&target, "what was there").unwrap();
    let params = json!({
        "timeline": cut, "format": "otio", "path": target, "luts": { "folder": luts },
    });
    let refused = agent.error("timeline.export", Some(params)).await;
    assert_eq!(refused["code"], -32001, "{refused}");
    assert_eq!(refused["data"]["reason"], "exists", "{refused}");
    assert_eq!(listed(&luts), [] as [String; 0]);

    // With `replace` it is replaced, and the LUT of the clip is in its folder; nothing is left
    // of the writing of either, and nothing is made beside the folder.
    let more = json!({ "path": target, "replace": true, "luts": { "folder": luts } });
    let written = exported(&mut agent, &cut, "otio", more).await;
    assert_eq!(written["path"], json!(target));
    assert_eq!(json!(std::fs::read_to_string(&target).unwrap()), text);
    let cube = "Cut.x_.._.._look.cube";
    assert_eq!(
        written["luts"],
        json!([{ "track": names["$v"], "clip": id, "path": luts.join(cube) }])
    );
    assert_eq!(listed(&luts), [cube]);
    assert_eq!(listed(output.path()), ["a.mp4", "cut.otio", "luts"]);
}

#[tokio::test]
async fn the_luts_of_an_export_keep_every_script_and_replace_none_unless_that_is_asked_for() {
    let dir = project_dir();
    let output = project_dir();
    let film = output.path().join("a.mp4");
    std::fs::write(&film, "a film").unwrap();
    let luts = output.path().join("luts");
    std::fs::create_dir(&luts).unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut agent = engine.client("agent").await;
    // A timeline and a clip named in other scripts than the Latin.
    let mut other_scripts = timeline("$t");
    other_scripts["name"] = json!("剪辑 カット: 1");
    let id = "镜头1";
    let applied = agent
        .apply(json!([
            { "op": "add_media", "media": media("$m", film.to_str().unwrap()) },
            { "op": "add_timeline", "timeline": other_scripts },
            { "op": "insert_clip", "timeline": "$t", "track": "$v", "clip": clip(id, "$m", 0, 50) },
        ]))
        .await;
    let names = &applied["names"];
    let cut = names["$t"].as_str().unwrap().to_owned();
    let grade = json!({ "level": "clip", "timeline": cut, "clip": id });
    let node = serde_json::to_value(columbina_model::Node::corrector("$node")).unwrap();
    agent
        .apply(
            json!([{ "op": "add_node", "grade": grade, "node": node, "links": [
            { "from": "source", "to": "$node", "kind": "rgb", "input": 0 },
            { "from": "$node", "to": "output", "kind": "rgb", "input": 0 }] }]),
        )
        .await;
    let target = output.path().join("cut.otio");
    let more = json!({ "path": target, "luts": { "folder": luts } });
    let written = exported(&mut agent, &cut, "otio", more).await;
    let cube = "剪辑 カット_ 1.镜头1.cube";
    assert_eq!(
        written["luts"],
        json!([{ "track": names["$v"], "clip": id, "path": luts.join(cube) }])
    );
    assert_eq!(listed(&luts), [cube]);

    // The `replace` of the export is of its file alone: a LUT that is there is named in the
    // refusal, and neither it nor the file of the timeline is written.
    std::fs::write(luts.join(cube), "a LUT of the user").unwrap();
    std::fs::write(&target, "what was there").unwrap();
    let params = json!({
        "timeline": cut, "format": "otio", "path": target, "replace": true,
        "luts": { "folder": luts },
    });
    let refused = agent.error("timeline.export", Some(params)).await;
    assert_eq!(refused["code"], -32001, "{refused}");
    assert_eq!(refused["data"]["reason"], "luts_exist", "{refused}");
    assert_eq!(
        refused["data"]["files"],
        json!([luts.join(cube)]),
        "{refused}"
    );
    assert_eq!(
        std::fs::read_to_string(luts.join(cube)).unwrap(),
        "a LUT of the user"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "what was there");

    // With `luts.replace` it is replaced, and the file of the timeline with it.
    let more = json!({
        "path": target, "replace": true, "luts": { "folder": luts, "replace": true },
    });
    let written = exported(&mut agent, &cut, "otio", more).await;
    assert_eq!(
        written["luts"].as_array().map(Vec::len),
        Some(1),
        "{written}"
    );
    let baked = std::fs::read_to_string(luts.join(cube)).unwrap();
    assert!(baked.contains("LUT_3D_SIZE 33"), "{baked}");
    assert_ne!(std::fs::read_to_string(&target).unwrap(), "what was there");
    assert_eq!(listed(&luts), [cube]);
}

/// The first clip of the first track of the timeline `id` of the project.
async fn first_clip(client: &mut super::Client, id: &Value) -> Value {
    let now = project(client).await["project"].clone();
    let timelines = now["timelines"].as_array().unwrap();
    let read = timelines.iter().find(|t| t["id"] == *id).unwrap();
    read["tracks"][0]["clips"][0].clone()
}

#[tokio::test]
async fn the_cdls_of_an_edl_are_answered_and_put_as_nodes_where_that_is_asked_for() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut agent = engine.client("agent").await;
    agent
        .apply(json!([{ "op": "add_media", "media": media("$m", "a.mp4") }]))
        .await;
    let list = dir.path().join("graded.edl");
    std::fs::write(
        &list,
        "TITLE: Graded\nFCM: NON-DROP FRAME\n\n\
         001  AX       V     C        00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00\n\
         * FROM CLIP NAME: a.mp4\n\
         *ASC_SOP (1.250000 1.000000 1.000000)(0.000000 0.000000 -0.100000)\
         (1.000000 1.000000 1.000000)\n\
         *ASC_SAT 1.000000\n",
    )
    .unwrap();
    // Asked dry, the file alone is read: the name of its timeline, and no file to read as
    // media, since the project has the one that it is cut from; nothing changes.
    let before = project(&mut agent).await["revision"].clone();
    let dry = json!({ "path": list, "rate": { "num": 25, "den": 1 }, "dry": true });
    let would = agent.result("timeline.import", Some(dry)).await;
    assert_eq!(would["name"], "Graded", "{would}");
    assert_eq!(would["media"], json!([]), "{would}");
    assert!(would["notes"].is_array(), "{would}");
    assert_eq!(project(&mut agent).await["revision"], before);
    // A file that the project has not is one that an import would read.
    let other = dir.path().join("other.edl");
    std::fs::write(
        &other,
        "TITLE: Other\nFCM: NON-DROP FRAME\n\n\
         001  AX       V     C        00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00\n\
         * FROM CLIP NAME: b.mp4\n\
         * SOURCE FILE: C:/nowhere/b.mp4\n",
    )
    .unwrap();
    let dry = json!({ "path": other, "rate": { "num": 25, "den": 1 }, "dry": true });
    let would = agent.result("timeline.import", Some(dry)).await;
    assert_eq!(would["name"], "Other", "{would}");
    let media = would["media"].as_array().unwrap();
    assert_eq!(media.len(), 1, "{would}");
    assert!(media[0].as_str().unwrap().ends_with("b.mp4"), "{would}");
    assert_eq!(project(&mut agent).await["revision"], before);
    // Answered with the clip that each is of, and nothing is done with them.
    let params = json!({ "path": list, "rate": { "num": 25, "den": 1 } });
    let imported = agent.result("timeline.import", Some(params.clone())).await;
    let cdls = imported["cdls"].as_array().unwrap();
    assert_eq!(cdls.len(), 1, "{imported}");
    assert_eq!(cdls[0]["clip"], imported["names"]["$clip1"], "{imported}");
    assert_eq!(cdls[0]["applied"], false);
    assert_eq!(cdls[0]["cdl"]["slope"], json!([1.25, 1.0, 1.0]));
    assert_eq!(cdls[0]["cdl"]["offset"], json!([0.0, 0.0, -0.1]));
    assert_eq!(cdls[0]["cdl"]["saturation"], 1.0);
    let plain = first_clip(&mut agent, &imported["timeline"]).await;
    assert_eq!(plain["grade"]["nodes"], json!([]));
    // Asked for, each is the first node of the grade of its clip, in the same transaction.
    let mut applying = params;
    applying["cdl"] = json!("apply");
    applying["name"] = json!("  Reel 2 ");
    let imported = agent.result("timeline.import", Some(applying)).await;
    assert_eq!(imported["cdls"][0]["applied"], true, "{imported}");
    assert_eq!(imported["done"].as_array().unwrap().len(), 1, "{imported}");
    let graded = first_clip(&mut agent, &imported["timeline"]).await;
    let nodes = graded["grade"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 1, "{graded}");
    assert_eq!(
        (&nodes[0]["id"], &nodes[0]["label"]),
        (&json!("cdl1"), &json!("CDL"))
    );
    assert_eq!(graded["grade"]["links"].as_array().unwrap().len(), 2);
    // It has the name that was asked for, without the spaces about it.
    let now = project(&mut agent).await["project"].clone();
    let names: Vec<_> = now["timelines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|timeline| timeline["id"] == imported["timeline"])
        .map(|timeline| timeline["name"].clone())
        .collect();
    assert_eq!(names, [json!("Reel 2")]);
    // What it does not take is refused, as is a name of nothing.
    let wrong = json!({ "path": list, "cdl": "ignore" });
    let refused = agent.error("timeline.import", Some(wrong)).await;
    assert_eq!(refused["code"], -32602, "{refused}");
    let unnamed = json!({ "path": list, "name": "  " });
    let refused = agent.error("timeline.import", Some(unnamed)).await;
    assert_eq!(refused["code"], -32602, "{refused}");
    assert_eq!(refused["data"]["reason"], "name", "{refused}");
}
