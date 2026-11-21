//! The camera, angle, scene, shot and take of media through the real engine connection.
use columbina_model::Project;
use serde_json::json;

use super::{engine, project, project_dir, Client};

#[tokio::test]
async fn the_slates_of_many_media_are_set_in_one_step_told_with_the_media_and_undone_at_once() {
    let dir = project_dir();
    let mut sample = Project::sample();
    let mut second = sample.media[0].clone();
    second.id = "m50".into();
    second.path = "C:/media/second.mp4".into();
    second.name = "second.mp4".into();
    sample.media.push(second);
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    assert!(before["project"]["media"][0].get("slate").is_none());
    client
        .result(
            "transaction.apply",
            Some(json!({"revision": before["revision"], "ops": [
                {"op": "set_media_slate", "id": "m1", "camera": "A", "scene": "12", "take": "3"},
                {"op": "set_media_slate", "id": "m50", "camera": "B", "scene": "12", "take": "3"},
            ]})),
        )
        .await;
    let set = project(&mut client).await;
    assert_eq!(
        set["project"]["media"][0]["slate"],
        json!({"camera": "A", "scene": "12", "take": "3"})
    );
    assert_eq!(
        set["project"]["media"][1]["slate"],
        json!({"camera": "B", "scene": "12", "take": "3"})
    );
    assert_eq!(set["project"]["timelines"], before["project"]["timelines"]);
    client.result("history.undo", None).await;
    let undone = project(&mut client).await;
    assert_eq!(undone["project"]["media"], before["project"]["media"]);
}
