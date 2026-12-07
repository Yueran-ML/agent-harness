//! Plugins through the real engine: the plugins of this user listed, each as it can be used or
//! why not, and started only when it is needed; a folder read again; a file of a plugin taken
//! in as media through it, and one of Blackmagic RAW refused by the name of the plugin that is
//! not there; and no process of a plugin left behind, however the engine ends. The plugin is
//! the fake one of the tests (`crates/media/fake-plugin`), which cargo builds beside the engine.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{project, project_dir, start_in, Engine, Started, Stderr, WAIT};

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

/// Install the fake plugin in a folder of plugins, as `fake-raw`, started with `args`: its
/// folder.
fn install(plugins: &Path, args: &[&str]) -> PathBuf {
    let dir = plugins.join("fake-raw");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_columbina-fake-plugin"),
        dir.join("fake-raw.exe"),
    )
    .unwrap();
    let manifest = json!({
        "manifest": 1, "id": "fake-raw", "name": "Fake RAW", "version": "0.1.0",
        "executable": "fake-raw.exe", "args": args, "protocol": 1, "vendor": "Columbina",
        "formats": [{"id": "fraw", "name": "Fake RAW", "extensions": ["fraw"]}],
    });
    std::fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
    dir
}

/// How long a file is, 0 where it is not there.
fn length(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |file| file.len())
}

/// Wait until a file is there and holds something.
async fn grows(path: &Path) {
    let deadline = Instant::now() + WAIT;
    while length(path) == 0 {
        assert!(Instant::now() < deadline, "{} is written", path.display());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Whether a file stops growing: the process that beats into it has ended.
async fn stops_growing(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let before = length(path);
        tokio::time::sleep(Duration::from_millis(250)).await;
        if length(path) == before {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
    }
}

/// The plugin of `id` among those that were listed.
fn listed<'a>(listing: &'a Value, id: &str) -> &'a Value {
    listing["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|plugin| plugin["id"] == id)
        .unwrap_or_else(|| panic!("{id} is listed: {listing}"))
}

#[tokio::test]
async fn the_plugins_of_this_user_are_listed_and_started_only_when_they_are_asked_to_be() {
    let plugins = tempfile::tempdir().unwrap();
    let fake = install(plugins.path(), &["--heartbeat", "beat"]);
    std::fs::create_dir_all(plugins.path().join("broken")).unwrap();
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path()).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;

    let listing = desktop.result("plugins.list", None).await;
    assert_eq!(listing["protocol"], 1);
    assert_eq!(
        listing["folder"],
        json!(plugins.path().to_string_lossy()),
        "{listing}"
    );
    assert_eq!(
        *listed(&listing, "fake-raw"),
        json!({
            "id": "fake-raw", "name": "Fake RAW", "version": "0.1.0", "vendor": "Columbina",
            "directory": fake.to_string_lossy(),
            "formats": [{"id": "fraw", "name": "Fake RAW", "extensions": ["fraw"]}],
            "state": "installed", "pids": [],
        })
    );
    let broken = listed(&listing, "broken");
    assert_eq!(
        (&broken["state"], &broken["problem"]),
        (&json!("unusable"), &json!("it has no plugin.json"))
    );
    assert_eq!(listing["known"][0]["plugin"], "blackmagic-raw");
    assert_eq!(listing["known"][0]["installed"], false);
    // Listed, it was not started; an agent is answered the same.
    assert_eq!(agent.result("plugins.list", Some(json!({}))).await, listing);
    assert_eq!(length(&fake.join("beat")), 0);

    // Asked to be, it is started, and says what it can do.
    let started = agent
        .result("plugins.list", Some(json!({"start": true})))
        .await;
    let running = listed(&started, "fake-raw");
    assert_eq!(running["state"], "running", "{running}");
    assert_eq!(running["pids"].as_array().unwrap().len(), 1);
    let said = &running["said"];
    assert_eq!(said["plugin"]["name"], "Fake RAW");
    assert_eq!(said["protocol"], json!({"major": 1, "minor": 0}));
    assert_eq!(said["tiers"], json!(["full", "half", "quarter", "eighth"]));
    assert_eq!(said["gpu"]["active"], "fake-gpu");
    let settings: Vec<&str> = said["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|setting| setting["id"].as_str().unwrap())
        .collect();
    assert_eq!(settings, ["exposure", "tint", "flip", "lift"]);
    assert_eq!(
        said["settings"][0],
        json!({"id": "exposure", "label": "Exposure", "type": "number", "min": -5.0,
               "max": 5.0, "step": 0.01, "default": 0.0, "unit": "stops", "group": "Exposure"})
    );
    grows(&fake.join("beat")).await;
    // The one that cannot be used is as it was; and asked again, the plugin is the same process.
    assert_eq!(listed(&started, "broken")["state"], "unusable");
    let again = desktop
        .result("plugins.list", Some(json!({"start": true})))
        .await;
    assert_eq!(listed(&again, "fake-raw")["pids"], running["pids"]);

    // What `plugins.list` does not take is refused.
    let error = desktop
        .error("plugins.list", Some(json!({"stop": true})))
        .await;
    assert_eq!(error["code"], -32602);
}

#[tokio::test]
async fn a_plugin_installed_while_the_engine_runs_is_found_when_the_folder_is_read_again() {
    let plugins = tempfile::tempdir().unwrap();
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path()).await;
    let mut desktop = engine.client("desktop").await;
    let clip = dir.path().join("a.fraw");
    std::fs::write(&clip, "{}").unwrap();
    assert_eq!(
        desktop.result("plugins.list", None).await["plugins"],
        json!([])
    );
    install(plugins.path(), &[]);
    // Not until the folder is read again.
    assert_eq!(
        desktop.result("plugins.list", None).await["plugins"],
        json!([])
    );
    let found = desktop
        .result("plugins.list", Some(json!({"rescan": true})))
        .await;
    assert_eq!(listed(&found, "fake-raw")["state"], "installed");
    // And its files are read through it from then on.
    let added = desktop
        .result("media.import", Some(json!({"paths": [clip]})))
        .await;
    assert_eq!(added["added"], json!(["m1"]));
}

