//! Photos and albums (schema 6) through the real engine connection: added with names of the
//! transaction, graded as a clip is, refused keys, undone and redone, drawn from their files
//! where they are measured, and exported as a job of the queue of exports.

use serde_json::{json, Value};

use super::{engine, project, project_dir};

/// A still of 6000 by 4000 pixels, added with the name `$m`.
fn still() -> Value {
    json!({
        "id": "$m",
        "path": "C:/photos/lake.jpg",
        "identity": { "size": 1000, "modified_us": 1_790_000_000_000_000_i64, "digest": "0".repeat(64) },
        "facts": {
            "duration": { "ticks": 1, "scale": 25 },
            "video": {
                "still": true, "width": 6000, "height": 4000, "rate": { "num": 25, "den": 1 },
                "codec": "mjpeg", "bits": 8, "rotation": 0,
            },
        },
        "name": "lake.jpg", "bin": null, "mark_in": null, "mark_out": null,
    })
}

/// A photo of `media` with one version that changes nothing, added with the name `$p`.
fn photo(media: &str) -> Value {
    json!({
        "id": "$p", "media": media,
        "versions": [{
            "name": "Version 1",
            "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
            "frame": { "crop": null, "angle": 0, "turns": 0, "flip_horizontal": false, "flip_vertical": false },
        }],
        "version": 0, "rating": 0, "flag": "none", "label": null,
    })
}

#[tokio::test]
async fn photos_are_added_into_albums_graded_undone_and_drawn_from_their_files() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;

    let ops = json!([
        { "op": "add_media", "media": still() },
        { "op": "add_album", "album": { "id": "$a", "name": "Trip", "photos": [] } },
        { "op": "add_photos", "photos": [{ "photo": photo("$m"), "albums": [{ "album": "$a" }] }] },
        { "op": "set_photos", "photos": [{ "id": "$p", "rating": 4, "label": "teal" }] },
        { "op": "add_node", "grade": { "level": "photo", "photo": "$p" },
          "node": { "id": "$n", "kind": "corrector", "label": "", "enabled": true,
                    "params": serde_json::to_value(columbina_model::Node::corrector("x")).unwrap()["params"] },
          "links": [
              { "from": "source", "to": "$n", "kind": "rgb", "input": 0 },
              { "from": "$n", "to": "output", "kind": "rgb", "input": 0 },
          ] },
    ]);
    let applied = agent.apply(ops).await;
    let names = &applied["names"];
    let (media, album, photo_id, node) = (
        names["$m"].as_str().unwrap().to_owned(),
        names["$a"].as_str().unwrap().to_owned(),
        names["$p"].as_str().unwrap().to_owned(),
        names["$n"].as_str().unwrap().to_owned(),
    );
    assert!(
        photo_id.starts_with('p') && album.starts_with('l'),
        "{names}"
    );

    let got = project(&mut desktop).await;
    let written = &got["project"];
    assert_eq!(written["schema"], 6);
    assert_eq!(
        written["albums"],
        json!([{ "id": album, "name": "Trip", "photos": [photo_id] }])
    );
    let shown = &written["photos"][0];
    assert_eq!(shown["media"], media.as_str());
    assert_eq!(
        (shown["rating"].clone(), shown["label"].clone()),
        (json!(4), json!("teal"))
    );
    assert_eq!(
        shown["versions"][0]["grade"]["nodes"][0]["id"],
        node.as_str()
    );

    // A photo has no frames: a key of its grade is refused, as the model refuses it.
    let error = agent
        .error(
            "transaction.apply",
            Some(json!({ "ops": [{
                "op": "set_keys", "grade": { "level": "photo", "photo": photo_id }, "id": node,
                "path": "primaries.saturation",
                "param": { "keys": [{ "frame": 0, "value": 40, "interp": "linear" }] },
            }] })),
        )
        .await;
    assert_eq!(error["code"], -32001);
    assert_eq!(error["data"]["reason"], "out_of_range");
    assert_eq!(error["data"]["what"], "photo_keys");

    // Its media is not taken away while it is of it.
    let error = agent
        .error(
            "transaction.apply",
            Some(json!({ "ops": [{ "op": "remove_media", "id": media }] })),
        )
        .await;
    assert_eq!(error["data"]["reason"], "in_use");
    assert_eq!(error["data"]["by"], photo_id.as_str());

    // A sample of the picture at a node of its grade is drawn of the photo, whose file is read
    // first: one that is not there is refused as media whose file cannot be read.
    let error = agent
        .error(
            "view.sample",
            Some(json!({
                "x": 0.5, "y": 0.5,
                "grade": { "level": "photo", "photo": photo_id }, "node": node,
            })),
        )
        .await;
    assert_eq!(error["code"], -32002, "{error}");
    assert_eq!(error["data"]["reason"], "not_found", "{error}");
    assert_eq!(error["data"]["path"], "C:/photos/lake.jpg", "{error}");
    // Of a frame of a timeline, a photo is not drawn.
    let error = agent
        .error(
            "view.sample",
            Some(json!({
                "timeline": "t1", "frame": 0, "x": 0.5, "y": 0.5,
                "grade": { "level": "photo", "photo": photo_id }, "node": node,
            })),
        )
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    assert_eq!(error["data"]["reason"], "photo_not_drawn", "{error}");

    // Undone, the photo, its album and its media are gone; redone, they are back with their ids.
    agent.result("history.undo", None).await;
    let undone = project(&mut desktop).await;
    assert!(undone["project"].get("photos").is_none(), "{undone}");
    assert!(undone["project"].get("albums").is_none(), "{undone}");
    agent.result("history.redo", None).await;
    let redone = project(&mut desktop).await;
    assert_eq!(redone["project"]["photos"], written["photos"]);
    assert_eq!(redone["project"]["albums"], written["albums"]);
}

