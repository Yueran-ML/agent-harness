//! The render queue and the render presets through the real engine (plan of phase 5, T9 and
//! T10): presets listed, saved and applied to a timeline; jobs made of what a preset gives,
//! kept beside the project and found by the next engine; and, where there is a card, jobs
//! rendered one at a time by the project as it is when each starts, stopped, tried again, and
//! told of as the queue's own.

use std::path::Path;

use serde_json::{json, Value};

use super::{clip, project, project_dir, start_in, Client, Engine, Started, Stderr, WAIT};

async fn engine_with(dir: &Path, presets: &Path) -> Engine {
    match start_in(
        dir,
        &["--headless", "--no-proxies", "--idle-seconds", "1"],
        Stderr::Read,
        &[("COLUMBINA_RENDER_PRESETS", presets.as_os_str())],
    )
    .await
    {
        Started::Listening(engine) => *engine,
        Started::Ended { code, stderr } => panic!("the engine ended with {code}: {stderr}"),
    }
}

/// A timeline named Export, 320 by 180 at 25 frames a second, of a red clip of `length` frames:
/// its id.
async fn timeline(client: &mut Client, length: i64) -> Value {
    let mut color = clip("$color", "unused", 0, length);
    color["source"] = json!({"kind":"color", "color":"#ff0000ff"});
    client
        .apply(json!([{"op":"add_timeline", "timeline":{
            "id":"$t", "name":"Export", "width":320, "height":180,
            "rate":{"num":25,"den":1}, "sample_rate":48000,
            "tracks":[{"id":"$v", "kind":"video", "name":"Picture", "enabled":true,
                "locked":false, "clips":[color], "transitions":[]}]
        }}]))
        .await["names"]["$t"]
        .clone()
}

/// The next message that `wanted` picks, of those that came already and those that come. No
/// export of the queue is ever told as `render.progress`.
async fn told(client: &mut Client, wanted: impl Fn(&Value) -> bool) -> Value {
    let mut pending = client.take_notifications().into_iter();
    tokio::time::timeout(WAIT, async {
        loop {
            let message = match pending.next() {
                Some(message) => message,
                None => client.message().await,
            };
            assert_ne!(message["method"], "render.progress", "{message}");
            if wanted(&message) {
                return message["params"].clone();
            }
        }
    })
    .await
    .expect("the queue tells")
}

/// The next `render.queue.progress` of job `job` that says `state`.
async fn progress(client: &mut Client, job: &str, state: &str) -> Value {
    told(client, |message| {
        message["method"] == "render.queue.progress"
            && message["params"]["job"] == job
            && message["params"]["state"] == state
    })
    .await
}

