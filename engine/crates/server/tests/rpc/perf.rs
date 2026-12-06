//! The times of a large project through the engine itself: the binary started on a project of
//! the benchmarks (`columbina_model::samples::large`), and a client that opens it and edits it
//! as the desktop does. It needs a quiet machine and a release build, and never runs with the
//! other tests: it is ignored, and run by one command (from `engine/`, through the script that
//! lets one heavy job run at a time):
//!
//! ```text
//! COLUMBINA_BENCH_SIZE=L \
//! COLUMBINA_BENCH_BASELINE="F:/agent harness/_review/perf/baseline-L.json" \
//! bash "F:/agent harness/_review/heavy.sh" \
//!   cargo test --release -p columbina-server --test rpc perf::the_times -- --ignored --nocapture
//! ```
//!
//! It prints one object of JSON on stdout, and under it the same numbers as a page to read,
//! each beside the budget of the plan and beside the baseline. The baseline is a file outside
//! the repository, named by `COLUMBINA_BENCH_BASELINE`: where there is none yet, this run is
//! written as it; where there is one, it is compared with and left as it is
//! (`COLUMBINA_BENCH_REBASE=1` writes this run over it). `COLUMBINA_BENCH_SIZE` is `M`, `L`
//! (as when it is not set) or `XL`; `COLUMBINA_BENCH_DIR` is where the project is made (a
//! directory `columbina-bench-<size>` in it, which is left there), a temporary directory
//! otherwise; `COLUMBINA_BENCH_OUT` is a file that the object is written to as well.
//!
//! Nothing is held to a bound here: times depend on the machine and on what else it does, and
//! what the benchmarks hold the engine to is counted elsewhere (`model/tests/large.rs`,
//! `store/tests/large.rs`, `server/src/session/counts.rs`).
//!
//! The media of the project is not there, so nothing is read of pictures or sound: the export
//! is timed to the first word that the engine says of it, which may be that it cannot read a
//! file.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

use columbina_model::resolve::{duration, video_at};
use columbina_model::samples::large::{written, Size, Spec};
use columbina_model::samples::session::{session, Step};
use columbina_model::Project;
use columbina_store::samples::write_large;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStdout, Command};

use super::Client;

/// The seed of the projects of the benchmarks.
const SEED: u64 = 6;

/// How long the engine may take over one thing before the run is given up: a project of the
/// largest size is opened and copied slowly today.
const PATIENCE: Duration = Duration::from_mins(15);

/// The longest line of the engine that is read as JSON; a longer one (the answer to
/// `project.get`) is only measured.
const SMALL: usize = 4 << 20;

/// How many trims are timed.
const EDITS: usize = 20;

/// How long the wheel is dragged at least, and for how many turns at least.
const DRAG: Duration = Duration::from_secs(10);
const TURNS: u32 = 60;

/// The most turns of the wheel in a second, as a hand drags it: one a frame of a screen of 60 Hz.
/// A turn that the engine answers sooner waits for its frame, as the desktop would.
const FRAME: Duration = Duration::from_micros(16_667);

/// How many frames of the main timeline are asked what they show.
const FRAMES: i64 = 1000;

/// The budgets of the plan for a film (the research of performance, 1.4), by the name of the
/// number that each is of.
const BUDGETS: [(&str, f64); 10] = [
    ("open_usable_ms", 5000.0),
    ("edit_ms_p95", 50.0),
    ("ripple_ms", 50.0),
    ("turn_ms_p95", 8.0),
    ("undo_ms", 50.0),
    ("redo_ms", 50.0),
    ("saved_bytes_a_minute_dragging", 50_000_000.0),
    ("resolve_us_a_frame_mean", 1000.0),
    ("export_first_word_ms", 2000.0),
    ("engine_peak_bytes", 2_000_000_000.0),
];

/// An engine that was started for the benchmark.
struct Started {
    child: Child,
    /// Its stdout, kept open so that it never writes to a closed pipe.
    _stdout: BufReader<ChildStdout>,
    address: String,
    pid: u32,
}

