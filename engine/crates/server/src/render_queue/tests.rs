//! The render queue against a runner that renders nothing: what it is told of an export, the
//! test tells it.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use super::names::{civil, fps, rfc3339, safe, Piece};
use super::*;

#[test]
fn desktop_requests_use_the_queue_and_decode_each_nested_export() {
    use crate::session::desktop_requests::read;

    let _: Nothing = read("render.queue.list");
    let _: Start = read("render.queue.start");
    let _: Retry = read("render.queue.retry");
    let _: Jobs = read("render.queue.remove");
    let _: Jobs = read("render.queue.reorder");
    let _: Clear = read("render.queue.clear");
    let _: Nothing = read("render.queue.stop");

    let add: Add = read("render.queue.add");
    assert_eq!(add.jobs.len(), 2);
    for job in add.jobs {
        let settings = Value::Object(job.settings);
        match job.kind {
            Kind::Timeline => {
                let _: crate::render::Request = serde_json::from_value(settings).unwrap();
            }
            Kind::Photos => {
                let _: crate::photo::export::Request = serde_json::from_value(settings).unwrap();
            }
        }
    }
    let change: Change = read("render.queue.change");
    let name: Name = read("render.queue.name");
    for settings in [change.settings.unwrap(), name.settings] {
        let _: crate::render::Request = serde_json::from_value(Value::Object(settings)).unwrap();
    }
}

/// 2026-11-20 15:30:45 UTC, in seconds since 1970.
const NOW: i64 = 1_795_188_645;

/// An export that the runner of the tests made ready.
#[derive(Clone, Debug)]
struct Made {
    kind: Kind,
    settings: Value,
    /// The names of the timelines of the snapshot that it was given.
    timelines: Vec<String>,
    render: String,
}

/// A runner that renders nothing.
#[derive(Default)]
struct Fake {
    made: Mutex<Vec<Made>>,
    /// The exports that were started, in order.
    started: Arc<Mutex<Vec<String>>>,
    cancelled: Mutex<Vec<String>>,
    /// What the next export is refused with.
    refuse: Mutex<Option<Fault>>,
}

impl Fake {
    fn made(&self) -> Vec<Made> {
        self.made.lock().unwrap().clone()
    }

    fn started(&self) -> Vec<String> {
        self.started.lock().unwrap().clone()
    }

    fn cancelled(&self) -> Vec<String> {
        self.cancelled.lock().unwrap().clone()
    }
}

impl Runner for Fake {
    fn prepare(
        &self,
        kind: Kind,
        project: Arc<Project>,
        settings: Value,
    ) -> Result<Prepared, Fault> {
        if let Some(fault) = self.refuse.lock().unwrap().take() {
            return Err(fault);
        }
        let mut made = self.made.lock().unwrap();
        let render = format!("render-{}", made.len() + 1);
        made.push(Made {
            kind,
            settings,
            timelines: project
                .timelines
                .iter()
                .map(|timeline| timeline.name.clone())
                .collect(),
            render: render.clone(),
        });
        let started = Arc::clone(&self.started);
        let id = render.clone();
        Ok(Prepared {
            render,
            go: Box::new(move || started.lock().unwrap().push(id)),
        })
    }

    /// The film; or of an export of clips the films of two clips, c1 and c2 of the reel A on
    /// V1, named as the export names them.
    fn files(&self, _project: Arc<Project>, settings: Value) -> Result<Vec<PathBuf>, Fault> {
        let path = PathBuf::from(settings["path"].as_str().unwrap_or_default());
        if settings["mode"] != "clips" {
            return Ok(vec![path]);
        }
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let pattern = settings["clips"]["name"]
            .as_str()
            .unwrap_or("{stem}_{index}");
        Ok([("001", "c1"), ("002", "c2")]
            .iter()
            .map(|(index, clip)| {
                let name = pattern
                    .replace("{stem}", &stem)
                    .replace("{index}", index)
                    .replace("{clip}", clip)
                    .replace("{reel}", "A")
                    .replace("{track}", "V1");
                path.with_file_name(format!("{name}.{extension}"))
            })
            .collect())
    }

    fn cancel(&self, render: &str) {
        self.cancelled.lock().unwrap().push(render.to_owned());
    }
}

/// A queue of a project in a folder of its own, with a folder to export into.
struct Bench {
    dir: tempfile::TempDir,
    queue: Arc<Queue>,
    fake: Arc<Fake>,
    told: Arc<Mutex<Vec<(String, Value)>>>,
    project: Arc<Mutex<(Project, u64)>>,
    clock: Arc<AtomicI64>,
}

impl Bench {
    fn new() -> Bench {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("project")).unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        Bench::open(dir)
    }

    /// The queue of the project in `dir`, as an engine that starts finds it.
    fn open(dir: tempfile::TempDir) -> Bench {
        let told = Arc::new(Mutex::new(Vec::new()));
        let project = Arc::new(Mutex::new((Project::sample(), 3)));
        let clock = Arc::new(AtomicI64::new(NOW));
        let queue = Queue::open_with(
            &dir.path().join("project"),
            {
                let told = Arc::clone(&told);
                Arc::new(move |method: &str, params: &Value| {
                    told.lock()
                        .unwrap()
                        .push((method.to_owned(), params.clone()));
                })
            },
            {
                let project = Arc::clone(&project);
                Arc::new(move || {
                    let (project, revision) = project.lock().unwrap().clone();
                    (Arc::new(project), revision)
                })
            },
            {
                let clock = Arc::clone(&clock);
                Arc::new(move || clock.load(Ordering::Acquire))
            },
        );
        let fake = Arc::new(Fake::default());
        queue.attach(Arc::clone(&fake) as Arc<dyn Runner>);
        Bench {
            dir,
            queue,
            fake,
            told,
            project,
            clock,
        }
    }

    /// The engine ends, and another starts on the same project.
    fn again(self) -> Bench {
        self.queue.stop();
        Bench::open(self.dir)
    }

    /// A file named `name` in the folder that the jobs export into.
    fn out(&self, name: &str) -> String {
        self.dir
            .path()
            .join("out")
            .join(name)
            .to_string_lossy()
            .into_owned()
    }

    /// The settings of an export of the timeline into a file named `name`.
    fn film(&self, name: &str) -> Value {
        json!({"timeline": "t1", "path": self.out(name), "codec": "h264", "quality": "high"})
    }

    /// Add a job for each of `settings`.
    fn add(&self, settings: &[Value]) -> Result<Vec<Job>, Fault> {
        let jobs: Vec<Value> = settings
            .iter()
            .map(|settings| json!({"settings": settings}))
            .collect();
        self.queue.add(request(json!({"jobs": jobs})))
    }

    fn job(&self, id: &str) -> Job {
        let listed = self.queue.list();
        let jobs: Vec<Job> = serde_json::from_value(listed["jobs"].clone()).unwrap();
        jobs.into_iter().find(|job| job.id == id).expect("the job")
    }

    fn ids(&self) -> Vec<String> {
        self.queue.list()["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|job| job["id"].as_str().unwrap().to_owned())
            .collect()
    }

    fn running(&self) -> bool {
        self.queue.list()["running"] == json!(true)
    }

    /// Wait for the `count`th export to be started, and give it.
    fn export(&self, count: usize) -> Made {
        until(|| self.fake.started().len() >= count);
        self.fake.made()[count - 1].clone()
    }

    /// Tell the queue that the export `render` ended as `state`.
    fn end(&self, render: &str, state: &str) -> bool {
        self.queue.observe(&json!({
            "job": render, "state": state, "frame": 10, "frames": 10, "fps": 25.0,
            "message": "the encoder failed",
        }))
    }

    /// What was told as `method`, in order.
    fn told(&self, method: &str) -> Vec<Value> {
        self.told
            .lock()
            .unwrap()
            .iter()
            .filter(|(told, _)| told == method)
            .map(|(_, params)| params.clone())
            .collect()
    }

    /// The table as its file has it.
    fn file(&self) -> Value {
        let path = self.dir.path().join("project").join(table::FILE);
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }
}

