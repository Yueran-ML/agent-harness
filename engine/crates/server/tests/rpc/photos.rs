//! Photos and albums (schema 6) through the real engine connection: added with names of the
//! transaction, graded as a clip is, refused keys, undone and redone, and drawn from their files
//! where they are measured.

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
