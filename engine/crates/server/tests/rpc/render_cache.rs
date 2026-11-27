//! The render cache through the real engine: the marks of a clip and the settings of the
//! project set and undone, the permit of work done unasked as the desktop tells of the user,
//! the room of the cache folder of a project, counted and cleaned, and a render of the sequence
//! cache asked for.

use columbina_model::Project;
use serde_json::json;

use super::{engine, project, project_dir, Client};

#[tokio::test]
async fn the_marks_of_a_clip_and_the_settings_of_the_cache_are_set_and_undone_in_a_step_each() {
    let dir = project_dir();
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&Project::sample()).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    client
        .result(
            "transaction.apply",
            Some(json!({"revision": before["revision"], "ops": [
                {"op": "set_clip_cache", "timeline": "t1", "clip": "c1",
                 "cache": {"fusion_output": "on"}},
                {"op": "set_cache_settings", "settings": {"mode": "user"}},
            ]})),
        )
        .await;
    let set = project(&mut client).await;
    let clip = &set["project"]["timelines"][0]["tracks"][0]["clips"][0];
    assert_eq!(clip["cache"], json!({"fusion_output": "on"}));
    assert_eq!(set["project"]["cache"], json!({"mode": "user"}));
    client.result("history.undo", None).await;
    let undone = project(&mut client).await;
    assert_eq!(undone["project"], before["project"]);
}

#[tokio::test]
async fn work_done_unasked_is_allowed_only_once_the_desktop_says_the_user_has_stopped_in_front() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let status = client.result("cache.status", None).await;
    assert_eq!(
        status["background"],
        json!({"allowed": false, "why": "not_told", "paused": false})
    );
    let busy = client
        .result("app.presence", Some(json!({"front": true, "idle_ms": 0})))
        .await;
    assert_eq!(busy["why"], "busy");
    let allowed = client
        .result(
            "app.presence",
            Some(json!({"front": true, "idle_ms": 30_000})),
        )
        .await;
    assert_eq!(allowed["allowed"], true);
    let paused = client
        .result("background.pause", Some(json!({"paused": true})))
        .await;
    assert_eq!(paused["why"], "paused");
    let behind = client
        .result("background.pause", Some(json!({"paused": false})))
        .await;
    assert_eq!(behind["allowed"], true);
    let behind = client
        .result(
            "app.presence",
            Some(json!({"front": false, "idle_ms": 30_000})),
        )
        .await;
    assert_eq!(behind["why"], "behind");
}

#[tokio::test]
async fn the_cache_folder_is_counted_by_kind_and_the_thumbnails_and_waveforms_are_cleaned() {
    let dir = project_dir();
    let cache = dir.path().join("cache");
    std::fs::create_dir_all(cache.join("thumbs")).unwrap();
    std::fs::create_dir_all(cache.join("waveforms")).unwrap();
    std::fs::write(cache.join("thumbs").join("m1-a.png"), [0u8; 100]).unwrap();
    std::fs::write(cache.join("waveforms").join("m1-b.bin"), [0u8; 60]).unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let status = client.result("cache.status", None).await;
    assert_eq!(status["used"]["thumbnails"], 100);
    assert_eq!(status["used"]["waveforms"], 60);
    assert_eq!(status["project_bytes"], 100_u64 * 1024 * 1024 * 1024);
    assert_eq!(status["free_bytes"], 20_u64 * 1024 * 1024 * 1024);
    assert_ne!(status["volume_free"], json!(null));
    let cleaned = client
        .result("cache.clean", Some(json!({"what": "analysis"})))
        .await;
    assert_eq!(
        (cleaned["deleted"].clone(), cleaned["bytes"].clone()),
        (json!(2), json!(160))
    );
    assert_eq!(cleaned["used"]["thumbnails"], 0);
    let refused = client
        .error("cache.budget", Some(json!({"project_bytes": 1000})))
        .await;
    assert_eq!(refused["code"], -32602);
    let set = client
        .result(
            "cache.budget",
            Some(json!({"project_bytes": 5_u64 * 1024 * 1024 * 1024})),
        )
        .await;
    assert_eq!(set["project_bytes"], 5_u64 * 1024 * 1024 * 1024);
}

#[tokio::test]
async fn a_render_of_the_sequence_cache_is_asked_for_by_its_frames_and_never_with_clips() {
    let dir = project_dir();
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&Project::sample()).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let both = client
        .error("cache.render", Some(json!({"span": true, "clips": ["c1"]})))
        .await;
    assert_eq!(both["code"], -32602);
    let backwards = client
        .error(
            "cache.render",
            Some(json!({"span": true, "from": 10, "to": 10})),
        )
        .await;
    assert_eq!(backwards["code"], -32602);
    let asked = client
        .result(
            "cache.render",
            Some(json!({"span": true, "from": 0, "to": 10})),
        )
        .await;
    assert_eq!(asked["job"], "cache-1");
    assert_eq!(asked["state"], "running");
}
