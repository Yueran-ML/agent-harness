//! What the jobs of Super Scale left in the `generated/` of a project, as it is opened again.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{add_media, engine, project, project_dir, saved, saved_with_journal, WAIT};

/// The scaled file that the projects of these tests record ([`recorded`]).
const RECORDED: &str = "m1-ss2-0123456789ab.mov";

/// Wait until `done` holds.
async fn until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "it did not come");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The names of what is in the `generated/` of the project in `dir`, in order.
fn generated_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir.join("generated"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Make a project in `dir` that has the files [`RECORDED`] and `others` in its `generated/`, and
/// give the record of the first, which its journal alone holds, as its engine is killed.
async fn recorded(dir: &Path, others: &[&str]) -> Value {
    let generated = dir.join("generated");
    let scaled = json!({
        "path": generated.join(RECORDED), "width": 3840, "height": 2160, "codec": "prores",
        "digest_of_source": "0".repeat(64), "settings": "0123456789abcdef0123456789abcdef",
    });
    let mut engine = engine(dir, &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    // The first change of a new project is written whole, and the next in its journal.
    agent.apply(add_media("C:/media/a.mp4")).await;
    let written = dir.join("project.json");
    until(|| written.is_file()).await;
    std::fs::create_dir(&generated).unwrap();
    for name in [RECORDED].iter().chain(others) {
        std::fs::write(generated.join(name), b"a file").unwrap();
    }
    agent
        .apply(json!([{"op": "set_media_ai", "id": "m1", "scaled": scaled}]))
        .await;
    until(|| saved_with_journal(dir)["media"][0]["ai"]["scaled"] == scaled).await;
    // Killed, as by the task manager, it does not write the project whole as it ends.
    engine.child.start_kill().unwrap();
    let _ = engine.child.wait().await;
    assert_eq!(saved(dir)["media"][0].get("ai"), None);
    scaled
}

#[tokio::test]
async fn opening_sweeps_parts_and_keeps_finished_files_whether_or_not_the_journal_names_them() {
    let dir = project_dir();
    let others = [
        "m1-ss2-0123456789ab.mov.part",
        "m1-ss3-0123456789ab.mov",
        "m2-ss4-0123456789ab.mov.part",
        "talk.mov",
    ];
    let scaled = recorded(dir.path(), &others).await;
    // Gone before the next engine listens.
    let engine = engine(dir.path(), &["--headless"]).await;
    assert_eq!(
        generated_in(dir.path()),
        [RECORDED, "m1-ss3-0123456789ab.mov", "talk.mov"]
    );
    let mut agent = engine.client("agent").await;
    let opened = project(&mut agent).await;
    assert_eq!(opened["project"]["media"][0]["ai"]["scaled"], scaled);
}

#[tokio::test]
async fn a_scaled_file_is_there_again_once_a_project_that_was_opened_elsewhere_is_back() {
    let root = project_dir();
    let [own, elsewhere] = ["own", "elsewhere"].map(|name| root.path().join(name));
    let scaled = recorded(&own, &[]).await;
    // Its folder is moved, and it is opened where no file is at the path that its record says.
    // Nothing of it is changed, so that its journal still says the record as that engine ends.
    until(|| std::fs::rename(&own, &elsewhere).is_ok()).await;
    let moved = engine(&elsewhere, &["--headless", "--idle-seconds", "1"]).await;
    assert_eq!(moved.ended().await, 0);
    assert_eq!(generated_in(&elsewhere), [RECORDED]);
    // Moved back, the file is at that path again.
    until(|| std::fs::rename(&elsewhere, &own).is_ok()).await;
    let back = engine(&own, &["--headless"]).await;
    assert_eq!(generated_in(&own), [RECORDED]);
    let mut agent = back.client("agent").await;
    let opened = project(&mut agent).await;
    assert_eq!(opened["project"]["media"][0]["ai"]["scaled"], scaled);
}
