//! What the jobs of Super Scale left in the `generated/` of a project, as it is opened again.

use std::time::{Duration, Instant};

use serde_json::json;

use super::{add_media, engine, project, project_dir, saved, saved_with_journal, WAIT};

/// Wait until `done` holds.
async fn until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "it did not come");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn what_super_scale_left_goes_as_a_project_is_opened_but_not_what_its_journal_names() {
    let dir = project_dir();
    let generated = dir.path().join("generated");
    let recorded = "m1-ss2-0123456789ab.mov";
    let scaled = json!({
        "path": generated.join(recorded), "width": 3840, "height": 2160, "codec": "prores",
        "digest_of_source": "0".repeat(64), "settings": "0123456789abcdef0123456789abcdef",
    });
    {
        let mut engine = engine(dir.path(), &["--headless"]).await;
        let mut agent = engine.client("agent").await;
        // The first change of a new project is written whole, and the next in its journal.
        agent.apply(add_media("C:/media/a.mp4")).await;
        let written = dir.path().join("project.json");
        until(|| written.is_file()).await;
        std::fs::create_dir(&generated).unwrap();
        for name in [
            recorded,
            "m1-ss2-0123456789ab.mov.part",
            "m1-ss3-0123456789ab.mov",
            "m2-ss4-0123456789ab.mov.part",
            "talk.mov",
        ] {
            std::fs::write(generated.join(name), b"a file").unwrap();
        }
        agent
            .apply(json!([{"op": "set_media_ai", "id": "m1", "scaled": scaled}]))
            .await;
        until(|| saved_with_journal(dir.path())["media"][0]["ai"]["scaled"] == scaled).await;
        // Killed, as by the task manager, it does not write the project whole as it ends.
        engine.child.start_kill().unwrap();
        let _ = engine.child.wait().await;
        assert_eq!(saved(dir.path())["media"][0].get("ai"), None);
    }
    // Gone before the next engine listens.
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut left: Vec<_> = std::fs::read_dir(&generated)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, [recorded, "talk.mov"]);
    let mut agent = engine.client("agent").await;
    let opened = project(&mut agent).await;
    assert_eq!(opened["project"]["media"][0]["ai"]["scaled"], scaled);
}
