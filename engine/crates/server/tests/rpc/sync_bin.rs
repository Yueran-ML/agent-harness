//! The Sync Bin and Source Overwrite through the real engine connection: `timeline.sync_bin`
//! lists the media in sync with the clip under the playhead, each with its frame there, and the
//! edit `source_overwrite` puts one of them over that clip in sync, as one step of undo, or is
//! refused with a reason that the desktop words.
use columbina_model::{Project, Timecode};
use serde_json::{json, Value};

use super::{engine, project, project_dir, Client};

/// The sample, its m1 at `01:00:00:00` on the clock, with m2, a camera like it of camera `B`
/// that began 25 frames after it, and m3 like it with no timecode.
fn shoot() -> Project {
    let mut shoot = Project::sample();
    shoot.media[0].facts.timecode = Some(Timecode {
        frame: 90_000,
        drop_frame: false,
    });
    for (id, timecode) in [("m2", Some(90_025)), ("m3", None)] {
        let mut media = shoot.media[0].clone();
        id.clone_into(&mut media.id);
        media.path = format!("C:/media/{id}.mov");
        media.name = format!("{id}.mov");
        media.facts.timecode = timecode.map(|frame| Timecode {
            frame,
            drop_frame: false,
        });
        if id == "m2" {
            media.slate.camera = Some("B".to_owned());
        }
        shoot.media.push(media);
    }
    shoot.next_id = 100;
    shoot
}

/// A client of an engine that opened [`shoot`], after its hello.
async fn opened(dir: &tempfile::TempDir) -> (super::Engine, Client) {
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&shoot()).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    (engine, client)
}

/// The clips of a track of the first timeline: start, length and where each begins.
fn spans(project: &Value, track: &str) -> Vec<(i64, i64, i64)> {
    project["project"]["timelines"][0]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == track)
        .map(|row| {
            row["clips"]
                .as_array()
                .unwrap()
                .iter()
                .map(|clip| {
                    (
                        clip["start"].as_i64().unwrap(),
                        clip["length"].as_i64().unwrap(),
                        clip["source"]["in"]["ticks"].as_i64().unwrap(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn the_sync_bin_lists_the_media_in_sync_and_source_overwrite_puts_one_in_sync() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let told = client
        .result(
            "timeline.sync_bin",
            Some(json!({"timeline": "t1", "at": 40})),
        )
        .await;
    assert_eq!(told["reference"]["clip"], "c1");
    assert_eq!(told["total"], 2);
    // Camera B first, at its frame 15; then m1, the media of the clip under the playhead.
    assert_eq!(told["media"][0]["media"], "m2");
    assert_eq!(told["media"][0]["frame"], 15);
    assert_eq!(told["media"][0]["camera"], "B");
    assert_eq!(told["media"][1]["media"], "m1");
    assert_eq!(told["media"][1]["current"], true);
    let before = project(&mut client).await;
    // m2 from its frame 15 (15 * 15360 / 25 ticks) is put at 40, on a new track above V1, and
    // its sound on a new one beside A1.
    let from = 15 * 15360 / 25;
    client
        .result(
            "transaction.apply",
            Some(json!({"revision": before["revision"], "ops": [{
                "edit": "source_overwrite", "timeline": "t1", "at": 40,
                "source": {"kind": "media", "media": "m2", "from": {"ticks": from, "scale": 15360}, "length": 20},
            }]})),
        )
        .await;
    let after = project(&mut client).await;
    let tracks = after["project"]["timelines"][0]["tracks"]
        .as_array()
        .unwrap();
    assert_eq!(tracks.len(), 4);
    let top = tracks.iter().rfind(|row| row["kind"] == "video").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(spans(&after, &top), [(40, 20, from)]);
    // One step of undo takes it back.
    client.result("history.undo", None).await;
    let undone = project(&mut client).await;
    assert_eq!(
        undone["project"]["timelines"],
        before["project"]["timelines"]
    );
}

#[tokio::test]
async fn source_overwrite_is_refused_with_a_reason_for_media_out_of_sync() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let refusal = |media: &str, at: i64| {
        json!({"ops": [{
            "edit": "source_overwrite", "timeline": "t1", "at": at,
            "source": {"kind": "media", "media": media, "length": 10},
        }]})
    };
    for (media, at, reason) in [
        ("m3", 40, "no_timecode"),
        ("m2", 10, "no_match"),
        ("m2", 400, "nothing_at"),
    ] {
        let error = client
            .error("transaction.apply", Some(refusal(media, at)))
            .await;
        assert_eq!(error["data"]["reason"], reason, "{error}");
    }
    let told = client
        .result(
            "timeline.sync_bin",
            Some(json!({"timeline": "t1", "at": 400})),
        )
        .await;
    assert_eq!(told["reference"], Value::Null);
    assert_eq!(told["why"], "nothing_at");
}
