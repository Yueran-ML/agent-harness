//! A multicam clip made of media through the real engine connection (`multicam.create`): laid
//! by timecode in one step to undo, with the media that could not be laid told.
use columbina_model::{Project, Timecode};
use serde_json::json;

use super::{engine, project, project_dir, Client};

#[tokio::test]
async fn a_multicam_clip_is_made_by_timecode_in_one_step_and_media_without_one_is_told() {
    let dir = project_dir();
    let mut sample = Project::sample();
    sample.media[0].facts.timecode = Some(Timecode {
        frame: 90_050,
        drop_frame: false,
    });
    let mut second = sample.media[0].clone();
    second.id = "m50".into();
    second.path = "C:/media/second.mp4".into();
    second.name = "second.mp4".into();
    second.facts.timecode = Some(Timecode {
        frame: 90_000,
        drop_frame: false,
    });
    let mut third = second.clone();
    third.id = "m51".into();
    third.path = "C:/media/third.mp4".into();
    third.name = "third.mp4".into();
    third.facts.timecode = None;
    sample.media.extend([second, third]);
    sample.next_id = 60;
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    let made = client
        .result(
            "multicam.create",
            Some(json!({
                "revision": before["revision"],
                "media": ["m1", "m50", "m51"],
                "sync": "timecode",
                "name": "Interview",
                "angle_names": "name",
            })),
        )
        .await;
    assert_eq!(
        made["unsynced"],
        json!([{"media": "m51", "reason": "no_timecode"}])
    );
    let id = made["timeline"].as_str().unwrap().to_owned();
    let after = project(&mut client).await;
    let timelines = after["project"]["timelines"].as_array().unwrap();
    let container = timelines.iter().find(|t| t["id"] == id.as_str()).unwrap();
    assert_eq!(container["name"], "Interview");
    let names: Vec<&str> = container["multicam"]["angles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|angle| angle["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, [sample.media[0].name.as_str(), "second.mp4"]);
    // `m50` is the earliest: the multicam clip starts at its timecode, and `m1` two seconds in.
    assert_eq!(container["start_timecode"]["frame"], 90_000);
    let starts: Vec<(String, i64)> = container["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|track| track["kind"] == "video")
        .map(|track| {
            let clip = &track["clips"][0];
            let media = clip["source"]["media"].as_str().unwrap().to_owned();
            (media, clip["start"].as_i64().unwrap())
        })
        .collect();
    assert_eq!(starts, [("m1".to_owned(), 50), ("m50".to_owned(), 0)]);
    client.result("history.undo", None).await;
    let undone = project(&mut client).await;
    assert_eq!(
        undone["project"]["timelines"],
        before["project"]["timelines"]
    );
}

#[tokio::test]
async fn a_multicam_clip_of_media_that_none_can_be_laid_is_refused_and_nothing_changes() {
    let dir = project_dir();
    let sample = Project::sample();
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    let before = project(&mut client).await;
    let refused = client
        .error(
            "multicam.create",
            Some(json!({"media": ["m1"], "sync": "in"})),
        )
        .await;
    assert_eq!(refused["data"]["reason"], "unsynced");
    let missing = client
        .error(
            "multicam.create",
            Some(json!({"media": ["m9"], "sync": "timecode"})),
        )
        .await;
    assert_eq!(missing["data"]["reason"], "missing");
    let after = project(&mut client).await;
    assert_eq!(after["project"], before["project"]);
}