fn request<T: serde::de::DeserializeOwned>(params: Value) -> T {
    serde_json::from_value(params).unwrap()
}

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn reason(fault: &Fault) -> String {
    fault.data.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// Wait for `what`, which a thread of the queue brings about.
fn until(what: impl Fn() -> bool) {
    let since = Instant::now();
    while !what() {
        assert!(
            since.elapsed() < Duration::from_secs(10),
            "what the queue was to do did not come"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A job as the file of a table has it.
fn written(id: &str, status: &str) -> Value {
    json!({
        "id": id, "name": "Film", "kind": "timeline", "utc_offset": 0, "status": status,
        "settings": {"timeline": "t1", "path": "C:/out/Film.mp4", "codec": "h264", "quality": "high"},
        "added": "2026-11-20T15:30:45Z",
    })
}

#[test]
fn the_table_is_written_whole_and_read_back_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(table::read(dir.path()), (Table::default(), None));
    let mut table = Table::default();
    let id = table.new_id();
    let mut job: Job = request(written(&id, "done"));
    job.preset = Some("YouTube 1080p".to_owned());
    job.progress = Some(Progress {
        frame: 250,
        frames: 250,
        fps: 48.5,
    });
    job.revision = Some(42);
    job.result = Some(json!({"path": "C:/out/Film.mp4", "bytes": 1024, "encoder": "h264_nvenc"}));
    table.jobs.push(job);
    table::write(dir.path(), &table).unwrap();
    assert_eq!(table::read(dir.path()), (table.clone(), None));
    // Nothing is left beside it, and it is written over whole.
    let names = |dir: &Path| -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(dir.path()), ["renders.json"]);
    table.jobs.clear();
    table::write(dir.path(), &table).unwrap();
    assert_eq!(
        table::read(dir.path()).0.jobs,
        [] as [crate::render_queue::table::Job; 0]
    );
    assert_eq!(
        table::read(dir.path()).0.next,
        2,
        "an id is never given twice"
    );
    assert_eq!(names(dir.path()), ["renders.json"]);
    // A file beside it that cannot be put in its place is taken away, and the table stays.
    let blocked = tempfile::tempdir().unwrap();
    fs::create_dir(blocked.path().join("renders.json")).unwrap();
    assert!(table::write(blocked.path(), &table).is_err());
    assert_eq!(names(blocked.path()), ["renders.json"]);
}

#[test]
fn a_file_that_is_no_table_is_set_aside_and_the_queue_starts_empty() {
    for bad in [
        "not json".to_owned(),
        json!({"format": 2, "next": 1, "jobs": []}).to_string(),
        json!({"format": 1, "next": 1, "jobs": [], "more": true}).to_string(),
        json!({"format": 1, "next": 3, "jobs": [written("job-1", "queued"), written("job-1", "done")]})
            .to_string(),
        json!({"format": 1, "next": 2, "jobs": [written("job-1", "paused")]}).to_string(),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("renders.json"), &bad).unwrap();
        let (table, aside) = table::read(dir.path());
        assert_eq!(table, Table::default(), "{bad}");
        let aside = aside.expect("set aside");
        assert_eq!(aside, dir.path().join("renders.json.unreadable"));
        assert_eq!(fs::read_to_string(&aside).unwrap(), bad);
        assert!(!dir.path().join("renders.json").exists());
    }
    // The next id is after every id of the table, whatever the file says.
    let dir = tempfile::tempdir().unwrap();
    let low = json!({"format": 1, "next": 1, "jobs": [written("job-7", "queued")]});
    fs::write(dir.path().join("renders.json"), low.to_string()).unwrap();
    let (mut table, aside) = table::read(dir.path());
    assert_eq!(aside, None);
    assert_eq!(table.new_id(), "job-8");
}

#[test]
fn a_job_that_was_rendering_when_its_engine_ended_is_read_as_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let mut rendering = written("job-2", "rendering");
    rendering["render"] = json!("render-5");
    rendering["started"] = json!("2026-11-20T15:31:00Z");
    let file = json!({"format": 1, "next": 3, "jobs": [written("job-1", "queued"), rendering]});
    fs::write(dir.path().join("renders.json"), file.to_string()).unwrap();
    let (table, aside) = table::read(dir.path());
    assert_eq!(aside, None);
    assert_eq!(table.jobs[0].status, Status::Queued);
    assert_eq!(table.jobs[1].status, Status::Interrupted);
    assert_eq!(table.jobs[1].render, None);
    assert!(table.jobs[1].error.is_some());
    assert_eq!(
        table.jobs[1].started.as_deref(),
        Some("2026-11-20T15:31:00Z")
    );
    // No job is ever read as rendering.
    assert!(table.jobs.iter().all(|job| job.status != Status::Rendering));
}

#[test]
fn the_paths_of_a_job_of_photos_that_an_older_engine_kept_are_read_as_other_programs_write_them() {
    // A job into `folder` that wrote one of its photos, and could not write the other.
    let job = |folder: &str| {
        let mut job = written("job-1", "done");
        job["kind"] = json!("photos");
        job["settings"] =
            json!({"photos": ["p1", "p2"], "folder": "C:/Exports/Trip", "format": "jpeg"});
        job["output"] = json!(folder);
        job["result"] = json!({
            "path": folder,
            "failed": 1,
            "files": [
                {"photo": "p1", "path": format!(r"{folder}\IMG_0042.jpg")},
                {"photo": "p2", "error": {"data": {"reason": "write", "path": folder}}},
            ],
        });
        job
    };
    let kept = r"\\?\C:\Exports\Trip";
    let dir = tempfile::tempdir().unwrap();
    let file = json!({"format": 1, "next": 2, "jobs": [job(kept)]});
    fs::write(dir.path().join("renders.json"), file.to_string()).unwrap();
    let (table, aside) = table::read(dir.path());
    assert_eq!(aside, None);
    // Windows alone writes a path so.
    let told = if cfg!(windows) {
        r"C:\Exports\Trip"
    } else {
        kept
    };
    assert_eq!(table.jobs, [request::<Job>(job(told))]);
}

#[test]
fn several_jobs_are_added_at_once_all_of_them_or_none() {
    let bench = Bench::new();
    let added = bench
        .add(&[bench.film("A.mp4"), bench.film("B.mov")])
        .unwrap();
    assert_eq!(
        added.iter().map(|job| job.id.as_str()).collect::<Vec<_>>(),
        ["job-1", "job-2"]
    );
    let first = &added[0];
    assert_eq!(first.name, "Timeline 1");
    assert_eq!(first.kind, Kind::Timeline);
    assert_eq!(first.status, Status::Queued);
    assert_eq!(first.added, "2026-11-20T15:30:45Z");
    assert_eq!(first.output.as_deref(), Some(bench.out("A.mp4").as_str()));
    assert_eq!((first.revision, &first.result), (None, &None));
    // The table is told with a serial that grows, and is in the file.
    let told = bench.told(CHANGED);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0], bench.queue.list());
    assert_eq!(told[0]["serial"], 1);
    assert_eq!(told[0]["running"], false);
    assert_eq!(bench.file()["jobs"], bench.queue.list()["jobs"]);
    assert_eq!(bench.file()["next"], 3);
    // One that cannot be among them, and none is kept.
    let mut bad = bench.film("D.mp4");
    bad["timeline"] = json!("t9");
    let fault = bench.add(&[bench.film("C.mp4"), bad]).unwrap_err();
    assert_eq!(reason(&fault), "missing");
    assert_eq!(fault.data.as_ref().unwrap()["index"], 1);
    assert_eq!(bench.ids(), ["job-1", "job-2"]);
    assert_eq!(bench.told(CHANGED).len(), 1);
    // A name and a preset of its own, and the place of its clock.
    let named = bench
        .queue
        .add(request(json!({
            "jobs": [{"name": "  Master  ", "preset": "ProRes Master", "settings": bench.film("E.mov")}],
            "utc_offset": 480,
        })))
        .unwrap();
    assert_eq!(named[0].id, "job-3");
    assert_eq!(named[0].name, "Master");
    assert_eq!(named[0].preset.as_deref(), Some("ProRes Master"));
    assert_eq!(named[0].utc_offset, 480);
}