/// Start the engine on `dir`, headless, and wait for the line that says where it listens.
async fn start(dir: &Path) -> Started {
    let mut child = Command::new(env!("CARGO_BIN_EXE_columbina-engine"))
        .arg("--project")
        .arg(dir)
        .arg("--headless")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    tokio::time::timeout(PATIENCE, stdout.read_line(&mut first))
        .await
        .expect("the engine says where it listens")
        .unwrap();
    assert!(!first.is_empty(), "the engine ended before it listened");
    let line: Value = serde_json::from_str(&first).unwrap();
    Started {
        child,
        _stdout: stdout,
        address: line["listening"].as_str().unwrap().to_owned(),
        pid: u32::try_from(line["pid"].as_u64().unwrap()).unwrap(),
    }
}

/// The milliseconds since `since`.
fn millis(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// The next line of the engine, with its newline, if it comes within `within`.
async fn line_within(client: &mut Client, within: Duration) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let read = tokio::time::timeout(within, client.reader.read_until(b'\n', &mut bytes))
        .await
        .ok()?
        .unwrap();
    assert!(
        read > 0 && bytes.ends_with(b"\n"),
        "the engine closed the connection"
    );
    Some(bytes)
}

/// What the engine answered a request with.
struct Answered {
    /// The answer, unless it was too long to be read as JSON.
    answer: Option<Value>,
    /// How many bytes the answer was.
    bytes: usize,
    /// How long it took, from the request being written to the last byte of the answer.
    ms: f64,
    /// The notifications that came before it.
    notes: Vec<Value>,
}

impl Answered {
    /// The result, of an answer that is one and was read.
    fn result(&self) -> &Value {
        let answer = self
            .answer
            .as_ref()
            .expect("an answer short enough to read");
        assert!(answer.get("error").is_none(), "{answer}");
        &answer["result"]
    }
}

/// A line of the engine as JSON, and whether it is an answer: a line too long to read is taken
/// for a notification where it says a method at its start, and else for the answer.
fn read(line: &[u8]) -> (Option<Value>, bool) {
    if line.len() <= SMALL {
        let value: Value = serde_json::from_slice(line).unwrap();
        let answer = value.get("id").is_some();
        (Some(value), answer)
    } else {
        let head = String::from_utf8_lossy(&line[..256]);
        (None, !head.contains("\"method\""))
    }
}

/// Call a method and wait for its answer, however long it is.
async fn ask(client: &mut Client, method: &str, params: Option<Value>) -> Answered {
    let started = Instant::now();
    let id = client.request(method, params).await;
    let mut notes = vec![];
    loop {
        let line = line_within(client, PATIENCE)
            .await
            .unwrap_or_else(|| panic!("no answer to {method} in time"));
        let ms = millis(started);
        match read(&line) {
            (value, true) => {
                if let Some(value) = &value {
                    assert_eq!(value["id"], id, "{value}");
                }
                return Answered {
                    answer: value,
                    bytes: line.len(),
                    ms,
                    notes,
                };
            }
            (Some(note), false) => notes.push(note),
            (None, false) => {}
        }
    }
}

/// Apply one change as a transaction, as part of the gesture `wheel` where `gesture` says
/// whether it ends it; and give how long the engine took to answer.
async fn apply(client: &mut Client, change: &Value, gesture: Option<bool>) -> f64 {
    let mut params = json!({ "ops": [change] });
    if let Some(end) = gesture {
        params["gesture"] = json!({ "id": "wheel", "end": end });
    }
    let answered = ask(client, "transaction.apply", Some(params)).await;
    let _ = answered.result();
    answered.ms
}

/// The numbers of a run, in the order in which they were measured.
#[derive(Default)]
struct Numbers(Vec<(String, Value)>);

impl Numbers {
    /// A value of any kind.
    fn say(&mut self, name: &str, value: Value) {
        self.0.push((name.into(), value));
    }

    /// A time or another number with a fraction, kept to a hundredth.
    fn put(&mut self, name: &str, value: f64) {
        self.say(name, json!((value * 100.0).round() / 100.0));
    }

    /// A count.
    fn count(&mut self, name: &str, value: u64) {
        self.say(name, json!(value));
    }

