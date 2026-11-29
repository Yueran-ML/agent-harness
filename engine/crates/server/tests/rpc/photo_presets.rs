//! Presets of the Photo page through the real engine (plan P7): the studio's listed with the
//! user's, applied to photos chosen as one undo step that the version keeps, its amount moved in a
//! gesture, the user's saved from a photo of one project and listed in another, renamed, exported
//! to a file and imported back, and deleted without touching any project.

use std::path::Path;

use serde_json::{json, Value};

use super::{project, project_dir, start_in, Client, Engine, Started, Stderr};

async fn engine_with(dir: &Path, presets: &Path) -> Engine {
    match start_in(
        dir,
        &["--headless"],
        Stderr::Read,
        &[("COLUMBINA_PHOTO_PRESETS", presets.as_os_str())],
    )
    .await
    {
        Started::Listening(engine) => *engine,
        Started::Ended { code, stderr } => panic!("the engine ended with {code}: {stderr}"),
    }
}

/// Two photos of a still that is not there (nothing here draws them): their ids.
async fn two_photos(client: &mut Client) -> (String, String) {
    let still = json!({
        "id": "$m", "path": "C:/photos/lake.jpg",
        "identity": { "size": 1000, "modified_us": 1_790_000_000_000_000_i64, "digest": "0".repeat(64) },
        "facts": { "duration": { "ticks": 1, "scale": 25 }, "video": {
            "still": true, "width": 600, "height": 400, "rate": { "num": 25, "den": 1 },
            "codec": "mjpeg", "bits": 8, "rotation": 0 } },
        "name": "lake.jpg", "bin": null, "mark_in": null, "mark_out": null,
    });
    let photo = |name: &str| {
        json!({ "photo": {
            "id": name, "media": "$m",
            "versions": [{ "name": "Version 1",
                "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
                "frame": { "crop": null, "angle": 0, "turns": 0, "flip_horizontal": false, "flip_vertical": false } }],
            "version": 0, "rating": 0, "flag": "none", "label": null } })
    };
    let made = client
        .apply(json!([
            { "op": "add_media", "media": still },
            { "op": "add_photos", "photos": [photo("$a"), photo("$b")] },
        ]))
        .await;
    (
        made["names"]["$a"].as_str().unwrap().to_owned(),
        made["names"]["$b"].as_str().unwrap().to_owned(),
    )
}