#[test]
#[allow(clippy::too_many_lines, reason = "one refusal after another")]
fn a_job_is_refused_for_what_it_cannot_be() {
    let bench = Bench::new();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut settings = bench.film("Film.mp4");
        change(&mut settings);
        bench.add(&[settings]).unwrap_err()
    };
    // Its settings are those of render.start, and no more.
    assert_eq!(reason(&with(&|s| s["unheard_of"] = json!(1))), "settings");
    assert_eq!(reason(&with(&|s| s["codec"] = json!("vp9"))), "settings");
    assert_eq!(reason(&with(&|s| s["revision"] = json!(3))), "settings");
    let fault = with(&|s| s["timeline"] = json!("t9"));
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::INVALID_PARAMS, "missing".to_owned())
    );
    // Where it writes.
    assert_eq!(
        with(&|s| s["path"] = json!("Film.mp4")).code,
        rpc::INVALID_PARAMS
    );
    let nowhere = bench.dir.path().join("nowhere").join("Film.mp4");
    assert_eq!(
        with(&|s| s["path"] = json!(nowhere.to_string_lossy())).code,
        rpc::INVALID_PARAMS
    );
    // The variables of its name.
    let fault = with(&|s| s["path"] = json!(bench.out("{timeline}_{shot}.mp4")));
    assert_eq!(reason(&fault), "variable");
    assert_eq!(fault.data.as_ref().unwrap()["variable"], "shot");
    let fault = with(&|s| s["path"] = json!(bench.out("{clip}.mp4")));
    assert_eq!(reason(&fault), "variable");
    assert_eq!(fault.data.as_ref().unwrap()["variable"], "clip");
    assert_eq!(
        reason(&with(&|s| s["path"] = json!(bench.out("{timeline.mp4")))),
        "name"
    );
    // A file that is there, unless the job says to replace it.
    fs::write(bench.out("Film.mp4"), b"a film").unwrap();
    let fault = with(&|_| {});
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::REFUSED, "exists".to_owned())
    );
    let mut replacing = bench.film("Film.mp4");
    replacing["replace"] = json!(true);
    bench.add(&[replacing.clone()]).unwrap();
    // Two jobs that wait and write the same file, in one call or in two, in any case of its
    // letters where the system ignores it.
    let fault = bench.add(&[replacing.clone()]).unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::REFUSED, "duplicate".to_owned())
    );
    assert_eq!(fault.data.as_ref().unwrap()["job"], "job-1");
    let fault = bench
        .add(&[bench.film("Twice.mp4"), bench.film("Twice.mp4")])
        .unwrap_err();
    assert_eq!(reason(&fault), "duplicate");
    assert_eq!(fault.data.as_ref().unwrap()["index"], 1);
    // The same name of two timelines' worth of variables is two files; a counter keeps apart
    // what would be one.
    bench
        .add(&[
            bench.film("{timeline}_{codec}.mp4"),
            bench.film("{timeline}_{counter}.mp4"),
            bench.film("{timeline}_{counter}.mp4"),
        ])
        .unwrap();
    let fault = bench
        .add(&[bench.film("{timeline}_{codec}.mp4")])
        .unwrap_err();
    assert_eq!(reason(&fault), "duplicate");
    // How many, and what they are named.
    let none = bench.queue.add(request(json!({"jobs": []}))).unwrap_err();
    assert_eq!(reason(&none), "jobs");
    let many: Vec<Value> = (0..65)
        .map(|n| bench.film(&format!("Many{n}.mp4")))
        .collect();
    assert_eq!(reason(&bench.add(&many).unwrap_err()), "jobs");
    let long = bench
        .queue
        .add(request(json!({
            "jobs": [{"name": "x".repeat(201), "settings": bench.film("Long.mp4")}],
        })))
        .unwrap_err();
    assert_eq!(reason(&long), "out_of_range");
    let far = bench
        .queue
        .add(request(json!({
            "jobs": [{"settings": bench.film("Far.mp4")}], "utc_offset": 900,
        })))
        .unwrap_err();
    assert_eq!(reason(&far), "utc_offset");
    // An export of photos is a job of its own kind, checked as `photo.export` checks it.
    let photos = |settings: Value| {
        bench
            .queue
            .add(request(
                json!({"jobs": [{"kind": "photos", "settings": settings}]}),
            ))
            .unwrap_err()
    };
    let folder = bench.dir.path().join("out");
    assert_eq!(reason(&photos(bench.film("Film.mp4"))), "settings");
    let fault = photos(json!({"photos": ["p9"], "folder": folder, "format": "jpeg"}));
    assert_eq!(reason(&fault), "missing");
    assert_eq!(bench.ids().len(), 4, "nothing that was refused was kept");
}