    /// The number of a name, if it was measured.
    fn get(&self, name: &str) -> Option<&Value> {
        self.0
            .iter()
            .find(|(of, _)| of == name)
            .map(|(_, value)| value)
    }

    /// The numbers as one object of JSON, in their order.
    fn object(&self) -> String {
        let fields: Vec<String> = self
            .0
            .iter()
            .map(|(name, value)| format!("{}:{value}", Value::String(name.clone())))
            .collect();
        format!("{{{}}}", fields.join(","))
    }

    /// The middle, the 95th hundredth and the most of `times`, under `name`.
    fn spread(&mut self, name: &str, times: &mut [f64]) {
        times.sort_by(f64::total_cmp);
        let at = |hundredths: usize| times[(times.len() * hundredths).div_ceil(100).max(1) - 1];
        self.put(&format!("{name}_p50"), at(50));
        self.put(&format!("{name}_p95"), at(95));
        self.put(&format!("{name}_max"), at(100));
    }
}

/// A number of JSON as a float.
fn float(value: &Value) -> Option<f64> {
    value.as_f64()
}

/// The numbers as a page to read: each beside the budget of the plan, where it has one, and
/// beside the baseline, where there is one, with how many times the baseline it is.
fn page(now: &[(String, Value)], baseline: Option<&Map<String, Value>>) -> String {
    let mut page = format!(
        "{:<34} {:>16} {:>16} {:>16} {:>8}\n",
        "", "now", "budget", "baseline", "times"
    );
    for (name, value) in now {
        let budget = BUDGETS
            .iter()
            .find(|(of, _)| *of == name.as_str())
            .map_or_else(String::new, |(_, budget)| budget.to_string());
        let before = baseline.and_then(|baseline| baseline.get(name));
        let times = match (float(value), before.and_then(float)) {
            (Some(now), Some(before)) if before > 0.0 => format!("{:.2}", now / before),
            _ => String::new(),
        };
        let before = before.map_or_else(String::new, Value::to_string);
        let _ = writeln!(
            page,
            "{name:<34} {:>16} {budget:>16} {before:>16} {times:>8}",
            value.to_string()
        );
    }
    page
}

/// The resident memory of a process and the most that it has been, in bytes, where the system
/// says them.
#[cfg(windows)]
fn memory_of(pid: u32) -> Option<(u64, u64)> {
    let script =
        format!("$p = Get-Process -Id {pid}; \"$($p.WorkingSet64) $($p.PeakWorkingSet64)\"");
    let said = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&said.stdout).into_owned();
    let mut numbers = text.split_whitespace().map(str::parse::<u64>);
    Some((numbers.next()?.ok()?, numbers.next()?.ok()?))
}

/// The resident memory of a process and the most that it has been, in bytes, where the system
/// says them.
#[cfg(target_os = "linux")]
fn memory_of(pid: u32) -> Option<(u64, u64)> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let kilobytes = |name: &str| {
        let line = status.lines().find(|line| line.starts_with(name))?;
        line.split_whitespace().nth(1)?.parse::<u64>().ok()
    };
    Some((kilobytes("VmRSS:")? * 1024, kilobytes("VmHWM:")? * 1024))
}

/// The memory of a process and the most that it has been, in bytes, where the system says them:
/// on macOS its footprint, the memory that the system counts as the process's (as Activity
/// Monitor shows it), since the system keeps no peak of what is resident.
#[cfg(target_os = "macos")]
fn memory_of(pid: u32) -> Option<(u64, u64)> {
    let pid = i32::try_from(pid).ok()?;
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the flavour V4 has the system write a `rusage_info_v4` where it is pointed to, which
    // `usage` has room for and outlives the call; it is read only once the call says it was written.
    #[allow(
        unsafe_code,
        reason = "the usage of another process, which only the system tells"
    )]
    let usage = unsafe {
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, usage.as_mut_ptr().cast()) != 0 {
            return None;
        }
        usage.assume_init()
    };
    Some((
        usage.ri_phys_footprint,
        usage.ri_lifetime_max_phys_footprint,
    ))
}