/// The table as its file has it.
fn file(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("renders.json")).unwrap()).unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one story through two engines")]
async fn jobs_are_made_of_presets_kept_beside_the_project_and_found_by_the_next_engine() {
    let library = tempfile::tempdir().unwrap();
    let dir = project_dir();
    let output = project_dir();
    let engine = engine_with(dir.path(), library.path()).await;
    let mut client = engine.client("agent").await;
    let timeline = timeline(&mut client, 50).await;

    // The presets of the studio, and one of the user's, kept as a file of its own.
    let listed = client.result("render.presets.list", None).await;
    let presets = listed["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 15);
    assert_eq!(presets[0]["id"], "builtin:bilibili_1080p");
    assert_eq!(presets[0]["builtin"], true);
    assert_eq!(listed["unusable"], json!([]));
    client.take_notifications();
    let saved = client
        .result(
            "render.presets.save",
            Some(json!({
                "name": "Mine", "extension": "mov",
                "settings": {"codec": "prores", "quality": "high", "profile": "lt"},
            })),
        )
        .await;
    assert_eq!(saved["id"], "Mine");
    assert_eq!(saved["group"], "user");
    assert!(library.path().join("Mine.json").is_file());
    let notes = client.take_notifications();
    assert!(
        notes
            .iter()
            .any(|note| note["method"] == "render.presets.changed"),
        "told before it is answered: {notes:?}"
    );
    let listed = client.result("render.presets.list", None).await;
    assert_eq!(listed["presets"].as_array().unwrap().len(), 16);
    assert_eq!(listed["presets"][15], saved);
    let refused = client
        .error(
            "render.presets.save",
            Some(json!({
                "name": "Bound", "extension": "mov",
                "settings": {"codec": "prores", "quality": "high", "path": "C:/film.mov"},
            })),
        )
        .await;
    assert_eq!(
        (refused["code"].as_i64(), &refused["data"]["reason"]),
        (Some(-32602), &json!("settings"))
    );

    // Applied to the timeline, it gives the settings of an export of it.
    let applied = client
        .result(
            "render.presets.apply",
            Some(json!({"preset": "Mine", "timeline": timeline})),
        )
        .await;
    assert_eq!(applied["preset"], "Mine");
    assert_eq!(applied["extension"], "mov");
    assert_eq!(applied["warnings"], json!([]));
    assert_eq!(
        applied["settings"],
        json!({"timeline": timeline, "codec": "prores", "quality": "high", "profile": "lt"})
    );
    let vertical = client
        .result(
            "render.presets.apply",
            Some(json!({"preset": "builtin:douyin_vertical", "timeline": timeline})),
        )
        .await;
    assert_eq!(vertical["warnings"][0]["warning"], "crop");
    assert_eq!(vertical["settings"]["size"]["scaling"], "fill");
    let missing = client
        .error(
            "render.presets.apply",
            Some(json!({"preset": "Mine", "timeline": "t99"})),
        )
        .await;
    assert_eq!(missing["data"]["reason"], "missing");

    // Two jobs of the one timeline, added at once: the queue is beside the project, and no
    // step of its history.
    let revision = project(&mut client).await["revision"].clone();
    let mut first = applied["settings"].clone();
    first["path"] = json!(output.path().join("{timeline}_{preset}.mov"));
    let mut second = first.clone();
    second["path"] = json!(output.path().join("{timeline}_{counter}.mov"));
    client.take_notifications();
    let added = client
        .result(
            "render.queue.add",
            Some(json!({
                "jobs": [
                    {"settings": first, "preset": "Mine"},
                    {"settings": second, "name": "Second"},
                ],
                "utc_offset": 480,
            })),
        )
        .await;
    let jobs = added["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0]["id"], "job-1");
    assert_eq!(jobs[0]["name"], "Export");
    assert_eq!(jobs[0]["status"], "queued");
    assert_eq!(jobs[0]["preset"], "Mine");
    assert_eq!(
        jobs[0]["output"],
        json!(output.path().join("Export_Mine.mov"))
    );
    assert_eq!(
        jobs[0]["settings"]["path"], first["path"],
        "the pattern is kept"
    );
    assert_eq!(jobs[1]["name"], "Second");
    assert_eq!(
        jobs[1]["output"],
        json!(output.path().join("Export_001.mov"))
    );
    let changed = told(&mut client, |message| {
        message["method"] == "render.queue.changed"
    })
    .await;
    assert_eq!(changed["jobs"], added["jobs"]);
    assert_eq!(changed["running"], false);
    assert_eq!(changed["serial"], 1);
    assert_eq!(file(dir.path())["jobs"], added["jobs"]);
    assert_eq!(file(dir.path())["format"], 1);
    assert_eq!(project(&mut client).await["revision"], revision);
    assert_eq!(client.result("render.queue.list", None).await, changed);

    // What cannot be is refused, and nothing is kept of it.
    let twice = client
        .error(
            "render.queue.add",
            Some(json!({"jobs": [{"settings": first, "preset": "Mine"}]})),
        )
        .await;
    assert_eq!(twice["code"], -32001);
    assert_eq!(twice["data"]["reason"], "duplicate");
    assert_eq!(twice["data"]["job"], "job-1");
    let mut unknown = first.clone();
    unknown["path"] = json!(output.path().join("{timeline}_{shot}.mov"));
    let variable = client
        .error(
            "render.queue.add",
            Some(json!({"jobs": [{"settings": unknown}]})),
        )
        .await;
    assert_eq!(variable["code"], -32602);
    assert_eq!(variable["data"]["reason"], "variable");
    assert_eq!(variable["data"]["variable"], "shot");
    assert_eq!(variable["data"]["index"], 0);
    let nothing = client
        .error("render.queue.start", Some(json!({"jobs": ["job-9"]})))
        .await;
    assert_eq!(nothing["data"]["reason"], "missing");

    // The name of a job is worked out before it is added, by the rules that add it, and what
    // is in its way is answered: here, the job that writes that file already.
    let named = client
        .result(
            "render.queue.name",
            Some(json!({"settings": first, "preset": "Mine", "utc_offset": 480})),
        )
        .await;
    let film = json!(output.path().join("Export_Mine.mov"));
    assert_eq!(named["name"], "Export_Mine.mov");
    assert_eq!(named["path"], film);
    assert_eq!(named["output"], film);
    assert_eq!(named["files"], json!([film]));
    assert_eq!(named["variables"], json!(["timeline", "preset"]));
    assert_eq!(named["exists"], json!([]));
    assert_eq!(named["duplicate"], "job-1");
    let own = client
        .result(
            "render.queue.name",
            Some(json!({"settings": first, "preset": "Mine", "job": "job-1"})),
        )
        .await;
    assert_eq!(own["duplicate"], Value::Null);
    let no_name = client
        .error("render.queue.name", Some(json!({"settings": unknown})))
        .await;
    assert_eq!(no_name["data"]["reason"], "variable");
    // Each clip as a file of its own: what is of each clip is handed on to the export, which
    // says the films, and the job is shown to write into their folder.
    let mut each = applied["settings"].clone();
    each["mode"] = json!("clips");
    each["path"] = json!(output.path().join("{timeline}_{index}_{track}.mov"));
    let named = client
        .result("render.queue.name", Some(json!({"settings": each})))
        .await;
    let films = json!([output.path().join("Export_001_V1.mov")]);
    assert_eq!(named["clips_name"], "Export_{index}_{track}");
    assert_eq!(named["output"], json!(output.path()));
    assert_eq!(named["files"], films);
    let clips = client
        .result(
            "render.queue.add",
            Some(json!({"jobs": [{"settings": each}]})),
        )
        .await;
    assert_eq!(clips["jobs"][0]["id"], "job-3");
    assert_eq!(clips["jobs"][0]["output"], json!(output.path()));
    assert_eq!(clips["jobs"][0]["files"], films);
    let mut one = applied["settings"].clone();
    one["path"] = json!(output.path().join("Export_001_V1.mov"));
    let rival = client
        .error(
            "render.queue.add",
            Some(json!({"jobs": [{"settings": one}]})),
        )
        .await;
    assert_eq!(rival["data"]["reason"], "duplicate");
    assert_eq!(rival["data"]["job"], "job-3");
    // What the export itself refuses is refused as the job is added.
    let mut held = applied["settings"].clone();
    held["path"] = json!(output.path().join("film.mp4"));
    let container = client
        .error(
            "render.queue.add",
            Some(json!({"jobs": [{"settings": held}]})),
        )
        .await;
    assert_eq!(container["code"], -32602);
    client
        .result("render.queue.remove", Some(json!({"jobs": ["job-3"]})))
        .await;

    // A job that waits is renamed and moved.
    let renamed = client
        .result(
            "render.queue.change",
            Some(json!({"job": "job-2", "name": "Numbered"})),
        )
        .await;
    assert_eq!(renamed["name"], "Numbered");
    client
        .result(
            "render.queue.reorder",
            Some(json!({"jobs": ["job-2", "job-1"]})),
        )
        .await;
    let order = client
        .error("render.queue.reorder", Some(json!({"jobs": ["job-1"]})))
        .await;
    assert_eq!(order["data"]["reason"], "order");
    let listed = client.result("render.queue.list", None).await;
    assert_eq!(listed["jobs"][0]["id"], "job-2");
    assert_eq!(listed["jobs"][1]["id"], "job-1");

    // The engine ends; the next one finds the table as it was left, and nothing running.
    drop(client);
    assert_eq!(engine.ended().await, 0);
    let engine = engine_with(dir.path(), library.path()).await;
    let mut client = engine.client("agent").await;
    let found = client.result("render.queue.list", None).await;
    assert_eq!(found["jobs"], listed["jobs"]);
    assert_eq!(found["running"], false);
    assert_eq!(
        client
            .result("render.presets.get", Some(json!({"preset": "Mine"})))
            .await,
        saved
    );
    // Ids go on from where they were.
    let mut third = first.clone();
    third["path"] = json!(output.path().join("third.mov"));
    let added = client
        .result(
            "render.queue.add",
            Some(json!({"jobs": [{"settings": third}]})),
        )
        .await;
    assert_eq!(added["jobs"][0]["id"], "job-4");
    let removed = client
        .result("render.queue.remove", Some(json!({"jobs": ["job-4"]})))
        .await;
    assert_eq!(removed["removed"], json!(["job-4"]));
    let cleared = client
        .result("render.queue.clear", Some(json!({"which": "all"})))
        .await;
    assert_eq!(cleared["removed"], json!(["job-2", "job-1"]));
    assert_eq!(file(dir.path())["jobs"], json!([]));
    let removed = client
        .result("render.presets.remove", Some(json!({"preset": "Mine"})))
        .await;
    assert_eq!(removed["removed"], "Mine");
    assert!(!library.path().join("Mine.json").exists());
    drop(client);
    assert_eq!(engine.ended().await, 0);
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one story of a run of the queue")]
async fn the_queue_renders_each_job_by_the_project_as_it_is_when_the_job_starts() {
    if columbina_compose::gpu_for_tests().is_none() {
        return;
    }
    let library = tempfile::tempdir().unwrap();
    let dir = project_dir();
    let output = project_dir();
    let engine = engine_with(dir.path(), library.path()).await;
    let mut client = engine.client("agent").await;
    let timeline = timeline(&mut client, 10_000).await;
    let applied = client
        .result(
            "render.presets.apply",
            Some(json!({"preset": "builtin:prores_master", "timeline": timeline})),
        )
        .await;
    // A long job, then a short one.
    let mut long = applied["settings"].clone();
    long["path"] = json!(output.path().join("{timeline}_{counter}.mov"));
    let mut short = applied["settings"].clone();
    short["path"] = json!(output.path().join("{timeline}_short.mov"));
    short["range"] = json!({"from": 0, "to": 3});
    client
        .result(
            "render.queue.add",
            Some(json!({"jobs": [{"settings": long}, {"settings": short}]})),
        )
        .await;
    // The project is edited after the jobs were added: they render it as it is when they
    // start.
    client
        .apply(
            json!([{"op":"add_track", "timeline":timeline, "track":{"id":"", "kind":"subtitle",
            "name":"en", "enabled":false, "locked":false, "language":"en",
            "cues":[{"id":"", "start":0, "length":25, "text":"Beside"}]}}]),
        )
        .await;
    let revision = project(&mut client).await["revision"].clone();

    let started = client.result("render.queue.start", None).await;
    assert_eq!(started["started"], json!(["job-1", "job-2"]));
    let running = progress(&mut client, "job-1", "running").await;
    assert!(running["render"].as_str().unwrap().starts_with("render-"));
    assert_eq!(running["frames"], 10_000);
    // While the run goes on, an export apart from it is refused.
    let mut apart = applied["settings"].clone();
    apart["path"] = json!(output.path().join("apart.mov"));
    let busy = client.error("render.start", Some(apart.clone())).await;
    assert_eq!(busy["code"], -32001);
    assert_eq!(busy["data"]["reason"], "busy");
    assert_eq!(busy["data"]["queue"], true);
    // And the job that renders is not changed or taken away.
    let late = client
        .error("render.queue.remove", Some(json!({"jobs": ["job-1"]})))
        .await;
    assert_eq!(late["data"]["reason"], "rendering");

    // Stopped: the job that renders is cancelled, the other goes on waiting.
    let stopped = client.result("render.queue.stop", None).await;
    assert_eq!(stopped["stopped"], "job-1");
    progress(&mut client, "job-1", "cancelled").await;
    let listed = client.result("render.queue.list", None).await;
    assert_eq!(listed["jobs"][0]["status"], "cancelled");
    assert_eq!(listed["jobs"][0]["revision"], revision);
    assert_eq!(listed["jobs"][1]["status"], "queued");
    assert_eq!(listed["running"], false);
    assert!(!output.path().join("Export_001.mov").exists());
    assert!(!output.path().join("Export_001.mov.part").exists());
    // The queue does not run: an export apart from it is taken.
    apart["range"] = json!({"from": 0, "to": 2});
    let job = client.result("render.start", Some(apart)).await["job"].clone();
    let mut pending = client.take_notifications().into_iter();
    loop {
        let message = match pending.next() {
            Some(message) => message,
            None => client.message().await,
        };
        if message["method"] == "render.progress"
            && message["params"]["job"] == job
            && message["params"]["state"] != "running"
        {
            assert_eq!(message["params"]["state"], "done", "{message}");
            break;
        }
    }

    // Tried again as a shorter job, and both are rendered, one after the other.
    client
        .result("render.queue.retry", Some(json!({"jobs": ["job-1"]})))
        .await;
    let mut shorter = long.clone();
    shorter["range"] = json!({"from": 0, "to": 4});
    client
        .result(
            "render.queue.change",
            Some(json!({"job": "job-1", "settings": shorter})),
        )
        .await;
    client.take_notifications();
    client.result("render.queue.start", None).await;
    let first = progress(&mut client, "job-1", "done").await;
    assert_eq!(first["frames"], 4);
    assert_eq!(first["encoder"], "prores_ks");
    assert_eq!(first["path"], json!(output.path().join("Export_001.mov")));
    let second = progress(&mut client, "job-2", "done").await;
    assert_eq!(second["frames"], 3);
    let ended = told(&mut client, |message| {
        message["method"] == "render.queue.changed" && message["params"]["running"] == false
    })
    .await;
    for (job, name) in ended["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["Export_001.mov", "Export_short.mov"])
    {
        assert_eq!(job["status"], "done", "{job}");
        assert_eq!(job["revision"], revision);
        assert_eq!(job["output"], json!(output.path().join(name)));
        assert_eq!(job["result"]["encoder"], "prores_ks");
        assert!(job["result"]["bytes"].as_u64().unwrap() > 100, "{job}");
        assert!(
            job.get("render").is_none() && job.get("error").is_none(),
            "{job}"
        );
        assert!(std::fs::metadata(output.path().join(name)).unwrap().len() > 100);
    }
    assert_eq!(file(dir.path())["jobs"], ended["jobs"]);

    // The next engine finds them done.
    drop(client);
    assert_eq!(engine.ended().await, 0);
    let engine = engine_with(dir.path(), library.path()).await;
    let mut client = engine.client("agent").await;
    let found = client.result("render.queue.list", None).await;
    assert_eq!(found["jobs"], ended["jobs"]);
    drop(client);
    assert_eq!(engine.ended().await, 0);
}