#[test]
fn the_output_of_a_job_of_photos_is_its_folder_as_other_programs_write_it() {
    let bench = Bench::new();
    {
        let mut project = bench.project.lock().unwrap();
        let media = project.0.media[0].id.clone();
        let photo = clavilux_model::Photo::new("p1", media);
        project.0.photos.push(photo.into());
    }
    // On Windows this is `\\?\C:\…`, which Explorer does not open.
    let canonical = fs::canonicalize(bench.dir.path().join("out")).unwrap();
    let folder = plain(canonical.clone()).to_string_lossy().into_owned();
    assert!(!folder.starts_with(r"\\?\"), "{folder}");
    let settings = json!({"photos": ["p1"], "folder": canonical, "format": "jpeg"});
    let added = bench
        .queue
        .add(request(
            json!({"jobs": [{"kind": "photos", "settings": settings}]}),
        ))
        .unwrap();
    assert_eq!(added[0].output.as_deref(), Some(folder.as_str()));
    // And as it starts, from its settings, which stay as they were given.
    bench.queue.start(None).unwrap();
    let export = bench.export(1);
    assert_eq!(export.kind, Kind::Photos);
    assert_eq!(export.settings["folder"], json!(canonical));
    assert_eq!(bench.job("job-1").output, Some(folder));
}

#[test]
fn the_queue_renders_its_jobs_one_at_a_time_in_their_order() {
    let bench = Bench::new();
    bench
        .add(&[
            bench.film("A.mp4"),
            bench.film("B.mp4"),
            bench.film("C.mp4"),
        ])
        .unwrap();
    assert!(!bench.running());
    assert!(
        bench.fake.made().is_empty(),
        "nothing renders until it is started"
    );
    let started = bench.queue.start(None).unwrap();
    assert_eq!(started, ["job-1", "job-2", "job-3"]);
    let first = bench.export(1);
    assert_eq!(first.kind, Kind::Timeline);
    assert_eq!(first.settings["path"], bench.out("A.mp4"));
    let job = bench.job("job-1");
    assert_eq!(job.status, Status::Rendering);
    assert_eq!(job.render.as_deref(), Some("render-1"));
    assert_eq!(job.started.as_deref(), Some("2026-11-20T15:30:45Z"));
    assert_eq!(job.revision, Some(3));
    assert!(bench.running());
    assert_eq!(bench.file()["jobs"][0]["status"], "rendering");
    // What its export tells is told of the job, and not as the export's own.
    let note = json!({
        "job": "render-1", "state": "running", "frame": 5, "frames": 10, "fps": 24.5,
        "path": bench.out("A.mp4"),
    });
    assert!(bench.queue.observe(&note));
    let progress = bench.told(PROGRESS);
    assert_eq!(progress.len(), 1);
    assert_eq!(progress[0]["job"], "job-1");
    assert_eq!(progress[0]["render"], "render-1");
    assert_eq!(progress[0]["frame"], 5);
    assert_eq!(
        bench.job("job-1").progress,
        Some(Progress {
            frame: 5,
            frames: 10,
            fps: 24.5
        })
    );
    // What an export that is not the queue's tells is not the queue's.
    assert!(!bench
        .queue
        .observe(&json!({"job": "render-77", "state": "running"})));
    assert_eq!(bench.told(PROGRESS).len(), 1);
    // Only one at a time: the second waits for the first to end.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(bench.fake.made().len(), 1);
    fs::write(bench.out("A.mp4"), b"film").unwrap();
    bench.clock.store(NOW + 60, Ordering::Release);
    let done = json!({
        "job": "render-1", "state": "done", "frame": 10, "frames": 10, "fps": 25.0,
        "path": bench.out("A.mp4"), "encoder": "h264_fake",
    });
    assert!(bench.queue.observe(&done));
    let job = bench.job("job-1");
    assert_eq!(job.status, Status::Done);
    assert_eq!(job.ended.as_deref(), Some("2026-11-20T15:31:45Z"));
    assert_eq!(job.render, None);
    assert_eq!(
        job.result,
        Some(json!({
            "frame": 10, "frames": 10, "fps": 25.0, "path": bench.out("A.mp4"),
            "encoder": "h264_fake", "bytes": 4,
        }))
    );
    assert_eq!(bench.told(PROGRESS).last().unwrap()["state"], "done");
    let second = bench.export(2);
    assert_eq!(second.settings["path"], bench.out("B.mp4"));
    assert!(bench.end(&second.render, "done"));
    let third = bench.export(3);
    assert_eq!(third.settings["path"], bench.out("C.mp4"));
    assert!(bench.running());
    assert!(bench.end(&third.render, "done"));
    until(|| !bench.running());
    assert_eq!(bench.fake.made().len(), 3);
    assert_eq!(bench.fake.started(), ["render-1", "render-2", "render-3"]);
    // Each change is told with a serial of its own, and the one of the greatest serial is the
    // table as it is, whatever order two threads told them in.
    let mut changes = bench.told(CHANGED);
    changes.sort_by_key(|told| told["serial"].as_u64().unwrap());
    let serials: Vec<u64> = changes
        .iter()
        .map(|told| told["serial"].as_u64().unwrap())
        .collect();
    assert!(
        serials.windows(2).all(|pair| pair[0] < pair[1]),
        "{serials:?}"
    );
    assert_eq!(changes.last().unwrap(), &bench.queue.list());
    assert_eq!(bench.file()["jobs"], bench.queue.list()["jobs"]);
    // Nothing waits: there is nothing to start.
    assert_eq!(reason(&bench.queue.start(None).unwrap_err()), "empty");
}

#[test]
fn the_snapshot_is_taken_when_a_job_starts_and_the_job_keeps_its_revision() {
    let bench = Bench::new();
    let added = bench.add(&[bench.film("{timeline}.mp4")]).unwrap();
    assert_eq!(
        added[0].output.as_deref(),
        Some(bench.out("Timeline 1.mp4").as_str())
    );
    assert_eq!(added[0].revision, None);
    // The project is edited after the job was added, and before it starts.
    {
        let mut project = bench.project.lock().unwrap();
        project.0.timelines[0].name = "Final cut".into();
        project.1 = 7;
    }
    bench.queue.start(None).unwrap();
    let export = bench.export(1);
    assert_eq!(export.timelines, ["Final cut"]);
    assert_eq!(export.settings["path"], bench.out("Final cut.mp4"));
    let job = bench.job("job-1");
    assert_eq!(job.revision, Some(7));
    assert_eq!(
        job.output.as_deref(),
        Some(bench.out("Final cut.mp4").as_str())
    );
    // The settings of the job keep its pattern, for when it is rendered again.
    assert_eq!(job.settings["path"], bench.out("{timeline}.mp4"));
    // An edit made while it renders changes nothing of what it keeps.
    bench.project.lock().unwrap().1 = 9;
    assert!(bench.end(&export.render, "done"));
    assert_eq!(bench.job("job-1").revision, Some(7));
}

#[test]
fn a_revision_bound_run_refuses_a_later_job_after_an_edit() {
    let bench = Bench::new();
    bench
        .add(&[bench.film("A.mp4"), bench.film("B.mp4")])
        .unwrap();
    assert_eq!(
        reason(&bench.queue.start_at(None, Some(1)).unwrap_err()),
        "stale_revision"
    );
    bench.queue.start_at(None, Some(3)).unwrap();
    let first = bench.export(1);
    bench.project.lock().unwrap().1 = 4;
    assert!(bench.end(&first.render, "done"));
    until(|| !bench.running());
    let job = bench.job("job-2");
    assert_eq!(job.status, Status::Failed);
    assert_eq!(job.result.unwrap()["reason"], "stale_revision");
    assert_eq!(job.revision, None);
}

#[test]
fn retry_reports_a_conflict_before_replacing_the_previous_export() {
    let bench = Bench::new();
    bench.add(&[bench.film("A.mp4")]).unwrap();
    bench.queue.start(None).unwrap();
    let first = bench.export(1);
    fs::write(bench.out("A.mp4"), b"complete").unwrap();
    assert!(bench.end(&first.render, "done"));
    let selected = ids(&["job-1"]);
    assert_eq!(reason(&bench.queue.retry(&selected).unwrap_err()), "exists");
    assert_eq!(fs::read(bench.out("A.mp4")).unwrap(), b"complete");
    let again = bench.queue.retry_with(&selected, true).unwrap();
    assert_eq!(again[0].settings["replace"], true);
    assert_eq!(again[0].status, Status::Queued);
}

#[test]
fn a_job_fails_is_stopped_and_is_tried_again() {
    let bench = Bench::new();
    bench
        .add(&[
            bench.film("A.mp4"),
            bench.film("B.mp4"),
            bench.film("C.mp4"),
        ])
        .unwrap();
    // One that is not rendering has not ended, and is not tried again.
    assert_eq!(
        reason(&bench.queue.retry(&ids(&["job-1"])).unwrap_err()),
        "not_ended"
    );
    bench.queue.start(None).unwrap();
    // The first fails as it renders: the next goes on. The second cannot be made ready: it
    // fails with why, and the third goes on at once.
    let first = bench.export(1);
    *bench.fake.refuse.lock().unwrap() = Some(Fault::params("export to .mp4 (h264/hevc) or .mov"));
    assert!(bench.end(&first.render, "failed"));
    let job = bench.job("job-1");
    assert_eq!(job.status, Status::Failed);
    assert_eq!(job.error.as_deref(), Some("the encoder failed"));
    assert_eq!(job.result, None);
    let second = bench.export(2);
    // (The export that was refused is none: the second one made is the third job's.)
    assert_eq!(second.settings["path"], bench.out("C.mp4"));
    let job = bench.job("job-2");
    assert_eq!(job.status, Status::Failed);
    assert_eq!(
        job.error.as_deref(),
        Some("export to .mp4 (h264/hevc) or .mov")
    );
    assert!(job.ended.is_some());
    // The third is stopped: it is cancelled, and ends as its export tells.
    assert_eq!(bench.queue.halt().as_deref(), Some("job-3"));
    assert_eq!(bench.fake.cancelled(), std::slice::from_ref(&second.render));
    assert_eq!(bench.job("job-3").status, Status::Rendering);
    assert!(bench.end(&second.render, "cancelled"));
    let job = bench.job("job-3");
    assert_eq!(job.status, Status::Cancelled);
    assert_eq!(job.error.as_deref(), Some("the job was stopped"));
    until(|| !bench.running());
    // Each goes back to waiting, with nothing kept of its last rendering.
    assert_eq!(
        reason(&bench.queue.retry(&ids(&["job-9"])).unwrap_err()),
        "missing"
    );
    assert_eq!(
        reason(&bench.queue.retry(&ids(&["job-1", "job-1"])).unwrap_err()),
        "jobs"
    );
    let again = bench
        .queue
        .retry(&ids(&["job-1", "job-2", "job-3"]))
        .unwrap();
    for job in &again {
        assert_eq!(job.status, Status::Queued);
        assert_eq!(
            (
                &job.error,
                &job.started,
                &job.ended,
                &job.progress,
                job.revision
            ),
            (&None, &None, &None, &None, None)
        );
    }
    // They wait until they are started.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(bench.fake.made().len(), 2);
    assert!(!bench.running());
    bench.queue.start(None).unwrap();
    let third = bench.export(3);
    assert_eq!(third.settings["path"], bench.out("A.mp4"));
    // A job that is done may be rendered again too.
    assert!(bench.end(&third.render, "done"));
    until(|| bench.fake.started().len() == 4);
    assert_eq!(
        bench.queue.retry(&ids(&["job-1"])).unwrap()[0].status,
        Status::Queued
    );
}

#[test]
fn only_the_jobs_named_are_rendered_and_stopping_leaves_the_rest_waiting() {
    let bench = Bench::new();
    bench
        .add(&[
            bench.film("A.mp4"),
            bench.film("B.mp4"),
            bench.film("C.mp4"),
        ])
        .unwrap();
    assert_eq!(
        reason(&bench.queue.start(Some(&ids(&["job-9"]))).unwrap_err()),
        "missing"
    );
    assert_eq!(reason(&bench.queue.start(Some(&[])).unwrap_err()), "jobs");
    // Render Selected: the second alone.
    assert_eq!(
        bench.queue.start(Some(&ids(&["job-2"]))).unwrap(),
        ["job-2"]
    );
    let only = bench.export(1);
    assert_eq!(only.settings["path"], bench.out("B.mp4"));
    // One that renders does not wait, and is not started again.
    assert_eq!(
        reason(&bench.queue.start(Some(&ids(&["job-2"]))).unwrap_err()),
        "not_queued"
    );
    assert!(bench.end(&only.render, "done"));
    until(|| !bench.running());
    assert_eq!(bench.job("job-1").status, Status::Queued);
    assert_eq!(bench.job("job-3").status, Status::Queued);
    assert_eq!(bench.fake.made().len(), 1);
    // A job added while a run goes on waits for the next run.
    bench.queue.start(None).unwrap();
    let first = bench.export(2);
    assert_eq!(first.settings["path"], bench.out("A.mp4"));
    bench.add(&[bench.film("D.mp4")]).unwrap();
    // Stop: the one that renders is cancelled, the others stay as they are.
    assert_eq!(bench.queue.halt().as_deref(), Some("job-1"));
    assert!(bench.end(&first.render, "cancelled"));
    until(|| !bench.running());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(bench.fake.made().len(), 2);
    assert_eq!(bench.job("job-1").status, Status::Cancelled);
    assert_eq!(bench.job("job-3").status, Status::Queued);
    assert_eq!(bench.job("job-4").status, Status::Queued);
    // Stopping a queue that does not run stops nothing.
    assert_eq!(bench.queue.halt(), None);
}

#[test]
fn jobs_are_reordered_and_removed_while_one_renders() {
    let bench = Bench::new();
    bench
        .add(&[
            bench.film("A.mp4"),
            bench.film("B.mp4"),
            bench.film("C.mp4"),
        ])
        .unwrap();
    bench.queue.start(None).unwrap();
    let first = bench.export(1);
    // The order of the table is that of the rendering.
    bench
        .queue
        .reorder(&ids(&["job-3", "job-2", "job-1"]))
        .unwrap();
    assert_eq!(bench.ids(), ["job-3", "job-2", "job-1"]);
    assert_eq!(bench.file()["jobs"][0]["id"], "job-3");
    for order in [
        ids(&["job-3", "job-2"]),
        ids(&["job-3", "job-2", "job-2"]),
        ids(&["job-3", "job-2", "job-9"]),
        ids(&["job-3", "job-2", "job-1", "job-1"]),
    ] {
        assert_eq!(reason(&bench.queue.reorder(&order).unwrap_err()), "order");
    }
    // The one that renders stays; another goes.
    let fault = bench.queue.remove(&ids(&["job-2", "job-1"])).unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::REFUSED, "rendering".to_owned())
    );
    assert_eq!(bench.ids().len(), 3, "all of them or none");
    assert_eq!(
        reason(&bench.queue.remove(&ids(&["job-9"])).unwrap_err()),
        "missing"
    );
    assert_eq!(bench.queue.remove(&ids(&["job-2"])).unwrap(), ["job-2"]);
    assert_eq!(bench.ids(), ["job-3", "job-1"]);
    // The run goes on with what is left of it, in the new order.
    assert_eq!(bench.job("job-1").status, Status::Rendering);
    assert!(bench.end(&first.render, "done"));
    let next = bench.export(2);
    assert_eq!(next.settings["path"], bench.out("C.mp4"));
    assert!(bench.end(&next.render, "done"));
    until(|| !bench.running());
    assert_eq!(bench.fake.made().len(), 2);
    // An id is never given twice, whatever was taken away.
    assert_eq!(bench.add(&[bench.film("E.mp4")]).unwrap()[0].id, "job-4");
}

