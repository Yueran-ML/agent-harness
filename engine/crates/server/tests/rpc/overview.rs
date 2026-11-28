//! A project in short and by pages through the real engine connection: `project.summary`
//! counts what the project holds, `timeline.clips` and `media.list` give each clip and each
//! media once, a page at a time, with their filters, their cap and their refusals.
use columbina_model::project::{Bin, Clip, Cue, Track, TrackKind};
use columbina_model::shared::shared;
use columbina_model::{Project, Time};
use serde_json::{json, Value};

use super::{engine, project, project_dir, Client};

/// The clips of `V1`, of `A1`, and the cues of `S1` of [`film`].
const PICTURE: usize = 250;
const SOUND: usize = 30;
const CUES: usize = 5;
/// The rows of a page at most, as `PROTOCOL.md` says it.
const MOST: usize = 200;

/// A project of one timeline: 250 clips of picture, ten frames each, every fiftieth from the
/// seventh named `Interview n`; 30 clips of sound, ten frames each, the even ones of `m2`; five
/// cues, fifty frames each, a hundred frames apart; six media, `m2` and `m3` in the bin `b1`,
/// `m4` in `b2`, which is in `b1`, and the others in no bin.
fn film() -> Project {
    let mut film = Project::sample();
    let source_in = Time {
        ticks: 0,
        scale: 15360,
    };
    for at in 2..=6 {
        let mut media = film.media[0].clone();
        media.id = format!("m{at}");
        media.path = format!("C:/media/reel_{at}.mov");
        media.name = format!("reel_{at}.mov");
        media.bin = match at {
            2 | 3 => Some("b1".to_owned()),
            4 => Some("b2".to_owned()),
            _ => None,
        };
        film.media.push(media);
    }
    film.bins = vec![
        Bin {
            id: "b1".to_owned(),
            name: "Rushes".to_owned(),
            parent: None,
        },
        Bin {
            id: "b2".to_owned(),
            name: "Sound".to_owned(),
            parent: Some("b1".to_owned()),
        },
    ];
    let picture = (0..PICTURE)
        .map(|at| {
            let start = i64::try_from(at).unwrap() * 10;
            let mut clip = Clip::of_media(format!("c{}", 10 + at), "m1", source_in, start, 10);
            if at % 50 == 7 {
                clip.name = Some(format!("Interview {at}"));
            }
            clip
        })
        .collect();
    let sound = (0..SOUND)
        .map(|at| {
            let start = i64::try_from(at).unwrap() * 10;
            let media = if at % 2 == 0 { "m2" } else { "m1" };
            Clip::of_media(format!("c{}", 500 + at), media, source_in, start, 10)
        })
        .collect();
    let mut subtitles = Track::new("S1", TrackKind::Subtitle);
    subtitles.cues = (0..CUES)
        .map(|at| Cue {
            id: format!("q{}", 800 + at),
            start: i64::try_from(at).unwrap() * 100,
            length: 50,
            text: format!("Hello there {at}"),
            words: Vec::new(),
        })
        .collect();
    film.timelines[0].tracks = shared(vec![
        Track::new("V1", TrackKind::Video).with_clips(picture),
        Track::new("A1", TrackKind::Audio).with_clips(sound),
        subtitles,
    ]);
    film.next_id = 1000;
    film
}

/// A client of an engine that opened [`film`], after its hello.
async fn opened(dir: &tempfile::TempDir) -> (super::Engine, Client) {
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&film()).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = Client::connect(&engine.address).await;
    client.hello("agent").await;
    (engine, client)
}