#[tokio::test]
async fn a_file_of_a_plugin_is_taken_in_through_it_and_one_whose_plugin_is_not_there_is_refused() {
    let plugins = tempfile::tempdir().unwrap();
    install(plugins.path(), &[]);
    let dir = project_dir();
    let engine = engine_with(dir.path(), plugins.path()).await;
    let mut desktop = engine.client("desktop").await;
    let clip = dir.path().join("A001_C003.fraw");
    let said = json!({"width": 128, "height": 72, "frames": 50, "num": 25, "reel": "A001"});
    std::fs::write(&clip, said.to_string()).unwrap();
    let added = desktop
        .result("media.import", Some(json!({"paths": [clip]})))
        .await;
    assert_eq!(added["added"], json!(["m1"]));
    // What the plugin said of the clip is the facts of the media, kept in the project.
    let got = project(&mut desktop).await;
    let facts = &got["project"]["media"][0]["facts"];
    assert_eq!(facts["duration"], json!({"ticks": 50, "scale": 25}));
    assert_eq!(
        facts["video"],
        json!({"width": 128, "height": 72, "rate": {"num": 25, "den": 1}, "codec": "fraw",
               "bits": 12, "rotation": 0})
    );
    assert_eq!(facts["audio"]["channels"], 2);
    assert_eq!(
        facts["timecode"],
        json!({"frame": 86400, "drop_frame": false})
    );
    assert_eq!(facts["reel"], "A001");
    // The plugin was started to read it.
    let listing = desktop.result("plugins.list", None).await;
    assert_eq!(listed(&listing, "fake-raw")["state"], "running");

    // Blackmagic RAW, whose plugin is not installed: refused by the name of that plugin, and
    // nothing is added. The file is an MP4 by its bytes, which libav is never given.
    let braw = dir.path().join("A002_C001.braw");
    std::fs::write(&braw, b"\0\0\0\x18ftypmp42").unwrap();
    let error = desktop
        .error("media.import", Some(json!({"paths": [braw]})))
        .await;
    assert_eq!(error["code"], -32002);
    assert_eq!(error["data"]["reason"], "needs_plugin");
    assert_eq!(
        error["data"]["message"],
        "it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and that \
         plugin is not installed"
    );
    // A clip that the plugin cannot read is refused as media that cannot be read is.
    let broken = dir.path().join("broken.fraw");
    std::fs::write(&broken, "no clip").unwrap();
    let error = desktop
        .error("media.import", Some(json!({"paths": [broken]})))
        .await;
    assert_eq!(error["data"]["reason"], "not_media");
    let media = project(&mut desktop).await["project"]["media"].clone();
    assert_eq!(media.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_plugins_of_an_engine_that_ends_are_ended_with_it() {
    let plugins = tempfile::tempdir().unwrap();
    let fake = install(plugins.path(), &["--heartbeat", "beat"]);
    let dir = project_dir();
    let mut engine = engine_with(dir.path(), plugins.path()).await;
    let mut desktop = engine.client("desktop").await;
    desktop
        .result("plugins.list", Some(json!({"start": true})))
        .await;
    grows(&fake.join("beat")).await;
    drop(desktop);
    drop(engine.child.stdin.take());
    assert_eq!(engine.ended().await, 0);
    assert!(stops_growing(&fake.join("beat")).await);
}

/// The plugin here does not end by itself, when it is told to or when its stdin closes: only
/// what ends it with the engine does, the job of the system that it was put in on Windows, and
/// the reaper of the engine on macOS.
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn the_plugin_of_an_engine_that_is_killed_ends_with_it() {
    let plugins = tempfile::tempdir().unwrap();
    let fake = install(plugins.path(), &["--linger", "--heartbeat", "beat"]);
    let dir = project_dir();
    let mut engine = engine_with(dir.path(), plugins.path()).await;
    let mut desktop = engine.client("desktop").await;
    let started = desktop
        .result("plugins.list", Some(json!({"start": true})))
        .await;
    assert_eq!(listed(&started, "fake-raw")["state"], "running");
    grows(&fake.join("beat")).await;
    // Killed, as by the task manager or the Activity Monitor: it has no time to stop its plugins.
    engine.child.start_kill().unwrap();
    let _ = engine.child.wait().await;
    assert!(
        stops_growing(&fake.join("beat")).await,
        "the plugin goes on: {}",
        engine.stderr()
    );
}

/// What a plugin starts in turn ends with it on macOS too, however the engine ends: each process
/// of a plugin is the first of a process group of its own, and the reaper of the engine kills
/// that group whole, as the plugin is ended by the engine and as the engine is killed. (On
/// Windows the job of the system that the plugin is in holds what it starts as well.) The
/// plugin here lingers, so that the engine that ends kills it itself.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn what_a_plugin_starts_ends_with_it_however_the_engine_ends() {
    for killed in [false, true] {
        let plugins = tempfile::tempdir().unwrap();
        let fake = install(
            plugins.path(),
            &["--linger", "--heartbeat", "beat", "--helper", "helped"],
        );
        let dir = project_dir();
        let mut engine = engine_with(dir.path(), plugins.path()).await;
        let mut desktop = engine.client("desktop").await;
        let started = desktop
            .result("plugins.list", Some(json!({"start": true})))
            .await;
        assert_eq!(listed(&started, "fake-raw")["state"], "running");
        grows(&fake.join("beat")).await;
        grows(&fake.join("helped")).await;
        let stderr = std::sync::Arc::clone(&engine.stderr);
        if killed {
            engine.child.start_kill().unwrap();
            let _ = engine.child.wait().await;
        } else {
            drop(desktop);
            drop(engine.child.stdin.take());
            assert_eq!(engine.ended().await, 0);
        }
        for (file, what) in [
            ("beat", "the plugin"),
            ("helped", "what the plugin started"),
        ] {
            assert!(
                stops_growing(&fake.join(file)).await,
                "{what} goes on after the engine was {}: {}",
                if killed { "killed" } else { "ended" },
                stderr.lock().unwrap()
            );
        }
    }
}