#[test]
fn the_jobs_that_ended_are_cleared_or_all_but_the_one_that_renders() {
    let bench = Bench::new();
    bench
        .add(&[
            bench.film("A.mp4"),
            bench.film("B.mp4"),
            bench.film("C.mp4"),
            bench.film("D.mp4"),
        ])
        .unwrap();
    assert_eq!(
        bench.queue.clear(Which::Finished).unwrap(),
        Vec::<String>::new()
    );
    bench
        .queue
        .start(Some(&ids(&["job-1", "job-2", "job-3"])))
        .unwrap();
    let first = bench.export(1);
    assert!(bench.end(&first.render, "done"));
    let second = bench.export(2);
    assert!(bench.end(&second.render, "failed"));
    bench.export(3);
    assert_eq!(
        bench.queue.clear(Which::Finished).unwrap(),
        ["job-1", "job-2"]
    );
    assert_eq!(bench.ids(), ["job-3", "job-4"]);
    assert_eq!(bench.queue.clear(Which::All).unwrap(), ["job-4"]);
    assert_eq!(bench.ids(), ["job-3"]);
    assert_eq!(bench.job("job-3").status, Status::Rendering);
    assert_eq!(bench.file()["jobs"].as_array().unwrap().len(), 1);
}

#[test]
fn a_job_that_waits_is_changed_and_one_that_does_not_is_not() {
    let bench = Bench::new();
    bench
        .add(&[bench.film("A.mp4"), bench.film("B.mp4")])
        .unwrap();
    let mut settings = bench.film("{timeline}_{resolution}.mov");
    settings["codec"] = json!("prores");
    settings["size"] = json!({"width": 1280, "height": 720});
    let changed = bench
        .queue
        .change(request(json!({
            "job": "job-1", "name": "Proxy", "preset": "Mine", "settings": settings,
        })))
        .unwrap();
    assert_eq!(changed.name, "Proxy");
    assert_eq!(changed.preset.as_deref(), Some("Mine"));
    assert_eq!(changed.settings["codec"], "prores");
    assert_eq!(
        changed.output.as_deref(),
        Some(bench.out("Timeline 1_1280x720.mov").as_str())
    );
    assert_eq!(bench.job("job-1"), changed);
    assert_eq!(bench.file()["jobs"][0]["name"], "Proxy");
    // What is not given is left as it is.
    let renamed = bench
        .queue
        .change(request(json!({"job": "job-1", "name": "Proxy 2"})))
        .unwrap();
    assert_eq!(renamed.settings, changed.settings);
    assert_eq!(renamed.preset, changed.preset);
    // It is checked as a job that is added is, but against the others alone.
    let same = bench
        .queue
        .change(request(json!({"job": "job-1", "settings": settings})))
        .unwrap();
    assert_eq!(same.output, changed.output);
    // Replacing all settings without naming a preset clears its old attribution.
    assert_eq!(same.preset, None);
    assert_eq!(same.name, renamed.name);
    let fault = bench
        .queue
        .change(request(
            json!({"job": "job-1", "settings": bench.film("B.mp4")}),
        ))
        .unwrap_err();
    assert_eq!(reason(&fault), "duplicate");
    let fault = bench
        .queue
        .change(request(
            json!({"job": "job-1", "settings": {"timeline": "t1"}}),
        ))
        .unwrap_err();
    assert_eq!(reason(&fault), "settings");
    assert_eq!(bench.job("job-1"), same);
    let fault = bench
        .queue
        .change(request(json!({"job": "job-9", "name": "None"})))
        .unwrap_err();
    assert_eq!(reason(&fault), "missing");
    // Once it has started, it is not changed.
    bench.queue.start(Some(&ids(&["job-2"]))).unwrap();
    let export = bench.export(1);
    let fault = bench
        .queue
        .change(request(json!({"job": "job-2", "name": "Late"})))
        .unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::REFUSED, "not_queued".to_owned())
    );
    assert!(bench.end(&export.render, "done"));
    let fault = bench
        .queue
        .change(request(json!({"job": "job-2", "name": "Later"})))
        .unwrap_err();
    assert_eq!(reason(&fault), "not_queued");
}