/// The ids of the rows of a page.
fn ids(rows: &Value) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn the_summary_counts_what_the_project_holds_at_the_revision_that_it_is_at() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let whole = project(&mut client).await;
    let told = client.result("project.summary", None).await;
    assert_eq!(told["revision"], whole["revision"]);
    assert_eq!(
        told["counts"],
        json!({
            "timelines": 1,
            "tracks": {"video": 1, "audio": 1, "subtitle": 1},
            "clips": PICTURE + SOUND,
            "cues": CUES,
            "media": 6,
            "bins": 2,
            "markers": 0,
            "groups": 0,
        })
    );
    let timeline = &whole["project"]["timelines"][0];
    let row = &told["timelines"][0];
    for same in ["id", "name", "rate", "width", "height"] {
        assert_eq!(row[same], timeline[same], "{same}");
    }
    assert_eq!(row["frames"], 2500);
    assert_eq!(row["markers"], 0);
    assert!(
        row.get("start_timecode").is_none(),
        "a start that the project does not write"
    );
    assert_eq!(
        row["tracks"],
        json!([
            {"id": "V1", "kind": "video", "name": "V1", "clips": PICTURE, "from": 0, "to": 2500},
            {"id": "A1", "kind": "audio", "name": "A1", "clips": SOUND, "from": 0, "to": 300},
            {"id": "S1", "kind": "subtitle", "name": "S1", "cues": CUES, "from": 0, "to": 450},
        ])
    );
    assert_eq!(
        told["bins"],
        json!([
            {"id": "b1", "name": "Rushes", "parent": null, "media": 2, "bins": 1},
            {"id": "b2", "name": "Sound", "parent": "b1", "media": 1, "bins": 0},
        ])
    );
    assert_eq!(told["media_outside_bins"], 3);
    // Params that are no params are taken; others are refused.
    assert_eq!(
        client.result("project.summary", Some(json!({}))).await,
        told
    );
    let error = client
        .error("project.summary", Some(json!({"timeline": "t1"})))
        .await;
    assert_eq!(error["code"], -32602);
    // A change is counted at its revision.
    client
        .result(
            "transaction.apply",
            Some(json!({"revision": whole["revision"], "ops": [
                {"op": "set_media_slate", "id": "m1", "camera": "A", "scene": "12", "take": "3"},
            ]})),
        )
        .await;
    let after = client.result("project.summary", None).await;
    assert_eq!(after["revision"], project(&mut client).await["revision"]);
    assert_ne!(after["revision"], told["revision"]);
    assert_eq!(after["counts"], told["counts"]);
}

#[tokio::test]
async fn the_pages_of_a_timeline_give_each_clip_and_cue_once_as_the_project_writes_it() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let whole = project(&mut client).await;
    let mut expected = Vec::new();
    for track in whole["project"]["timelines"][0]["tracks"]
        .as_array()
        .unwrap()
    {
        let rows = track.get("clips").or_else(|| track.get("cues")).unwrap();
        for row in rows.as_array().unwrap() {
            let mut row = row.clone();
            row["track"] = track["id"].clone();
            expected.push(row);
        }
    }
    assert_eq!(expected.len(), PICTURE + SOUND + CUES);
    let mut got = Vec::new();
    let mut sizes = Vec::new();
    loop {
        let page = client
            .result(
                "timeline.clips",
                Some(json!({"timeline": "t1", "offset": got.len(), "limit": 100})),
            )
            .await;
        assert_eq!(page["revision"], whole["revision"]);
        assert_eq!(page["total"], expected.len());
        let rows = page["clips"].as_array().unwrap().clone();
        if rows.is_empty() {
            break;
        }
        sizes.push(rows.len());
        got.extend(rows);
    }
    assert_eq!(sizes, [100, 100, 85]);
    assert_eq!(got, expected);
}

#[tokio::test]
async fn a_page_of_clips_holds_two_hundred_at_most_and_nothing_beyond_the_last() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let all = PICTURE + SOUND + CUES;
    let unlimited = client
        .result("timeline.clips", Some(json!({"timeline": "t1"})))
        .await;
    assert_eq!(unlimited["total"], all);
    assert_eq!(unlimited["clips"].as_array().unwrap().len(), MOST);
    let capped = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "limit": 500})),
        )
        .await;
    assert_eq!(capped["clips"], unlimited["clips"]);
    let last = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "offset": all - 5, "limit": 50})),
        )
        .await;
    assert_eq!(
        ids(&last["clips"]),
        ["q800", "q801", "q802", "q803", "q804"]
    );
    let beyond = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "offset": 1000})),
        )
        .await;
    assert_eq!(beyond["total"], all);
    assert_eq!(beyond["clips"], json!([]));
    let counted = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "limit": 0})),
        )
        .await;
    assert_eq!(counted["total"], all);
    assert_eq!(counted["clips"], json!([]));
}

