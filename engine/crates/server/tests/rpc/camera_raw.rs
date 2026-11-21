//! Camera raw through the real engine and the fake plugin of the tests: media of a plugin told
//! of as its plugin is, what is set of its developing set by an operation, read back with what
//! the plugin lets be set, and taken back by an undo.

use std::path::Path;

use serde_json::{json, Value};

use super::{project_dir, start_in, Engine, Started, Stderr};

/// An engine whose plugins are those of the folder `plugins`, which makes no proxies.
async fn engine_with(dir: &Path, plugins: &Path) -> Engine {
    match start_in(
        dir,
        &["--no-proxies"],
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

/// The ids of the settings that a plugin said may be set of a clip.
fn ids(specs: &Value) -> Vec<&str> {
    specs
        .as_array()
        .expect("the settings are a list")
        .iter()
        .filter_map(|spec| spec["id"].as_str())
        .collect()
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one engine and one plugin, asked each thing in turn"
)]
async fn the_camera_raw_of_media_is_told_of_set_by_an_operation_and_taken_back_by_an_undo() {
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path());
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path()).await;
    let mut desktop = engine.client("desktop").await;
    // A project of no camera raw has none to tell of.
    assert_eq!(
        desktop.result("raw.status", None).await,
        json!({"media": []})
    );
    let clip = dir.path().join("A001_C003.fraw");
    let said = json!({"width": 128, "height": 72, "frames": 50, "num": 25});
    std::fs::write(&clip, said.to_string()).unwrap();
    let added = desktop
        .result("media.import", Some(json!({"paths": [clip]})))
        .await;
    assert_eq!(added["added"], json!(["m1"]));
    let plugin = json!({"id": "fake-raw", "name": "Fake RAW"});
    let available = json!({"id": "m1", "state": "available", "plugin": plugin});
    assert_eq!(
        desktop.result("raw.status", None).await,
        json!({ "media": [available] })
    );
    assert_eq!(
        desktop
            .result("raw.status", Some(json!({"probe": true})))
            .await,
        json!({ "media": [available] })
    );

    // Nothing is set yet: the plugin says what may be, and what the camera wrote.
    let got = desktop
        .result("raw.get", Some(json!({"media": "m1"})))
        .await;
    assert_eq!(got["raw"], true);
    assert_eq!(got["source"], "fake-raw");
    assert_eq!(got["state"], available);
    assert_eq!(
        got["settings"],
        json!({"clip": null, "media": null, "project": null, "in_force": {}, "levels": {}})
    );
    let may_be_set = ids(&got["said"]["specs"]);
    assert!(
        may_be_set.contains(&"exposure") && may_be_set.contains(&"tint"),
        "{may_be_set:?}"
    );
    assert_eq!(
        got["said"]["sizes"][0],
        json!({"tier": "full", "width": 128, "height": 72})
    );
    assert_eq!(got["said"]["sizes"][1]["tier"], "half");
    assert_eq!(got["said"]["frames"], 50);

    // The media and the project each set something; the project is told of both.
    let ops = json!([
        {"op": "set_media_raw", "id": "m1", "raw": {"exposure": 1, "tint": "red"}},
        {"op": "set_raw_default", "source": "fake-raw", "raw": {"exposure": -1, "flip": true}},
    ]);
    desktop
        .result("transaction.apply", Some(json!({ "ops": ops })))
        .await;
    let got = desktop
        .result("raw.get", Some(json!({"media": "m1"})))
        .await;
    assert_eq!(
        got["settings"],
        json!({
            "clip": null,
            "media": {"exposure": 1.0, "tint": "red"},
            "project": {"exposure": -1.0, "flip": true},
            "in_force": {"exposure": 1.0, "tint": "red", "flip": true},
            "levels": {"exposure": "media", "tint": "media", "flip": "project"},
        })
    );
    let kept = super::project(&mut desktop).await["project"].clone();
    assert_eq!(
        kept["media"][0]["raw"],
        json!({"exposure": 1.0, "tint": "red"})
    );
    assert_eq!(
        kept["raw"],
        json!({"fake-raw": {"exposure": -1.0, "flip": true}})
    );

    // Settings that cannot be kept are refused, and nothing changes.
    let bad = json!([{"op": "set_media_raw", "id": "m1", "raw": {"Exposure": 1}}]);
    let error = desktop
        .error("transaction.apply", Some(json!({ "ops": bad })))
        .await;
    assert_eq!(error["code"], -32001);

    // An undo takes both back, and the project is written without a word of camera raw.
    desktop.result("history.undo", None).await;
    let got = desktop
        .result("raw.get", Some(json!({"media": "m1"})))
        .await;
    assert_eq!(got["settings"]["media"], Value::Null);
    assert_eq!(got["settings"]["in_force"], json!({}));
    let kept = super::project(&mut desktop).await["project"].clone();
    assert_eq!(kept["media"][0].get("raw"), None);
    assert_eq!(kept.get("raw"), None);

    // What raw.get is asked of is there, or it says what is not.
    let error = desktop.error("raw.get", Some(json!({"media": "m9"}))).await;
    assert_eq!(error["code"], -32602);
    let error = desktop.error("raw.get", Some(json!({}))).await;
    assert_eq!(error["code"], -32602);
}

#[tokio::test]
async fn media_of_a_plugin_that_cannot_be_started_is_told_of_as_failed_and_not_waited_for() {
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path());
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path()).await;
    let mut desktop = engine.client("desktop").await;
    let clip = dir.path().join("A001_C004.fraw");
    std::fs::write(&clip, "{}").unwrap();
    let added = desktop
        .result("media.import", Some(json!({"paths": [clip]})))
        .await;
    assert_eq!(added["added"], json!(["m1"]));
    // The plugin is put in place of one whose program is no program: it cannot be started.
    let folder = plugins.path().join("fake-raw");
    std::fs::write(folder.join("broken.exe"), b"no program").unwrap();
    let manifest = folder.join("plugin.json");
    let mut written: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    written["executable"] = json!("broken.exe");
    std::fs::write(&manifest, written.to_string()).unwrap();
    desktop
        .result("plugins.list", Some(json!({"rescan": true})))
        .await;
    let started = std::time::Instant::now();
    let status = desktop
        .result("raw.status", Some(json!({"probe": true})))
        .await;
    assert!(started.elapsed() < super::WAIT, "it was answered in time");
    let told = &status["media"][0];
    assert_eq!(told["id"], "m1");
    assert_eq!(told["state"], "plugin_failed");
    assert_eq!(told["reason"], "plugin");
    assert_eq!(told["plugin"]["id"], "fake-raw");
    // And what is set is still told, with nothing of what the plugin would say.
    let got = desktop
        .result("raw.get", Some(json!({"media": "m1"})))
        .await;
    assert_eq!(got["state"]["state"], "plugin_failed");
    assert_eq!(got["said"], Value::Null);
}