#[test]
fn the_engine_ending_keeps_the_job_that_renders_as_interrupted() {
    let bench = Bench::new();
    bench
        .add(&[bench.film("A.mp4"), bench.film("B.mp4")])
        .unwrap();
    bench.queue.start(None).unwrap();
    let export = bench.export(1);
    // The engine stops: its export is cancelled by the engine, not by anyone who stopped it.
    bench.queue.stop();
    assert!(bench.end(&export.render, "cancelled"));
    let job = bench.job("job-1");
    assert_eq!(job.status, Status::Interrupted);
    assert_eq!(bench.file()["jobs"][0]["status"], "interrupted");
    assert_eq!(bench.job("job-2").status, Status::Queued);
    assert_eq!(reason(&bench.queue.start(None).unwrap_err()), "stopping");
    // The engine that starts next finds the table as it was left, and nothing running.
    let bench = bench.again();
    assert_eq!(bench.ids(), ["job-1", "job-2"]);
    assert_eq!(bench.job("job-1").status, Status::Interrupted);
    assert_eq!(bench.job("job-2").status, Status::Queued);
    assert!(!bench.running());
    assert!(bench.fake.made().is_empty());
    // One that ended without a word (the engine was killed) is found interrupted too.
    bench.queue.start(Some(&ids(&["job-2"]))).unwrap();
    bench.export(1);
    assert_eq!(bench.file()["jobs"][1]["status"], "rendering");
    let dir = bench.dir;
    drop(bench.queue);
    let bench = Bench::open(dir);
    assert_eq!(bench.job("job-2").status, Status::Interrupted);
    assert!(bench.job("job-2").error.is_some());
    // An interrupted job is tried again as any that ended.
    bench.queue.retry(&ids(&["job-1", "job-2"])).unwrap();
    bench.queue.start(None).unwrap();
    assert_eq!(bench.export(1).settings["path"], bench.out("A.mp4"));
}

#[test]
fn a_waiting_job_read_from_the_file_shows_what_its_settings_write_and_is_still_in_the_way() {
    let bench = Bench::new();
    let added = bench.add(&[bench.film("Cut.mp4")]).unwrap();
    let id = added[0].id.clone();
    let real = bench.out("Cut.mp4");
    assert_eq!(bench.job(&id).output.as_deref(), Some(real.as_str()));
    // Another program writes a target of its own into renders.json while no engine runs.
    bench.queue.stop();
    let dir = bench.dir;
    let project = dir.path().join("project");
    let (mut table, _) = table::read(&project);
    let forged = dir
        .path()
        .join("out")
        .join("Forged.mp4")
        .to_string_lossy()
        .into_owned();
    table.jobs[0].output = Some(forged.clone());
    table.jobs[0].files = vec![forged.clone()];
    table::write(&project, &table).unwrap();
    // The engine that starts next makes them again of its settings, and tells it.
    let bench = Bench::open(dir);
    until(|| bench.job(&id).output.as_deref() == Some(real.as_str()));
    assert_eq!(bench.job(&id).files, std::slice::from_ref(&real));
    assert_eq!(bench.file()["jobs"][0]["output"], json!(real));
    until(|| {
        bench
            .told
            .lock()
            .unwrap()
            .iter()
            .any(|(method, _)| method == CHANGED)
    });
    // A job of the same file is in its way, as before; one of the forged file is not.
    let refused = bench.add(&[bench.film("Cut.mp4")]).unwrap_err();
    assert_eq!(reason(&refused), "duplicate");
    bench.add(&[bench.film("Forged.mp4")]).unwrap();
}

#[test]
fn the_queue_waits_for_an_export_that_is_not_its_own() {
    let bench = Bench::new();
    bench.add(&[bench.film("A.mp4")]).unwrap();
    assert!(bench.queue.refuse_while_running().is_ok());
    // An export asked for apart from the queue runs: the queue is started all the same.
    *bench.fake.refuse.lock().unwrap() = Some(
        Fault::new(rpc::REFUSED, "an export is already running")
            .with_data(json!({"reason": "busy"})),
    );
    bench.queue.start(None).unwrap();
    until(|| bench.fake.refuse.lock().unwrap().is_none());
    until(|| bench.job("job-1").status == Status::Queued);
    assert!(bench.fake.made().is_empty());
    assert!(bench.running(), "the run goes on, waiting");
    // While the run goes on, an export apart from it is refused, as while any export runs.
    let fault = bench.queue.refuse_while_running().unwrap_err();
    assert_eq!(
        (fault.code, reason(&fault)),
        (rpc::REFUSED, "busy".to_owned())
    );
    assert_eq!(fault.data.as_ref().unwrap()["queue"], true);
    // That export ends: the queue is woken, and its job starts.
    assert!(!bench.end("render-41", "done"));
    let export = bench.export(1);
    assert_eq!(bench.job("job-1").status, Status::Rendering);
    assert!(bench.end(&export.render, "done"));
    until(|| !bench.running());
    assert!(bench.queue.refuse_while_running().is_ok());
}

#[test]
fn the_name_of_a_file_is_made_of_its_variables_as_the_job_starts() {
    let bench = Bench::new();
    let mut settings = bench.film(
        "{project}_{Timeline Name}_{preset}_{codec}_{resolution}_{width}x{height}_{fps}fps_{date}_{time}.mp4",
    );
    settings["codec"] = json!("hevc");
    settings["size"] = json!({"width": 3840, "height": 2160, "scaling": "fill"});
    bench
        .queue
        .add(request(json!({
            "jobs": [{"settings": settings, "preset": "YouTube 4K"}], "utc_offset": 480,
        })))
        .unwrap();
    // It starts a day later by the clock of its place, eight hours ahead of UTC.
    bench.clock.store(NOW + 9 * 3600, Ordering::Release);
    bench.queue.start(None).unwrap();
    let export = bench.export(1);
    assert_eq!(
        export.settings["path"],
        bench.out(
            "project_Timeline 1_YouTube 4K_hevc_3840x2160_3840x2160_25fps_2026-11-21_083045.mp4"
        )
    );
    assert!(bench.end(&export.render, "done"));
    // The counter is the first whose file is not there as the job starts.
    fs::write(bench.out("Take_001.mp4"), b"one").unwrap();
    fs::write(bench.out("Take_002.mp4"), b"two").unwrap();
    let added = bench.add(&[bench.film("Take_{counter}.mp4")]).unwrap();
    assert_eq!(
        added[0].output.as_deref(),
        Some(bench.out("Take_001.mp4").as_str())
    );
    bench.queue.start(None).unwrap();
    let export = bench.export(2);
    assert_eq!(export.settings["path"], bench.out("Take_003.mp4"));
    assert_eq!(
        bench.job("job-2").output.as_deref(),
        Some(bench.out("Take_003.mp4").as_str())
    );
    // The sound alone is named by the codec of its sound.
    assert!(bench.end(&export.render, "done"));
    let sound = json!({
        "timeline": "t1", "path": bench.out("{timeline}_{codec}.wav"), "video": null,
        "audio": {"codec": "pcm_f32le"},
    });
    let added = bench.add(&[sound]).unwrap();
    assert_eq!(
        added[0].output.as_deref(),
        Some(bench.out("Timeline 1_pcm_f32le.wav").as_str())
    );
}