/// The resident memory of a process, in bytes, where the system says it: the most that it has
/// been is not said here, and is given as the same.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn memory_of(pid: u32) -> Option<(u64, u64)> {
    let said = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let kilobytes = String::from_utf8_lossy(&said.stdout)
        .trim()
        .parse::<u64>()
        .ok()?;
    Some((kilobytes * 1024, kilobytes * 1024))
}

/// The size to run: `COLUMBINA_BENCH_SIZE`, or a film.
fn size() -> Size {
    match std::env::var("COLUMBINA_BENCH_SIZE") {
        Ok(name) => Size::named(&name).unwrap_or_else(|| panic!("no size is named {name}")),
        Err(_) => Size::L,
    }
}

/// When the file of the project was written last, and how long it is.
fn written_at(file: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// How many bytes the journal of the project holds, beside its file: none where there is no
/// journal.
fn journal_bytes(file: &Path) -> u64 {
    std::fs::metadata(file.with_file_name(columbina_store::JOURNAL_FILE))
        .map_or(0, |meta| meta.len())
}

/// Open the project: start the engine, say hello and take the whole project, as the desktop
/// does before its timeline can be used.
async fn open(dir: &Path, numbers: &mut Numbers) -> (Started, Client) {
    let started = Instant::now();
    let engine = start(dir).await;
    numbers.put("open_listening_ms", millis(started));
    let mut client = Client::connect(&engine.address).await;
    client.hello("desktop").await;
    numbers.put("open_hello_ms", millis(started));
    let project = ask(&mut client, "project.get", None).await;
    numbers.put("open_project_get_ms", project.ms);
    numbers.count("project_get_bytes", u64::try_from(project.bytes).unwrap());
    numbers.put("open_usable_ms", millis(started));
    (engine, client)
}

/// Time the edits of the session: twenty trims, the ripple delete and the move.
async fn edits(client: &mut Client, steps: &[Step], numbers: &mut Numbers) {
    for step in steps {
        let Step::Change { name, change } = step else {
            continue;
        };
        if *name == "trim" {
            let mut one = change.clone();
            one["delta"] = json!(-1);
            let mut times = Vec::with_capacity(EDITS);
            for _ in 0..EDITS {
                times.push(apply(client, &one, None).await);
            }
            numbers.spread("edit_ms", &mut times);
        } else {
            let ms = apply(client, change, None).await;
            numbers.put(&format!("{name}_ms"), ms);
        }
    }
}

/// Drag the wheel for [`DRAG`] and [`TURNS`] turns at least, each turn a transaction of one
/// gesture, and count what the engine writes of the project meanwhile.
async fn drag(client: &mut Client, steps: &[Step], file: &Path, numbers: &mut Numbers) {
    let turn = steps
        .iter()
        .find_map(|step| match step {
            Step::Gesture { changes, .. } => changes.first(),
            _ => None,
        })
        .expect("the wheel of the session");
    let mut times = vec![];
    let (mut saves, mut written) = (0_u64, 0_u64);
    let mut last = written_at(file);
    let mut journaled = journal_bytes(file);
    let started = Instant::now();
    let mut turns = 0_u32;
    while turns < TURNS || started.elapsed() < DRAG {
        turns += 1;
        let mut one = turn.clone();
        // A value that the turn before did not set, within what a gain may be.
        one["params"]["primaries"]["gain"]["y"] = json!(1.001 + f64::from(turns % 1000) * 0.001);
        times.push(apply(client, &one, Some(false)).await);
        let now = written_at(file);
        if now != last {
            saves += 1;
            written += now.map_or(0, |(_, bytes)| bytes);
            last = now;
        }
        // What the journal grew by is written too: the records of the turns. It begins again
        // where the file of the project is written, which is counted above.
        let held = journal_bytes(file);
        written += held.saturating_sub(journaled);
        journaled = held;
        // The next turn comes with the next frame of the screen, not before.
        let next = started + FRAME * turns;
        if let Some(wait) = next.checked_duration_since(Instant::now()) {
            tokio::time::sleep(wait).await;
        }
    }
    let mut end = turn.clone();
    end["params"]["primaries"]["gain"]["y"] = json!(1.5);
    times.push(apply(client, &end, Some(true)).await);
    let dragged = millis(started);
    numbers.count("turns", u64::from(turns) + 1);
    numbers.spread("turn_ms", &mut times);
    numbers.count("saves_dragging", saves);
    let a_minute = float(&json!(written)).unwrap_or(0.0) * 60_000.0 / dragged;
    numbers.put("saved_bytes_a_minute_dragging", a_minute);
}

/// Time the undo and the redo of the drag: the middle of three of each.
async fn steps_back(client: &mut Client, numbers: &mut Numbers) {
    let (mut undos, mut redos) = (vec![], vec![]);
    for _ in 0..3 {
        let undo = ask(client, "history.undo", None).await;
        let _ = undo.result();
        undos.push(undo.ms);
        let redo = ask(client, "history.redo", None).await;
        let _ = redo.result();
        redos.push(redo.ms);
    }
    undos.sort_by(f64::total_cmp);
    redos.sort_by(f64::total_cmp);
    numbers.put("undo_ms", undos[1]);
    numbers.put("redo_ms", redos[1]);
}

/// Time the start of an export of the first second of the main timeline: to the answer, and
/// to the first word of its progress, which may be that it failed, the media not being there.
async fn export(client: &mut Client, timeline: &str, out: &Path, numbers: &mut Numbers) {
    let started = Instant::now();
    let params = json!({
        "timeline": timeline, "path": out.join("first-second.mov"), "codec": "prores",
        "quality": "high", "replace": false, "range": { "from": 0, "to": 24 },
    });
    let answered = ask(client, "render.start", Some(params)).await;
    numbers.put("export_answer_ms", answered.ms);
    let answer = answered.answer.clone().unwrap_or(Value::Null);
    if let Some(error) = answer.get("error") {
        numbers.put("export_first_word_ms", answered.ms);
        numbers.say("export_first_word", error["message"].clone());
        return;
    }
    let mut notes = answered.notes;
    let word = loop {
        if let Some(note) = notes
            .iter()
            .find(|note| note["method"] == "render.progress")
        {
            break Some(note["params"].clone());
        }
        let Some(line) = line_within(client, Duration::from_secs(60)).await else {
            break None;
        };
        if let (Some(note), false) = read(&line) {
            notes.push(note);
        }
    };
    numbers.put("export_first_word_ms", millis(started));
    let state = word
        .as_ref()
        .map_or(Value::Null, |word| word["state"].clone());
    numbers.say("export_first_word", state.clone());
    if state == "running" {
        // Whatever it answers: the engine is ended after this.
        let job = answer["result"]["job"].clone();
        let _ = ask(client, "render.cancel", Some(json!({ "job": job }))).await;
    }
}

/// Time what the model says a frame shows, over frames of the whole main timeline, in this
/// program: the engine asks the same of the same model for every frame that it draws.
fn resolve(project: &Project, numbers: &mut Numbers) {
    let main = &project.timelines[0];
    let frames = duration(main);
    let (mut all, mut most) = (0.0_f64, 0.0_f64);
    for asked in 0..FRAMES {
        let started = Instant::now();
        let layers = video_at(main, project, frames * asked / FRAMES);
        let micros = started.elapsed().as_secs_f64() * 1_000_000.0;
        assert!(layers.len() <= 2 * main.tracks.len());
        all += micros;
        most = most.max(micros);
    }
    numbers.put(
        "resolve_us_a_frame_mean",
        all / float(&json!(FRAMES)).unwrap_or(1.0),
    );
    numbers.put("resolve_us_a_frame_max", most);
}

/// Where the project of the run is made: a directory of `COLUMBINA_BENCH_DIR`, which is kept,
/// or a temporary one, which is taken away with what is given back.
fn project_dir(size: Size) -> (PathBuf, Option<tempfile::TempDir>) {
    if let Some(dir) = std::env::var_os("COLUMBINA_BENCH_DIR") {
        let dir = PathBuf::from(dir).join(format!("columbina-bench-{}", size.name()));
        (dir, None)
    } else {
        let dir = tempfile::tempdir().unwrap();
        (dir.path().to_owned(), Some(dir))
    }
}

/// Write the numbers where the environment says, and print them: the object on stdout, and the
/// page under it, beside the baseline where there is one.
fn report(numbers: &Numbers) {
    let text = numbers.object();
    println!("{text}");
    if let Some(out) = std::env::var_os("COLUMBINA_BENCH_OUT") {
        std::fs::write(out, format!("{text}\n")).unwrap();
    }
    let mut baseline = None;
    if let Some(file) = std::env::var_os("COLUMBINA_BENCH_BASELINE").map(PathBuf::from) {
        let rebase = std::env::var_os("COLUMBINA_BENCH_REBASE").is_some();
        match std::fs::read_to_string(&file) {
            Ok(before) if !rebase => {
                let before: Value = serde_json::from_str(&before).unwrap();
                baseline = before.as_object().cloned();
            }
            _ => {
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent).unwrap();
                }
                std::fs::write(&file, format!("{text}\n")).unwrap();
                println!("this run is written as the baseline, {}", file.display());
            }
        }
    }
    println!("{}", page(&numbers.0, baseline.as_ref()));
}