/// A still of a photo (the Color page grading photos) names the photo alone, keeps the photo's
/// own grade, needs no monitor, and reads the photo's file before it keeps anything.
#[tokio::test]
async fn a_still_of_a_photo_is_grabbed_of_the_photo_alone_and_its_file_is_read_first() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let applied = agent
        .apply(json!([
            { "op": "add_media", "media": still() },
            { "op": "add_photos", "photos": [{ "photo": photo("$m") }] },
        ]))
        .await;
    let photo_id = applied["names"]["$p"].as_str().unwrap().to_owned();
    for asked in [
        json!({ "photo": photo_id, "clip": "c1" }),
        json!({ "photo": photo_id, "level": "pre_clip" }),
    ] {
        let error = agent.error("still.grab", Some(asked.clone())).await;
        assert_eq!(error["code"], -32602, "{asked}: {error}");
        assert_eq!(error["data"]["reason"], "photo", "{asked}: {error}");
    }
    let error = agent
        .error("still.grab", Some(json!({ "photo": "p999" })))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    assert_eq!(error["data"]["reason"], "missing", "{error}");
    // Its file is not there: refused as media whose file cannot be read, nothing kept.
    let error = agent
        .error("still.grab", Some(json!({ "photo": photo_id })))
        .await;
    assert_eq!(error["code"], -32002, "{error}");
    assert_eq!(error["data"]["reason"], "not_found", "{error}");
    let listed = agent.result("gallery.list", None).await;
    let stills: usize = listed["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|album| album["stills"].as_array().unwrap().len())
        .sum();
    assert_eq!(stills, 0, "{listed}");
}

/// The last `render.progress` of job `job` that `client` is told, once it has ended.
async fn ended(client: &mut super::Client, job: &Value) -> Value {
    let mut pending = client.take_notifications().into_iter();
    loop {
        let message = match pending.next() {
            Some(value) => value,
            None => client.message().await,
        };
        if message["method"] == "render.progress"
            && message["params"]["job"] == *job
            && message["params"]["state"] != "running"
        {
            return message["params"].clone();
        }
    }
}

#[tokio::test]
async fn an_export_of_photos_is_checked_before_it_starts_and_a_photo_whose_file_is_not_there_fails()
{
    let dir = project_dir();
    let out = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let applied = agent
        .apply(json!([
            { "op": "add_media", "media": still() },
            { "op": "add_photos", "photos": [{ "photo": photo("$m") }] },
        ]))
        .await;
    let photo_id = applied["names"]["$p"].as_str().unwrap().to_owned();
    let folder = out.path().to_string_lossy().into_owned();
    let ask = |more: &Value| {
        let mut params = json!({ "photos": [photo_id], "folder": folder, "format": "jpeg" });
        for (key, value) in more.as_object().unwrap() {
            params[key] = value.clone();
        }
        params
    };
    for (more, code, reason) in [
        (json!({ "photos": ["p404"] }), -32602, json!("missing")),
        (json!({ "photos": [] }), -32602, Value::Null),
        (json!({ "folder": "relative" }), -32602, json!("folder")),
        (
            json!({ "folder": dir.path().join("cache") }),
            -32602,
            json!("folder"),
        ),
        (json!({ "bits": 16 }), -32602, json!("bits")),
        (json!({ "quality": 0 }), -32602, json!("quality")),
        (
            json!({ "size": { "mode": "fit", "width": 0, "height": 10 } }),
            -32602,
            json!("size"),
        ),
        (json!({ "name": "{nope}" }), -32602, json!("name")),
        (json!({ "format": "heif" }), -32602, Value::Null),
        (json!({ "colour": "srgb" }), -32602, Value::Null),
        (json!({ "revision": 999 }), -32001, json!("stale_revision")),
    ] {
        let error = agent.error("photo.export", Some(ask(&more))).await;
        assert_eq!(error["code"], code, "{more}: {error}");
        assert_eq!(error["data"]["reason"], reason, "{more}: {error}");
    }
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);

    // Its file is not there: the job is made, and fails, saying why of the photo.
    let started = agent
        .result("photo.export", Some(ask(&json!({ "suffix": "-web" }))))
        .await;
    let job = started["job"].clone();
    assert!(job.as_str().unwrap().starts_with("render-"), "{started}");
    let last = ended(&mut agent, &job).await;
    assert_eq!(last["kind"], "photos", "{last}");
    assert_eq!(last["state"], "failed", "{last}");
    // Its folder is told in full, and on Windows without `\\?\`: Explorer opens no path with it.
    assert_eq!(last["path"], super::written(out.path()), "{last}");
    assert_eq!(
        (
            last["frame"].clone(),
            last["frames"].clone(),
            last["failed"].clone()
        ),
        (json!(1), json!(1), json!(1))
    );
    let file = &last["files"][0];
    assert_eq!(file["photo"], photo_id.as_str(), "{last}");
    assert_eq!(file["error"]["code"], -32002, "{last}");
    assert_eq!(file["error"]["data"]["reason"], "not_found", "{last}");
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
    // The job is over: it is cancelled harmlessly, and another starts.
    agent
        .result("render.cancel", Some(json!({ "job": job })))
        .await;
    let again = agent.result("photo.export", Some(ask(&json!({})))).await;
    assert_ne!(again["job"], job);
    ended(&mut agent, &again["job"]).await;
}