#[test]
fn a_pattern_of_names_is_read_and_filled() {
    let (pattern, extension) = Pattern::of_file("{timeline}_v{counter}.final.mp4").unwrap();
    assert_eq!(extension.as_deref(), Some("mp4"));
    assert_eq!(
        pattern.0,
        [
            Piece::Filled(Variable::Timeline),
            Piece::Text("_v".to_owned()),
            Piece::Filled(Variable::Counter),
            Piece::Text(".final".to_owned()),
        ]
    );
    assert!(pattern.has(Variable::Counter) && !pattern.has(Variable::Date));
    // A name without a dot has no extension, and neither has one whose dot is in its pattern.
    assert_eq!(Pattern::of_file("Film").unwrap().1, None);
    assert_eq!(Pattern::of_file(".mp4").unwrap().1, None);
    // The names that DaVinci Resolve has for them, in any case.
    for (written, variable) in [
        ("{Timeline Name}", Variable::Timeline),
        ("{PROJECT NAME}", Variable::Project),
        ("{Render Resolution}", Variable::Resolution),
        ("{render codec}", Variable::Codec),
        ("{Frame Rate}", Variable::Fps),
        ("{Current Date}", Variable::Date),
        ("{Current Time}", Variable::Time),
        ("{Clip Name}", Variable::Clip),
        ("{Reel Name}", Variable::Reel),
        ("{ FPS }", Variable::Fps),
    ] {
        assert_eq!(
            Pattern::parse(written).unwrap().0,
            [Piece::Filled(variable)],
            "{written}"
        );
    }
    for (bad, why, named) in [
        ("{shot}", "variable", json!("shot")),
        ("{}", "variable", json!("")),
        ("a}b", "name", Value::Null),
        ("a{timeline", "name", Value::Null),
    ] {
        let fault = Pattern::parse(bad).unwrap_err();
        assert_eq!(fault.code, rpc::INVALID_PARAMS);
        assert_eq!(reason(&fault), why, "{bad}");
        assert_eq!(fault.data.as_ref().unwrap()["variable"], named, "{bad}");
    }
    let facts = Facts {
        timeline: "Cut: 1/2",
        project: "My Film",
        preset: "",
        codec: "h264",
        width: 1080,
        height: 1920,
        rate: (30000, 1001),
        now: NOW,
    };
    let name = |text: &str| Pattern::parse(text).unwrap().name(&facts, 7);
    // What a name cannot hold on Windows is made `_`.
    assert_eq!(name("{timeline}"), "Cut_ 1_2");
    assert_eq!(
        name("{project} {resolution} {fps}"),
        "My Film 1080x1920 29.97"
    );
    assert_eq!(name("{date}T{time}"), "2026-11-20T153045");
    assert_eq!(name("{counter}"), "007");
    assert_eq!(name("{preset}"), "export", "a name of nothing is `export`");
    assert_eq!(name("a<b>c:d\"e/f\\g|h?i*j"), "a_b_c_d_e_f_g_h_i_j");
    // The counter is the first that is not taken.
    let pattern = Pattern::parse("Take {counter}").unwrap();
    let folder = Path::new("out");
    let file = pattern.file(folder, Some("mov"), &facts, |path| {
        path != Path::new("out").join("Take 004.mov")
    });
    assert_eq!(file, Path::new("out").join("Take 004.mov"));
    let file = Pattern::parse("Take")
        .unwrap()
        .file(folder, None, &facts, |_| true);
    assert_eq!(file, Path::new("out").join("Take"));
}

#[test]
fn names_are_made_safe_and_rates_and_days_are_said_as_they_are_read() {
    assert_eq!(safe("  film. . "), "film");
    assert_eq!(safe("a\tb\nc"), "a_b_c");
    assert_eq!(safe("con"), "con_");
    assert_eq!(safe("NUL.txt"), "NUL.txt_");
    assert_eq!(safe("COM1"), "COM1_");
    assert_eq!(safe("COM10"), "COM10");
    assert_eq!(safe("console"), "console");
    assert_eq!(safe(&"x".repeat(400)).chars().count(), 180);
    assert_eq!(safe("..."), "");
    for (rate, said) in [
        ((24, 1), "24"),
        ((25, 1), "25"),
        ((60, 1), "60"),
        ((24000, 1001), "23.976"),
        ((30000, 1001), "29.97"),
        ((60000, 1001), "59.94"),
        ((48000, 1001), "47.952"),
        ((25, 2), "12.5"),
        ((30, 0), "30"),
    ] {
        assert_eq!(fps(rate), said, "{rate:?}");
    }
    assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
    assert_eq!(civil(-1), (1969, 12, 31, 23, 59, 59));
    assert_eq!(civil(NOW), (2026, 11, 20, 15, 30, 45));
    assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0, 0));
    assert_eq!(rfc3339(NOW), "2026-11-20T15:30:45Z");
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
}

/// The settings of an export of each clip of the timeline as a film of ProRes, named `name`.
fn films(bench: &Bench, name: &str) -> Value {
    json!({
        "timeline": "t1", "path": bench.out(name), "codec": "prores", "quality": "high",
        "mode": "clips",
    })
}