#[tokio::test]
async fn clips_are_left_by_their_track_by_the_frames_they_touch_and_by_a_name_of_no_case() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let sound = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "track": "A1", "limit": 3})),
        )
        .await;
    assert_eq!(sound["total"], SOUND);
    assert_eq!(ids(&sound["clips"]), ["c500", "c501", "c502"]);
    assert_eq!(sound["clips"][0]["track"], "A1");
    // Frames 100 to 119: the clip that ends at 100 and the one that starts at 120 are not there.
    let touched = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "range": {"from": 100, "to": 120}})),
        )
        .await;
    assert_eq!(
        ids(&touched["clips"]),
        ["c20", "c21", "c510", "c511", "q801"]
    );
    assert_eq!(touched["total"], 5);
    let named = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "search": " INTERVIEW "})),
        )
        .await;
    assert_eq!(ids(&named["clips"]), ["c17", "c67", "c117", "c167", "c217"]);
    // The name of the media that a clip is cut from is looked in too.
    let of_media = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "search": "Reel_2"})),
        )
        .await;
    assert_eq!(of_media["total"], SOUND / 2);
    assert_eq!(of_media["clips"][1]["id"], "c502");
    // And the text of a cue.
    let said = client
        .result(
            "timeline.clips",
            Some(json!({"timeline": "t1", "search": "hello there 3"})),
        )
        .await;
    assert_eq!(ids(&said["clips"]), ["q803"]);
    assert_eq!(said["clips"][0]["track"], "S1");
    // Filters narrow together.
    let both = client
        .result(
            "timeline.clips",
            Some(json!({
                "timeline": "t1", "track": "V1", "search": "interview",
                "range": {"from": 0, "to": 1000},
            })),
        )
        .await;
    assert_eq!(ids(&both["clips"]), ["c17", "c67"]);
}

#[tokio::test]
async fn media_are_listed_by_pages_by_their_bin_and_by_their_name_or_path() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let whole = project(&mut client).await;
    let all = client.result("media.list", None).await;
    assert_eq!(all["revision"], whole["revision"]);
    assert_eq!(all["total"], 6);
    assert_eq!(all["media"], whole["project"]["media"]);
    assert_eq!(client.result("media.list", Some(json!({}))).await, all);
    let rushes = client
        .result("media.list", Some(json!({"bin": "b1"})))
        .await;
    assert_eq!(ids(&rushes["media"]), ["m2", "m3"]);
    let outside = client
        .result("media.list", Some(json!({"bin": "root"})))
        .await;
    assert_eq!(ids(&outside["media"]), ["m1", "m5", "m6"]);
    let reels = client
        .result("media.list", Some(json!({"search": "REEL"})))
        .await;
    assert_eq!(reels["total"], 5);
    // `C:/media/…` is in the path of every one.
    let by_path = client
        .result("media.list", Some(json!({"search": "c:/media"})))
        .await;
    assert_eq!(by_path["total"], 6);
    let one = client
        .result("media.list", Some(json!({"bin": "b1", "search": "reel_3"})))
        .await;
    assert_eq!(ids(&one["media"]), ["m3"]);
    let page = client
        .result("media.list", Some(json!({"offset": 4, "limit": 5})))
        .await;
    assert_eq!(ids(&page["media"]), ["m5", "m6"]);
    assert_eq!(page["total"], 6);
}

#[tokio::test]
async fn what_is_not_there_and_what_cannot_be_asked_is_refused_and_says_what_was_missing() {
    let dir = project_dir();
    let (_engine, mut client) = opened(&dir).await;
    let error = client
        .error("timeline.clips", Some(json!({"timeline": "t9"})))
        .await;
    assert_eq!(error["code"], -32602);
    assert_eq!(
        error["data"],
        json!({"reason": "missing", "timeline": "t9"})
    );
    let error = client
        .error(
            "timeline.clips",
            Some(json!({"timeline": "t1", "track": "V9"})),
        )
        .await;
    assert_eq!(error["code"], -32602);
    assert_eq!(
        error["data"],
        json!({"reason": "missing", "timeline": "t1", "track": "V9"})
    );
    let error = client.error("media.list", Some(json!({"bin": "b9"}))).await;
    assert_eq!(error["code"], -32602);
    assert_eq!(error["data"], json!({"reason": "missing", "bin": "b9"}));
    for bad in [
        json!({}),
        json!({"timeline": "t1", "range": {"from": 10, "to": 10}}),
        json!({"timeline": "t1", "range": {"from": -1, "to": 10}}),
        json!({"timeline": "t1", "range": {"from": 0}}),
        json!({"timeline": "t1", "search": "  "}),
        json!({"timeline": "t1", "offset": -1}),
        json!({"timeline": "t1", "limit": "all"}),
        json!({"timeline": "t1", "items": "clips"}),
    ] {
        let error = client.error("timeline.clips", Some(bad.clone())).await;
        assert_eq!(error["code"], -32602, "{bad}");
    }
    for bad in [
        json!({"search": ""}),
        json!({"timeline": "t1"}),
        json!({"limit": -5}),
    ] {
        let error = client.error("media.list", Some(bad.clone())).await;
        assert_eq!(error["code"], -32602, "{bad}");
    }
    // A refusal changes nothing: the project is at the revision that it was at.
    let told = client.result("project.summary", None).await;
    assert_eq!(told["revision"], project(&mut client).await["revision"]);
}