#[tokio::test]
#[ignore = "times need a quiet machine and a release build: run by the command of this file"]
async fn the_times_of_a_large_project_through_the_engine_are_measured_and_compared() {
    let size = size();
    let (dir, _kept) = project_dir(size);
    let mut numbers = Numbers::default();
    numbers.say("size", Value::String(size.name().into()));
    numbers.count("seed", SEED);

    let started = Instant::now();
    let (store, project) = write_large(&dir, &Spec::of(size), SEED).unwrap();
    numbers.put("make_and_write_ms", millis(started));
    let file = store.project_path();
    numbers.count("bytes_of_the_file", written(&project).0);
    let clips: usize = project
        .timelines
        .iter()
        .flat_map(|timeline| &timeline.tracks)
        .map(|track| track.clips.len())
        .sum();
    numbers.count("clips", u64::try_from(clips).unwrap());
    let steps = session(&project);
    let timeline = project.timelines[0].id.clone();
    resolve(&project, &mut numbers);
    // The engine has the machine to itself from here.
    drop(project);

    let (mut engine, mut client) = open(&dir, &mut numbers).await;
    if let Some((resident, _)) = memory_of(engine.pid) {
        numbers.count("engine_resident_bytes_opened", resident);
    }
    edits(&mut client, &steps, &mut numbers).await;
    drag(&mut client, &steps, &file, &mut numbers).await;
    steps_back(&mut client, &mut numbers).await;
    let out = tempfile::tempdir().unwrap();
    export(&mut client, &timeline, out.path(), &mut numbers).await;
    if let Some((resident, peak)) = memory_of(engine.pid) {
        numbers.count("engine_resident_bytes", resident);
        numbers.count("engine_peak_bytes", peak);
    }
    // It is ended as it is, not asked to save a last time: nothing of the project is kept.
    drop(client);
    let _ = engine.child.kill().await;
    report(&numbers);
}

#[test]
fn the_page_of_numbers_sets_each_beside_its_budget_and_its_baseline() {
    let mut now = Numbers::default();
    now.put("edit_ms_p95", 120.0);
    now.count("clips", 8000);
    let before = json!({ "edit_ms_p95": 60.0 });
    let page = page(&now.0, before.as_object());
    let lines: Vec<Vec<&str>> = page
        .lines()
        .map(|line| line.split_whitespace().collect())
        .collect();
    assert_eq!(lines[0], ["now", "budget", "baseline", "times"]);
    assert_eq!(lines[1], ["edit_ms_p95", "120.0", "50", "60.0", "2.00"]);
    assert_eq!(lines[2], ["clips", "8000"]);
    let mut times = [5.0, 1.0, 3.0, 2.0, 4.0];
    now.spread("turn_ms", &mut times);
    assert_eq!(now.get("turn_ms_p50"), Some(&json!(3.0)));
    assert_eq!(now.get("turn_ms_p95"), Some(&json!(5.0)));
    assert_eq!(now.get("turn_ms_max"), Some(&json!(5.0)));
    assert_eq!(
        serde_json::from_str::<Value>(&now.object()).unwrap()["clips"],
        8000
    );
}