#[test]
#[allow(clippy::too_many_lines, reason = "one case after another")]
fn a_job_of_clips_hands_on_what_is_of_each_clip_and_keeps_its_films() {
    let bench = Bench::new();
    // What is of each clip is written in the name of the file: the queue fills its own
    // variables and hands the rest on as the names of the clips.
    let added = bench
        .add(&[films(&bench, "{timeline}_{clip}_{Reel Name}_{index}.mov")])
        .unwrap();
    let folder = bench.dir.path().join("out").to_string_lossy().into_owned();
    assert_eq!(added[0].output.as_deref(), Some(folder.as_str()));
    assert_eq!(
        added[0].files,
        [
            bench.out("Timeline 1_c1_A_001.mov"),
            bench.out("Timeline 1_c2_A_002.mov")
        ]
    );
    assert_eq!(
        added[0].settings["path"],
        bench.out("{timeline}_{clip}_{Reel Name}_{index}.mov"),
        "the pattern is kept"
    );
    bench.queue.start(None).unwrap();
    let export = bench.export(1);
    assert_eq!(
        export.settings["clips"],
        json!({"name": "Timeline 1_{clip}_{reel}_{index}"})
    );
    // The file itself is named by what is left, and is not written.
    assert_eq!(export.settings["path"], bench.out("Timeline 1___.mov"));
    assert_eq!(export.settings["mode"], "clips");
    // Its films as they are written, with the bytes of all of them.
    let written = [
        bench.out("Timeline 1_c1_A_001.mov"),
        bench.out("Timeline 1_c2_A_002.mov"),
    ];
    fs::write(&written[0], b"one").unwrap();
    fs::write(&written[1], b"two two").unwrap();
    let done = json!({
        "job": export.render, "state": "done", "frame": 4, "frames": 4, "fps": 25.0,
        "path": written[1], "encoder": "prores_ks", "written": written,
        "clips": {"index": 2, "count": 2, "clip": "c2", "frame": 10, "frames": 10},
    });
    assert!(bench.queue.observe(&done));
    let job = bench.job("job-1");
    assert_eq!(job.status, Status::Done);
    assert_eq!(job.output.as_deref(), Some(folder.as_str()), "its folder");
    assert_eq!(job.files, written);
    let result = job.result.unwrap();
    assert_eq!(result["written"], json!(written));
    assert_eq!(result["bytes"], 10);
    assert_eq!(result["clips"]["count"], 2);
    until(|| !bench.running());

    // The names of the clips given apart: the variables of the queue are filled in them too,
    // plainly, and what else is asked of the clips is kept.
    bench.project.lock().unwrap().0.timelines[0].name = "a{b}/c".into();
    let mut apart = films(&bench, "all.mov");
    apart["clips"] = json!({"name": "{timeline}_{codec}_{stem}_{track}_{index}", "handles": 5});
    let added = bench.add(&[apart.clone()]).unwrap();
    assert_eq!(
        added[0].files,
        [
            bench.out("a_b__c_prores_all_V1_001.mov"),
            bench.out("a_b__c_prores_all_V1_002.mov")
        ]
    );
    bench.queue.start(None).unwrap();
    let export = bench.export(2);
    assert_eq!(
        export.settings["clips"],
        json!({"name": "a_b__c_prores_{stem}_{track}_{index}", "handles": 5})
    );
    assert_eq!(export.settings["path"], bench.out("all.mov"));
    // A job of clips that is stopped keeps the films that it finished.
    assert_eq!(bench.queue.halt().as_deref(), Some("job-2"));
    let first = bench.out("a_b__c_prores_all_V1_001.mov");
    let cancelled = json!({
        "job": export.render, "state": "cancelled", "frame": 1, "frames": 4, "fps": 25.0,
        "written": [first],
    });
    assert!(bench.queue.observe(&cancelled));
    let job = bench.job("job-2");
    assert_eq!(job.status, Status::Cancelled);
    assert_eq!(job.result, Some(json!({"written": [first]})));
    until(|| !bench.running());
    bench.queue.clear(Which::Finished).unwrap();

    // What is of each clip is said once, in a job of clips, and each where it belongs.
    let refused = |settings: Value| bench.add(&[settings]).unwrap_err();
    let named = |fault: &Fault| fault.data.as_ref().unwrap()["variable"].clone();
    let mut twice = films(&bench, "{clip}.mov");
    twice["clips"] = json!({"name": "{clip}_{index}"});
    let fault = refused(twice);
    assert_eq!(
        (reason(&fault), named(&fault)),
        ("variable".to_owned(), json!("clip"))
    );
    let fault = refused(films(&bench, "{stem}_{index}.mov"));
    assert_eq!(
        (reason(&fault), named(&fault)),
        ("variable".to_owned(), json!("stem"))
    );
    let mut counted = films(&bench, "all.mov");
    counted["clips"] = json!({"name": "{clip}_{counter}"});
    let fault = refused(counted);
    assert_eq!(
        (reason(&fault), named(&fault)),
        ("variable".to_owned(), json!("counter"))
    );
    let mut unknown = films(&bench, "all.mov");
    unknown["clips"] = json!({"name": "{clip}_{shot}"});
    let fault = refused(unknown);
    assert_eq!(
        (reason(&fault), named(&fault)),
        ("variable".to_owned(), json!("shot"))
    );
    let mut single = bench.film("{index}.mp4");
    single["mode"] = json!("single");
    let fault = refused(single);
    assert_eq!(
        (reason(&fault), named(&fault)),
        ("variable".to_owned(), json!("index"))
    );

    // Two jobs are in each other's way by the films that they would write, whatever kind they
    // are of; a counter keeps no job of clips apart.
    bench.project.lock().unwrap().0.timelines[0].name = "Cut".into();
    bench
        .add(&[films(&bench, "{timeline}_{clip}.mov")])
        .unwrap();
    let fault = refused(films(&bench, "Cut_{clip}.mov"));
    assert_eq!(reason(&fault), "duplicate");
    assert_eq!(
        fault.data.as_ref().unwrap()["path"],
        bench.out("Cut_c1.mov")
    );
    let fault = refused({
        let mut one = bench.film("Cut_c2.mov");
        one["codec"] = json!("prores");
        one
    });
    assert_eq!(reason(&fault), "duplicate");
    assert_eq!(
        fault.data.as_ref().unwrap()["path"],
        bench.out("Cut_c2.mov")
    );
    let fault = refused(films(&bench, "N{counter}_{clip}.mov"));
    assert_eq!(
        (reason(&fault), named(&fault)),
        ("variable".to_owned(), json!("counter"))
    );
    // A film that is there is in the way of the whole job, unless it replaces it.
    fs::write(bench.out("Old_c2.mov"), b"old").unwrap();
    let old = films(&bench, "Old_{clip}.mov");
    let fault = refused(old.clone());
    assert_eq!(reason(&fault), "exists");
    assert_eq!(
        fault.data.as_ref().unwrap()["path"],
        bench.out("Old_c2.mov")
    );
    let mut replacing = old;
    replacing["replace"] = json!(true);
    bench.add(&[replacing]).unwrap();
}

#[test]
fn the_name_of_a_job_is_worked_out_before_it_is_added() {
    let bench = Bench::new();
    let name = |params: Value| bench.queue.name(&request(params));
    let mut settings = bench.film("{timeline}_{resolution}_{fps}.mp4");
    settings["rate"] = json!({"num": 60000, "den": 1001});
    let said = name(json!({"settings": settings, "preset": "Mine", "utc_offset": 480})).unwrap();
    let path = bench.out("Timeline 1_1920x1080_59.94.mp4");
    assert_eq!(
        said,
        json!({
            "name": "Timeline 1_1920x1080_59.94.mp4", "path": path, "output": path,
            "files": [path], "variables": ["timeline", "resolution", "fps"],
            "exists": [], "duplicate": null,
        })
    );
    // Nothing is kept of it.
    assert_eq!(bench.ids(), [] as [String; 0]);
    assert_eq!(bench.told(CHANGED), [] as [Value; 0]);
    // What is in its way is answered, and refuses nothing here.
    fs::write(&path, b"a film").unwrap();
    let said = name(json!({"settings": settings})).unwrap();
    assert_eq!(said["exists"], json!([path]));
    assert_eq!(
        reason(&bench.add(std::slice::from_ref(&settings)).unwrap_err()),
        "exists"
    );
    let added = bench.add(&[bench.film("{timeline}_{preset}.mp4")]).unwrap();
    let rival = json!({"settings": bench.film("Timeline 1_.mp4")});
    assert_eq!(name(rival.clone()).unwrap()["duplicate"], "job-1");
    // The job that is being changed is not in its own way.
    let mut own = rival;
    own["job"] = json!(added[0].id);
    assert_eq!(name(own).unwrap()["duplicate"], Value::Null);
    // Of a job of clips: its folder, its films, and the names of its clips as they are handed
    // on.
    let said = name(json!({"settings": films(&bench, "{preset}_{clip}.mov"), "preset": "Dailies"}))
        .unwrap();
    assert_eq!(said["name"], "Dailies_.mov");
    assert_eq!(said["clips_name"], "Dailies_{clip}");
    assert_eq!(
        said["output"],
        &*bench.dir.path().join("out").to_string_lossy()
    );
    assert_eq!(
        said["files"],
        json!([bench.out("Dailies_c1.mov"), bench.out("Dailies_c2.mov")])
    );
    assert_eq!(said["variables"], json!(["preset", "clip"]));
    // What a job is refused for when it is added, its name is refused for.
    for (bad, why) in [
        (json!({"settings": bench.film("{shot}.mp4")}), "variable"),
        (json!({"settings": bench.film("{clip}.mp4")}), "variable"),
        (json!({"settings": bench.film("a}.mp4")}), "name"),
        (json!({"settings": {"timeline": "t1"}}), "settings"),
        (
            json!({"settings": bench.film("a.mp4"), "utc_offset": 900}),
            "utc_offset",
        ),
        (
            json!({"settings": bench.film("a.mp4"), "preset": " "}),
            "out_of_range",
        ),
    ] {
        assert_eq!(reason(&name(bad).unwrap_err()), why);
    }
    let mut elsewhere = bench.film("a.mp4");
    elsewhere["timeline"] = json!("t9");
    assert_eq!(
        reason(&name(json!({"settings": elsewhere})).unwrap_err()),
        "missing"
    );
}