fn version_of<'a>(project: &'a Value, photo: &str) -> &'a Value {
    let photos = project["project"]["photos"].as_array().unwrap();
    let found = photos.iter().find(|each| each["id"] == photo).unwrap();
    &found["versions"][usize::try_from(found["version"].as_u64().unwrap()).unwrap()]
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one story through two engines")]
async fn a_preset_is_applied_to_photos_as_one_step_its_amount_moved_and_the_library_shared() {
    let library = tempfile::tempdir().unwrap();
    let dir = project_dir();
    let engine = engine_with(dir.path(), library.path()).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;
    let (first, second) = two_photos(&mut desktop).await;

    let listed = desktop.result("photo_presets.list", None).await;
    let presets = listed["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 24);
    assert_eq!(presets[0]["id"], "builtin:portrait_soft");
    assert_eq!(presets[0]["category"], "portrait");
    assert_eq!(presets[0]["builtin"], true);

    // Applied to both photos: one step, which the versions keep.
    let applied = desktop
        .result(
            "photo_presets.apply",
            Some(json!({"preset": "builtin:film_cinema", "photos": [first, second]})),
        )
        .await;
    assert_eq!(applied["done"].as_array().unwrap().len(), 4, "{applied}");
    let got = project(&mut desktop).await;
    for photo in [&first, &second] {
        let version = version_of(&got, photo);
        assert_eq!(version["preset"]["preset"], "builtin:film_cinema");
        assert_eq!(version["preset"]["name"], "Cinematic");
        assert_eq!(version["preset"]["amount"], 100.0);
        assert_eq!(version["grade"]["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(version["grade"]["nodes"][0]["kind"], "photo");
    }
    // The amount, moved in a gesture of three, is one step.
    for (k, amount) in [70, 40, 25].into_iter().enumerate() {
        desktop
            .result(
                "transaction.apply",
                Some(json!({
                    "ops": [{"edit": "set_photo_preset_amount", "photos": [first, second], "amount": amount}],
                    "gesture": {"id": "amount", "end": k == 2},
                })),
            )
            .await;
    }
    let moved = project(&mut desktop).await;
    assert_eq!(version_of(&moved, &first)["preset"]["amount"], 25.0);
    let gain = &version_of(&moved, &first)["grade"]["nodes"][1]["params"]["key"]["output"]["gain"];
    assert!((gain.as_f64().unwrap() - 0.25).abs() < 1e-12, "{gain}");
    desktop.result("history.undo", None).await;
    let back = project(&mut desktop).await;
    assert_eq!(version_of(&back, &first)["preset"]["amount"], 100.0);
    desktop.result("history.undo", None).await;
    let none = project(&mut desktop).await;
    assert!(version_of(&none, &first).get("preset").is_none());
    assert_eq!(version_of(&none, &second)["grade"]["nodes"], json!([]));
    desktop.result("history.redo", None).await;

    // A preset not there, and an amount of a photo whose preset was changed by hand.
    let error = desktop
        .error(
            "photo_presets.apply",
            Some(json!({"preset": "builtin:nothing", "photos": [first]})),
        )
        .await;
    assert_eq!(error["data"]["reason"], "missing");
    let tab = version_of(&project(&mut desktop).await, &first)["grade"]["nodes"][0]["id"].clone();
    desktop
        .apply(
            json!([{"op": "set_node", "grade": {"level": "photo", "photo": first}, "id": tab,
            "params": {"contrast": 3.0}}]),
        )
        .await;
    let error = desktop
        .error(
            "transaction.apply",
            Some(json!({"ops": [{"edit": "set_photo_preset_amount", "photos": [first], "amount": 50}]})),
        )
        .await;
    assert_eq!(error["code"], -32001);
    assert_eq!(error["data"]["what"], "preset_changed", "{error}");

    // Saved from a photo: every slider as it is; the other client is told.
    agent.take_notifications();
    let saved = desktop
        .result(
            "photo_presets.save",
            Some(
                json!({"name": "Mine", "photo": first, "parts": {"sliders": true, "grade": false}}),
            ),
        )
        .await;
    assert_eq!(saved["id"], "pp1");
    assert_eq!(saved["category"], "user");
    assert_eq!(saved["look"]["basic"]["contrast"], 3.0);
    assert!(saved["look"].get("grade").is_none());
    agent.result("photo_presets.list", None).await;
    assert!(agent
        .take_notifications()
        .iter()
        .any(|note| note["method"] == "photo_presets.changed"));
    let error = desktop
        .error(
            "photo_presets.save",
            Some(
                json!({"name": "Mine", "photo": first, "parts": {"sliders": true, "grade": false}}),
            ),
        )
        .await;
    assert_eq!(error["data"]["reason"], "name_taken");
    let error = desktop
        .error(
            "photo_presets.rename",
            Some(json!({"preset": "builtin:film_warm", "name": "Mine 2"})),
        )
        .await;
    assert_eq!(error["data"]["reason"], "builtin");
    // Nothing of the library is in the project.
    assert!(!project(&mut desktop).await.to_string().contains("pp1"));

    // Exported to a file and imported back, under a new id and a free name.
    let file = library.path().join("out.json");
    let exported = desktop
        .result(
            "photo_presets.export",
            Some(json!({"presets": ["pp1", "builtin:bw_soft"], "path": file})),
        )
        .await;
    assert_eq!(exported["presets"], 2);
    let imported = desktop
        .result("photo_presets.import", Some(json!({"path": file})))
        .await;
    let names: Vec<&str> = imported["imported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|each| each["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Mine (2)", "Soft B&W"]);
    drop((desktop, agent));

    // Another project of the same user lists them, and a deletion is no step of its history.
    let other_dir = project_dir();
    let other = engine_with(other_dir.path(), library.path()).await;
    let mut desktop = other.client("desktop").await;
    let listed = desktop.result("photo_presets.list", None).await;
    assert_eq!(listed["presets"].as_array().unwrap().len(), 27);
    let renamed = desktop
        .result(
            "photo_presets.rename",
            Some(json!({"preset": "pp1", "name": "Mine at dusk"})),
        )
        .await;
    assert_eq!(renamed["name"], "Mine at dusk");
    let deleted = desktop
        .result("photo_presets.delete", Some(json!({"preset": "pp1"})))
        .await;
    assert_eq!(deleted, json!({"deleted": "pp1"}));
    let undone = desktop.result("history.undo", None).await;
    assert_eq!(undone["done"], Value::Null);
    // Previews of a photo whose file is not there are refused as its picture is.
    let (photo, _) = two_photos(&mut desktop).await;
    let error = desktop
        .error(
            "photo.preset_thumbnails",
            Some(json!({"photo": photo, "presets": ["builtin:film_warm"]})),
        )
        .await;
    assert_eq!(error["code"], -32002, "{error}");
}
