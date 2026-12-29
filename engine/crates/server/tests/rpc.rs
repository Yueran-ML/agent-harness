//! The engine as its clients see it: the binary itself, started on a directory of its own, and
//! clients that connect to it as the desktop and the agent do, by the address that it gives.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, Command};
use tokio::task::JoinHandle;

/// The media that the tests make, shared with the tests of `clavilux-media`.
#[path = "../../media/tests/support/mod.rs"]
mod support;

#[path = "rpc/timeline.rs"]
mod timeline;

#[path = "rpc/render.rs"]
mod render;

#[path = "rpc/null.rs"]
mod null;

#[path = "rpc/grades.rs"]
mod grades;

#[path = "rpc/scopes.rs"]
mod scopes;

#[path = "rpc/clipboard.rs"]
mod clipboard;

#[path = "rpc/media_audio.rs"]
mod media_audio;

#[path = "rpc/media_slate.rs"]
mod media_slate;

#[path = "rpc/audition.rs"]
mod audition;

#[path = "rpc/mixed_waveforms.rs"]
mod mixed_waveforms;

#[path = "rpc/luts.rs"]
mod luts;

#[path = "rpc/compare.rs"]
mod compare;

#[path = "rpc/palettes.rs"]
mod palettes;

#[path = "rpc/stills.rs"]
mod stills;

#[path = "rpc/project_luts.rs"]
mod project_luts;

#[path = "rpc/highlight.rs"]
mod highlight;

#[path = "rpc/fusion_view.rs"]
mod fusion_view;

#[path = "rpc/color_page.rs"]
mod color_page;

#[path = "rpc/lut_preview.rs"]
mod lut_preview;

#[path = "rpc/viewport.rs"]
mod viewport;

#[path = "rpc/overlay.rs"]
mod overlay;

#[cfg(any(windows, target_os = "macos"))]
#[path = "rpc/presentation.rs"]
mod presentation;

#[cfg(any(windows, target_os = "macos"))]
#[path = "rpc/window.rs"]
mod window;

#[path = "rpc/window_presets.rs"]
mod window_presets;

#[path = "rpc/photo_presets.rs"]
mod photo_presets;

#[path = "rpc/window_nodes.rs"]
mod window_nodes;

#[path = "rpc/tracking.rs"]
mod tracking;

#[path = "rpc/fusion_tracking.rs"]
mod fusion_tracking;

#[path = "rpc/planar_tracking.rs"]
mod planar_tracking;

#[path = "rpc/stabilizing.rs"]
mod stabilizing;

#[path = "rpc/super_scale.rs"]
mod super_scale;

#[path = "rpc/processor_curves.rs"]
mod processor_curves;
#[path = "rpc/protocol.rs"]
mod protocol;
#[path = "rpc/sound.rs"]
mod sound;

#[path = "rpc/phase4_export.rs"]
mod phase4_export;

#[path = "rpc/photos.rs"]
mod photos;

#[path = "rpc/oriented_stills.rs"]
mod oriented_stills;

#[path = "rpc/media_metadata.rs"]
mod media_metadata;

#[path = "rpc/markers.rs"]
mod markers;

#[path = "rpc/interchange.rs"]
mod interchange;

#[path = "rpc/render_queue.rs"]
mod render_queue;

#[path = "rpc/perf.rs"]
mod perf;

#[path = "rpc/plugins.rs"]
mod plugins;

#[path = "rpc/camera_raw.rs"]
mod camera_raw;

#[path = "rpc/cinema_dng.rs"]
mod cinema_dng;

#[path = "rpc/raw_sound.rs"]
mod raw_sound;

#[path = "rpc/raw_readers.rs"]
mod raw_readers;

#[path = "rpc/overview.rs"]
mod overview;

#[path = "rpc/multicam.rs"]
mod multicam;
#[path = "rpc/render_cache.rs"]
mod render_cache;
#[path = "rpc/sync_bin.rs"]
mod sync_bin;

/// How long anything that should happen soon is waited for before the test fails.
const WAIT: Duration = Duration::from_secs(30);

/// A new directory for a project.
/// Whether the engine plays here in real time, as on a Mac or a PC of its own and on the runners
/// of Windows. A Mac that is a virtual machine, as the runners of GitHub's macOS are, has its
/// processors taken by the host for longer than the sound is kept ahead of the device, and its
/// sound comes short: a test that holds what plays to its time is not tried there, and says so.
fn plays_in_real_time(test: &str) -> bool {
    let virtual_machine = clavilux_media::virtual_machine();
    if virtual_machine {
        eprintln!("{test}: not tried on a Mac that is a virtual machine, which plays late");
    }
    !virtual_machine
}

fn project_dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// A directory as the engine writes it: in full, and on Windows without `\\?\`.
fn written(dir: &Path) -> String {
    let full = std::fs::canonicalize(dir).unwrap();
    let text = full.to_str().unwrap().to_owned();
    text.strip_prefix(r"\\?\")
        .map_or(text.clone(), str::to_owned)
}

/// An engine that was started, as its owner sees it.
struct Engine {
    child: Child,
    address: String,
    pid: u32,
    stderr: Arc<Mutex<String>>,
    /// Its stderr, where it is not read.
    _unread: Option<ChildStderr>,
    /// What it writes to stdout after its first line.
    stdout: JoinHandle<String>,
    _home: tempfile::TempDir,
}

/// What becomes of the stderr of an engine that is started.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stderr {
    /// It is read, a line at a time.
    Read,
    /// The pipe is closed at once, as when its owner has ended.
    Closed,
    /// It is never read, so that the pipe fills.
    Unread,
}

/// What came of starting an engine.
enum Started {
    Listening(Box<Engine>),
    Ended { code: i32, stderr: String },
}

/// Start an engine on `dir`, and read its first line.
async fn start(dir: &Path, args: &[&str]) -> Started {
    start_with(dir, args, Stderr::Read).await
}

/// Start an engine on `dir` whose stderr is read or not, and read its first line.
async fn start_with(dir: &Path, args: &[&str], mode: Stderr) -> Started {
    start_in(dir, args, mode, &[]).await
}

/// As [`start_with`], with the variables of `env` set for the engine.
async fn start_in(
    dir: &Path,
    args: &[&str],
    mode: Stderr,
    env: &[(&str, &std::ffi::OsStr)],
) -> Started {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_clavilux-engine"))
        .arg("--project")
        .arg(dir)
        .args(args)
        .env("CLAVILUX_HOME", home.path())
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stderr = Arc::new(Mutex::new(String::new()));
    let pipe = child.stderr.take().unwrap();
    let mut unread = None;
    let reading_stderr = match mode {
        Stderr::Read => {
            let mut errors = BufReader::new(pipe).lines();
            let stderr = Arc::clone(&stderr);
            tokio::spawn(async move {
                while let Ok(Some(line)) = errors.next_line().await {
                    let mut stderr = stderr.lock().unwrap();
                    stderr.push_str(&line);
                    stderr.push('\n');
                }
            })
        }
        Stderr::Closed => {
            drop(pipe);
            tokio::spawn(async {})
        }
        Stderr::Unread => {
            unread = Some(pipe);
            tokio::spawn(async {})
        }
    };
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    tokio::time::timeout(WAIT, stdout.read_line(&mut first))
        .await
        .expect("the engine says where it listens")
        .unwrap();
    if first.is_empty() {
        let status = tokio::time::timeout(WAIT, child.wait())
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(WAIT, reading_stderr)
            .await
            .unwrap()
            .unwrap();
        let stderr = stderr.lock().unwrap().clone();
        return Started::Ended {
            code: status.code().unwrap(),
            stderr,
        };
    }
    let line: Value = serde_json::from_str(&first).unwrap();
    let keys: Vec<&String> = line.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["listening", "pid", "protocol"], "{line}");
    assert_eq!(line["protocol"], 2);
    let pid = u32::try_from(line["pid"].as_u64().unwrap()).unwrap();
    assert_eq!(Some(pid), child.id());
    let rest = tokio::spawn(async move {
        let mut rest = String::new();
        let _ = stdout.read_to_string(&mut rest).await;
        rest
    });
    Started::Listening(Box::new(Engine {
        child,
        address: line["listening"].as_str().unwrap().to_owned(),
        pid,
        stderr,
        _unread: unread,
        stdout: rest,
        _home: home,
    }))
}

/// Start an engine on `dir` that must start.
async fn engine(dir: &Path, args: &[&str]) -> Engine {
    match start(dir, args).await {
        Started::Listening(engine) => *engine,
        Started::Ended { code, stderr } => panic!("the engine ended with {code}: {stderr}"),
    }
}

/// Start an engine on `dir` that must end at once, and give its code and its refusal on stderr.
async fn refused(dir: &Path, args: &[&str]) -> (i32, Value) {
    match start(dir, args).await {
        Started::Listening(engine) => panic!("the engine listens at {}", engine.address),
        Started::Ended { code, stderr } => {
            // Logs such as shader_compiler can come before the refusal.
            let mut lines = stderr
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|line| line.get("event").is_none());
            let line = lines.next().expect("a refusal on stderr");
            assert!(lines.next().is_none(), "one refusal on stderr: {stderr}");
            (code, line)
        }
    }
}

impl Engine {
    /// Wait for the engine to end, and give its code once it is checked that it wrote nothing
    /// more to stdout.
    async fn ended(mut self) -> i32 {
        let status = tokio::time::timeout(WAIT, self.child.wait())
            .await
            .expect("the engine ends")
            .unwrap();
        let rest = tokio::time::timeout(WAIT, self.stdout)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rest, "", "nothing more on stdout");
        status.code().unwrap()
    }

    fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    async fn client(&self, kind: &str) -> Client {
        let mut client = Client::connect(&self.address).await;
        client.hello(kind).await;
        client
    }
}

type Reader = BufReader<Box<dyn AsyncRead + Unpin + Send>>;
type Writer = Box<dyn AsyncWrite + Unpin + Send>;

/// A client of the engine, which reads and writes lines of JSON.
struct Client {
    reader: Reader,
    writer: Writer,
    next_id: u64,
    /// The notifications that came while the client waited for answers, in order.
    notifications: Vec<Value>,
}

impl Client {
    /// Open the address that the engine gave, as a client in another language would.
    async fn connect(address: &str) -> Client {
        #[cfg(windows)]
        let stream = {
            use tokio::net::windows::named_pipe::ClientOptions;
            const PIPE_BUSY: i32 = 231;
            let deadline = Instant::now() + WAIT;
            loop {
                match ClientOptions::new().open(address) {
                    Ok(pipe) => break pipe,
                    Err(error)
                        if error.raw_os_error() == Some(PIPE_BUSY) && Instant::now() < deadline =>
                    {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    Err(error) => panic!("cannot open {address}: {error}"),
                }
            }
        };
        #[cfg(unix)]
        let stream = tokio::net::UnixStream::connect(address).await.unwrap();
        let (reader, writer) = tokio::io::split(stream);
        Client {
            reader: BufReader::new(Box::new(reader)),
            writer: Box::new(writer),
            next_id: 1,
            notifications: Vec::new(),
        }
    }

    async fn send_raw(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).await.unwrap();
    }

    async fn send(&mut self, message: &Value) {
        let mut line = serde_json::to_vec(message).unwrap();
        line.push(b'\n');
        self.send_raw(&line).await;
    }

    /// The next message that the engine sends.
    async fn message(&mut self) -> Value {
        let message = read_message(&mut self.reader).await;
        message.expect("the engine closed the connection")
    }

    /// Send a request, and give its id.
    async fn request(&mut self, method: &str, params: Option<Value>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut request = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        if let Some(params) = params {
            request["params"] = params;
        }
        self.send(&request).await;
        id
    }

    /// Read until the answer to `id` comes, keeping the notifications that come before it.
    async fn answer(&mut self, id: u64) -> Value {
        loop {
            let message = self.message().await;
            if message.get("id").is_some() {
                assert_eq!(message["id"], id, "{message}");
                assert_eq!(message["jsonrpc"], "2.0");
                return message;
            }
            self.notifications.push(message);
        }
    }

    /// Call a method, and give the whole answer.
    async fn call(&mut self, method: &str, params: Option<Value>) -> Value {
        let id = self.request(method, params).await;
        self.answer(id).await
    }

    /// Call a method that must succeed, and give its result.
    async fn result(&mut self, method: &str, params: Option<Value>) -> Value {
        let answer = self.call(method, params).await;
        assert!(answer.get("error").is_none(), "{answer}");
        answer["result"].clone()
    }

    /// Call a method that must fail, and give its error.
    async fn error(&mut self, method: &str, params: Option<Value>) -> Value {
        let answer = self.call(method, params).await;
        assert!(answer.get("result").is_none(), "{answer}");
        answer["error"].clone()
    }

    /// The phase-0 source-monitor scenarios remain source scenarios in protocol 2.
    async fn source_result(&mut self, method: &str, params: Option<Value>) -> Value {
        self.result(method, Some(source_params(params))).await
    }

    async fn source_error(&mut self, method: &str, params: Option<Value>) -> Value {
        self.error(method, Some(source_params(params))).await
    }

    async fn hello(&mut self, kind: &str) -> Value {
        self.result("hello", Some(json!({ "client": kind, "protocol": 2 })))
            .await
    }

    async fn apply(&mut self, ops: Value) -> Value {
        self.result("transaction.apply", Some(json!({ "ops": ops })))
            .await
    }

    /// The notifications that came, and forget them.
    fn take_notifications(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.notifications)
    }

    /// Read what is left until the engine closes the connection, and give it.
    async fn rest(mut self) -> Vec<Value> {
        let mut rest = Vec::new();
        while let Some(message) = read_message(&mut self.reader).await {
            rest.push(message);
        }
        rest
    }
}

/// The next message on a connection, or none if it was closed.
async fn read_message(reader: &mut Reader) -> Option<Value> {
    let mut line = String::new();
    let read = tokio::time::timeout(WAIT, reader.read_line(&mut line))
        .await
        .expect("a message from the engine");
    match read {
        // A line cut short is what was being written when the connection was closed.
        Ok(_) if line.ends_with('\n') => Some(serde_json::from_str(&line).unwrap()),
        _ => None,
    }
}

/// Media with picture and sound, ten seconds long.
fn media(id: &str, path: &str) -> Value {
    json!({
        "id": id,
        "path": path,
        "identity": { "size": 1000, "modified_us": 1_790_000_000_000_000_i64, "digest": "0".repeat(64) },
        "facts": {
            "duration": { "ticks": 153_600, "scale": 15360 },
            "video": {
                "width": 1920, "height": 1080, "rate": { "num": 25, "den": 1 },
                "codec": "h264", "bits": 8, "rotation": 0,
            },
            "audio": { "rate": 48000, "channels": 2, "codec": "aac" },
        },
        "name": "a.mp4", "bin": null, "mark_in": null, "mark_out": null,
        "color_override": {
            "input": null, "levels": "auto", "lut": { "1d": null, "3d": null }, "inverse_drt": true,
        },
    })
}

fn clip(id: &str, media: &str, start: i64, length: i64) -> Value {
    let mut clip = json!({
        "id": id, "start": start, "length": length,
        "source": { "kind": "media", "media": media, "in": { "ticks": 0, "scale": 15360 } },
        "enabled": true, "speed": { "num": 1, "den": 1 }, "reverse": false, "link": null,
        "transform": { "x": 0.0, "y": 0.0, "scale": 1.0, "rotation": 0.0, "opacity": 1.0 },
        "gain_db": 0.0, "pan": 0.0, "fade_in": 0, "fade_out": 0,
        "grade": { "nodes": [], "links": [{ "from": "source", "to": "output", "kind": "rgb", "input": 0 }] },
        "group": null,
    });
    // What schema 4 adds, as a new clip has it: the engine writes it whole.
    let source_in = clavilux_model::Time {
        ticks: 0,
        scale: 15360,
    };
    let made = serde_json::to_value(clavilux_model::Clip::of_media(
        id, media, source_in, start, length,
    ))
    .unwrap();
    for (name, value) in made.as_object().unwrap() {
        clip.as_object_mut()
            .unwrap()
            .entry(name.clone())
            .or_insert_with(|| value.clone());
    }
    assert_eq!(clip, made, "a clip written as schema 4 writes it");
    clip
}

fn add_media(path: &str) -> Value {
    json!([{ "op": "add_media", "media": media("", path) }])
}

/// The project as `project.get` gives it.
async fn project(client: &mut Client) -> Value {
    client.result("project.get", None).await
}

/// The project as it was saved.
fn saved(dir: &Path) -> Value {
    let text = std::fs::read_to_string(dir.join("project.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The project as an engine would open it now: the snapshot with the records of its journal
/// done to it. A copy of the two files is opened, so that nothing is done to the directory of
/// the engine that runs, and a record that it is still writing is left out as torn.
fn saved_with_journal(dir: &Path) -> Value {
    let copy = project_dir();
    for name in [clavilux_store::PROJECT_FILE, clavilux_store::JOURNAL_FILE] {
        let from = dir.join(name);
        if from.exists() {
            std::fs::copy(&from, copy.path().join(name)).unwrap();
        }
    }
    let (_, project) = clavilux_store::Store::open(copy.path()).unwrap();
    serde_json::to_value(&project).unwrap()
}

#[tokio::test]
async fn the_engine_says_where_it_listens_and_answers_hello() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let hash = if cfg!(windows) {
        engine
            .address
            .strip_prefix(r"\\.\pipe\clavilux-engine-")
            .unwrap()
            .to_owned()
    } else {
        let path = Path::new(&engine.address);
        assert!(!path.starts_with(dir.path()), "not in the project");
        let name = path.file_name().unwrap().to_str().unwrap();
        name.strip_suffix(".sock").unwrap().to_owned()
    };
    assert_eq!(hash.len(), 16);
    assert!(hash
        .bytes()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    let lock = std::fs::read_to_string(dir.path().join("engine.lock")).unwrap();
    let lock: Value = serde_json::from_str(&lock).unwrap();
    assert_eq!(lock["address"], engine.address.as_str());
    assert_eq!(lock["pid"], engine.pid);

    let mut client = Client::connect(&engine.address).await;
    let hello = client.hello("agent").await;
    assert_eq!(
        hello,
        json!({
            "engine": "0.2.0",
            "protocol": 2,
            "features": 1,
            "revision": 0,
            "project": written(dir.path()),
            "pid": engine.pid,
            "headless": true,
        })
    );
    let got = project(&mut client).await;
    assert_eq!(got["revision"], 0);
    assert_eq!(got["next_id"], 1);
    assert_eq!(
        got["project"],
        json!({
            "schema": clavilux_model::SCHEMA, "next_id": 1, "bins": [], "media": [], "timelines": [], "groups": [],
            "color": serde_json::to_value(clavilux_model::ColorSettings::default()).unwrap(),
        })
    );
    drop(client);
    assert_eq!(engine.ended().await, 0);
    assert!(!dir.path().join("engine.lock").exists());
}

#[tokio::test]
async fn a_headless_engine_yields_its_project_to_the_desktop_and_ends() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    agent.apply(add_media("C:/media/a.mp4")).await;
    let last = project(&mut agent).await["project"].clone();
    let mut desktop = Client::connect(&engine.address).await;
    let hello = desktop.hello("desktop").await;
    assert_eq!(
        (&hello["headless"], &hello["pid"]),
        (&json!(true), &json!(engine.pid))
    );
    // Answered before the engine ends, and nothing is answered after it.
    let answer = desktop.call("engine.yield", None).await;
    assert_eq!(answer["result"], json!({}), "{answer}");
    let yielding = json!({
        "jsonrpc": "2.0", "method": "engine.yielding", "params": { "to": "desktop" },
    });
    // Told to everyone, the desktop too, before the answer.
    assert_eq!(
        desktop.take_notifications(),
        std::slice::from_ref(&yielding)
    );
    let rest = desktop.rest().await;
    assert!(rest.is_empty(), "{rest:?}");
    // The agent is told, and its connection closed: it waits for the desktop's engine to name
    // itself in engine.lock.
    let rest = agent.rest().await;
    assert_eq!(rest, [yielding]);
    assert_eq!(engine.ended().await, 0);
    assert!(!dir.path().join("engine.lock").exists());
    assert_eq!(saved(dir.path()), last);
    // The lock is let go: the desktop's own engine takes the project.
    let next = self::engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = next.client("desktop").await;
    assert_eq!(project(&mut client).await["project"], last);
}

#[tokio::test]
async fn only_the_desktop_may_ask_and_only_a_headless_engine_yields() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let error = agent.error("engine.yield", None).await;
    assert_eq!(error["code"], -32600, "{error}");
    let mut cli = engine.client("cli").await;
    assert_eq!(cli.error("engine.yield", None).await["code"], -32600);
    let mut desktop = engine.client("desktop").await;
    let error = desktop
        .error("engine.yield", Some(json!({ "now": true })))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    // Still there.
    assert_eq!(project(&mut agent).await["revision"], 0);
    drop((agent, cli, desktop));

    // The desktop's own engine does not yield: it ends when its stdin is closed.
    let dir = project_dir();
    let mut own = self::engine(dir.path(), &[]).await;
    let mut desktop = Client::connect(&own.address).await;
    assert_eq!(desktop.hello("desktop").await["headless"], false);
    let error = desktop.error("engine.yield", None).await;
    assert_eq!(error["code"], -32601, "{error}");
    assert!(own.running());
    drop(desktop);
    drop(own.child.stdin.take());
    assert_eq!(own.ended().await, 0);
}

#[tokio::test]
async fn requests_that_cannot_be_answered_are_refused_with_their_codes() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = Client::connect(&engine.address).await;

    let error = client.error("project.get", None).await;
    assert_eq!(error["code"], -32600, "{error}");
    assert!(error["message"].as_str().unwrap().contains("hello"));
    let error = client.error("no.such.method", None).await;
    assert_eq!(
        error["code"], -32600,
        "before hello, even a method that is not there"
    );

    for params in [
        json!({ "client": "robot", "protocol": 2 }),
        json!({ "client": "agent" }),
        json!({ "client": "agent", "protocol": 2, "colour": "red" }),
        json!([1]),
        json!(["agent", 2]),
    ] {
        let error = client.error("hello", Some(params.clone())).await;
        assert_eq!(error["code"], -32602, "{params}: {error}");
    }
    let error = client.error("hello", None).await;
    assert_eq!(error["code"], -32602);

    client.hello("desktop").await;
    let error = client
        .error("hello", Some(json!({ "client": "agent", "protocol": 2 })))
        .await;
    assert_eq!(error["code"], -32600, "hello once");
    let error = client.error("no.such.method", None).await;
    assert_eq!(error["code"], -32601);
    let error = client
        .error("project.get", Some(json!({ "monitor": "source", "x": 1 })))
        .await;
    assert_eq!(error["code"], -32602);
    let error = client.error("history.undo", Some(json!([1]))).await;
    assert_eq!(error["code"], -32602);
    for params in [None, Some(json!({})), Some(json!({ "ops": 3 }))] {
        let error = client.error("transaction.apply", params).await;
        assert_eq!(error["code"], -32602, "{error}");
    }
    let error = client
        .error(
            "transaction.apply",
            Some(
                json!({ "ops": [{ "op": "add_media", "media": media("", "a") }, { "op": "fly" }] }),
            ),
        )
        .await;
    assert_eq!(error["code"], -32602);
    assert_eq!(error["data"]["index"], 1, "{error}");

    // A request of another version of JSON-RPC, answered to its id.
    client
        .send(&json!({ "jsonrpc": "1.0", "id": "x", "method": "project.get" }))
        .await;
    let answer = client.message().await;
    assert_eq!(answer["id"], "x");
    assert_eq!(answer["error"]["code"], -32600);
    // A notification is not answered: the next answer is to the next request.
    client
        .send(&json!({ "jsonrpc": "2.0", "method": "project.get" }))
        .await;
    assert_eq!(project(&mut client).await["revision"], 0);
}

#[tokio::test]
async fn a_line_that_is_not_json_is_refused_and_the_connection_goes_on() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("cli").await;
    client.send_raw(b"{nonsense\n").await;
    let answer = client.message().await;
    assert_eq!(answer["id"], Value::Null);
    assert_eq!(answer["error"]["code"], -32700, "{answer}");
    client.send_raw(b"[1, 2]\n\n  \r\n").await;
    let answer = client.message().await;
    assert_eq!(answer["error"]["code"], -32600, "{answer}");
    // A line that ends in \r\n is read as one that ends in \n.
    client
        .send_raw(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"project.get\"}\r\n")
        .await;
    let answer = client.message().await;
    assert_eq!(answer["id"], 9);
    assert_eq!(answer["result"]["revision"], 0);
}

#[tokio::test]
async fn a_line_over_16_mib_is_refused_and_the_connection_goes_on() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("cli").await;
    // 17 MiB, written a MiB at a time.
    let piece = vec![b'x'; 1024 * 1024];
    for _ in 0..17 {
        client.send_raw(&piece).await;
    }
    client.send_raw(b"\n").await;
    let answer = client.message().await;
    assert_eq!(answer["id"], Value::Null);
    assert_eq!(answer["error"]["code"], -32600);
    assert_eq!(answer["error"]["message"], "request line exceeds 16 MiB");
    // The rest of the long line was let go, and the next one is read.
    assert_eq!(project(&mut client).await["revision"], 0);
    // A request just under the most is read whole.
    let path = "p".repeat(16 * 1024 * 1024 - 1024);
    let ops = json!({ "ops": add_media(&path) });
    let request =
        json!({ "jsonrpc": "2.0", "id": 5, "method": "transaction.apply", "params": ops });
    let line = serde_json::to_vec(&request).unwrap();
    assert!(line.len() < 16 * 1024 * 1024);
    client.send(&request).await;
    let notification = client.message().await;
    assert_eq!(notification["method"], "project.changed");
    let answer = client.message().await;
    assert_eq!(answer["result"]["revision"], 1);
}

#[tokio::test]
async fn protocol_one_is_refused_with_the_supported_versions() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = Client::connect(&engine.address).await;
    let error = client
        .error("hello", Some(json!({"client": "agent", "protocol": 1})))
        .await;
    assert_eq!(error["code"], -32600);
    assert_eq!(
        error["data"],
        json!({"reason": "protocol", "supported": [2]})
    );
    let error = client.error("project.get", None).await;
    assert_eq!(error["code"], -32600);
    client.hello("agent").await;
}

#[tokio::test]
async fn mixed_edits_are_one_shared_undo_step_and_broadcast_only_basic_operations() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let added = agent.apply(json!([{"op": "add_timeline", "timeline": {
        "id": "$t", "name": "Cut", "rate": {"num": 25, "den": 1}, "width": 1920, "height": 1080, "sample_rate": 48000,
        "tracks": [{"id": "V1", "kind": "video", "name": "", "enabled": true, "locked": false, "clips": [], "transitions": []}]
    }}])).await;
    let timeline = added["names"]["$t"].clone();
    agent.take_notifications();
    let mut desktop = engine.client("desktop").await;
    let before = project(&mut agent).await;
    let applied = agent.apply(json!([
        {"edit": "insert", "timeline": timeline, "at": 0, "source": {"kind": "color", "color": "#000000ff", "length": 30}},
        {"edit": "blade", "timeline": timeline, "at": 10},
        {"op": "set_track", "timeline": timeline, "id": "V1", "name": "Picture"},
        {"edit": "ripple_delete_range", "timeline": timeline, "from": 10, "to": 20},
    ])).await;
    assert_eq!(applied["clamped"], json!([]));
    assert!(applied["done"]
        .as_array()
        .unwrap()
        .iter()
        .all(|op| op.get("op").is_some() && op.get("edit").is_none()));
    let seen = agent.take_notifications();
    assert_eq!(seen.len(), 1);
    assert_eq!(desktop.message().await, seen[0]);
    assert_eq!(seen[0]["params"]["done"], applied["done"]);
    assert_eq!(
        agent
            .result("timeline.duration", Some(json!({"timeline": timeline})))
            .await,
        json!({"frames": 20})
    );
    let after = project(&mut agent).await;
    let refused = agent
        .error(
            "transaction.apply",
            Some(json!({"ops": [
                {"op": "set_track", "timeline": timeline, "id": "V1", "locked": true},
                {"edit": "blade", "timeline": timeline, "at": 5, "tracks": ["V1"]}
            ]})),
        )
        .await;
    assert_eq!(refused["data"]["reason"], "locked");
    assert_eq!(refused["data"]["index"], 1);
    assert_eq!(project(&mut agent).await, after);
    let undone = desktop.result("history.undo", None).await;
    assert_eq!(
        undone["revision"],
        applied["revision"].as_u64().unwrap() + 1
    );
    let mut expected = before["project"].clone();
    expected["next_id"] = after["next_id"].clone();
    assert_eq!(project(&mut agent).await["project"], expected);
    desktop.result("history.redo", None).await;
    assert_eq!(project(&mut agent).await["project"], after["project"]);
}

#[tokio::test]
async fn a_subtitle_blade_broadcasts_word_halves_and_undo_restores_them() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let added = agent
        .apply(json!([{"op": "add_timeline", "timeline": {
            "id": "$t", "name": "Captions", "rate": {"num": 25, "den": 1},
            "width": 1920, "height": 1080, "sample_rate": 48000,
            "tracks": [{"id": "S1", "kind": "subtitle", "name": "", "language": "en",
            "enabled": true, "locked": false, "cues": [{"id": "$q", "start": 0,
                    "length": 30, "text": "Hello world", "words": [
                        {"from": 0, "to": 5, "at": 0, "length": 15},
                        {"from": 6, "to": 11, "at": 15, "length": 10}
                    ]}]}]
        }}]))
        .await;
    let timeline = added["names"]["$t"].clone();
    let before = project(&mut agent).await;
    agent.take_notifications();
    let mut desktop = engine.client("desktop").await;
    let applied = agent
        .apply(json!([
            {"edit": "blade", "timeline": timeline, "at": 10, "tracks": ["S1"]}
        ]))
        .await;
    let seen = desktop.message().await;
    assert_eq!(seen["params"]["done"], applied["done"]);
    assert_eq!(applied["done"][0]["op"], "set_cue");
    assert_eq!(applied["done"][1]["op"], "add_cue");
    let after = project(&mut agent).await;
    let cues = &after["project"]["timelines"][0]["tracks"][0]["cues"];
    assert_eq!(cues.as_array().unwrap().len(), 2);
    assert_eq!(cues[0]["text"], "Hello");
    assert_eq!(
        cues[0]["words"],
        json!([{"from": 0, "to": 5, "at": 0, "length": 10}])
    );
    assert_eq!(cues[1]["text"], "world");
    assert_eq!(cues[1]["start"], 10);
    assert_eq!(cues[1]["length"], 20);
    assert_eq!(
        cues[1]["words"],
        json!([{"from": 0, "to": 5, "at": 5, "length": 10}])
    );
    desktop.result("history.undo", None).await;
    let mut expected = before["project"].clone();
    expected["next_id"] = after["next_id"].clone();
    assert_eq!(project(&mut agent).await["project"], expected);
    desktop.result("history.redo", None).await;
    assert_eq!(project(&mut agent).await["project"], after["project"]);
}

#[tokio::test]
async fn named_edit_outputs_clamping_and_duration_cross_the_real_protocol() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("agent").await;
    let added = client
        .apply(json!([{"op":"add_timeline", "timeline":{
            "id":"$t", "name":"Names", "rate":{"num":25,"den":1}, "width":1920, "height":1080,
            "sample_rate":48000, "tracks":[]
        }}]))
        .await;
    let timeline = added["names"]["$t"].clone();
    assert_eq!(
        client
            .result("timeline.duration", Some(json!({"timeline":timeline})))
            .await,
        json!({"frames":0})
    );
    let result = client.apply(json!([
        {"edit":"add_track", "timeline":timeline, "kind":"video", "name":"$display"},
        {"edit":"insert", "timeline":timeline, "at":0, "source":{"kind":"color","color":"#AbCdEfff","length":30},"name":"$c"},
        {"edit":"trim", "timeline":timeline, "clip":"$c", "edge":"out", "delta":-100},
        {"edit":"add_track", "timeline":timeline, "kind":"subtitle", "language":"en"},
        {"edit":"add_cue", "timeline":timeline, "track":"S1", "start":20, "length":5, "text":"$literal", "name":"$q"},
        {"op":"set_cue", "timeline":timeline, "id":"$q", "text":"Named subtitle"}
    ])).await;
    assert_eq!(result["clamped"], json!([2]));
    assert!(result["names"]["$c"].as_str().unwrap().starts_with('c'));
    assert!(result["names"]["$q"].as_str().unwrap().starts_with('q'));
    let before = project(&mut client).await;
    assert_eq!(
        before["project"]["timelines"][0]["tracks"][0]["clips"][0]["source"]["color"],
        "#abcdefff"
    );
    assert_eq!(
        client
            .result("timeline.duration", Some(json!({"timeline":timeline})))
            .await,
        json!({"frames":25})
    );
    client.take_notifications();
    let refused = client.error("transaction.apply", Some(json!({"ops":[
        {"op":"set_track", "timeline":timeline, "id":"V1", "name":"Changed"},
        {"edit":"append", "timeline":timeline, "source":{"kind":"color","color":"#000000ff","length":5},"name":{"audio":"$a"}}
    ]}))).await;
    assert_eq!(refused["code"], -32001);
    assert_eq!(refused["data"]["index"], 1);
    assert_eq!(refused["data"]["what"], "named output");
    assert_eq!(project(&mut client).await, before);
    assert_eq!(client.take_notifications(), [] as [Value; 0]);
    let missing = client
        .error("timeline.duration", Some(json!({"timeline":"absent"})))
        .await;
    assert_eq!(missing["code"], -32602);
    assert_eq!(
        missing["data"],
        json!({"reason":"missing","timeline":"absent"})
    );
    let extra = client
        .error(
            "timeline.duration",
            Some(json!({"timeline":timeline,"extra":true})),
        )
        .await;
    assert_eq!(extra["code"], -32602);
    assert_eq!(project(&mut client).await, before);
}

#[tokio::test]
async fn every_client_is_told_of_a_change_and_the_one_that_made_it_first() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;

    let ops = json!([
        { "op": "add_media", "media": media("$m", "C:/media/a.mp4") },
        { "op": "add_timeline", "timeline": {
            "id": "$t", "name": "Cut", "rate": { "num": 25, "den": 1 }, "width": 1920, "height": 1080, "sample_rate": 48000, "tracks": [],
        } },
        { "op": "add_track", "timeline": "$t", "track": { "id": "$v", "kind": "video", "name": "", "enabled": true, "locked": false, "transitions": [], "clips": [] } },
        { "op": "insert_clip", "timeline": "$t", "track": "$v", "clip": clip("$c", "$m", 0, 50) },
        { "op": "move_clip", "timeline": "$t", "id": "$c", "track": "$v", "start": 10 },
    ]);
    let applied = agent.apply(ops).await;
    assert_eq!(applied["revision"], 1);
    assert_eq!(applied["next_id"], 4);
    assert_eq!(
        applied["names"],
        json!({ "$m": "m1", "$t": "t2", "$v": "V1", "$c": "c3" })
    );
    let done = applied["done"].as_array().unwrap();
    assert_eq!(done.len(), 5);
    assert_eq!(
        done[4],
        json!({ "op": "move_clip", "timeline": "t2", "id": "c3", "track": "V1", "start": 10 })
    );

    // The agent saw its change before the answer, and the desktop sees the same.
    let seen = agent.take_notifications();
    assert_eq!(seen.len(), 1);
    let changed = &seen[0];
    assert_eq!(changed["jsonrpc"], "2.0");
    assert_eq!(changed["method"], "project.changed");
    assert!(changed.get("id").is_none());
    assert_eq!(
        changed["params"],
        json!({
            "revision": 1,
            "by": "agent",
            "made_by": "agent",
            "done": applied["done"],
            "next_id": 4,
        })
    );
    assert_eq!(&desktop.message().await, changed);

    let got = project(&mut desktop).await;
    assert_eq!(got["revision"], 1);
    assert_eq!(got["next_id"], 4);
    let timeline = &got["project"]["timelines"][0];
    assert_eq!(timeline["id"], "t2");
    assert_eq!(timeline["tracks"][0]["clips"][0]["id"], "c3");
    assert_eq!(timeline["tracks"][0]["clips"][0]["start"], 10);
    assert_eq!(desktop.take_notifications(), Vec::<Value>::new());
}

#[tokio::test]
async fn a_refused_transaction_changes_nothing() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;

    let ops = json!([
        { "op": "add_media", "media": media("$m", "a.mp4") },
        { "op": "insert_clip", "timeline": "t9", "track": "V1", "clip": clip("", "$m", 0, 10) },
    ]);
    let error = agent
        .error("transaction.apply", Some(json!({ "ops": ops })))
        .await;
    assert_eq!(error["code"], -32001);
    assert_eq!(
        error["data"],
        json!({
            "index": 1,
            "reason": "missing",
            "what": "timeline",
            "id": "t9",
            "message": "operation 1 of the transaction was refused: there is no timeline t9",
        })
    );
    assert_eq!(error["message"], error["data"]["message"]);

    let error = agent
        .error("transaction.apply", Some(json!({ "ops": [] })))
        .await;
    assert_eq!(error["code"], -32001);
    assert_eq!(error["data"]["reason"], "empty");

    let ops = json!([{ "op": "remove_media", "id": "$nobody" }]);
    let error = agent
        .error("transaction.apply", Some(json!({ "ops": ops })))
        .await;
    assert_eq!(error["code"], -32602);
    assert_eq!(
        error["data"],
        json!({ "index": 0, "name": "$nobody", "reason": "unknown_name" })
    );
    assert!(error["message"].as_str().unwrap().contains("$nobody"));

    let got = project(&mut desktop).await;
    assert_eq!(got["revision"], 0);
    assert_eq!(got["project"]["media"], json!([]));
    assert_eq!(desktop.take_notifications(), Vec::<Value>::new());
    assert_eq!(agent.take_notifications(), Vec::<Value>::new());
}

#[tokio::test]
async fn undo_and_redo_are_told_to_everyone() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;

    assert_eq!(
        agent.result("history.undo", None).await,
        json!({ "revision": 0, "done": null })
    );
    assert_eq!(
        agent.result("history.redo", Some(json!({}))).await,
        json!({ "revision": 0, "done": null })
    );

    desktop.apply(add_media("a.mp4")).await;
    desktop.take_notifications();
    assert_eq!(agent.message().await["params"]["revision"], 1);

    let undone = agent.result("history.undo", None).await;
    assert_eq!(
        undone,
        json!({
            "revision": 2, "made_by": "desktop",
            "done": [{ "op": "remove_media", "id": "m1" }], "next_id": 2
        })
    );
    let changed = agent.take_notifications();
    assert_eq!(changed.len(), 1);
    assert_eq!(
        changed[0]["params"],
        json!({
            "revision": 2, "by": "agent", "made_by": "desktop",
            "done": undone["done"], "next_id": 2,
        })
    );
    let seen = desktop.message().await;
    assert_eq!(seen["params"], changed[0]["params"]);

    let redone = desktop.result("history.redo", None).await;
    desktop.take_notifications();
    assert_eq!(redone["revision"], 3);
    assert_eq!(redone["made_by"], "desktop");
    assert_eq!(
        redone["done"],
        json!([{ "op": "add_media", "media": media("m1", "a.mp4"), "index": 0 }])
    );
    let seen = agent.message().await;
    assert_eq!(seen["params"]["by"], "desktop");
    assert_eq!(seen["params"]["made_by"], "desktop");
    assert_eq!(seen["params"]["revision"], 3);

    agent.result("history.undo", None).await;
    assert_eq!(
        agent.result("history.undo", None).await,
        json!({ "revision": 4, "done": null })
    );
    assert_eq!(project(&mut desktop).await["project"]["media"], json!([]));
    let seen = desktop.take_notifications();
    assert_eq!(seen.len(), 1, "nothing undone is no change: {seen:?}");
    assert_eq!(seen[0]["params"]["revision"], 4);
}

#[tokio::test]
async fn the_project_is_saved_after_a_change_and_when_the_engine_ends() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = engine.client("agent").await;
    client.apply(add_media("a.mp4")).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(saved(dir.path()), project(&mut client).await["project"]);

    // A change soon after a save is saved within the next period, or as the engine ends.
    client.apply(add_media("b.mp4")).await;
    let last = project(&mut client).await["project"].clone();
    assert_eq!(last["media"].as_array().unwrap().len(), 2);
    drop(client);
    assert_eq!(engine.ended().await, 0);
    assert_eq!(saved(dir.path()), last);
    assert!(!dir.path().join("engine.lock").exists());

    // And the next engine opens it.
    let engine = self::engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = engine.client("cli").await;
    assert_eq!(project(&mut client).await["project"], last);
}

#[tokio::test]
async fn a_save_that_fails_is_told_to_every_client() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut agent = engine.client("agent").await;
    let mut desktop = engine.client("desktop").await;
    // A directory where the project is written first keeps it from being saved.
    std::fs::create_dir(dir.path().join("project.json.tmp")).unwrap();
    agent.apply(add_media("a.mp4")).await;
    for client in [&mut agent, &mut desktop] {
        let error = loop {
            let message = client.message().await;
            if message["method"] == "engine.error" {
                break message;
            }
            assert_eq!(message["method"], "project.changed", "{message}");
        };
        assert_eq!(error["params"]["kind"], "save");
        let message = error["params"]["message"].as_str().unwrap();
        assert!(message.contains("project.json.tmp"), "{message}");
    }
    drop(agent);
    drop(desktop);
    // The last save fails too, and the engine says so as it ends.
    let stderr = Arc::clone(&engine.stderr);
    assert_eq!(engine.ended().await, 1);
    assert!(stderr.lock().unwrap().contains("save_failed"));
    assert!(!dir.path().join("engine.lock").exists());
    assert!(!dir.path().join("project.json").exists());
}

#[tokio::test]
async fn a_second_engine_of_a_project_ends_with_3_and_the_address_of_the_first() {
    let dir = project_dir();
    let first = engine(dir.path(), &["--headless"]).await;
    let (code, line) = refused(dir.path(), &["--headless"]).await;
    assert_eq!(code, 3);
    assert_eq!(
        line,
        json!({ "held": { "pid": first.pid, "address": first.address } })
    );
    // The first is not disturbed.
    let mut client = first.client("agent").await;
    assert_eq!(project(&mut client).await["revision"], 0);
}

#[tokio::test]
async fn a_project_that_cannot_be_read_ends_the_engine_with_2() {
    let dir = project_dir();
    std::fs::write(dir.path().join("project.json"), "not json").unwrap();
    let (code, line) = refused(dir.path(), &["--headless"]).await;
    assert_eq!(code, 2);
    let message = line["error"].as_str().unwrap();
    assert!(message.contains("project.json"), "{message}");
    assert!(!dir.path().join("engine.lock").exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("project.json")).unwrap(),
        "not json"
    );

    let (code, line) = refused(dir.path(), &["--headless", "--colour"]).await;
    assert_eq!(code, 2);
    assert!(line["error"].as_str().unwrap().contains("--colour"));
}

#[tokio::test]
async fn a_proxy_at_a_path_that_is_not_absolute_is_dropped_and_the_project_is_read() {
    let dir = project_dir();
    {
        let args = ["--headless", "--no-proxies", "--idle-seconds", "1"];
        let engine = engine(dir.path(), &args).await;
        let mut agent = engine.client("agent").await;
        agent.apply(add_media("C:/media/a.mp4")).await;
        drop(agent);
        assert_eq!(engine.ended().await, 0);
    }
    // Written by hand or by another program: the project could not be read with this proxy.
    let mut written = saved(dir.path());
    written["media"][0]["proxy"] = json!({
        "path": "cache/proxies/m1-000000000000.mov", "width": 960, "height": 540,
        "codec": "hevc", "digest_of_source": "0".repeat(64),
    });
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_string_pretty(&written).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--no-proxies"]).await;
    let mut agent = engine.client("agent").await;
    let read = project(&mut agent).await;
    assert_eq!(read["project"]["media"][0]["proxy"], Value::Null, "{read}");
    assert_eq!(read["project"]["media"][0]["id"], written["media"][0]["id"]);
}

#[tokio::test]
async fn a_scaled_file_is_kept_in_the_generated_folder_of_the_project_and_dropped_elsewhere() {
    let dir = project_dir();
    let elsewhere = tempfile::tempdir().unwrap();
    let generated = dir.path().join("generated");
    std::fs::create_dir(&generated).unwrap();
    let mut sample = clavilux_model::Project::sample();
    let mut second = sample.media[0].clone();
    second.id = "m2".into();
    sample.media.push(second);
    let folders = [generated.as_path(), elsewhere.path()];
    for (media, folder) in sample.media.iter_mut().zip(folders) {
        let path = folder.join(format!("{}-ss2-0123456789ab.mov", media.id));
        std::fs::write(&path, b"scaled").unwrap();
        media.ai.scaled = Some(clavilux_model::super_scale::Scaled {
            path: path.to_str().unwrap().to_owned(),
            width: 3840,
            height: 2160,
            codec: "prores".to_owned(),
            digest_of_source: "0".repeat(64),
            settings: "0".repeat(32),
        });
    }
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_vec_pretty(&sample).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--headless", "--no-proxies"]).await;
    let mut agent = engine.client("agent").await;
    let read = project(&mut agent).await;
    let kept = serde_json::to_value(&sample.media[0].ai).unwrap();
    assert_eq!(read["project"]["media"][0]["ai"], kept, "{read}");
    assert_eq!(read["project"]["media"][1].get("ai"), None, "{read}");
    let dropped = logged_at_least(&engine, "scaled_dropped", 1).await;
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert_eq!(dropped[0]["media"], "m2", "{dropped:?}");
}

#[tokio::test]
async fn a_headless_engine_ends_once_no_one_has_been_connected_for_a_while() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let client = engine.client("agent").await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let left = Instant::now();
    drop(client);
    assert_eq!(engine.ended().await, 0);
    let after = left.elapsed();
    assert!(after >= Duration::from_millis(900), "{after:?}");
}

#[tokio::test]
async fn a_headless_engine_stays_if_someone_comes_back_in_time() {
    let dir = project_dir();
    let mut engine = engine(dir.path(), &["--headless", "--idle-seconds", "2"]).await;
    drop(engine.client("agent").await);
    tokio::time::sleep(Duration::from_secs(1)).await;
    // Comes back, goes, and comes back once more, within the two seconds.
    drop(engine.client("agent").await);
    let client = engine.client("desktop").await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(engine.running());
    drop(client);
    assert_eq!(engine.ended().await, 0);
}

#[tokio::test]
async fn an_engine_that_is_not_headless_ends_when_its_stdin_is_closed() {
    let dir = project_dir();
    let mut engine = engine(dir.path(), &[]).await;
    let mut client = engine.client("desktop").await;
    client.apply(add_media("a.mp4")).await;
    let last = project(&mut client).await["project"].clone();
    // No one connected is no reason to end.
    drop(client);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(engine.running());
    drop(engine.child.stdin.take());
    assert_eq!(engine.ended().await, 0);
    assert_eq!(saved(dir.path()), last);
    assert!(!dir.path().join("engine.lock").exists());
}

#[tokio::test]
async fn a_client_that_does_not_read_is_closed_and_the_others_get_everything() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless", "--queue-capacity", "8"]).await;
    let slow = engine.client("agent").await;
    let mut fast = engine.client("desktop").await;
    // Long changes, so that what the slow client does not read fills what the system holds for
    // it, and then its queue.
    let path = "p".repeat(32 * 1024);
    let count = 200;
    for revision in 1..=count {
        let applied = fast.apply(add_media(&path)).await;
        assert_eq!(applied["revision"], revision);
        let seen = fast.take_notifications();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["params"]["revision"], revision);
    }
    let rest = slow.rest().await;
    assert!(
        rest.len() < usize::try_from(count).unwrap(),
        "{}",
        rest.len()
    );
    for (at, message) in rest.iter().enumerate() {
        assert_eq!(message["params"]["revision"], at + 1);
    }
    let stderr = engine.stderr();
    assert!(stderr.contains("\"kicked\""), "{stderr}");
    assert!(stderr.contains("\"agent\""), "{stderr}");
    // The fast client goes on.
    assert_eq!(project(&mut fast).await["revision"], count);
}

/// Send `count` transactions without waiting for their answers, and read until all are
/// answered. Gives the notifications and the revisions of the answers, in the order in which
/// they came.
async fn burst(client: &mut Client, count: usize) -> (Vec<Value>, Vec<(usize, u64)>) {
    let mut requests = Vec::new();
    for id in 1..=count {
        let request = json!({
            "jsonrpc": "2.0", "id": id, "method": "transaction.apply",
            "params": { "ops": add_media(&format!("{id}.mp4")) },
        });
        requests.extend(serde_json::to_vec(&request).unwrap());
        requests.push(b'\n');
    }
    let Client { reader, writer, .. } = client;
    let writing = async {
        // A few lines at a time, so that the two clients' requests come in between each other.
        for piece in requests.chunks(4096) {
            writer.write_all(piece).await.unwrap();
            tokio::task::yield_now().await;
        }
    };
    let reading = async {
        let mut notifications = Vec::new();
        let mut answers = Vec::new();
        while answers.len() < count {
            let message = read_message(reader).await.unwrap();
            if let Some(id) = message.get("id") {
                let revision = message["result"]["revision"].as_u64().unwrap();
                answers.push((usize::try_from(id.as_u64().unwrap()).unwrap(), revision));
                // Its own change came before it.
                assert!(
                    notifications
                        .iter()
                        .any(|n: &Value| n["params"]["revision"] == revision),
                    "{message}"
                );
            } else {
                notifications.push(message);
            }
        }
        (notifications, answers)
    };
    let ((), read) = tokio::join!(writing, reading);
    read
}

#[tokio::test]
async fn two_clients_that_change_the_project_at_once_see_the_same_changes_in_order() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;
    let count = 200;
    let ((mut desktop_seen, desktop_answers), (mut agent_seen, agent_answers)) =
        tokio::join!(burst(&mut desktop, count), burst(&mut agent, count));
    // Each read until its own answers came: the rest of the other's changes are still coming.
    while desktop_seen.len() < 2 * count {
        desktop_seen.push(desktop.message().await);
    }
    while agent_seen.len() < 2 * count {
        agent_seen.push(agent.message().await);
    }
    assert_eq!(desktop_seen, agent_seen);
    let total = u64::try_from(2 * count).unwrap();
    let revisions: Vec<u64> = desktop_seen
        .iter()
        .map(|n| n["params"]["revision"].as_u64().unwrap())
        .collect();
    assert_eq!(revisions, (1..=total).collect::<Vec<_>>());
    // Each client's requests were answered in the order in which it sent them.
    for answers in [&desktop_answers, &agent_answers] {
        let ids: Vec<usize> = answers.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, (1..=count).collect::<Vec<_>>());
        assert!(answers.windows(2).all(|pair| pair[0].1 < pair[1].1));
    }
    let by: Vec<&str> = desktop_seen
        .iter()
        .map(|n| n["params"]["by"].as_str().unwrap())
        .collect();
    assert_eq!(by.iter().filter(|by| **by == "agent").count(), count);
    assert_eq!(project(&mut agent).await["revision"], total);
}

/// A program that is not an engine of the project, at the name that the engine would listen at.
#[cfg(windows)]
fn squat(address: &str, project: String) -> JoinHandle<()> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(address)
        .unwrap();
    tokio::spawn(async move {
        server.connect().await.unwrap();
        let (read, mut write) = tokio::io::split(server);
        let mut line = String::new();
        BufReader::new(read).read_line(&mut line).await.unwrap();
        let hello: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(hello["method"], "hello");
        let answer = json!({
            "jsonrpc": "2.0", "id": hello["id"],
            "result": { "engine": "0.1.0", "protocol": 2, "revision": 0, "project": project, "pid": 4242 },
        });
        let mut answer = serde_json::to_vec(&answer).unwrap();
        answer.push(b'\n');
        write.write_all(&answer).await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
    })
}

#[cfg(windows)]
#[tokio::test]
async fn an_engine_whose_pipe_is_taken_asks_who_has_it() {
    let dir = project_dir();
    // Where the engine of this project listens.
    let first = engine(dir.path(), &["--headless", "--idle-seconds", "0"]).await;
    let address = first.address.clone();
    assert_eq!(first.ended().await, 0);

    // An engine of the same project that is still ending.
    let squatter = squat(&address, written(dir.path()));
    let (code, line) = refused(dir.path(), &["--headless"]).await;
    assert_eq!(code, 3);
    assert_eq!(line, json!({ "held": { "pid": 4242, "address": address } }));
    assert!(!dir.path().join("engine.lock").exists());
    squatter.abort();
    let _ = squatter.await;

    // Something else.
    let squatter = squat(&address, "elsewhere".into());
    let (code, line) = refused(dir.path(), &["--headless"]).await;
    assert_eq!(code, 2);
    assert!(line["error"].as_str().unwrap().contains(&address), "{line}");
    squatter.abort();
}

/// Start an engine on `dir` whose stderr is read or not, which must start.
async fn engine_with(dir: &Path, args: &[&str], stderr: Stderr) -> Engine {
    match start_with(dir, args, stderr).await {
        Started::Listening(engine) => *engine,
        Started::Ended { code, stderr } => panic!("the engine ended with {code}: {stderr}"),
    }
}

#[tokio::test]
async fn an_engine_whose_stderr_is_closed_still_ends_when_its_stdin_is_closed() {
    let dir = project_dir();
    let mut engine = engine_with(dir.path(), &[], Stderr::Closed).await;
    let mut client = engine.client("desktop").await;
    client.apply(add_media("a.mp4")).await;
    let last = project(&mut client).await["project"].clone();
    drop(client);
    drop(engine.child.stdin.take());
    assert_eq!(engine.ended().await, 0);
    assert_eq!(saved(dir.path()), last);
    assert!(!dir.path().join("engine.lock").exists());
}

#[tokio::test]
async fn a_headless_engine_whose_stderr_is_closed_still_ends_when_no_one_is_connected() {
    let dir = project_dir();
    let args = [
        "--headless",
        "--idle-seconds",
        "1",
        "--queue-capacity",
        "4",
        "--queue-bytes",
        "262144",
    ];
    let engine = engine_with(dir.path(), &args, Stderr::Closed).await;
    // Clients that do not read, each of which is closed and logged to no one.
    let mut slow = Vec::new();
    for _ in 0..5 {
        slow.push(engine.client("agent").await);
    }
    let mut client = engine.client("desktop").await;
    let path = "p".repeat(64 * 1024);
    for _ in 0..10 {
        client.apply(add_media(&path)).await;
        client.take_notifications();
    }
    for slow in slow {
        slow.rest().await;
    }
    drop(client);
    assert_eq!(engine.ended().await, 0);
    assert!(!dir.path().join("engine.lock").exists());
}

#[tokio::test]
async fn an_engine_whose_stderr_is_never_read_goes_on_however_much_it_logs() {
    let dir = project_dir();
    let args = [
        "--headless",
        "--idle-seconds",
        "1",
        "--queue-capacity",
        "4",
        "--queue-bytes",
        "262144",
    ];
    let engine = engine_with(dir.path(), &args, Stderr::Unread).await;
    // Clients that do not read, each of which is closed and logged: more than the pipe of
    // stderr holds.
    let mut slow = Vec::new();
    for _ in 0..600 {
        slow.push(engine.client("agent").await);
    }
    let mut fast = engine.client("desktop").await;
    let path = "p".repeat(64 * 1024);
    for _ in 0..20 {
        fast.apply(add_media(&path)).await;
        fast.take_notifications();
    }
    for client in slow {
        client.rest().await;
    }
    assert_eq!(project(&mut fast).await["revision"], 20);
    drop(fast);
    assert_eq!(engine.ended().await, 0);
}

#[tokio::test]
async fn an_engine_that_ends_lets_the_next_one_listen_at_once() {
    let dir = project_dir();
    let mut current = engine(dir.path(), &[]).await;
    for cycle in 0..30 {
        // A client is still connected as the engine ends.
        let client = current.client("desktop").await;
        drop(current.child.stdin.take());
        let next = loop {
            match start(dir.path(), &[]).await {
                Started::Listening(next) => break *next,
                // The last one still has the project open: try again.
                Started::Ended { code: 3, .. } => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Started::Ended { code, stderr } => {
                    panic!("cycle {cycle}: the engine ended with {code}: {stderr}")
                }
            }
        };
        assert_eq!(current.ended().await, 0);
        drop(client);
        current = next;
    }
}

#[tokio::test]
async fn a_name_of_a_track_is_named_only_with_its_timeline() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let timeline = |id: &str, track: &str| {
        json!({
            "id": id, "name": id, "rate": { "num": 25, "den": 1 }, "width": 1920, "height": 1080, "sample_rate": 48000,
            "tracks": [{ "id": track, "kind": "video", "name": "", "enabled": true, "locked": false, "transitions": [], "clips": [] }],
        })
    };
    let ops = json!([
        { "op": "add_media", "media": media("$m", "a.mp4") },
        { "op": "add_timeline", "timeline": timeline("$one", "$v") },
        { "op": "add_timeline", "timeline": timeline("$two", "$w") },
        // $v is the V1 of $one, and $two has a V1 too.
        { "op": "insert_clip", "timeline": "$two", "track": "$v", "clip": clip("", "$m", 0, 10) },
    ]);
    let error = agent
        .error("transaction.apply", Some(json!({ "ops": ops })))
        .await;
    assert_eq!(error["code"], -32602);
    assert_eq!(
        error["data"],
        json!({ "index": 3, "name": "$v", "reason": "name_elsewhere" })
    );
    assert_eq!(project(&mut agent).await["revision"], 0);
}

#[tokio::test]
async fn clips_named_on_two_tracks_at_one_frame_are_told_apart() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let ops = json!([
        { "op": "add_media", "media": media("$m", "a.mp4") },
        { "op": "add_timeline", "timeline": {
            "id": "$t", "name": "Cut", "rate": { "num": 25, "den": 1 }, "width": 1920, "height": 1080, "sample_rate": 48000,
            "tracks": [
                { "id": "$pic", "kind": "video", "name": "", "enabled": true, "locked": false, "transitions": [], "clips": [clip("$p2", "$m", 40, 10), clip("$p1", "$m", 0, 10)] },
                { "id": "$snd", "kind": "audio", "name": "", "enabled": true, "locked": false, "transitions": [], "clips": [clip("$s1", "$m", 0, 20), clip("$s2", "$m", 40, 20)] },
            ],
        } },
        { "op": "move_clip", "timeline": "$t", "id": "$s1", "track": "$snd", "start": 100 },
        { "op": "remove_clip", "timeline": "$t", "id": "$p1" },
    ]);
    let applied = agent.apply(ops).await;
    // m1; t2, then V1 and its clips in the order of the list, then A1 and its clips.
    assert_eq!(
        applied["names"],
        json!({
            "$m": "m1", "$t": "t2", "$pic": "V1", "$p2": "c3", "$p1": "c4",
            "$snd": "A1", "$s1": "c5", "$s2": "c6",
        })
    );
    let got = project(&mut agent).await;
    let tracks = &got["project"]["timelines"][0]["tracks"];
    assert_eq!(tracks[0]["clips"], json!([clip("c3", "m1", 40, 10)]));
    assert_eq!(
        tracks[1]["clips"],
        json!([clip("c6", "m1", 40, 20), clip("c5", "m1", 100, 20)])
    );
}

#[tokio::test]
async fn an_id_that_is_too_long_or_not_a_string_or_a_whole_number_is_refused() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("cli").await;
    for id in [json!("i".repeat(300)), json!(1.5), Value::Null, json!([1])] {
        client
            .send(&json!({ "jsonrpc": "2.0", "id": id, "method": "project.get" }))
            .await;
        let answer = client.message().await;
        assert_eq!(answer["id"], Value::Null, "{id}");
        assert_eq!(answer["error"]["code"], -32600, "{id}");
    }
    let id = "i".repeat(200);
    client
        .send(&json!({ "jsonrpc": "2.0", "id": id, "method": "project.get" }))
        .await;
    assert_eq!(client.message().await["id"], id.as_str());
}

#[tokio::test]
async fn a_client_whose_answers_wait_for_too_many_bytes_is_closed() {
    let dir = project_dir();
    let args = ["--headless", "--queue-bytes", "1048576"];
    let engine = engine(dir.path(), &args).await;
    let mut slow = engine.client("agent").await;
    slow.apply(add_media(&"p".repeat(256 * 1024))).await;
    slow.take_notifications();
    // A hundred requests for the whole project, sent at once and never read: far fewer messages
    // than a queue holds, and far more bytes.
    let mut requests = Vec::new();
    for id in 0..100 {
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": "project.get" });
        requests.extend(serde_json::to_vec(&request).unwrap());
        requests.push(b'\n');
    }
    slow.send_raw(&requests).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let rest = slow.rest().await;
    assert!(rest.len() < 100, "{}", rest.len());
    let stderr = engine.stderr();
    assert!(stderr.contains("\"kicked\""), "{stderr}");
    let mut other = engine.client("desktop").await;
    assert_eq!(project(&mut other).await["revision"], 1);
}

#[tokio::test]
async fn files_are_taken_in_as_media_in_one_transaction() {
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let mut desktop = engine.client("desktop").await;
    let path = made.path.to_str().unwrap();
    // The same file twice is two media, as in an editor.
    let result = agent
        .result("media.import", Some(json!({ "paths": [path, path] })))
        .await;
    assert_eq!(
        result,
        json!({ "revision": 1, "added": ["m1", "m2"], "next_id": 3 })
    );
    let changed = agent.take_notifications();
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(changed[0]["method"], "project.changed");
    assert_eq!(changed[0]["params"]["by"], "agent");
    let done = changed[0]["params"]["done"].as_array().unwrap();
    assert_eq!(done.len(), 2);
    assert_eq!(done[0]["op"], "add_media");
    assert_eq!(done[0]["media"]["id"], "m1");
    assert_eq!(desktop.message().await, changed[0]);

    let got = project(&mut desktop).await;
    let media = &got["project"]["media"][0];
    let full = std::path::absolute(&made.path).unwrap();
    assert_eq!(media["path"], full.to_str().unwrap());
    let size = std::fs::metadata(&made.path).unwrap().len();
    assert_eq!(media["identity"]["size"], size);
    assert_eq!(media["identity"]["digest"].as_str().unwrap().len(), 64);
    let facts = &media["facts"];
    assert_eq!(facts["video"]["width"], 1920);
    assert_eq!(facts["video"]["codec"], "h264");
    assert_eq!(facts["video"]["rate"], json!({ "num": 25, "den": 1 }));
    // With the layout of its channels and every stream of sound, numbered among all streams.
    assert_eq!(
        facts["audio"],
        json!({
            "rate": 48000, "channels": 2, "codec": "aac", "layout": "stereo",
            "streams": [{ "index": 1, "channels": 2, "layout": "stereo" }],
        })
    );
    let duration = &facts["duration"];
    assert_eq!(
        duration["ticks"].as_i64().unwrap(),
        4 * duration["scale"].as_i64().unwrap()
    );
    assert_eq!(got["project"]["media"][1]["identity"], media["identity"]);

    // A clip is cut from it in the scale of its duration.
    let clip = json!([{ "op": "add_timeline", "timeline": {
        "id": "", "name": "Cut", "rate": { "num": 25, "den": 1 }, "width": 1920, "height": 1080, "sample_rate": 48000,
        "tracks": [{ "id": "", "kind": "video", "name": "", "enabled": true, "locked": false, "transitions": [], "clips": [{
            "id": "", "start": 0, "length": 100,
            "source": { "kind": "media", "media": "m1", "in": { "ticks": 0, "scale": duration["scale"] } },
            "enabled": true, "speed": { "num": 1, "den": 1 }, "reverse": false, "link": null,
        "transform": { "x": 0.0, "y": 0.0, "scale": 1.0, "rotation": 0.0, "opacity": 1.0 },
        "gain_db": 0.0, "pan": 0.0, "fade_in": 0, "fade_out": 0,
        }] }],
    } }]);
    agent.apply(clip).await;
}

#[tokio::test]
async fn importing_into_a_bin_is_one_undo_and_an_unknown_bin_adds_nothing() {
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let added = agent
        .apply(json!([{"op":"add_bin","bin":{"id":"$rushes","name":"Rushes","parent":null}}]))
        .await;
    let bin = &added["names"]["$rushes"];
    agent
        .result("media.import", Some(json!({"paths":[made.path],"bin":bin})))
        .await;
    let got = project(&mut agent).await;
    assert_eq!(got["project"]["media"][0]["bin"], *bin);
    agent.result("history.undo", None).await;
    let before = project(&mut agent).await;
    assert_eq!(before["project"]["media"], json!([]));
    assert_eq!(before["project"]["bins"].as_array().unwrap().len(), 1);
    let error = agent
        .error(
            "media.import",
            Some(json!({"paths":[made.path],"bin":"missing"})),
        )
        .await;
    assert_eq!(error["code"], -32001);
    assert_eq!(project(&mut agent).await, before);
}

fn thumbnail_pixels(result: &Value) -> (u32, u32, Vec<u8>) {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(result["png"].as_str().unwrap())
        .unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(result["width"], info.width);
    assert_eq!(result["height"], info.height);
    pixels.truncate(info.buffer_size());
    (info.width, info.height, pixels)
}

#[tokio::test]
async fn an_edit_based_on_an_old_revision_cannot_cut_the_new_timeline() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let op = json!({"op":"add_bin","bin":{"id":"","name":"Rushes","parent":null}});
    agent.apply(json!([op])).await;
    let before = project(&mut agent).await;
    let refused = agent
        .error("transaction.apply", Some(json!({"ops":[op],"revision":0})))
        .await;
    assert_eq!(refused["code"], -32001);
    assert_eq!(refused["data"]["reason"], "stale_revision");
    assert_eq!(project(&mut agent).await, before);
    agent
        .result("transaction.apply", Some(json!({"ops":[op],"revision":1})))
        .await;
    assert_eq!(
        project(&mut agent).await["project"]["bins"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn inspecting_media_prepares_a_single_migration_transaction_without_importing() {
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let before = project(&mut agent).await;
    let inspected = agent
        .result("media.inspect", Some(json!({"paths":[made.path]})))
        .await;
    assert_eq!(project(&mut agent).await, before);
    assert_eq!(inspected["media"][0]["id"], "");
    assert_eq!(inspected["media"][0]["facts"]["video"]["width"], 1920);
    let mut media = inspected["media"][0].clone();
    media["id"] = json!("$source");
    agent.apply(json!([
        {"op":"add_media","media":media},
        {"op":"add_timeline","timeline":{"id":"$film","name":"Migrated","rate":{"num":25,"den":1},"width":1920,"height":1080,"sample_rate":48000,"tracks":[]}},
        {"edit":"add_track","timeline":"$film","kind":"video"},
        {"edit":"insert","timeline":"$film","source":{"kind":"media","media":"$source","length":25},"at":0,"audio_track":null}
    ])).await;
    agent.result("history.undo", None).await;
    let undone = project(&mut agent).await;
    assert_eq!(undone["project"]["media"], json!([]));
    assert_eq!(undone["project"]["timelines"], json!([]));
    assert!(agent.result("history.undo", None).await["done"].is_null());
}

#[tokio::test]
async fn analysis_thumbnails_are_scaled_cached_and_do_not_edit_the_project() {
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("desktop").await;
    client
        .result("media.import", Some(json!({"paths": [made.path]})))
        .await;
    let before = project(&mut client).await;
    let first = client
        .result(
            "media.thumbnail",
            Some(json!({"media":"m1", "frame":0, "height":180})),
        )
        .await;
    let (width, height, pixels) = thumbnail_pixels(&first);
    assert_eq!((width, height), (320, 180));
    assert!(pixels[..3].iter().all(|byte| *byte < 8));
    assert!(pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 255));
    let middle = client
        .result("media.thumbnail", Some(json!({"media":"m1", "height":90})))
        .await;
    assert_eq!(thumbnail_pixels(&middle).0, 160);
    assert_eq!(
        middle,
        client
            .result(
                "media.thumbnail",
                Some(json!({"media":"m1", "frame":50, "height":90}))
            )
            .await
    );
    let cache = dir.path().join("cache/thumbs");
    let files: Vec<_> = std::fs::read_dir(&cache)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    assert_eq!(files.len(), 2);
    // A truncated cache is regenerated, not returned as a successful PNG.
    for file in &files {
        std::fs::write(file, b"broken PNG").unwrap();
    }
    assert_eq!(
        first,
        client
            .result(
                "media.thumbnail",
                Some(json!({"media":"m1", "frame":0, "height":180}))
            )
            .await
    );
    for params in [
        json!({"media":"m1", "height":0}),
        json!({"media":"m1", "height":271}),
        json!({"media":"m1", "frame":-1, "height":90}),
        json!({"media":"m1", "frame":100, "height":90}),
        json!({"media":"m1", "height":90, "extra":true}),
    ] {
        assert_eq!(
            client.error("media.thumbnail", Some(params)).await["code"],
            -32602
        );
    }
    assert_eq!(
        client
            .error(
                "media.thumbnail",
                Some(json!({"media":"gone", "height":90}))
            )
            .await["data"]["reason"],
        "missing"
    );
    assert_eq!(project(&mut client).await, before);
}

#[tokio::test]
async fn analysis_thumbnail_turns_portrait_media_upright() {
    let Some(made) = support::media(support::Sample::Portrait) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("desktop").await;
    client
        .result("media.import", Some(json!({"paths": [made.path]})))
        .await;
    let result = client
        .result(
            "media.thumbnail",
            Some(json!({"media":"m1", "frame":0, "height":160})),
        )
        .await;
    let (width, height, _) = thumbnail_pixels(&result);
    assert_eq!((width, height), (90, 160));
}

async fn waveform(client: &mut Client, media: &str) -> Value {
    let result = client
        .result("media.waveform", Some(json!({"media":media})))
        .await;
    if result["pending"] == true {
        let ready =
            |note: &Value| note["method"] == "media.waveform" && note["params"]["media"] == media;
        if !client.take_notifications().iter().any(ready) {
            loop {
                if ready(&client.message().await) {
                    break;
                }
            }
        }
        client
            .result("media.waveform", Some(json!({"media":media})))
            .await
    } else {
        result
    }
}

/// The waveform of a stream of sound of a media, once it is made.
async fn stream_waveform(client: &mut Client, media: &str, stream: usize) -> Value {
    let params = json!({"media":media, "stream":stream});
    let result = client.result("media.waveform", Some(params.clone())).await;
    if result["pending"] == true {
        let ready = |note: &Value| note["method"] == "media.waveform" && note["params"] == params;
        if !client.take_notifications().iter().any(ready) {
            loop {
                if ready(&client.message().await) {
                    break;
                }
            }
        }
        client.result("media.waveform", Some(params)).await
    } else {
        result
    }
}

#[tokio::test]
async fn analysis_waveform_of_each_stream_of_sound_has_its_channels_and_its_own_cache() {
    use base64::Engine as _;
    let Some(made) = support::media(support::Sample::TwoMonoStreams) else {
        return;
    };
    let dir = project_dir();
    let source = dir.path().join("source.mov");
    std::fs::copy(made.path, &source).unwrap();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("agent").await;
    client
        .result("media.import", Some(json!({"paths":[source]})))
        .await;
    let peaks = |result: &Value| {
        base64::engine::general_purpose::STANDARD
            .decode(result["peaks"].as_str().unwrap())
            .unwrap()
    };
    // Stream 0 at amplitude 0.25, stream 1 at 0.5: 127 × each, rounded.
    let mut waves = Vec::new();
    for (stream, most) in [(0, 32), (1, 64)] {
        let result = stream_waveform(&mut client, "m1", stream).await;
        assert_eq!(result["rate"], 100);
        assert_eq!(result["channels"], 1, "stream {stream}");
        let peaks = peaks(&result);
        assert_eq!(peaks.len(), 200 * 2);
        let pairs = peaks.as_chunks::<2>().0;
        assert_eq!(
            pairs.iter().map(|pair| pair[1].cast_signed()).max(),
            Some(most)
        );
        assert_eq!(
            pairs.iter().map(|pair| pair[0].cast_signed()).min(),
            Some(-most)
        );
        waves.push(result);
    }
    // The sound of the media is its best stream, the first, in a cache of its own.
    assert_eq!(waveform(&mut client, "m1").await, waves[0]);
    assert_eq!(stream_waveform(&mut client, "m1", 1).await, waves[1]);
    let mut caches: Vec<String> = std::fs::read_dir(dir.path().join("cache/waveforms"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    caches.sort();
    assert_eq!(caches.len(), 3, "{caches:?}");
    assert!(caches[0].ends_with("-s0.bin") && caches[1].ends_with("-s1.bin"));
    // No third stream.
    let error = client
        .error("media.waveform", Some(json!({"media":"m1", "stream":2})))
        .await;
    assert_eq!(error["code"], -32602);
    assert_eq!(error["data"], json!({"reason":"stream", "stream":2}));
    // Offline, the waveform made of a stream is still given from its cache.
    std::fs::rename(&source, source.with_extension("offline")).unwrap();
    assert_eq!(stream_waveform(&mut client, "m1", 1).await, waves[1]);
}

/// The peaks of a waveform, decoded: for each bin, the least and the most of each channel.
fn peaks_of(result: &Value) -> Vec<i8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(result["peaks"].as_str().unwrap())
        .unwrap()
        .into_iter()
        .map(u8::cast_signed)
        .collect()
}

/// A media of the tests imported into a new engine, copied into its project first.
async fn imported(sample: support::Sample) -> Option<(tempfile::TempDir, Engine, Client)> {
    let made = support::media(sample)?;
    let dir = project_dir();
    let extension = made.path.extension().unwrap().to_str().unwrap().to_owned();
    let source = dir.path().join(format!("source.{extension}"));
    std::fs::copy(&made.path, &source).unwrap();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("agent").await;
    client
        .result("media.import", Some(json!({"paths":[source]})))
        .await;
    Some((dir, engine, client))
}

#[tokio::test]
async fn analysis_waveform_of_a_stream_lays_its_channels_out_as_the_stream_does() {
    let Some((_dir, _engine, mut client)) = imported(support::Sample::ThreeZero).await else {
        return;
    };
    // 3.0: L, R and C at amplitude 0.25 each; C is the third channel of the stream.
    let own = stream_waveform(&mut client, "m1", 0).await;
    assert_eq!(own["channels"], 3);
    let peaks = peaks_of(&own);
    let most = |peaks: &[i8], channel: usize| {
        peaks
            .as_chunks::<6>()
            .0
            .iter()
            .map(|bin| bin[channel * 2 + 1])
            .max()
            .unwrap()
    };
    for channel in 0..3 {
        assert_eq!(most(&peaks, channel), 32, "channel {channel}");
    }
    // Without a stream, swresample lays the channels out as 2.1, the default of three: C is
    // mixed into the left and right, and the third channel is of the low frequencies, silent.
    let mixed = waveform(&mut client, "m1").await;
    assert_eq!(mixed["channels"], 3);
    assert_ne!(mixed, own);
    assert_eq!(most(&peaks_of(&mixed), 2), 0);
}

#[tokio::test]
async fn analysis_waveform_of_a_stream_is_named_by_its_index_among_all_the_streams() {
    let Some((_dir, _engine, mut client)) = imported(support::Sample::Fhd).await else {
        return;
    };
    // The picture is stream 0, the sound stream 1.
    let sound = stream_waveform(&mut client, "m1", 1).await;
    assert_eq!(sound, waveform(&mut client, "m1").await);
    let error = client
        .error("media.waveform", Some(json!({"media":"m1", "stream":0})))
        .await;
    assert_eq!(error["code"], -32602);
    assert_eq!(error["data"], json!({"reason":"stream", "stream":0}));
}

#[tokio::test]
async fn analysis_waveform_of_a_stream_that_starts_later_is_silent_until_it_starts() {
    let Some((_dir, _engine, mut client)) = imported(support::Sample::LateStream).await else {
        return;
    };
    // The sound of the media starts at 0 with stream 0; stream 1 half a second later.
    let late = stream_waveform(&mut client, "m1", 1).await;
    let peaks = peaks_of(&late);
    assert_eq!(peaks.len(), 200 * 2);
    let bins = peaks.as_chunks::<2>().0;
    assert!(
        bins[..50].iter().all(|bin| *bin == [0, 0]),
        "{:?}",
        &bins[..52]
    );
    assert!(
        bins[51..].iter().all(|bin| bin[1] >= 60),
        "{:?}",
        &bins[48..56]
    );
}

#[tokio::test]
async fn analysis_waveform_of_a_stream_of_a_file_offline_is_pending_and_then_fails() {
    let Some((dir, _engine, mut client)) = imported(support::Sample::TwoMonoStreams).await else {
        return;
    };
    let source = dir.path().join("source.mov");
    std::fs::rename(&source, source.with_extension("offline")).unwrap();
    // As the sound of the media does: pending, told, and the error at the next query.
    let params = json!({"media":"m1", "stream":1});
    assert_eq!(
        client.result("media.waveform", Some(params.clone())).await,
        json!({"pending":true})
    );
    let ready = |note: &Value| note["method"] == "media.waveform" && note["params"] == params;
    if !client.take_notifications().iter().any(ready) {
        while !ready(&client.message().await) {}
    }
    let failed = client.error("media.waveform", Some(params.clone())).await;
    assert_eq!(failed["code"], -32002);
    assert_eq!(failed["data"]["reason"], "not_found");
    // Restored, it is made.
    std::fs::rename(source.with_extension("offline"), &source).unwrap();
    assert_eq!(stream_waveform(&mut client, "m1", 1).await["channels"], 1);
}

#[tokio::test]
async fn analysis_waveform_is_100_peaks_per_second_per_channel_and_cached() {
    use base64::Engine as _;
    let Some(made) = support::media(support::Sample::Wav) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("agent").await;
    client
        .result("media.import", Some(json!({"paths":[made.path]})))
        .await;
    let before = project(&mut client).await;
    let result = waveform(&mut client, "m1").await;
    assert_eq!(result["rate"], 100);
    assert_eq!(result["channels"], 2);
    let peaks = base64::engine::general_purpose::STANDARD
        .decode(result["peaks"].as_str().unwrap())
        .unwrap();
    assert_eq!(peaks.len(), 200 * 2 * 2);
    assert!(peaks
        .as_chunks::<2>()
        .0
        .iter()
        .all(|pair| (pair[0].cast_signed()) < 0 && (pair[1].cast_signed()) > 0));
    assert_eq!(waveform(&mut client, "m1").await, result);
    assert_eq!(
        std::fs::read_dir(dir.path().join("cache/waveforms"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(project(&mut client).await, before);
    assert_eq!(
        client
            .error("media.thumbnail", Some(json!({"media":"m1", "height":90})))
            .await["data"]["reason"],
        "no_video"
    );
}

#[tokio::test]
async fn analysis_uses_an_available_proxy_and_falls_back_when_it_is_unreadable() {
    let Some(original) = support::media(support::Sample::Fhd) else {
        return;
    };
    let Some(copy) = support::media(support::Sample::Prores) else {
        return;
    };
    let dir = project_dir();
    let source = dir.path().join("source.mp4");
    std::fs::copy(original.path, &source).unwrap();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("desktop").await;
    client
        .result("media.import", Some(json!({"paths":[source]})))
        .await;
    let imported = project(&mut client).await;
    let digest = imported["project"]["media"][0]["identity"]["digest"]
        .as_str()
        .unwrap();
    let proxy_dir = Path::new(&written(dir.path())).join("cache/proxies");
    std::fs::create_dir_all(&proxy_dir).unwrap();
    let proxy = proxy_dir.join(format!("m1-{}.mov", &digest[..12]));
    std::fs::copy(copy.path, &proxy).unwrap();
    client
        .apply(json!([{"op":"set_proxy", "media":"m1", "proxy": {
            "path":proxy, "width":1920, "height":1080, "codec":"prores", "digest_of_source":digest
        }}]))
        .await;
    let offline = source.with_extension("offline");
    std::fs::rename(&source, &offline).unwrap();
    let result = client
        .result(
            "media.thumbnail",
            Some(json!({"media":"m1", "frame":0, "height":89})),
        )
        .await;
    assert_eq!(thumbnail_pixels(&result).1, 89);
    std::fs::rename(&offline, &source).unwrap();
    std::fs::write(&proxy, b"damaged proxy").unwrap();
    let before = project(&mut client).await;
    let result = client
        .result(
            "media.thumbnail",
            Some(json!({"media":"m1", "frame":0, "height":90})),
        )
        .await;
    assert_eq!(thumbnail_pixels(&result).1, 90);
    assert_eq!(project(&mut client).await, before);
}

#[tokio::test]
async fn analysis_cache_survives_a_restart_and_an_offline_source() {
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    let dir = project_dir();
    let source = dir.path().join("source.mp4");
    std::fs::copy(made.path, &source).unwrap();
    let first_engine = engine(dir.path(), &["--headless", "--idle-seconds", "1"]).await;
    let mut client = first_engine.client("desktop").await;
    client
        .result("media.import", Some(json!({"paths":[source]})))
        .await;
    let thumb = client
        .result(
            "media.thumbnail",
            Some(json!({"media":"m1", "frame":0, "height":90})),
        )
        .await;
    let wave = waveform(&mut client, "m1").await;
    let before = project(&mut client).await;
    drop(client);
    assert_eq!(first_engine.ended().await, 0);
    std::fs::rename(&source, source.with_extension("offline")).unwrap();
    let second_engine = engine(dir.path(), &["--headless"]).await;
    let mut client = second_engine.client("desktop").await;
    assert_eq!(
        client
            .result(
                "media.thumbnail",
                Some(json!({"media":"m1", "frame":0, "height":90}))
            )
            .await,
        thumb
    );
    assert_eq!(
        client
            .result("media.waveform", Some(json!({"media":"m1"})))
            .await,
        wave
    );
    // Opening the saved project resets its ephemeral revision, not the project itself.
    assert_eq!(project(&mut client).await["project"], before["project"]);
}

#[tokio::test]
async fn analysis_reports_failed_waveforms_and_can_retry_a_restored_source() {
    let Some(made) = support::media(support::Sample::Wav) else {
        return;
    };
    let dir = project_dir();
    let source = dir.path().join("source.wav");
    std::fs::copy(made.path, &source).unwrap();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("agent").await;
    let mut observer = engine.client("desktop").await;
    client
        .result("media.import", Some(json!({"paths":[source]})))
        .await;
    observer.message().await; // Import notification.
    let offline = source.with_extension("offline");
    std::fs::rename(&source, &offline).unwrap();
    assert_eq!(
        client
            .result("media.waveform", Some(json!({"media":"m1"})))
            .await,
        json!({"pending":true})
    );
    assert_eq!(
        observer.message().await,
        json!({"jsonrpc":"2.0", "method":"media.waveform", "params":{"media":"m1"}})
    );
    let failed = client
        .error("media.waveform", Some(json!({"media":"m1"})))
        .await;
    assert_eq!(failed["code"], -32002);
    assert_eq!(failed["data"]["reason"], "not_found");
    std::fs::rename(&offline, &source).unwrap();
    client.take_notifications();
    assert_eq!(waveform(&mut client, "m1").await["channels"], 2);
}

#[tokio::test]
async fn analysis_waveform_is_aligned_to_the_video_origin_not_audio_preroll() {
    use base64::Engine as _;
    let Some(made) = support::media(support::Sample::MkvOffsetAudio) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("desktop").await;
    client
        .result("media.import", Some(json!({"paths":[made.path]})))
        .await;
    let result = waveform(&mut client, "m1").await;
    let got = base64::engine::general_purpose::STANDARD
        .decode(result["peaks"].as_str().unwrap())
        .unwrap();
    let snapshot = project(&mut client).await;
    let duration: clavilux_model::Time =
        serde_json::from_value(snapshot["project"]["media"][0]["facts"]["duration"].clone())
            .unwrap();
    let mut decoder = clavilux_media::AudioDecoder::open(&made.path, None).unwrap();
    let format = decoder.format();
    let origin = clavilux_media::video_start(&made.path).unwrap();
    assert!(origin.ticks > 0);
    let start = origin.ticks * i64::from(format.rate) / i64::from(origin.scale);
    let length = (duration.ticks * i64::from(format.rate) + i64::from(duration.scale) - 1)
        / i64::from(duration.scale);
    // Build the reference in float bins before quantization. Sound before the first picture
    // is omitted, including the distinctive higher level before 1 s in this PCM fixture.
    let bins = usize::try_from(
        (duration.ticks * 100 + i64::from(duration.scale) - 1) / i64::from(duration.scale),
    )
    .unwrap();
    let mut expected =
        vec![[f32::INFINITY, f32::NEG_INFINITY]; bins * usize::from(format.channels)];
    while let Some(samples) = decoder.next().unwrap() {
        for (index, frame) in samples
            .data
            .chunks_exact(usize::from(format.channels))
            .enumerate()
        {
            let at = samples.start + i64::try_from(index).unwrap() - start;
            if at < 0 || at >= length {
                continue;
            }
            let bin = usize::try_from(at * 100 / i64::from(format.rate)).unwrap();
            for (channel, sample) in frame.iter().enumerate() {
                let pair = &mut expected[bin * usize::from(format.channels) + channel];
                pair[0] = pair[0].min(*sample);
                pair[1] = pair[1].max(*sample);
            }
        }
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "reference quantization is clamped to -127..=127"
    )]
    let expected: Vec<u8> = expected
        .iter()
        .flat_map(|pair| {
            pair.iter().map(|value| {
                if value.is_finite() {
                    ((value.clamp(-1.0, 1.0) * 127.0).round() as i8).cast_unsigned()
                } else {
                    0
                }
            })
        })
        .collect();
    assert_eq!(got.len(), expected.len());
    for (index, (actual, expected)) in got.iter().zip(expected.iter()).enumerate() {
        assert_eq!(actual, expected, "waveform byte {index}");
    }
    assert_eq!(&got[..4], &[32, 32, 161, 161]); // Left +0.25, right -0.75, from 1 s.
}

#[tokio::test]
async fn analysis_can_answer_without_a_writable_cache_and_refuses_unsupported_requests() {
    let Some(sound) = support::media(support::Sample::Wav) else {
        return;
    };
    let Some(picture) = support::media(support::Sample::Prores) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut client = engine.client("desktop").await;
    client
        .result(
            "media.import",
            Some(json!({"paths":[sound.path, picture.path]})),
        )
        .await;
    std::fs::create_dir_all(dir.path().join("cache")).unwrap();
    // These files prevent the engine creating its cache directories, on every platform.
    std::fs::write(dir.path().join("cache/thumbs"), b"occupied").unwrap();
    std::fs::write(dir.path().join("cache/waveforms"), b"occupied").unwrap();
    assert_eq!(waveform(&mut client, "m1").await["channels"], 2);
    let result = client
        .result("media.thumbnail", Some(json!({"media":"m2", "height":90})))
        .await;
    assert_eq!(thumbnail_pixels(&result).1, 90);
    assert_eq!(
        client
            .error("media.waveform", Some(json!({"media":"m2"})))
            .await["data"]["reason"],
        "no_audio"
    );
    for params in [
        json!({"media":"m1", "rate":50}),
        json!({}),
        json!({"media":3}),
    ] {
        assert_eq!(
            client.error("media.waveform", Some(params)).await["code"],
            -32602
        );
    }
    let mut large = media("huge", sound.path.to_str().unwrap());
    large["facts"]["duration"]["ticks"] = json!(9_007_199_254_740_991_i64);
    client
        .apply(json!([{"op":"add_media", "media":large}]))
        .await;
    let error = client
        .error("media.waveform", Some(json!({"media":"huge"})))
        .await;
    assert_eq!(error["code"], -32002);
    assert_eq!(error["data"]["reason"], "too_large");
}

#[tokio::test]
async fn files_that_cannot_be_read_are_none_of_them_taken_in() {
    let Some(made) = support::media(support::Sample::Wav) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let good = made.path.to_str().unwrap();
    let gone = dir.path().join("gone.mp4");
    let gone = gone.to_str().unwrap();
    let text = dir.path().join("notes.txt");
    std::fs::write(
        &text,
        "These are notes, and no picture or sound.
",
    )
    .unwrap();
    let text = text.to_str().unwrap();
    for (paths, path, reason) in [
        (json!([good, gone, text]), gone, "not_found"),
        (json!([good, text, gone]), text, "not_media"),
        (
            json!([dir.path().to_str().unwrap()]),
            dir.path().to_str().unwrap(),
            "unreadable",
        ),
    ] {
        let error = agent
            .error("media.import", Some(json!({ "paths": paths })))
            .await;
        assert_eq!(error["code"], -32002, "{error}");
        assert_eq!(error["data"]["path"], path, "{error}");
        assert_eq!(error["data"]["reason"], reason, "{error}");
        assert!(error["message"].as_str().unwrap().contains(path), "{error}");
    }
    let got = project(&mut agent).await;
    assert_eq!(got["revision"], 0);
    assert_eq!(got["project"]["media"], json!([]));
    assert_eq!(agent.take_notifications(), Vec::<Value>::new());

    for params in [json!({ "paths": [] }), json!({ "paths": "a" }), json!({})] {
        let error = agent.error("media.import", Some(params)).await;
        assert_eq!(error["code"], -32602, "{error}");
    }
    // A path that is not absolute means nothing to the engine.
    for relative in ["a.mp4", "media/a.mp4"] {
        let error = agent
            .error("media.import", Some(json!({ "paths": [good, relative] })))
            .await;
        assert_eq!(error["code"], -32602, "{error}");
        assert_eq!(
            error["data"],
            json!({ "index": 1, "path": relative, "reason": "relative" })
        );
    }
    // The sound alone is taken in.
    let result = agent
        .result("media.import", Some(json!({ "paths": [good] })))
        .await;
    assert_eq!(result["added"], json!(["m1"]));
}

#[tokio::test]
async fn files_are_read_while_the_engine_goes_on_answering() {
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    let dir = project_dir();
    // The import waits before it reads each file until the gate is there.
    let gate = dir.path().join("gate");
    let engine = engine(
        dir.path(),
        &["--headless", "--read-gate", gate.to_str().unwrap()],
    )
    .await;
    let mut agent = engine.client("agent").await;
    let mut desktop = engine.client("desktop").await;
    let path = made.path.to_str().unwrap();
    let importing = agent
        .request("media.import", Some(json!({ "paths": [path, path] })))
        .await;
    // While the import is held, another client's transaction is applied and answered.
    let timeline = json!([{ "op": "add_timeline", "timeline": {
        "id": "", "name": "Cut", "rate": { "num": 25, "den": 1 }, "width": 1920, "height": 1080, "sample_rate": 48000, "tracks": [],
    } }]);
    let applied = desktop.apply(timeline).await;
    assert_eq!(applied["revision"], 1);
    assert_eq!(project(&mut desktop).await["project"]["media"], json!([]));
    std::fs::write(&gate, b"").unwrap();
    let imported = agent.answer(importing).await;
    assert_eq!(
        imported["result"],
        json!({ "revision": 2, "added": ["m2", "m3"], "next_id": 4 }),
        "{imported}"
    );
}

#[tokio::test]
async fn a_headless_engine_has_no_view() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut desktop = engine.client("desktop").await;
    for method in ["view.attach", "view.place", "view.show", "view.detach"] {
        let error = desktop.error(method, None).await;
        assert_eq!(error["code"], -32601, "{method}: {error}");
        assert!(
            error["message"].as_str().unwrap().contains("headless"),
            "{error}"
        );
    }
}

#[tokio::test]
async fn view_methods_require_a_source_or_timeline_monitor() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let mut desktop = engine.client("desktop").await;
    for monitor in ["source", "timeline"] {
        assert_eq!(
            desktop
                .result("view.detach", Some(json!({"monitor":monitor})))
                .await,
            json!({"detached":false})
        );
        let error = desktop
            .error("view.show", Some(json!({"monitor":monitor, "shown":true})))
            .await;
        assert_eq!(error["data"]["reason"], "no_view");
    }
    for params in [
        None,
        Some(json!({})),
        Some(json!({"monitor":"program"})),
        Some(json!({"monitor":null})),
    ] {
        assert_eq!(desktop.error("view.detach", params).await["code"], -32602);
    }
    for (method, params) in [
        (
            "view.attach",
            json!({"parent":"1", "x":0, "y":0, "width":64, "height":36}),
        ),
        ("view.place", json!({"x":0, "y":0, "width":64, "height":36})),
        ("view.show", json!({"shown":true})),
    ] {
        let error = desktop.error(method, Some(params)).await;
        assert_eq!(error["code"], -32602);
        assert!(
            error["message"].as_str().unwrap().contains("monitor"),
            "{error}"
        );
    }
}

#[cfg(windows)]
#[tokio::test]
async fn view_monitors_attach_hide_replace_and_detach_independently() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let parent = parent::Parent::open();
    let mut desktop = engine.client("desktop").await;
    let attach = |monitor: &str, x| json!({"monitor":monitor, "parent":parent.hwnd.to_string(), "x":x, "y":0, "width":64, "height":36});
    desktop
        .result("view.attach", Some(attach("source", 0)))
        .await;
    desktop
        .result("view.attach", Some(attach("timeline", 100)))
        .await;
    let views = until_views(&parent, "both monitors", |views| views.len() == 2).await;
    let source = views.iter().find(|view| view.2[0] == 0).unwrap().0;
    let timeline = views.iter().find(|view| view.2[0] == 100).unwrap().0;
    desktop
        .result(
            "view.show",
            Some(json!({"monitor":"timeline", "shown":false})),
        )
        .await;
    until_views(&parent, "only timeline hidden", |views| {
        views.iter().any(|v| v.0 == source && v.3) && views.iter().any(|v| v.0 == timeline && !v.3)
    })
    .await;
    desktop
        .result("view.attach", Some(attach("source", 10)))
        .await;
    until_views(
        &parent,
        "source replaced without changing timeline",
        |views| {
            views.len() == 2
                && views.iter().any(|v| v.2[0] == 10 && v.3)
                && views.iter().any(|v| v.0 == timeline && !v.3)
        },
    )
    .await;
    assert_eq!(
        desktop
            .result("view.detach", Some(json!({"monitor":"source"})))
            .await,
        json!({"detached":true})
    );
    let views = until_views(&parent, "timeline remains", |views| views.len() == 1).await;
    assert_eq!(views[0].0, timeline);
    assert_eq!(
        desktop
            .result("view.detach", Some(json!({"monitor":"source"})))
            .await,
        json!({"detached":false})
    );
    assert_eq!(
        desktop
            .result("view.detach", Some(json!({"monitor":"timeline"})))
            .await,
        json!({"detached":true})
    );
}

#[tokio::test]
async fn the_view_is_the_desktops_and_its_params_are_checked() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let mut agent = engine.client("agent").await;
    let rect =
        json!({ "monitor": "source", "parent": "1", "x": 0, "y": 0, "width": 64, "height": 36 });
    let error = agent.error("view.attach", Some(rect)).await;
    assert_eq!(error["code"], -32600, "{error}");

    let mut desktop = engine.client("desktop").await;
    let error = desktop
        .error(
            "view.place",
            Some(json!({ "monitor": "source", "x": 0, "y": 0, "width": 64, "height": 36 })),
        )
        .await;
    assert_eq!(error["code"], -32003, "{error}");
    assert_eq!(error["data"]["reason"], "no_view");
    let error = desktop
        .error(
            "view.show",
            Some(json!({ "monitor": "source", "shown": true })),
        )
        .await;
    assert_eq!(error["data"]["reason"], "no_view", "{error}");
    let detached = desktop
        .result("view.detach", Some(json!({"monitor":"source"})))
        .await;
    assert_eq!(detached, json!({ "detached": false }));
    for parent in ["", "abc", "0", "1.5"] {
        let params = json!({ "monitor": "source", "parent": parent, "x": 0, "y": 0, "width": 64, "height": 36 });
        let error = desktop.error("view.attach", Some(params)).await;
        assert_eq!(error["code"], -32602, "{parent}: {error}");
        assert_eq!(error["data"]["reason"], "parent", "{parent}: {error}");
    }
    for params in [
        json!({ "monitor": "source", "parent": 1, "x": 0, "y": 0, "width": 64, "height": 36 }),
        json!({ "monitor": "source", "parent": "1", "x": 0, "y": 0, "width": -1, "height": 36 }),
        json!({ "monitor": "source", "parent": "1", "x": 0, "y": 0, "width": 64 }),
        json!({ "monitor": "source", "parent": "1", "x": 0, "y": 0, "width": 64, "height": 36, "z": 1 }),
    ] {
        let error = desktop.error("view.attach", Some(params.clone())).await;
        assert_eq!(error["code"], -32602, "{params}: {error}");
    }
    let error = desktop
        .error(
            "view.show",
            Some(json!({ "monitor": "source", "shown": "yes" })),
        )
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    let error = desktop
        .error("view.detach", Some(json!({ "monitor": "source", "x": 1 })))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    if cfg!(windows) {
        // A handle that is no window.
        let params = json!({ "monitor": "source", "parent": "2147418113", "x": 0, "y": 0, "width": 64, "height": 36 });
        let error = desktop.error("view.attach", Some(params)).await;
        assert_eq!(error["code"], -32602, "{error}");
        assert_eq!(error["data"]["reason"], "parent", "{error}");
        let params = json!({ "monitor": "source", "parent": "1", "x": 0, "y": 0, "width": 20000, "height": 36 });
        let error = desktop.error("view.attach", Some(params)).await;
        assert_eq!(error["data"]["reason"], "rect", "{error}");
    }
}

/// Windows handles of the tests: a parent window for the engine's view, and process lifetimes.
#[cfg(windows)]
#[allow(unsafe_code)]
mod parent {
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        ScreenToClient, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowExW, GetClientRect,
        GetMessageW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, PostMessageW,
        RegisterClassExW, TranslateMessage, GWL_STYLE, MSG, WINDOW_EX_STYLE, WM_CLOSE, WNDCLASSEXW,
        WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
    };

    pub struct Process(windows::Win32::Foundation::HANDLE);

    impl Process {
        pub fn open(pid: u32) -> Option<Self> {
            use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;
            use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
            // SAFETY: only synchronization access to the test's logged child PID is requested.
            match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
                Ok(handle) => Some(Self(handle)),
                Err(error)
                    if error.code()
                        == windows::core::HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) =>
                {
                    None
                }
                Err(error) => panic!("cannot open test process {pid}: {error}"),
            }
        }

        pub fn running(&self) -> bool {
            use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
            use windows::Win32::System::Threading::WaitForSingleObject;
            // SAFETY: this live handle is owned here until Drop, and the zero wait never blocks.
            match unsafe { WaitForSingleObject(self.0, 0) } {
                WAIT_TIMEOUT => true,
                WAIT_OBJECT_0 => false,
                _ => panic!(
                    "cannot query test process: {}",
                    windows::core::Error::from_thread()
                ),
            }
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle was opened here and is closed exactly once.
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
        }
    }

    pub struct Parent {
        pub hwnd: isize,
        thread: Option<JoinHandle<()>>,
    }

    fn hwnd(value: isize) -> HWND {
        HWND(value as *mut core::ffi::c_void)
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        if message == windows::Win32::UI::WindowsAndMessaging::WM_DESTROY {
            unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    impl Parent {
        /// A top-level window that is not shown, served by a thread of its own.
        pub fn open() -> Parent {
            Parent::made(false)
        }

        /// A top-level window that is shown, of 960 × 540 at the top left of the screen, as a
        /// tool window, so that what the view draws in it can be read back.
        pub fn shown() -> Parent {
            Parent::made(true)
        }

        fn made(shown: bool) -> Parent {
            let (made, making) = mpsc::channel();
            let thread = std::thread::spawn(move || unsafe {
                let class = WNDCLASSEXW {
                    cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>()).unwrap(),
                    lpfnWndProc: Some(procedure),
                    lpszClassName: w!("ClaviluxTestDesktop"),
                    ..WNDCLASSEXW::default()
                };
                RegisterClassExW(&raw const class);
                let (extended, style, width, height) = if shown {
                    (
                        WS_EX_TOOLWINDOW,
                        WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN,
                        960,
                        540,
                    )
                } else {
                    (WINDOW_EX_STYLE(0), WS_POPUP, 800, 600)
                };
                let window = CreateWindowExW(
                    extended,
                    w!("ClaviluxTestDesktop"),
                    w!("clavilux-engine test"),
                    style,
                    0,
                    0,
                    width,
                    height,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                made.send(window.0 as isize).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&raw const message);
                    DispatchMessageW(&raw const message);
                }
            });
            Parent {
                hwnd: making.recv().unwrap(),
                thread: Some(thread),
            }
        }

        /// The views in it: their handles, the processes they belong to, their rectangles in
        /// its client area, and whether they are shown.
        pub fn views(&self) -> Vec<(isize, u32, [i32; 4], bool)> {
            let mut views = Vec::new();
            let mut after = None;
            loop {
                let found = unsafe {
                    FindWindowExW(Some(hwnd(self.hwnd)), after, w!("ClaviluxView"), None)
                };
                let Ok(found) = found else { break };
                let mut process = 0;
                unsafe { GetWindowThreadProcessId(found, Some(&raw mut process)) };
                let mut rect = RECT::default();
                unsafe { GetWindowRect(found, &raw mut rect) }.unwrap();
                let mut corners = [
                    POINT {
                        x: rect.left,
                        y: rect.top,
                    },
                    POINT {
                        x: rect.right,
                        y: rect.bottom,
                    },
                ];
                for corner in &mut corners {
                    let _ = unsafe { ScreenToClient(hwnd(self.hwnd), corner) };
                }
                let style = unsafe { GetWindowLongW(found, GWL_STYLE) }.cast_unsigned();
                views.push((
                    found.0 as isize,
                    process,
                    [
                        corners[0].x,
                        corners[0].y,
                        corners[1].x - corners[0].x,
                        corners[1].y - corners[0].y,
                    ],
                    style & WS_VISIBLE.0 != 0,
                ));
                after = Some(found);
            }
            views
        }
    }

    impl Parent {
        /// Its client area as it is shown, the drawing of the engine's view in it included,
        /// wherever it is (`PrintWindow` with `PW_CLIENTONLY | PW_RENDERFULLCONTENT`, which works
        /// on a locked desktop too): the luma of each pixel, of its grey, a row after another,
        /// and its width.
        pub fn grey(&self) -> (Vec<u8>, usize) {
            let mut client = RECT::default();
            unsafe { GetClientRect(hwnd(self.hwnd), &raw mut client) }.unwrap();
            let (width, height) = (client.right, client.bottom);
            unsafe {
                let screen = GetDC(None);
                let memory = CreateCompatibleDC(Some(screen));
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap(),
                        biWidth: width,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..BITMAPINFOHEADER::default()
                    },
                    ..BITMAPINFO::default()
                };
                let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
                let bitmap = CreateDIBSection(
                    Some(memory),
                    &raw const info,
                    DIB_RGB_COLORS,
                    &raw mut bits,
                    None,
                    0,
                )
                .unwrap();
                let old = SelectObject(memory, bitmap.into());
                let printed = PrintWindow(hwnd(self.hwnd), memory, PRINT_WINDOW_FLAGS(1 | 2));
                let length = usize::try_from(width * height * 4).unwrap();
                let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec();
                SelectObject(memory, old);
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(memory);
                ReleaseDC(None, screen);
                assert!(printed.as_bool(), "PrintWindow failed");
                // BGRA: the green of a grey is its grey.
                let grey = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| pixel[1])
                    .collect();
                (grey, usize::try_from(width).unwrap())
            }
        }
    }

    impl Drop for Parent {
        fn drop(&mut self) {
            let _ = unsafe { PostMessageW(Some(hwnd(self.hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

/// Wait until the views in a parent are as `wanted` says.
#[cfg(windows)]
async fn until_views(
    parent: &parent::Parent,
    what: &str,
    wanted: impl Fn(&[(isize, u32, [i32; 4], bool)]) -> bool,
) -> Vec<(isize, u32, [i32; 4], bool)> {
    let deadline = Instant::now() + WAIT;
    loop {
        let views = parent.views();
        if wanted(&views) {
            return views;
        }
        assert!(Instant::now() < deadline, "{what}: {views:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[cfg(windows)]
#[tokio::test]
async fn the_desktop_attaches_one_view_to_its_window_and_moves_shows_and_detaches_it() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let parent = parent::Parent::open();
    let mut desktop = engine.client("desktop").await;
    let rect = |x: i32, y: i32, width: u32, height: u32| json!({ "monitor": "source", "x": x, "y": y, "width": width, "height": height });
    let mut attach = rect(10, 20, 320, 180);
    attach["parent"] = json!(parent.hwnd.to_string());
    let attached = desktop.result("view.attach", Some(attach.clone())).await;
    assert!(attached["adapter"].as_str().is_some(), "{attached}");
    assert!(attached["backend"].as_str().is_some(), "{attached}");
    // A window of the engine's, in the test's window.
    let views = until_views(&parent, "attached", |views| views.len() == 1).await;
    let (first, process, place, shown) = views[0];
    assert_eq!(process, engine.pid);
    assert_eq!(place, [10, 20, 320, 180]);
    assert!(shown);

    assert_eq!(
        desktop
            .result("view.place", Some(rect(-5, 40, 200, 100)))
            .await,
        json!({})
    );
    until_views(&parent, "moved", |views| {
        views.len() == 1 && views[0].2 == [-5, 40, 200, 100]
    })
    .await;
    desktop
        .result(
            "view.show",
            Some(json!({ "monitor": "source", "shown": false })),
        )
        .await;
    until_views(&parent, "hidden", |views| views.len() == 1 && !views[0].3).await;
    desktop
        .result(
            "view.show",
            Some(json!({ "monitor": "source", "shown": true })),
        )
        .await;
    until_views(&parent, "shown", |views| views.len() == 1 && views[0].3).await;

    // A second attach takes the place of the first.
    let mut again = rect(0, 0, 64, 36);
    again["parent"] = json!(parent.hwnd.to_string());
    desktop.result("view.attach", Some(again)).await;
    until_views(&parent, "attached again", |views| {
        views.len() == 1 && views[0].0 != first && views[0].2 == [0, 0, 64, 36]
    })
    .await;

    // The view is the engine's: it stays when the desktop's connection closes.
    drop(desktop);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(parent.views().len(), 1);
    let mut desktop = engine.client("desktop").await;
    let detached = desktop
        .result("view.detach", Some(json!({"monitor":"source"})))
        .await;
    assert_eq!(detached, json!({ "detached": true }));
    assert_eq!(parent.views(), []);
    // The log is written by a thread of its own, and read here by a task: it comes soon.
    let deadline = Instant::now() + WAIT;
    while !engine.stderr().contains(r#""event":"view_detached""#) {
        assert!(Instant::now() < deadline, "{}", engine.stderr());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let stderr = engine.stderr();
    assert!(stderr.contains(r#""event":"view_attached""#), "{stderr}");
    assert!(stderr.contains(r#""event":"view_ready""#), "{stderr}");
}

#[cfg(windows)]
#[tokio::test]
async fn a_view_whose_window_is_closed_is_gone_and_then_there_is_none() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let parent = parent::Parent::open();
    let mut desktop = engine.client("desktop").await;
    let place = json!({ "monitor": "source", "x": 0, "y": 0, "width": 64, "height": 36 });
    let mut attach = place.clone();
    attach["parent"] = json!(parent.hwnd.to_string());
    desktop.result("view.attach", Some(attach)).await;
    // The desktop's window is closed, and the view's window with it.
    drop(parent);
    let deadline = Instant::now() + WAIT;
    let error = loop {
        let answer = desktop.call("view.place", Some(place.clone())).await;
        if let Some(error) = answer.get("error") {
            break error.clone();
        }
        assert!(Instant::now() < deadline, "the view still has its window");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(error["code"], -32003, "{error}");
    assert_eq!(error["data"]["reason"], "gone", "{error}");
    // The view was let go.
    let error = desktop.error("view.place", Some(place)).await;
    assert_eq!(error["data"]["reason"], "no_view", "{error}");
    let error = desktop
        .error(
            "view.show",
            Some(json!({ "monitor": "source", "shown": true })),
        )
        .await;
    assert_eq!(error["data"]["reason"], "no_view", "{error}");
    let detached = desktop
        .result("view.detach", Some(json!({"monitor":"source"})))
        .await;
    assert_eq!(detached, json!({ "detached": false }));
}

/// The parent of a view on macOS: a handle of the desktop's process (an `NSView *`), which the
/// engine only checks to be one of macOS, and never touches.
#[cfg(target_os = "macos")]
const MAC_PARENT: &str = "105553116270592";

/// Attach a view, and give what the engine answered. On macOS none is given where the test is to
/// be skipped: a session without a connection to the window server (no one logged in at the
/// screen) cannot make the context of Core Animation of a view, unless
/// `CLAVILUX_REQUIRE_WINDOW_SERVER` is 1, where it must.
#[cfg(any(windows, target_os = "macos"))]
async fn attach_view(desktop: &mut Client, attach: Value) -> Option<Value> {
    let attached = desktop.call("view.attach", Some(attach)).await;
    if let Some(error) = attached.get("error") {
        assert!(
            cfg!(target_os = "macos")
                && error["data"]["reason"] == "window"
                && std::env::var("CLAVILUX_REQUIRE_WINDOW_SERVER").as_deref() != Ok("1"),
            "{error}"
        );
        eprintln!("skipped: no context of Core Animation: {error}");
        return None;
    }
    Some(attached["result"].clone())
}

/// On macOS the view of each monitor is a layer in a context of Core Animation of its own, which
/// the desktop hosts in its window (`desktop/native/view-host`); how the layer is laid, hidden and
/// dropped is looked at by `layer_macos.rs` of `clavilux-view`. Here the views of the two
/// monitors are attached, moved, hidden, replaced and detached each alone, as the windows of the
/// views are on Windows (`view_monitors_attach_hide_replace_and_detach_independently`), and they
/// stay when the connection of the desktop closes.
#[cfg(target_os = "macos")]
#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "two views, from attached to detached"
)]
async fn on_macos_the_view_of_each_monitor_has_a_context_of_its_own_and_is_changed_alone() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let mut desktop = engine.client("desktop").await;
    let attach = |monitor: &str, x: i32| json!({"monitor":monitor, "parent":MAC_PARENT, "x":x, "y":0, "width":64, "height":36});
    let place = |monitor: &str, x: i32| json!({"monitor":monitor, "x":x, "y":40, "width":200, "height":100});
    let shown = |monitor: &str, shown: bool| json!({"monitor":monitor, "shown":shown});
    let Some(source) = attach_view(&mut desktop, attach("source", 0)).await else {
        return;
    };
    let timeline = attach_view(&mut desktop, attach("timeline", 100))
        .await
        .unwrap();
    assert!(source["adapter"].as_str().is_some(), "{source}");
    assert!(source["backend"].as_str().is_some(), "{source}");
    let context = |attached: &Value| -> u64 {
        let context = attached["ca_context"].as_u64();
        assert!(context.is_some_and(|context| context > 0), "{attached}");
        context.unwrap()
    };
    assert_ne!(context(&source), context(&timeline));

    // Each is moved, hidden and shown again alone.
    for (method, params) in [
        ("view.place", place("source", -5)),
        ("view.show", shown("timeline", false)),
        ("view.place", place("timeline", 100)),
        ("view.show", shown("timeline", true)),
    ] {
        assert_eq!(desktop.result(method, Some(params)).await, json!({}));
    }

    // A second attach of the source takes the place of its view, with a context of its own; the
    // view of the timeline stays as it is.
    let again = attach_view(&mut desktop, attach("source", 10))
        .await
        .unwrap();
    assert_ne!(context(&again), context(&source));
    assert_ne!(context(&again), context(&timeline));

    // The views are the engine's: they stay when the connection of the desktop closes.
    drop(desktop);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut desktop = engine.client("desktop").await;
    for monitor in ["source", "timeline"] {
        assert_eq!(
            desktop.result("view.place", Some(place(monitor, 0))).await,
            json!({})
        );
    }

    // The view of the source is detached alone.
    assert_eq!(
        desktop
            .result("view.detach", Some(json!({"monitor":"source"})))
            .await,
        json!({"detached":true})
    );
    let error = desktop.error("view.place", Some(place("source", 0))).await;
    assert_eq!(error["data"]["reason"], "no_view", "{error}");
    assert_eq!(
        desktop
            .result("view.show", Some(shown("timeline", false)))
            .await,
        json!({})
    );
    assert_eq!(
        desktop
            .result("view.detach", Some(json!({"monitor":"source"})))
            .await,
        json!({"detached":false})
    );
    assert_eq!(
        desktop
            .result("view.detach", Some(json!({"monitor":"timeline"})))
            .await,
        json!({"detached":true})
    );

    // What was logged: the context of each view that was made, which the desktop hosts.
    let deadline = Instant::now() + WAIT;
    while logged(&engine, "view_detached").len() < 2 {
        assert!(Instant::now() < deadline, "{}", engine.stderr());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let contexts: Vec<u64> = logged(&engine, "view_attached")
        .iter()
        .map(|line| line["ca_context"].as_u64().unwrap())
        .collect();
    assert_eq!(
        contexts,
        [context(&source), context(&timeline), context(&again)]
    );
    assert!(
        !logged(&engine, "view_ready").is_empty(),
        "{}",
        engine.stderr()
    );
}

// The transport.

fn source_params(params: Option<Value>) -> Value {
    let mut params = params.unwrap_or_else(|| json!({}));
    if let Some(object) = params.as_object_mut() {
        object.insert("monitor".into(), json!("source"));
    }
    params
}

#[tokio::test]
async fn timeline_transport_has_its_own_playhead_and_redraws_after_an_edit() {
    if clavilux_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = project_dir();
    let engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
    let mut agent = engine.client("agent").await;
    let mut red = clip("$red", "unused", 0, 100);
    red["source"] = json!({"kind":"color", "color":"#ff0000ff"});
    let added = agent
        .apply(json!([{"op":"add_timeline", "timeline":{
            "id":"$timeline", "name":"Cut", "width":64, "height":36,
            "rate":{"num":25,"den":1}, "sample_rate":48000,
            "tracks":[{"id":"$v", "kind":"video", "name":"Picture", "enabled":true,
                "locked":false, "clips":[red], "transitions":[]}]
        }}]))
        .await;
    let timeline = added["names"]["$timeline"].as_str().unwrap();
    let loaded = agent
        .result(
            "transport.load",
            Some(json!({"monitor":"timeline", "timeline":timeline})),
        )
        .await;
    assert_eq!(loaded["monitor"], "timeline");
    assert_eq!(loaded["frame"], 0);
    assert_eq!(loaded["last"], 99);
    let source = agent
        .result("transport.state", Some(json!({"monitor":"source"})))
        .await;
    assert_eq!(source["monitor"], "source");
    assert_eq!(source["media"], Value::Null);
    agent
        .result(
            "transport.seek",
            Some(json!({"monitor":"timeline", "frame":30})),
        )
        .await;
    let (sought, _) = agent
        .until_state("timeline at 30", |state| {
            state["monitor"] == "timeline" && state["shown"] == 30
        })
        .await;
    assert_eq!(sought["exact"], true);
    agent
        .result(
            "transport.step",
            Some(json!({"monitor":"timeline", "frames":-1})),
        )
        .await;
    agent
        .until_state("timeline at 29", |state| {
            state["monitor"] == "timeline" && state["shown"] == 29
        })
        .await;
    agent.take_notifications();
    agent
        .apply(json!([{"op":"trim_clip", "timeline":timeline,
        "id":added["names"]["$red"], "start":0, "length":20}]))
        .await;
    let (changed, _) = agent
        .until_state("clamped after edit", |state| {
            state["monitor"] == "timeline" && state["last"] == 19
        })
        .await;
    assert_eq!(changed["frame"], 19);
    assert_eq!(changed["shown"], 19);
}

impl Client {
    /// The next `transport.state` that `wanted` takes, of those that came or come, and when it
    /// was read; the others before it are let go.
    async fn until_state(
        &mut self,
        what: &str,
        wanted: impl Fn(&Value) -> bool,
    ) -> (Value, Instant) {
        let deadline = Instant::now() + WAIT;
        let mut seen = Vec::new();
        loop {
            let message = if self.notifications.is_empty() {
                assert!(Instant::now() < deadline, "{what}: {seen:?}");
                self.message().await
            } else {
                self.notifications.remove(0)
            };
            if message["method"] == "transport.state" {
                let state = message["params"].clone();
                if wanted(&state) {
                    return (state, Instant::now());
                }
                seen.push(state);
            }
        }
    }

    /// Each `transport.state` that comes within `time`, with when it was read.
    async fn states_for(&mut self, time: Duration) -> Vec<(Value, Instant)> {
        let end = Instant::now() + time;
        let mut states = Vec::new();
        for message in std::mem::take(&mut self.notifications) {
            if message["method"] == "transport.state" {
                states.push((message["params"].clone(), Instant::now()));
            }
        }
        while let Ok(message) =
            tokio::time::timeout_at(end.into(), read_message(&mut self.reader)).await
        {
            let message = message.expect("the engine closed the connection");
            if message["method"] == "transport.state" {
                states.push((message["params"].clone(), Instant::now()));
            }
        }
        states
    }
}

/// An engine that is not headless (so that it has a transport) and plays its sound muted, and
/// a client of it, with `samples` taken in as media `m1`, `m2`, … None where they cannot be
/// made. It makes no proxies, so that their picture is read from the media itself.
async fn transport_engine(dir: &Path, samples: &[support::Sample]) -> Option<(Engine, Client)> {
    transport_engine_with(dir, samples, &["--sound", "null"]).await
}

/// As [`transport_engine`], with the engine started with `args`.
async fn transport_engine_with(
    dir: &Path,
    samples: &[support::Sample],
    args: &[&str],
) -> Option<(Engine, Client)> {
    let mut paths = Vec::new();
    for &sample in samples {
        paths.push(support::media(sample)?.path.to_str().unwrap().to_owned());
    }
    let mut args = args.to_vec();
    args.push("--no-proxies");
    let engine = engine(dir, &args).await;
    let mut agent = engine.client("agent").await;
    agent
        .result("media.import", Some(json!({ "paths": paths })))
        .await;
    agent.take_notifications();
    Some((engine, agent))
}

/// How many frames a second the playhead moves at, read from what is told over `time`, once
/// it is past `from`.
async fn frames_a_second(client: &mut Client, from: i64, time: Duration) -> f64 {
    let (first, at) = client
        .until_state("playing", |state| state["frame"].as_i64().unwrap() >= from)
        .await;
    let states = client.states_for(time).await;
    let (last, then) = states.last().expect("states while playing");
    assert_eq!(last["playing"], true, "{states:?}");
    let frames = last["frame"].as_i64().unwrap() - first["frame"].as_i64().unwrap();
    #[allow(clippy::cast_precision_loss)]
    let rate = frames as f64 / then.duration_since(at).as_secs_f64();
    rate
}

#[tokio::test]
async fn a_source_plays_pauses_seeks_and_steps() {
    let dir = project_dir();
    let Some((engine, mut agent)) = transport_engine(dir.path(), &[support::Sample::Fhd]).await
    else {
        return;
    };
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    assert_eq!(loaded["media"], "m1", "{loaded}");
    assert_eq!(loaded["frame"], 0);
    assert_eq!(loaded["shown"], 0);
    assert_eq!(loaded["playing"], false);
    assert_eq!(loaded["exact"], true);
    assert_eq!(loaded["last"], 99);
    // The state was told before the answer, as a change is.
    let told = agent.take_notifications();
    assert_eq!(
        told.last().unwrap()["method"],
        "transport.state",
        "{told:?}"
    );
    assert_eq!(told.last().unwrap()["params"], loaded);

    // At speed 1, 25 frames a second, by the sound (of the output of no device).
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    let rate = frames_a_second(&mut agent, 5, Duration::from_millis(2000)).await;
    let state = agent.source_result("transport.state", None).await;
    assert_eq!(state["sound"], "on", "{state}");
    assert!((21.25..=28.75).contains(&rate), "{rate} frames a second");

    // Paused, it stays.
    agent.source_result("transport.pause", None).await;
    let (paused, _) = agent
        .until_state("paused", |state| state["playing"] == false)
        .await;
    assert_eq!(paused["exact"], true);
    assert_eq!(paused["sound"], "off");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let state = agent.source_result("transport.state", None).await;
    assert_eq!(state["frame"], paused["frame"]);
    assert_eq!(state["playing"], false);

    // A seek shows the frame sought, and what it did is told after the answer.
    agent.take_notifications();
    let id = agent
        .request(
            "transport.seek",
            Some(json!({ "monitor":"source", "frame": 37 })),
        )
        .await;
    agent.answer(id).await;
    let before: Vec<Value> = agent.take_notifications();
    assert!(
        before.iter().all(|told| told["params"]["frame"] != 37),
        "{before:?}"
    );
    let (sought, _) = agent
        .until_state("sought", |state| state["frame"] == 37)
        .await;
    assert_eq!(
        (&sought["exact"], &sought["shown"]),
        (&json!(true), &json!(37))
    );
    // Beyond the media, the nearest end.
    agent
        .source_result("transport.seek", Some(json!({ "frame": 500 })))
        .await;
    agent
        .until_state("the end", |state| {
            state["frame"] == 99 && state["shown"] == 99
        })
        .await;
    agent
        .source_result("transport.seek", Some(json!({ "frame": -5 })))
        .await;
    agent
        .until_state("the start", |state| {
            state["frame"] == 0 && state["shown"] == 0
        })
        .await;

    // Steps of one and of ten, within the media.
    agent
        .source_result("transport.seek", Some(json!({ "frame": 40 })))
        .await;
    agent.until_state("40", |state| state["shown"] == 40).await;
    for (frames, wanted) in [
        (1, 41),
        (-1, 40),
        (10, 50),
        (-10, 40),
        (-1, 39),
        (100, 99),
        (-1000, 0),
    ] {
        agent
            .source_result("transport.step", Some(json!({ "frames": frames })))
            .await;
        let (stepped, _) = agent
            .until_state("stepped", |state| state["frame"] == wanted)
            .await;
        assert_eq!(stepped["shown"], wanted, "{stepped}");
        assert_eq!(stepped["exact"], true);
        assert_eq!(stepped["playing"], false);
    }
    drop(engine);
}

#[tokio::test]
async fn a_scrub_shows_the_key_frame_first_and_the_frame_once_it_settles() {
    let dir = project_dir();
    let Some((_engine, mut agent)) = transport_engine(dir.path(), &[support::Sample::Fhd]).await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent.take_notifications();
    // 20 seeks within half a second, as a page sends them while the playhead is dragged. Key
    // frames are at 0 and 50.
    let started = Instant::now();
    let mut standing_in = Vec::new();
    for index in 0..20 {
        let frame = 5 * index + 3;
        agent
            .source_result(
                "transport.seek",
                Some(json!({ "frame": frame, "scrubbing": true })),
            )
            .await;
        for message in agent.take_notifications() {
            if message["params"]["exact"] == false {
                standing_in.push(message["params"].clone());
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    // Only the last frame sought is decoded, once no newer seek came.
    let states = agent.states_for(Duration::from_secs(2)).await;
    let (settled, _) = states.last().expect("the frame settles");
    assert_eq!(
        (&settled["frame"], &settled["shown"], &settled["exact"]),
        (&json!(98), &json!(98), &json!(true)),
        "{states:?}"
    );
    standing_in.extend(
        states
            .iter()
            .map(|(state, _)| state.clone())
            .filter(|state| state["exact"] == false),
    );
    assert!(
        standing_in.iter().any(|state| state["frame"] == 98),
        "the key frame stood in for the last frame sought: {standing_in:?}"
    );
    assert!(!standing_in.is_empty(), "no key frame stood in");
    for state in &standing_in {
        let shown = state["shown"].as_i64().unwrap();
        let frame = state["frame"].as_i64().unwrap();
        assert!([0, 50].contains(&shown), "{state}");
        assert!(shown <= frame && frame - shown < 50, "{state}");
    }
}

#[tokio::test]
async fn backward_from_the_middle_it_plays_to_frame_0_and_stops() {
    let dir = project_dir();
    let Some((_engine, mut agent)) = transport_engine(dir.path(), &[support::Sample::Fhd]).await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent
        .source_result("transport.seek", Some(json!({ "frame": 50 })))
        .await;
    agent.until_state("50", |state| state["shown"] == 50).await;
    let started = Instant::now();
    agent
        .source_result("transport.play", Some(json!({ "speed": -1 })))
        .await;
    let (playing, _) = agent
        .until_state("playing backward", |state| state["playing"] == true)
        .await;
    assert_eq!(playing["speed"], -1);
    assert_ne!(playing["sound"], "on", "backward is silent");
    let (stopped, _) = agent
        .until_state("stopped", |state| state["playing"] == false)
        .await;
    let took = started.elapsed();
    assert_eq!(stopped["frame"], 0, "{stopped}");
    assert_eq!(stopped["shown"], 0);
    assert_eq!(stopped["exact"], true);
    // 50 frames at 25 a second.
    assert!(took >= Duration::from_millis(1800), "{took:?}");
    assert!(took < Duration::from_secs(6), "{took:?}");
}

#[tokio::test]
async fn at_speed_4_it_moves_four_times_as_fast_and_stops_at_the_end() {
    let dir = project_dir();
    let Some((engine, mut agent)) = transport_engine(dir.path(), &[support::Sample::Fhd]).await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent
        .source_result("transport.play", Some(json!({ "speed": 4 })))
        .await;
    // The client may be descheduled while the engine keeps playing. Let notifications queue:
    // their read times are not the times at which the frames were shown.
    tokio::time::sleep(Duration::from_millis(250)).await;
    agent
        .until_state("playing at 4", |state| {
            state["playing"] == true && state["speed"] == 4
        })
        .await;
    let (stopped, _) = agent
        .until_state("stopped", |state| state["playing"] == false)
        .await;
    assert_eq!(stopped["frame"], 99, "{stopped}");
    assert_eq!(stopped["shown"], 99);
    assert_eq!(stopped["speed"], 4);
    assert_ne!(stopped["sound"], "on");
    // Measure the whole playback on the engine's clock, independent of the observer's
    // scheduling and of short bursts in which the decoder catches up.
    let played = logged_at_least(&engine, "transport_played", 1)
        .await
        .pop()
        .expect("the engine logged how it played");
    assert_eq!(played["speed"], 4, "{played}");
    let rate = 99.0 / played["seconds"].as_f64().unwrap();
    assert!(
        (85.0..=115.0).contains(&rate),
        "{rate} frames a second: {played}"
    );
    // Played from the end, it stays there.
    agent
        .source_result("transport.play", Some(json!({ "speed": 2 })))
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let state = agent.source_result("transport.state", None).await;
    assert_eq!(
        (&state["frame"], &state["playing"]),
        (&json!(99), &json!(false))
    );
}

#[tokio::test]
async fn another_media_is_loaded_and_media_that_is_removed_is_unloaded() {
    let dir = project_dir();
    let Some((engine, mut agent)) =
        transport_engine(dir.path(), &[support::Sample::Fhd, support::Sample::Fhd10]).await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    agent
        .until_state("playing", |state| state["frame"].as_i64() > Some(3))
        .await;
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m2" })))
        .await;
    assert_eq!(loaded["media"], "m2");
    assert_eq!(loaded["frame"], 0);
    assert_eq!(loaded["playing"], false);
    assert_eq!(loaded["last"], 24);
    assert_eq!(loaded["sound"], "none");

    // Another client sees the media go.
    let mut desktop = engine.client("desktop").await;
    agent
        .apply(json!([{ "op": "remove_media", "id": "m2" }]))
        .await;
    for client in [&mut agent, &mut desktop] {
        let (unloaded, _) = client
            .until_state("unloaded", |state| state["media"].is_null())
            .await;
        assert_eq!(unloaded["frame"], Value::Null);
        assert_eq!(unloaded["playing"], false);
    }
    let error = agent
        .source_error("transport.play", Some(json!({ "speed": 1 })))
        .await;
    assert_eq!(error["code"], -32004, "{error}");
    assert_eq!(error["data"]["reason"], "not_loaded");
    // Removing media that is not loaded unloads nothing.
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent
        .apply(json!([{ "op": "add_media", "media": media("", "C:/x.mp4") }]))
        .await;
    agent
        .apply(json!([{ "op": "remove_media", "id": "m3" }]))
        .await;
    let state = agent.source_result("transport.state", None).await;
    assert_eq!(state["media"], "m1");
}

#[tokio::test]
async fn what_the_transport_cannot_do_is_refused() {
    let dir = project_dir();
    let Some((_engine, mut agent)) =
        transport_engine(dir.path(), &[support::Sample::Fhd, support::Sample::Wav]).await
    else {
        return;
    };
    for method in ["transport.pause", "transport.step"] {
        let params = (method == "transport.step").then(|| json!({ "frames": 1 }));
        let error = agent.source_error(method, params).await;
        assert_eq!(error["code"], -32004, "{method}: {error}");
        assert_eq!(error["data"]["reason"], "not_loaded");
    }
    let state = agent.source_result("transport.state", None).await;
    assert_eq!(state["media"], Value::Null);
    let error = agent
        .source_error("transport.load", Some(json!({ "media": "m9" })))
        .await;
    assert_eq!(error["code"], -32602, "{error}");
    assert_eq!(error["data"], json!({ "reason": "missing", "media": "m9" }));
    // A file that is not there.
    let missing = agent
        .apply(json!([{ "op": "add_media", "media": media("", "C:/not there/x.mp4") }]))
        .await;
    let id = missing["done"][0]["media"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let error = agent
        .source_error("transport.load", Some(json!({ "media": id })))
        .await;
    assert_eq!(error["code"], -32002, "{error}");
    assert_eq!(error["data"]["reason"], "not_found");
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    for speed in [
        json!(0),
        json!(9),
        json!(-9),
        json!(i32::MIN),
        json!(1.5),
        json!("1"),
    ] {
        let error = agent
            .source_error("transport.play", Some(json!({ "speed": speed })))
            .await;
        assert_eq!(error["code"], -32602, "{speed}: {error}");
    }
    for (method, params) in [
        ("transport.seek", json!({})),
        ("transport.seek", json!({ "frame": "1" })),
        ("transport.step", json!({ "frames": 1, "x": 1 })),
        ("transport.state", json!({ "x": 1 })),
        ("transport.load", json!({})),
    ] {
        let error = agent.source_error(method, Some(params.clone())).await;
        assert_eq!(error["code"], -32602, "{method} {params}: {error}");
    }
    let error = agent.source_error("transport.rewind", None).await;
    assert_eq!(error["code"], -32601, "{error}");
}

#[tokio::test]
async fn a_headless_engine_has_no_transport() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    for method in [
        "transport.load",
        "transport.play",
        "transport.pause",
        "transport.seek",
        "transport.step",
        "transport.state",
    ] {
        let error = agent.error(method, None).await;
        assert_eq!(error["code"], -32601, "{method}: {error}");
        assert!(
            error["message"].as_str().unwrap().contains("headless"),
            "{error}"
        );
    }
}

#[tokio::test]
#[ignore = "plays on the real output device of the machine: run with --ignored"]
async fn a_source_plays_with_its_sound_on_the_output_device() {
    let dir = project_dir();
    let Some((engine, mut agent)) =
        transport_engine_with(dir.path(), &[support::Sample::Fhd], &["--mute"]).await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    let rate = frames_a_second(&mut agent, 5, Duration::from_millis(2000)).await;
    let state = agent.source_result("transport.state", None).await;
    match state["sound"].as_str().unwrap() {
        "on" => eprintln!("played with sound: the device is the clock"),
        "unavailable" => eprintln!("no sound: there is no device to play it on"),
        other => panic!("the sound is {other} while it plays at speed 1"),
    }
    assert!((21.25..=28.75).contains(&rate), "{rate} frames a second");
    agent.source_result("transport.pause", None).await;
    agent
        .until_state("paused", |state| state["playing"] == false)
        .await;
    eprintln!("{}", engine.stderr());
}

/// Go to frame 0, a frame on, and play at speed 1 for half a second, then pause, again and again,
/// as the keys Home, → and L, then K, do: each play starts at the playhead and goes by the clock
/// (the playhead never runs ahead of it), and stops at once when it is paused, where it is.
async fn played_again_and_again_from_the_start(args: &[&str]) {
    let dir = project_dir();
    let Some((engine, mut agent)) =
        transport_engine_with(dir.path(), &[support::Sample::Fhd], args).await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    for round in 0..4 {
        agent
            .source_result("transport.seek", Some(json!({ "frame": 0 })))
            .await;
        agent
            .until_state("at 0", |state| {
                state["shown"] == 0 && state["playing"] == false
            })
            .await;
        agent
            .source_result("transport.step", Some(json!({ "frames": 1 })))
            .await;
        agent
            .until_state("at 1", |state| {
                state["shown"] == 1 && state["playing"] == false
            })
            .await;
        agent.take_notifications();
        let played = Instant::now();
        agent
            .source_result("transport.play", Some(json!({ "speed": 1 })))
            .await;
        let states = agent.states_for(Duration::from_millis(500)).await;
        // At 25 fps a frame takes 40 ms. Allow two frames for the reading.
        let most = |from: i64, elapsed: Duration| {
            from + i64::try_from(elapsed.as_millis() / 40).unwrap() + 2
        };
        let mut moved = 1;
        let mut last = played;
        for (state, at) in &states {
            assert_eq!(state["playing"], true, "round {round}: {states:?}");
            let frame = state["frame"].as_i64().unwrap();
            let limit = most(1, at.duration_since(played));
            assert!(
                (moved..=limit).contains(&frame),
                "round {round}: frame {frame} outside {moved}..={limit}: {states:?}"
            );
            moved = frame;
            last = *at;
        }
        assert!(moved >= 6, "round {round}: it did not play: {states:?}");
        let paused_at = Instant::now();
        agent.source_result("transport.pause", None).await;
        let (paused, at) = agent
            .until_state("paused", |state| state["playing"] == false)
            .await;
        assert!(
            at.duration_since(paused_at) < Duration::from_millis(250),
            "round {round}: paused after {:?}",
            at.duration_since(paused_at)
        );
        let frame = paused["frame"].as_i64().unwrap();
        // Notifications are rate limited. The clock runs from the last one until
        // the pause request, but the time waiting for the reply must not count.
        let limit = most(moved, paused_at.duration_since(last))
            .min(most(1, paused_at.duration_since(played)));
        assert!(
            (moved..=limit).contains(&frame),
            "round {round}: {paused} outside {moved}..={limit}: {states:?}"
        );
        // Paused, it stays.
        let after = agent.states_for(Duration::from_millis(300)).await;
        assert!(
            after
                .iter()
                .all(|(state, _)| state["playing"] == false && state["frame"] == frame),
            "round {round}: {after:?}"
        );
    }
    drop(engine);
}

#[tokio::test]
async fn played_again_and_again_from_the_start_by_the_sound_it_stops_where_it_is_paused() {
    played_again_and_again_from_the_start(&["--sound", "null"]).await;
}

#[tokio::test]
#[ignore = "plays on the real output device of the machine: run with --ignored"]
async fn played_again_and_again_from_the_start_on_the_device_it_stops_where_it_is_paused() {
    played_again_and_again_from_the_start(&["--mute"]).await;
}

/// Wait until the engine has logged `event`, and give its log.
async fn until_logged(engine: &Engine, event: &str) -> String {
    let deadline = Instant::now() + WAIT;
    let wanted = format!(r#""event":"{event}""#);
    loop {
        let stderr = engine.stderr();
        if stderr.contains(&wanted) {
            return stderr;
        }
        assert!(Instant::now() < deadline, "no {event}: {stderr}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn sound_alone_plays_on_a_grid_of_frames_by_its_sound() {
    let dir = project_dir();
    let Some((_engine, mut agent)) =
        transport_engine(dir.path(), &[support::Sample::Wav, support::Sample::Noise]).await
    else {
        return;
    };
    // 2 s on a grid of 25 frames a second.
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    assert_eq!(
        (
            &loaded["frame"],
            &loaded["shown"],
            &loaded["last"],
            &loaded["exact"]
        ),
        (&json!(0), &Value::Null, &json!(49), &json!(true)),
        "{loaded}"
    );
    assert_eq!(loaded["sound"], "off");
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    let rate = frames_a_second(&mut agent, 3, Duration::from_millis(1000)).await;
    assert!((21.25..=28.75).contains(&rate), "{rate} frames a second");
    let (stopped, _) = agent
        .until_state("stopped", |state| state["playing"] == false)
        .await;
    assert_eq!(stopped["frame"], 49, "{stopped}");
    // Sought and stepped, as a picture is.
    agent
        .source_result(
            "transport.seek",
            Some(json!({ "frame": 10, "scrubbing": true })),
        )
        .await;
    agent
        .until_state("sought", |state| {
            state["frame"] == 10 && state["exact"] == true
        })
        .await;
    agent
        .source_result("transport.step", Some(json!({ "frames": 5 })))
        .await;
    agent
        .until_state("stepped", |state| state["frame"] == 15)
        .await;
    // At another speed, and backward, it moves in silence.
    agent
        .source_result("transport.play", Some(json!({ "speed": -4 })))
        .await;
    let (backward, _) = agent
        .until_state("backward", |state| state["playing"] == true)
        .await;
    assert_eq!(backward["sound"], "off");
    let (stopped, _) = agent
        .until_state("at the start", |state| state["playing"] == false)
        .await;
    assert_eq!(stopped["frame"], 0, "{stopped}");

    // On the grid of the first timeline of the project: 3 s at 30 frames a second.
    agent
        .apply(json!([{ "op": "add_timeline", "timeline": {
            "id": "", "name": "Cut", "rate": { "num": 30, "den": 1 }, "width": 1920, "height": 1080, "sample_rate": 48000, "tracks": [],
        } }]))
        .await;
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m2" })))
        .await;
    assert_eq!(loaded["last"], 89, "{loaded}");
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    let rate = frames_a_second(&mut agent, 3, Duration::from_millis(1000)).await;
    assert!((25.5..=34.5).contains(&rate), "{rate} frames a second");
    let state = agent.source_result("transport.state", None).await;
    assert_eq!(state["sound"], "on");
}

#[tokio::test]
async fn a_device_that_fails_is_left_for_the_clock_of_the_system_and_opened_again() {
    let dir = project_dir();
    let Some((engine, mut agent)) = transport_engine_with(
        dir.path(),
        &[support::Sample::Fhd],
        &["--sound", "fail-after=400"],
    )
    .await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    agent
        .until_state("playing with sound", |state| {
            state["playing"] == true && state["sound"] == "on"
        })
        .await;
    // The device fails after 400 ms: playing goes on from where it was, without a jump.
    let (lost, _) = agent
        .until_state("the sound lost", |state| state["sound"] == "unavailable")
        .await;
    assert_eq!(lost["playing"], true, "{lost}");
    let at = lost["frame"].as_i64().unwrap();
    assert!((5..=20).contains(&at), "{lost}");
    let states = agent.states_for(Duration::from_millis(600)).await;
    let frames: Vec<i64> = states
        .iter()
        .map(|(state, _)| state["frame"].as_i64().unwrap())
        .collect();
    assert!(
        frames.windows(2).all(|pair| pair[0] <= pair[1]),
        "{frames:?}"
    );
    let moved = frames.last().unwrap() - at;
    assert!((10..=20).contains(&moved), "{frames:?}");
    // Played again, the device is opened anew.
    agent.source_result("transport.pause", None).await;
    agent
        .source_result("transport.seek", Some(json!({ "frame": 0 })))
        .await;
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    agent
        .until_state("the sound again", |state| {
            state["playing"] == true && state["sound"] == "on"
        })
        .await;
    until_logged(&engine, "transport_sound_lost").await;
    // The log is read by a task of the test: the second device comes soon.
    let deadline = Instant::now() + WAIT;
    while engine.stderr().matches(r#""event":"sound_ready""#).count() < 2 {
        assert!(Instant::now() < deadline, "{}", engine.stderr());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_device_that_never_asks_for_sound_is_given_up() {
    let dir = project_dir();
    let Some((_engine, mut agent)) =
        transport_engine_with(dir.path(), &[support::Sample::Fhd], &["--sound", "stall"]).await
    else {
        return;
    };
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    let started = Instant::now();
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    // Nothing is heard: the playhead waits for the sound, then goes on without it.
    let (waiting, _) = agent
        .until_state("waiting for the sound", |state| {
            state["playing"] == true && state["sound"] == "on"
        })
        .await;
    assert_eq!(waiting["frame"], 0, "{waiting}");
    let (lost, _) = agent
        .until_state("the sound given up", |state| {
            if state["playing"] == true && state["sound"] == "on" {
                assert_eq!(state["frame"], 0, "the sound has not started: {state}");
            }
            state["sound"] == "unavailable"
        })
        .await;
    let took = started.elapsed();
    assert!(
        took >= Duration::from_millis(700) && took < Duration::from_millis(2000),
        "{took:?}"
    );
    assert_eq!(lost["playing"], true, "{lost}");
    // The system clock starts before the sound feeder is stopped and this state is sent.
    // The first notification may therefore be past frame 0. At 25 fps it must be no further
    // than the time since the earliest allowed fallback, rather than an arbitrary frame cap.
    let resumed = took.checked_sub(Duration::from_millis(700)).unwrap();
    let latest = i64::try_from(resumed.as_millis() / 40).unwrap();
    assert!(
        (0..=latest).contains(&lost["frame"].as_i64().unwrap()),
        "the picture jumped beyond the elapsed time ({took:?}): {lost}"
    );
    let rate = frames_a_second(&mut agent, 3, Duration::from_millis(1500)).await;
    assert!((21.25..=28.75).contains(&rate), "{rate} frames a second");
}

#[tokio::test]
async fn a_card_that_fails_to_give_a_frame_is_left_for_the_processor() {
    // A frame sought, and frames played.
    for (frame, play) in [(40, false), (20, true)] {
        let dir = project_dir();
        let at = frame.to_string();
        let Some((engine, mut agent)) = transport_engine_with(
            dir.path(),
            &[support::Sample::Fhd],
            &["--sound", "null", "--fail-card-at", &at],
        )
        .await
        else {
            return;
        };
        agent
            .source_result("transport.load", Some(json!({ "media": "m1" })))
            .await;
        let loaded = until_logged(&engine, "transport_loaded").await;
        if loaded.contains(r#""decoder":"software""#) {
            eprintln!("skipped: the file is not decoded on the graphics card");
            return;
        }
        agent.take_notifications();
        if play {
            agent
                .source_result("transport.play", Some(json!({ "speed": 4 })))
                .await;
            agent
                .until_state("playing", |state| state["playing"] == true)
                .await;
            let (stopped, _) = agent
                .until_state("the end", |state| state["playing"] == false)
                .await;
            assert_eq!(
                (&stopped["frame"], &stopped["shown"]),
                (&json!(99), &json!(99))
            );
        } else {
            agent
                .source_result("transport.seek", Some(json!({ "frame": frame })))
                .await;
            let (sought, _) = agent
                .until_state("sought", |state| state["frame"] == frame)
                .await;
            assert_eq!(
                (&sought["shown"], &sought["exact"]),
                (&json!(frame), &json!(true))
            );
        }
        let stderr = until_logged(&engine, "transport_device_failed").await;
        assert!(!stderr.contains("transport_error"), "{stderr}");
        // On the processor from then on.
        agent
            .source_result("transport.step", Some(json!({ "frames": -3 })))
            .await;
        let wanted = if play { 96 } else { frame - 3 };
        let (stepped, _) = agent
            .until_state("stepped", |state| state["frame"] == wanted)
            .await;
        assert_eq!(stepped["exact"], true);
    }
}

#[tokio::test]
async fn media_removed_while_it_is_loaded_is_unloaded_once_it_is() {
    let dir = project_dir();
    let Some((engine, mut agent)) = transport_engine(dir.path(), &[support::Sample::Fhd]).await
    else {
        return;
    };
    let mut desktop = engine.client("desktop").await;
    // The load is sent, and the media removed by another client before it is done.
    let load = agent
        .request(
            "transport.load",
            Some(json!({ "monitor":"source", "media": "m1" })),
        )
        .await;
    desktop
        .apply(json!([{ "op": "remove_media", "id": "m1" }]))
        .await;
    let answer = agent.answer(load).await;
    if let Some(error) = answer.get("error") {
        // It was removed before the load found it: nothing was loaded, and nothing is unloaded
        // (as happens where every core is busy, as on the CI).
        assert_eq!(error["data"]["reason"], "missing", "{answer}");
    } else {
        let (unloaded, _) = desktop
            .until_state("unloaded", |state| state["media"].is_null())
            .await;
        assert_eq!(unloaded["playing"], false);
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let state = agent.source_result("transport.state", None).await;
    assert_eq!(state["media"], Value::Null, "{state}");
}

#[tokio::test]
async fn a_command_sent_while_another_client_loads_is_not_refused() {
    let dir = project_dir();
    let Some((engine, mut agent)) = transport_engine(dir.path(), &[support::Sample::Fhd]).await
    else {
        return;
    };
    let mut desktop = engine.client("desktop").await;
    let load = agent
        .request(
            "transport.load",
            Some(json!({ "monitor":"source", "media": "m1" })),
        )
        .await;
    // Before the load is done (opening the decoder takes some 100 ms), once the engine has
    // read it: taken, and done after it.
    tokio::time::sleep(Duration::from_millis(20)).await;
    let played = desktop
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    assert_eq!(played, json!({}));
    let loaded = agent.answer(load).await;
    assert_eq!(loaded["result"]["playing"], false, "{loaded}");
    desktop
        .until_state("playing", |state| state["playing"] == true)
        .await;
}

/// The number that a frame of the test media carries, as the view shows it: the picture of
/// 1920 × 1080 fitted into a view of 960 × 540 at the top left of the window, so that each
/// block of a digit is 32 pixels wide, and grey of `(16 + 14·d − 16) × 255 / 219`.
#[cfg(windows)]
fn number_shown(grey: &[u8], width: usize) -> Option<i64> {
    let mut number = 0;
    for block in 0..3 {
        let mut sum = 0_u32;
        for y in 8..24 {
            for x in (block * 32 + 8)..(block * 32 + 24) {
                sum += u32::from(grey[y * width + x]);
            }
        }
        let mean = f64::from(sum) / 256.0;
        let digit = mean / (14.0 * 255.0 / 219.0);
        if (digit - digit.round()).abs() > 0.3 || !(-0.3..=15.3).contains(&digit) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        let digit = digit.round() as i64;
        number += digit << (4 * block);
    }
    Some(number)
}

#[cfg(windows)]
#[tokio::test]
async fn the_view_shows_the_frame_sought() {
    let dir = project_dir();
    let Some((engine, mut agent)) =
        transport_engine(dir.path(), &[support::Sample::Fhd, support::Sample::Wav]).await
    else {
        return;
    };
    let parent = parent::Parent::shown();
    let mut desktop = engine.client("desktop").await;
    // In SDR, as the screen is read back in 8 bits: a monitor with HDR on would show the picture
    // at the white of SDR of Windows, which a copy of the screen does not keep.
    desktop
        .result("view.display", Some(json!({ "hdr": false })))
        .await;
    let attach = json!({ "monitor": "source", "parent": parent.hwnd.to_string(), "x": 0, "y": 0, "width": 960, "height": 540 });
    desktop.result("view.attach", Some(attach)).await;
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    for (frame, scrubbing) in [(37, false), (77, true), (5, false)] {
        agent
            .source_result(
                "transport.seek",
                Some(json!({ "frame": frame, "scrubbing": scrubbing })),
            )
            .await;
        agent
            .until_state("sought", |state| {
                state["shown"] == frame && state["exact"] == true
            })
            .await;
        let deadline = Instant::now() + WAIT;
        loop {
            let (grey, width) = parent.grey();
            let shown = number_shown(&grey, width);
            if shown == Some(frame) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "frame {frame}: the view shows {shown:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    // Sound alone: the view is black.
    agent
        .source_result("transport.load", Some(json!({ "media": "m2" })))
        .await;
    let deadline = Instant::now() + WAIT;
    loop {
        let (grey, width) = parent.grey();
        let brightest = (0..540)
            .flat_map(|y| (0..960).map(move |x| (x, y)))
            .step_by(97)
            .map(|(x, y)| grey[y * width + x])
            .max()
            .unwrap();
        if brightest < 4 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the view is not black: {brightest}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// How the transport plays the 4K file and the 1080p file, and how fast it shows a frame
/// sought while scrubbing: run with `--ignored --nocapture`. `CLAVILUX_MEASURE_FILE` names
/// another file to play (one longer than 10 s, for the drift of the sound), and
/// `CLAVILUX_MEASURE_SOUND=1` plays the sound aloud.
#[tokio::test]
#[ignore = "a measurement, not a test"]
#[allow(clippy::too_many_lines)]
async fn measure_playing_and_scrubbing() {
    let (Some(fhd), Some(uhd)) = (
        support::media(support::Sample::Fhd),
        support::media(support::Sample::Uhd),
    ) else {
        return;
    };
    let mut files = vec![uhd.path.clone(), fhd.path.clone()];
    if let Ok(file) = std::env::var("CLAVILUX_MEASURE_FILE") {
        files.insert(0, std::path::PathBuf::from(file));
    }
    let dir = project_dir();
    let aloud = std::env::var("CLAVILUX_MEASURE_SOUND").as_deref() == Ok("1");
    let engine = engine(
        dir.path(),
        if aloud {
            &["--no-proxies"]
        } else {
            &["--mute", "--no-proxies"]
        },
    )
    .await;
    let mut agent = engine.client("agent").await;
    let paths: Vec<&str> = files.iter().map(|path| path.to_str().unwrap()).collect();
    let added = agent
        .result("media.import", Some(json!({ "paths": paths })))
        .await;
    for (media, path) in added["added"].as_array().unwrap().iter().zip(&files) {
        let loaded = agent
            .source_result("transport.load", Some(json!({ "media": media })))
            .await;
        let last = loaded["last"].as_i64().unwrap();
        eprintln!("{}: {loaded}", path.display());
        // Played to its end, or for 12 s.
        agent.take_notifications();
        agent
            .source_result("transport.play", Some(json!({ "speed": 1 })))
            .await;
        agent
            .until_state("playing", |state| state["playing"] == true)
            .await;
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let states = agent.states_for(Duration::from_millis(100)).await;
            if states.iter().any(|(state, _)| state["playing"] == false)
                || Instant::now() > deadline
            {
                break;
            }
        }
        agent.source_result("transport.pause", None).await;
        // Scrubbing: a seek every 1/30 s, as a page sends them, then the time to the key frame
        // and to the frame itself, after a last seek.
        let mut keys = Vec::new();
        let mut exacts = Vec::new();
        for round in 0..6_i64 {
            for index in 0..10_i64 {
                let frame = (round * 37 + index * 7 + 11) % (last + 1);
                agent
                    .source_result(
                        "transport.seek",
                        Some(json!({ "frame": frame, "scrubbing": true })),
                    )
                    .await;
                tokio::time::sleep(Duration::from_millis(33)).await;
            }
            agent
                .until_state("settled", |state| state["exact"] == true)
                .await;
            agent.take_notifications();
            let target = (round * 53 + 97) % (last + 1);
            let sent = Instant::now();
            agent
                .source_result(
                    "transport.seek",
                    Some(json!({ "frame": target, "scrubbing": true })),
                )
                .await;
            let (first, at) = agent
                .until_state("first", |state| state["frame"] == target)
                .await;
            let at = if first["exact"] == false {
                keys.push(at.duration_since(sent));
                agent
                    .until_state("exact", |state| {
                        state["frame"] == target && state["exact"] == true
                    })
                    .await
                    .1
            } else {
                at
            };
            exacts.push(at.duration_since(sent));
        }
        // Fast forward and backward, for a while each, from the start and the middle.
        for (from, speed) in [(0, 8), (last / 2, -1), (last, -8)] {
            agent
                .source_result("transport.seek", Some(json!({ "frame": from })))
                .await;
            agent
                .source_result("transport.play", Some(json!({ "speed": speed })))
                .await;
            tokio::time::sleep(Duration::from_millis(1500)).await;
            agent.source_result("transport.pause", None).await;
        }
        eprintln!(
            "{}: scrubbing, the key frame shown after {keys:?}; the frame itself after {exacts:?} \
             (which waits {} ms for no newer seek)",
            path.display(),
            150
        );
    }
    drop(agent);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for line in engine.stderr().lines() {
        if line.contains("transport_played")
            || line.contains("transport_loaded")
            || line.contains("sound_")
        {
            eprintln!("{line}");
        }
    }
}

// Proxies.

impl Client {
    /// Every `media.proxy` that comes, of those that came or come, until `done` takes those
    /// told so far; the other messages are let go. The engine tells how far the proxy being
    /// made has come every second: it fails if nothing is told of proxies for `2 * WAIT`, and
    /// after `10 * WAIT` in all. A proxy made on the processor, in `ProRes`, by a computer whose
    /// every core is busy with the other tests (as on the CI) takes a minute or more for the
    /// media of a test, and NVENC a few seconds.
    async fn proxies_until(&mut self, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let end = Instant::now() + 10 * WAIT;
        let mut deadline = Instant::now() + 2 * WAIT;
        let mut notes = Vec::new();
        loop {
            if done(&notes) {
                return notes;
            }
            let message = if self.notifications.is_empty() {
                let now = Instant::now();
                assert!(now < deadline && now < end, "{notes:?}");
                self.message().await
            } else {
                self.notifications.remove(0)
            };
            if message["method"] == "media.proxy" {
                notes.push(message["params"].clone());
                deadline = Instant::now() + 2 * WAIT;
            }
        }
    }

    /// Every `media.proxy` until each of `media` is done or has failed.
    async fn proxies_of(&mut self, media: &[&str]) -> Vec<Value> {
        self.proxies_until(|notes| {
            media.iter().all(|media| {
                notes.iter().any(|note| {
                    note["media"] == *media
                        && (note["state"] == "done" || note["state"] == "failed")
                })
            })
        })
        .await
    }
}

/// An engine that is not headless, makes proxies and plays its sound on no device, started with
/// `args` too, and a client of it, with `samples` taken in as media `m1`, `m2`, …
async fn proxy_engine(
    dir: &Path,
    samples: &[support::Sample],
    args: &[&str],
) -> Option<(Engine, Client)> {
    let mut paths = Vec::new();
    for &sample in samples {
        paths.push(support::media(sample)?.path.to_str().unwrap().to_owned());
    }
    // No desktop tells these engines of the user: their proxies are made unasked all the same.
    let mut all = vec!["--sound", "null", "--proxy-unasked"];
    let ffmpeg = build_ffmpeg();
    if let Some(ffmpeg) = &ffmpeg {
        all.extend(["--proxy-ffmpeg", ffmpeg.as_str()]);
    }
    all.extend(args);
    let engine = engine(dir, &all).await;
    let mut agent = engine.client("agent").await;
    agent
        .result("media.import", Some(json!({ "paths": paths })))
        .await;
    Some((engine, agent))
}

/// The `ffmpeg` of the LGPL build that the engine was built with, which makes proxies: an engine
/// of a release build finds none but the one beside it, which the tests do not put there. As the
/// engine looks for it, the one that `CLAVILUX_PROXY_FFMPEG` names by an absolute path comes
/// first, then the one of `FFMPEG_DIR` as the tests were built, which is not set on macOS.
fn build_ffmpeg() -> Option<String> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    std::env::var_os("CLAVILUX_PROXY_FFMPEG")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_file())
        .or_else(|| {
            option_env!("FFMPEG_DIR")
                .map(|dir| Path::new(dir).join("bin").join(name))
                .filter(|path| path.is_file())
        })
        .map(|path| path.to_string_lossy().into_owned())
}

/// The files in the directory of the proxies of a project.
fn proxy_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir.join("cache").join("proxies"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Numbers below `below` that are the same each time.
fn numbers(seed: u64, count: usize, below: i64) -> Vec<i64> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            i64::try_from((state >> 33) % u64::try_from(below).unwrap()).unwrap()
        })
        .collect()
}

/// Check that only one proxy is made at a time, each queued, made and done.
fn one_at_a_time(notes: &[Value], media: &[&str]) {
    let mut making: Option<String> = None;
    for note in notes {
        let id = note["media"].as_str().unwrap().to_owned();
        match note["state"].as_str().unwrap() {
            "queued" => assert_eq!(note["progress"], 0.0, "{notes:?}"),
            "running" => {
                if let Some(other) = &making {
                    assert_eq!(*other, id, "two at once: {notes:?}");
                }
                making = Some(id);
                let progress = note["progress"].as_f64().unwrap();
                assert!((0.0..=1.0).contains(&progress), "{note}");
            }
            "done" => {
                assert_eq!(making.as_deref(), Some(id.as_str()), "{notes:?}");
                assert_eq!(note["progress"], 1.0);
                making = None;
            }
            other => panic!("{other}: {notes:?}"),
        }
    }
    for media in media {
        let states: Vec<&str> = notes
            .iter()
            .filter(|note| note["media"] == *media)
            .map(|note| note["state"].as_str().unwrap())
            .collect();
        assert_eq!(states.first(), Some(&"queued"), "{media}: {states:?}");
        assert_eq!(states.get(1), Some(&"running"), "{media}: {states:?}");
        assert_eq!(states.last(), Some(&"done"), "{media}: {states:?}");
    }
}

/// Check that the proxy of media of a project is of every frame of the media, each a key frame,
/// and that the frame shown at each number is the frame of the media shown at it: decoding the
/// media on, frame after frame, as the rule of the numbers of frames has it, and seeking in the
/// proxy, number after number in an order of their own, and the key frame at or before each
/// number is the frame shown there, so that scrubbing shows it at once.
fn aligned(media: &Value, seed: u64) {
    use clavilux_media::{Hardware, VideoDecoder};
    let proxy = &media["proxy"];
    assert_eq!(
        proxy["digest_of_source"], media["identity"]["digest"],
        "{media}"
    );
    let path = Path::new(proxy["path"].as_str().unwrap());
    assert!(path.is_file(), "{proxy}");
    let source = Path::new(media["path"].as_str().unwrap());
    let rate = serde_json::from_value(media["facts"]["video"]["rate"].clone()).unwrap();
    let width = media["facts"]["video"]["width"].as_u64().unwrap();
    let blocks = usize::try_from(64 * proxy["width"].as_u64().unwrap() / width).unwrap();
    let carried = |picture: &clavilux_media::Picture, size: usize| {
        support::number_in_blocks(&picture.luma, picture.luma_stride, picture.bits, size)
    };
    // The media, decoded on: the frame shown at each number, and how many frames it has.
    let mut original = VideoDecoder::open(source, Hardware::Auto).unwrap();
    let mut frames = 0;
    let mut last = 0;
    while let Some(picture) = original.next().unwrap() {
        frames += 1;
        last = picture.frame;
    }
    let mut original = VideoDecoder::open(source, Hardware::Auto).unwrap();
    let shown: Vec<Option<i64>> = (0..=last)
        .map(|frame| carried(&original.frame_at(frame).unwrap(), 64))
        .collect();
    // Every frame a key frame, as many as the media has.
    let gop = clavilux_media::gop(path, u64::MAX).unwrap();
    assert!(gop.all_intra(), "{proxy}: {gop:?}");
    assert!(!gop.b_frames, "{proxy}: {gop:?}");
    assert_eq!(gop.packets, frames, "{proxy}");
    let mut decoder = VideoDecoder::open_at_rate(path, Hardware::Auto, rate).unwrap();
    let mut sought = numbers(seed, usize::try_from(last + 1).unwrap(), last + 1);
    sought.extend([0, last, last / 2]);
    sought.extend(0..=last);
    for frame in sought {
        let picture = decoder.frame_at(frame).unwrap();
        let at = usize::try_from(frame).unwrap();
        assert_eq!(
            carried(&picture, blocks),
            shown[at],
            "{} frame {frame}",
            source.display()
        );
        assert_eq!(
            decoder.keyframe_at_or_before(frame),
            Some(picture.frame),
            "{} frame {frame}",
            source.display()
        );
    }
}

/// The encoder that made the proxy of each of `media`, as the engine logs it: NVENC where it
/// can use a card of NVIDIA, VideoToolbox on a Mac, else ProRes, which is all that a computer
/// without either (as those of the CI) has. The log is written on a thread of its own, and may
/// come a little after the proxy is told done.
async fn made_by(engine: &Engine, media: &[&str]) -> Vec<String> {
    let deadline = Instant::now() + WAIT;
    loop {
        let made = logged(engine, "proxy_made");
        let found: Option<Vec<String>> = media
            .iter()
            .map(|id| {
                made.iter()
                    .find(|line| line["media"] == *id)
                    .and_then(|line| line["encoder"].as_str())
                    .map(str::to_owned)
            })
            .collect();
        if let Some(found) = found {
            return found;
        }
        assert!(Instant::now() < deadline, "{made:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The codec of a proxy that an encoder of the engine makes.
fn codec_of(encoder: &str) -> &'static str {
    match encoder {
        "hevc_nvenc" | "hevc_nvenc (cuda)" | "hevc_videotoolbox" => "hevc",
        "prores_ks" => "prores",
        other => panic!("no proxy is made by {other}"),
    }
}

#[tokio::test]
async fn proxies_are_made_one_at_a_time_with_every_frame_a_key_frame_numbered_as_the_media() {
    use support::Sample;
    let dir = project_dir();
    let samples = [
        Sample::Uhd,
        Sample::TsH264,
        Sample::Fhd,
        Sample::Collide,
        Sample::Vfr,
        Sample::SameTimes,
        Sample::MkvLateStart,
        Sample::Portrait,
        Sample::EditList,
        Sample::Dropped,
    ];
    let Some((engine, mut agent)) = proxy_engine(dir.path(), &samples, &[]).await else {
        return;
    };
    let ids: Vec<String> = (1..=samples.len()).map(|n| format!("m{n}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let notes = agent.proxies_of(&ids).await;
    one_at_a_time(&notes, &ids);
    let got = project(&mut agent).await;
    let encoders = made_by(&engine, &ids).await;
    for (index, sample) in samples.into_iter().enumerate() {
        let media = &got["project"]["media"][index];
        eprintln!("{sample:?}, by {}: {}", encoders[index], media["proxy"]);
        assert_eq!(
            media["proxy"]["codec"],
            codec_of(&encoders[index]),
            "{media}"
        );
        aligned(media, 17 + index as u64);
    }
    // The 4K picture is made 1920 wide, the others kept as they are.
    let size = |index: usize| {
        let proxy = &got["project"]["media"][index]["proxy"];
        (proxy["width"].clone(), proxy["height"].clone())
    };
    assert_eq!(size(0), (json!(1920), json!(1080)));
    assert_eq!(size(1), (json!(640), json!(360)));
    assert_eq!(size(7), (json!(640), json!(360)));
    // A phone's media with a frame dropped: the proxy has its 120 frames, as many as the media,
    // and one number of the 121 that its duration has is no frame's, in both.
    let made = logged(&engine, "proxy_made");
    let dropped = made.iter().find(|line| line["media"] == "m10").unwrap();
    assert_eq!(
        (
            &dropped["frames"],
            &dropped["frames_of_media"],
            &dropped["numbers_of_media"]
        ),
        (&json!(120), &json!(120), &json!(121)),
        "{dropped}"
    );
}

#[tokio::test]
async fn a_proxy_made_in_prores_where_nvenc_is_not_is_numbered_as_the_media() {
    use support::Sample;
    let dir = project_dir();
    let samples = [Sample::Uhd, Sample::Collide];
    let Some((_engine, mut agent)) =
        proxy_engine(dir.path(), &samples, &["--proxy-encoder", "prores"]).await
    else {
        return;
    };
    agent.proxies_of(&["m1", "m2"]).await;
    let got = project(&mut agent).await;
    for index in 0..2 {
        let media = &got["project"]["media"][index];
        assert_eq!(media["proxy"]["codec"], "prores", "{media}");
        aligned(media, 3 + index as u64);
    }
    // And the transport reads it, every frame at once.
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    assert_eq!(loaded["source"], "proxy");
    for (_, state) in scrub(&mut agent, &numbers(8, 10, 180)).await {
        assert_eq!(
            (&state["exact"], &state["shown"]),
            (&json!(true), &state["frame"])
        );
    }
}

/// A fake `ffmpeg` in `dir`, a script of the shell, that says that it has the encoders of
/// VideoToolbox and of ProRes, fails where it is to encode by VideoToolbox as an `ffmpeg` on a Mac
/// whose graphics have no encoder of HEVC fails, and runs `real` where it is to encode in ProRes.
/// It writes the arguments of each run that makes a proxy into a file, a line each. Gives the fake
/// and that file.
#[cfg(unix)]
fn without_videotoolbox(dir: &Path, real: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let calls = dir.join("calls");
    let ffmpeg = dir.join("ffmpeg");
    let script = format!(
        "#!/bin/sh\n\
         case \" $* \" in\n\
         *\" -encoders \"*)\n\
         echo ' V....D hevc_videotoolbox    VideoToolbox H.265 Encoder (codec hevc)'\n\
         echo ' VFS... prores_ks            Apple ProRes (iCodec Pro) (codec prores)'\n\
         exit 0\n\
         ;;\n\
         esac\n\
         echo \"$*\" >> '{calls}'\n\
         case \" $* \" in\n\
         *\" hevc_videotoolbox \"*)\n\
         echo '[hevc_videotoolbox @ 0x7874c78a80] Cannot create compression session: -12903' >&2\n\
         echo '[vost#0:0/hevc_videotoolbox @ 0x7875044300] Could not open encoder before EOF' >&2\n\
         exit 187\n\
         ;;\n\
         esac\n\
         exec '{real}' \"$@\"\n",
        calls = calls.display()
    );
    std::fs::write(&ffmpeg, script).unwrap();
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
    (ffmpeg, calls)
}

/// On a Mac whose graphics have no encoder of HEVC, the encoder of VideoToolbox can make no
/// compression session, and its `ffmpeg` fails before it encodes a frame: the engine remembers
/// that of the encoder, and makes the next proxy in ProRes without trying VideoToolbox again.
/// Here the proxies are made by a fake `ffmpeg` that fails so ([`without_videotoolbox`]), and
/// runs the `ffmpeg` of the build where it is to encode in ProRes.
#[cfg(unix)]
#[tokio::test]
async fn an_encoder_of_videotoolbox_that_could_make_no_session_is_not_tried_for_the_next_proxy() {
    use support::Sample;
    // A Mac that is a virtual machine makes its proxies in ProRes, and tries no VideoToolbox.
    if clavilux_media::virtual_machine() {
        eprintln!("skipped: a virtual machine makes its proxies in ProRes");
        return;
    }
    let Some(real) = build_ffmpeg() else {
        assert_ne!(
            std::env::var("CLAVILUX_REQUIRE_FFMPEG").as_deref(),
            Ok("1"),
            "CLAVILUX_REQUIRE_FFMPEG is 1, and there is no ffmpeg of the build to make proxies with"
        );
        eprintln!("skipped: there is no ffmpeg of the build to make proxies with");
        return;
    };
    let mut paths = Vec::new();
    for sample in [Sample::TsH264, Sample::Portrait] {
        let Some(made) = support::media(sample) else {
            return;
        };
        paths.push(made.path.to_str().unwrap().to_owned());
    }
    let dir = project_dir();
    let fake = tempfile::tempdir().unwrap();
    let (ffmpeg, calls) = without_videotoolbox(fake.path(), &real);
    let engine = engine(
        dir.path(),
        &[
            "--sound",
            "null",
            "--proxy-unasked",
            "--proxy-ffmpeg",
            ffmpeg.to_str().unwrap(),
        ],
    )
    .await;
    let mut agent = engine.client("agent").await;
    agent
        .result("media.import", Some(json!({ "paths": paths })))
        .await;
    let notes = agent.proxies_of(&["m1", "m2"]).await;
    for media in ["m1", "m2"] {
        let last = notes.iter().rfind(|note| note["media"] == media).unwrap();
        assert_eq!(last["state"], "done", "{notes:?}");
    }
    // VideoToolbox was tried for the proxy made first alone, which was then made in ProRes, as
    // the other was at once.
    let runs: Vec<(&str, &str)> = std::fs::read_to_string(&calls)
        .unwrap()
        .lines()
        .map(|line| {
            let media = ["m1", "m2"]
                .into_iter()
                .find(|media| line.contains(&format!("/{media}-")))
                .unwrap_or_else(|| panic!("a run for no media: {line}"));
            let encoder = ["hevc_videotoolbox", "prores_ks"]
                .into_iter()
                .find(|encoder| line.contains(&format!(" {encoder} ")))
                .unwrap_or_else(|| panic!("a run by no encoder of the fake: {line}"));
            (media, encoder)
        })
        .collect();
    let first = runs.first().map_or("m1", |run| run.0);
    let other = if first == "m1" { "m2" } else { "m1" };
    assert_eq!(
        runs,
        [
            (first, "hevc_videotoolbox"),
            (first, "prores_ks"),
            (other, "prores_ks")
        ]
    );
    assert_eq!(
        made_by(&engine, &["m1", "m2"]).await,
        ["prores_ks", "prores_ks"]
    );
    let failed = logged(&engine, "proxy_recipe_failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(
        (&failed[0]["media"], &failed[0]["encoder"]),
        (&json!(first), &json!("hevc_videotoolbox"))
    );
    assert!(
        failed[0]["message"].as_str().unwrap().contains("-12903"),
        "{failed:?}"
    );
}

#[tokio::test]
async fn a_proxy_of_media_that_is_removed_is_stopped_and_its_part_deleted() {
    let dir = project_dir();
    let Some((_engine, mut agent)) = proxy_engine(
        dir.path(),
        &[support::Sample::Uhd],
        &["--proxy-readrate", "1"],
    )
    .await
    else {
        return;
    };
    agent
        .proxies_until(|notes| notes.iter().any(|note| note["state"] == "running"))
        .await;
    let deadline = Instant::now() + WAIT;
    while !proxy_files(dir.path()).iter().any(|file| {
        Path::new(file)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("part"))
    }) {
        assert!(Instant::now() < deadline, "no .part");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    agent
        .apply(json!([{ "op": "remove_media", "id": "m1" }]))
        .await;
    let notes = agent
        .proxies_until(|notes| notes.iter().any(|note| note["state"] == "failed"))
        .await;
    let failed = notes.last().unwrap();
    assert_eq!(failed["media"], "m1");
    assert!(
        failed["message"].as_str().unwrap().contains("removed"),
        "{failed}"
    );
    assert!(
        proxy_files(dir.path()).is_empty(),
        "{:?}",
        proxy_files(dir.path())
    );
    // Nothing is set on media that is not there.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(proxy_files(dir.path()), Vec::<String>::new());
    assert_eq!(project(&mut agent).await["project"]["media"], json!([]));
}

/// Wait until the media at `index` of the project has a proxy made from its file, asking for the
/// project again and again, and give the media.
async fn until_proxy_set(client: &mut Client, index: usize) -> Value {
    let deadline = Instant::now() + 2 * WAIT;
    loop {
        let got = project(client).await;
        let media = got["project"]["media"][index].clone();
        if media["proxy"]["digest_of_source"] == media["identity"]["digest"] {
            return media;
        }
        assert!(Instant::now() < deadline, "{media}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_proxy_cut_short_by_the_end_of_the_engine_is_made_by_the_next() {
    let dir = project_dir();
    let Some((mut engine, mut agent)) = proxy_engine(
        dir.path(),
        &[support::Sample::Uhd],
        &["--proxy-readrate", "1"],
    )
    .await
    else {
        return;
    };
    agent
        .proxies_until(|notes| notes.iter().any(|note| note["state"] == "running"))
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(agent);
    drop(engine.child.stdin.take());
    assert_eq!(engine.ended().await, 0);
    // What it wrote is deleted, and nothing is set.
    assert!(
        proxy_files(dir.path()).is_empty(),
        "{:?}",
        proxy_files(dir.path())
    );
    assert_eq!(saved(dir.path())["media"][0].get("proxy"), None);
    // The next engine finds that the media has none, and makes it.
    let engine = self::engine(dir.path(), &["--sound", "null", "--proxy-unasked"]).await;
    let mut agent = engine.client("agent").await;
    let media = until_proxy_set(&mut agent, 0).await;
    assert!(Path::new(media["proxy"]["path"].as_str().unwrap()).is_file());
    assert_eq!(proxy_files(dir.path()).len(), 1);
}

#[tokio::test]
async fn with_no_desktop_to_tell_of_the_user_all_that_needs_a_proxy_is_queued_and_made_if_asked() {
    let dir = project_dir();
    let (Some(first), Some(second)) = (
        support::media(support::Sample::Fhd),
        support::media(support::Sample::Uhd),
    ) else {
        return;
    };
    let paths = [&first, &second].map(|made| made.path.to_str().unwrap());
    {
        let mut engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
        let mut agent = engine.client("agent").await;
        agent
            .result("media.import", Some(json!({ "paths": paths })))
            .await;
        drop(agent);
        drop(engine.child.stdin.take());
        assert_eq!(engine.ended().await, 0);
    }
    // The next engine follows the permit, and no desktop tells it of the user: a proxy made
    // unasked would be stopped. The permit is looked at as the engine starts and as media is
    // taken in, when what needs a proxy is being found.
    let mut args = vec!["--sound", "null"];
    let ffmpeg = build_ffmpeg();
    if let Some(ffmpeg) = &ffmpeg {
        args.extend(["--proxy-ffmpeg", ffmpeg.as_str()]);
    }
    let engine = engine(dir.path(), &args).await;
    let mut agent = engine.client("agent").await;
    for _ in 0..8 {
        agent
            .result("media.import", Some(json!({ "paths": [paths[0]] })))
            .await;
    }
    let ids: Vec<String> = (1..=10).map(|n| format!("m{n}")).collect();
    let queued = logged_at_least(&engine, "proxy_queued", ids.len()).await;
    let queued: Vec<&str> = queued
        .iter()
        .map(|line| line["media"].as_str().unwrap())
        .collect();
    assert_eq!(queued, ids);
    // None is made, also once the permit is looked at again, until a client asks for it.
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(logged(&engine, "proxy_started"), Vec::<Value>::new());
    agent
        .result("media.make_proxy", Some(json!({ "media": "m1" })))
        .await;
    let notes = agent.proxies_of(&["m1"]).await;
    assert_eq!(notes.last().unwrap()["state"], "done", "{notes:?}");
    let started = logged_at_least(&engine, "proxy_started", 1).await;
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0]["media"], "m1");
}

#[tokio::test]
async fn a_proxy_made_from_another_file_is_made_again() {
    let dir = project_dir();
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    {
        let mut engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
        let mut agent = engine.client("agent").await;
        agent
            .result(
                "media.import",
                Some(json!({ "paths": [made.path.to_str().unwrap()] })),
            )
            .await;
        drop(agent);
        drop(engine.child.stdin.take());
        assert_eq!(engine.ended().await, 0);
    }
    // A proxy of another file, as when the file was put in the place of another.
    let proxies = dir.path().join("cache").join("proxies");
    std::fs::create_dir_all(&proxies).unwrap();
    let stale = proxies.join("m1-ffffffffffff.mov");
    std::fs::write(&stale, b"not a proxy").unwrap();
    let mut saved_project = saved(dir.path());
    saved_project["media"][0]["proxy"] = json!({
        "path": stale.to_str().unwrap(), "width": 1920, "height": 1080, "codec": "hevc",
        "digest_of_source": "f".repeat(64),
    });
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_string_pretty(&saved_project).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--sound", "null", "--proxy-unasked"]).await;
    let mut agent = engine.client("agent").await;
    let media = until_proxy_set(&mut agent, 0).await;
    let path = media["proxy"]["path"].as_str().unwrap();
    assert_ne!(Path::new(path), stale);
    assert!(Path::new(path).is_file());
    // The one whose place it took is deleted, once the new one is set.
    let deadline = Instant::now() + WAIT;
    while stale.exists() {
        assert!(Instant::now() < deadline, "{} is left", stale.display());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // It is no step to undo: this engine has none.
    let undone = agent.result("history.undo", None).await;
    assert_eq!(undone["done"], Value::Null, "{undone}");
}

#[tokio::test]
async fn a_proxy_is_set_and_taken_back_by_a_transaction_and_its_undo() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut agent = engine.client("agent").await;
    let proxies = dir.path().join("cache").join("proxies");
    std::fs::create_dir_all(&proxies).unwrap();
    let path = Path::new(&written(dir.path()))
        .join("cache")
        .join("proxies")
        .join("m1-000000000000.mov");
    let proxy = json!({
        "path": path.to_str().unwrap(), "width": 960, "height": 540, "codec": "hevc",
        "digest_of_source": "0".repeat(64),
    });
    let mut added = add_media("C:/media/a.mp4");
    added[0]["media"]["id"] = "$m".into();
    added
        .as_array_mut()
        .unwrap()
        .push(json!({ "op": "set_proxy", "media": "$m", "proxy": proxy }));
    let applied = agent.apply(added).await;
    assert_eq!(applied["names"]["$m"], "m1");
    assert_eq!(applied["done"][1]["media"], "m1");
    let got = project(&mut agent).await;
    assert_eq!(got["project"]["media"][0]["proxy"], proxy);
    // Taken away, and back again by the undo.
    agent
        .apply(json!([{ "op": "set_proxy", "media": "m1", "proxy": null }]))
        .await;
    assert_eq!(
        project(&mut agent).await["project"]["media"][0].get("proxy"),
        None
    );
    let undone = agent.result("history.undo", None).await;
    assert_eq!(
        undone["done"],
        json!([{ "op": "set_proxy", "media": "m1", "proxy": proxy }])
    );
    assert_eq!(
        project(&mut agent).await["project"]["media"][0]["proxy"],
        proxy
    );
    // A path that is not where the engine keeps proxies is refused.
    let refused = agent
        .error(
            "transaction.apply",
            Some(
                json!({ "ops": [{ "op": "set_proxy", "media": "m1", "proxy": {
                "path": "m1.mov", "width": 1, "height": 1, "codec": "hevc",
                "digest_of_source": "",
            } }] }),
            ),
        )
        .await;
    assert_eq!(refused["code"], -32001);
    assert_eq!(refused["data"]["reason"], "not_a_proxy_path", "{refused}");
    // A headless engine makes no proxies.
    drop(agent);
    assert_eq!(proxy_files(dir.path()), Vec::<String>::new());
}

#[tokio::test]
async fn a_proxy_elsewhere_is_refused_and_taken_away_when_read_and_never_read_or_deleted() {
    let dir = project_dir();
    let elsewhere = tempfile::tempdir().unwrap();
    let Some(made) = support::media(support::Sample::Uhd) else {
        return;
    };
    // A file elsewhere, of the name of a proxy, damaged as a proxy would be.
    let victim = elsewhere.path().join("m1-0eb91568ee7d.mov");
    std::fs::write(&victim, vec![0_u8; 4096]).unwrap();
    {
        let mut engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
        let mut agent = engine.client("agent").await;
        agent
            .result(
                "media.import",
                Some(json!({ "paths": [made.path.to_str().unwrap()] })),
            )
            .await;
        std::fs::create_dir_all(dir.path().join("cache").join("proxies")).unwrap();
        let inside = Path::new(&written(dir.path()))
            .join("cache")
            .join("proxies");
        let proxy = |path: &Path| {
            json!({
                "path": path.to_str().unwrap(), "width": 1920, "height": 1080, "codec": "hevc",
                "digest_of_source": "0".repeat(64),
            })
        };
        let through = inside
            .join("..")
            .join("..")
            .join("..")
            .join(elsewhere.path().file_name().unwrap())
            .join("m1-0eb91568ee7d.mov");
        for path in [
            victim.clone(),
            through,
            inside.join("notes.txt"),
            inside.join("m1.mov"),
        ] {
            let refused = agent
                .error(
                    "transaction.apply",
                    Some(json!({ "ops": [
                        { "op": "set_proxy", "media": "m1", "proxy": proxy(&path) },
                    ] })),
                )
                .await;
            assert_eq!(refused["data"]["reason"], "not_a_proxy_path", "{refused}");
            assert_eq!(refused["data"]["path"], path.to_str().unwrap());
        }
        let mut added = add_media("C:/media/b.mp4");
        added[0]["media"]["proxy"] = proxy(&victim);
        let refused = agent
            .error("transaction.apply", Some(json!({ "ops": added })))
            .await;
        assert_eq!(refused["data"]["reason"], "not_a_proxy_path", "{refused}");
        // Taking a proxy away is always taken.
        agent
            .apply(json!([{ "op": "set_proxy", "media": "m1", "proxy": null }]))
            .await;
        drop(agent);
        drop(engine.child.stdin.take());
        assert_eq!(engine.ended().await, 0);
    }
    // A project written elsewhere names it as the proxy of its media.
    let mut saved_project = saved(dir.path());
    saved_project["media"][0]["proxy"] = json!({
        "path": victim.to_str().unwrap(), "width": 1920, "height": 1080, "codec": "hevc",
        "digest_of_source": saved_project["media"][0]["identity"]["digest"],
    });
    std::fs::write(
        dir.path().join("project.json"),
        serde_json::to_string_pretty(&saved_project).unwrap(),
    )
    .unwrap();
    let engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
    let mut agent = engine.client("agent").await;
    // Read without it: the transport reads the media itself, and nothing is deleted.
    assert_eq!(
        project(&mut agent).await["project"]["media"][0].get("proxy"),
        None
    );
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    assert_eq!(loaded["source"], "original", "{loaded}");
    agent
        .source_result("transport.seek", Some(json!({ "frame": 90 })))
        .await;
    agent.until_state("90", |state| state["shown"] == 90).await;
    let dropped = logged_at_least(&engine, "proxy_dropped", 1).await;
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert!(victim.exists(), "the file elsewhere is never deleted");
}

/// The time from each seek of a scrub to the first state that is told of its frame, and that
/// state; a seek every 1/30 s at most, as a page sends them.
async fn scrub(client: &mut Client, frames: &[i64]) -> Vec<(Duration, Value)> {
    let mut times = Vec::new();
    for &frame in frames {
        client.take_notifications();
        let sent = Instant::now();
        client
            .source_result(
                "transport.seek",
                Some(json!({ "frame": frame, "scrubbing": true })),
            )
            .await;
        let (state, at) = client
            .until_state("sought", |state| state["frame"] == frame)
            .await;
        times.push((at.duration_since(sent), state));
        let next = sent + Duration::from_millis(33);
        tokio::time::sleep_until(next.into()).await;
    }
    times
}

/// The median and the most of some times.
fn median_and_most(times: &[Duration]) -> (Duration, Duration) {
    let mut sorted = times.to_vec();
    sorted.sort();
    (sorted[sorted.len() / 2], *sorted.last().unwrap())
}

/// What the engine logged of `event`, once it has logged `count` of them or [`WAIT`] has
/// passed, each line read as JSON. The log is written by a thread of the engine's own, to its
/// stderr, which a task of the test reads: a line logged before a notification was sent may come
/// after it, so that a test that reads the log once, as soon as the notification comes, may not
/// find the line yet (as when the machine is busy).
async fn logged_at_least(engine: &Engine, event: &str, count: usize) -> Vec<Value> {
    let deadline = Instant::now() + WAIT;
    loop {
        let lines = logged(engine, event);
        if lines.len() >= count || Instant::now() >= deadline {
            return lines;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// What the engine logged of `event` so far, each line read as JSON.
fn logged(engine: &Engine, event: &str) -> Vec<Value> {
    let wanted = format!(r#""event":"{event}""#);
    engine
        .stderr()
        .lines()
        .filter(|line| line.contains(&wanted))
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn the_transport_reads_the_proxy_scrubs_exactly_and_falls_back_to_the_media() {
    let dir = project_dir();
    // Exercise the software-decoded proxy used on runners without NVIDIA hardware, even
    // when this computer can make and decode a HEVC proxy on the card.
    let Some((engine, mut agent)) = proxy_engine(
        dir.path(),
        &[support::Sample::Uhd, support::Sample::Fhd],
        &["--proxy-encoder", "prores"],
    )
    .await
    else {
        return;
    };
    agent.proxies_of(&["m1", "m2"]).await;
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    assert_eq!(
        (&loaded["source"], &loaded["proxies"], &loaded["last"]),
        (&json!("proxy"), &json!(true), &json!(179)),
        "{loaded}"
    );
    // Scrubbing shows the frame itself at once: every frame of the proxy is a key frame.
    let frames = numbers(5, 30, 180);
    let times = scrub(&mut agent, &frames).await;
    for (_, state) in &times {
        assert_eq!(state["exact"], true, "{state}");
        assert_eq!(state["shown"], state["frame"], "{state}");
    }
    let (median, most) = median_and_most(&times.iter().map(|(time, _)| *time).collect::<Vec<_>>());
    eprintln!(
        "scrubbing the proxy of 4K: the frame itself after {median:?} (median), {most:?} at most"
    );
    assert!(median < Duration::from_millis(100), "{median:?}");
    // Backward from the end, every frame (or nearly) is shown, at 60 a second.
    agent
        .source_result("transport.seek", Some(json!({ "frame": 179 })))
        .await;
    agent
        .until_state("179", |state| state["shown"] == 179)
        .await;
    agent
        .source_result("transport.play", Some(json!({ "speed": -1 })))
        .await;
    let (stopped, _) = agent
        .until_state("at frame 0", |state| {
            state["playing"] == false && state["frame"] == 0
        })
        .await;
    assert_eq!(stopped["shown"], 0);
    let deadline = Instant::now() + WAIT;
    while logged(&engine, "transport_played").is_empty() {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let played = logged(&engine, "transport_played").pop().unwrap();
    let presented = played["presented"].as_f64().unwrap();
    let seconds = played["seconds"].as_f64().unwrap();
    eprintln!(
        "backward at -1 on the proxy of 4K: {presented} frames in {seconds:.2} s, {:.1} a second",
        presented / seconds
    );
    // As fast as a Mac or a PC of its own plays it; a Mac that is a virtual machine has its
    // processors taken by the host, and plays fewer.
    if !clavilux_media::virtual_machine() {
        assert!(presented >= 0.75 * 179.0, "{played}");
    }
    // Proxies turned off: the media itself, at once while it does not play; and on again.
    agent
        .source_result("transport.proxies", Some(json!({ "on": false })))
        .await;
    let (off, _) = agent
        .until_state("off", |state| state["source"] == "original")
        .await;
    assert_eq!((&off["proxies"], &off["shown"]), (&json!(false), &json!(0)));
    agent
        .source_result(
            "transport.seek",
            Some(json!({ "frame": 61, "scrubbing": true })),
        )
        .await;
    let (sought, _) = agent.until_state("61", |state| state["frame"] == 61).await;
    // A key frame of the media stands in for it (one every 120 frames).
    assert_eq!(
        (&sought["exact"], &sought["shown"]),
        (&json!(false), &json!(0)),
        "{sought}"
    );
    agent
        .until_state("61 itself", |state| state["shown"] == 61)
        .await;
    agent
        .source_result("transport.proxies", Some(json!({ "on": true })))
        .await;
    agent
        .until_state("on", |state| {
            state["source"] == "proxy" && state["proxies"] == true
        })
        .await;
    // A proxy whose file is gone: the media itself is read, and the proxy is made again.
    agent
        .source_result("transport.load", Some(json!({ "media": "m2" })))
        .await;
    let got = project(&mut agent).await;
    let proxy = got["project"]["media"][0]["proxy"]["path"]
        .as_str()
        .unwrap()
        .to_owned();
    std::fs::remove_file(&proxy).unwrap();
    agent.take_notifications();
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    assert_eq!(loaded["source"], "original", "{loaded}");
    let notes = agent.proxies_of(&["m1"]).await;
    assert_eq!(notes.last().unwrap()["state"], "done", "{notes:?}");
    // Made again while the media is loaded, it is read at once.
    agent
        .until_state("the proxy again", |state| state["source"] == "proxy")
        .await;
    assert!(Path::new(&proxy).is_file());
    agent
        .source_result(
            "transport.seek",
            Some(json!({ "frame": 97, "scrubbing": true })),
        )
        .await;
    let (sought, _) = agent.until_state("97", |state| state["frame"] == 97).await;
    assert_eq!(
        (&sought["exact"], &sought["shown"]),
        (&json!(true), &json!(97))
    );
    assert_ne!(
        logged_at_least(&engine, "transport_proxy_failed", 1).await,
        Vec::<Value>::new()
    );
}

#[tokio::test]
async fn a_proxy_damaged_inside_is_let_go_for_the_media_and_made_again() {
    let dir = project_dir();
    let Some((engine, mut agent)) = proxy_engine(
        dir.path(),
        &[support::Sample::Uhd],
        &["--proxy-readrate", "1"],
    )
    .await
    else {
        return;
    };
    agent.proxies_of(&["m1"]).await;
    let got = project(&mut agent).await;
    let path = got["project"]["media"][0]["proxy"]["path"]
        .as_str()
        .unwrap()
        .to_owned();
    // Its middle third zeroed: it opens, and the frames there cannot be decoded.
    let mut bytes = std::fs::read(&path).unwrap();
    let third = bytes.len() / 3;
    bytes[third..2 * third].fill(0);
    std::fs::write(&path, &bytes).unwrap();
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    assert_eq!(loaded["source"], "proxy", "{loaded}");
    agent.take_notifications();
    agent
        .source_result("transport.seek", Some(json!({ "frame": 90 })))
        .await;
    // The media itself shows the frame, and the proxy is made again (slowly: as the media plays).
    let (sought, _) = agent
        .until_state("90 of the media", |state| {
            state["shown"] == 90 && state["source"] == "original"
        })
        .await;
    assert_eq!(sought["exact"], true, "{sought}");
    // Changes of the project meanwhile do not have it read again.
    for name in ["a", "b", "c", "d", "e"] {
        agent
            .apply(json!([{ "op": "add_timeline", "timeline": {
                "id": "", "name": name, "rate": { "num": 25, "den": 1 }, "width": 1920, "height": 1080, "sample_rate": 48000, "tracks": [],
            } }]))
            .await;
    }
    let notes = agent.proxies_of(&["m1"]).await;
    assert_eq!(notes.last().unwrap()["state"], "done", "{notes:?}");
    agent
        .until_state("the proxy again", |state| state["source"] == "proxy")
        .await;
    let failures = logged_at_least(&engine, "transport_proxy_failed", 1).await;
    assert_eq!(failures[0]["reason"], "decode");
    let opened = logged_at_least(&engine, "transport_source", 2).await;
    // Once what came before has been written: no more of either.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let failures = logged(&engine, "transport_proxy_failed");
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(
        logged(&engine, "transport_source"),
        opened,
        "to the media, and back"
    );
    assert_eq!(opened.len(), 2, "to the media, and back: {opened:?}");
    // The new one is whole.
    agent
        .source_result(
            "transport.seek",
            Some(json!({ "frame": 100, "scrubbing": true })),
        )
        .await;
    let (sought, _) = agent
        .until_state("100", |state| state["frame"] == 100)
        .await;
    assert_eq!(
        (&sought["exact"], &sought["shown"]),
        (&json!(true), &json!(100))
    );
}

#[tokio::test]
async fn an_ffmpeg_that_writes_no_frame_is_stopped() {
    let dir = project_dir();
    let Some((_engine, mut agent)) = proxy_engine(
        dir.path(),
        &[support::Sample::Uhd],
        &[
            "--proxy-readrate",
            "0.001",
            "--proxy-watchdog",
            "2",
            "--proxy-encoder",
            "prores",
        ],
    )
    .await
    else {
        return;
    };
    let started = Instant::now();
    let notes = agent.proxies_of(&["m1"]).await;
    let failed = notes.last().unwrap();
    assert_eq!(failed["state"], "failed", "{notes:?}");
    assert!(
        failed["message"]
            .as_str()
            .unwrap()
            .contains("wrote no frame for 2 s"),
        "{failed}"
    );
    assert!(started.elapsed() < Duration::from_secs(20));
    // Not taken for a failure of the file: nothing is remembered, and no .part is left.
    assert_eq!(proxy_files(dir.path()), Vec::<String>::new());
}

#[tokio::test]
async fn a_proxy_that_could_not_be_made_is_not_tried_again_until_asked() {
    let dir = project_dir();
    let Some(made) = support::media(support::Sample::Fhd) else {
        return;
    };
    let path = made.path.to_str().unwrap();
    let digest = {
        let mut engine = engine(dir.path(), &["--no-proxies", "--sound", "null"]).await;
        let mut agent = engine.client("agent").await;
        agent
            .result("media.import", Some(json!({ "paths": [path, path] })))
            .await;
        let got = project(&mut agent).await;
        drop(agent);
        drop(engine.child.stdin.take());
        assert_eq!(engine.ended().await, 0);
        got["project"]["media"][0]["identity"]["digest"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // Remembered as a failure, beside a file that no media names.
    let proxies = dir.path().join("cache").join("proxies");
    std::fs::create_dir_all(&proxies).unwrap();
    std::fs::write(
        proxies.join("failed.json"),
        serde_json::to_string(&json!({ digest.clone(): "no encoder made it" })).unwrap(),
    )
    .unwrap();
    std::fs::write(proxies.join("m7-0123456789ab.mov"), b"of media long gone").unwrap();
    let mut args = vec!["--sound", "null", "--proxy-unasked"];
    let ffmpeg = build_ffmpeg();
    if let Some(ffmpeg) = &ffmpeg {
        args.extend(["--proxy-ffmpeg", ffmpeg.as_str()]);
    }
    let engine = engine(dir.path(), &args).await;
    let deadline = Instant::now() + WAIT;
    while logged(&engine, "proxy_skipped").len() < 2 {
        assert!(Instant::now() < deadline, "{}", engine.stderr());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // The file that no media names is deleted; what failed is kept.
    assert_eq!(proxy_files(dir.path()), ["failed.json"]);
    let mut agent = engine.client("agent").await;
    let got = project(&mut agent).await;
    assert_eq!(got["project"]["media"][0].get("proxy"), None);
    // Connecting replays the saved failures. They precede both explicit attempts.
    let saved = agent.proxies_of(&["m1", "m2"]).await;
    for id in ["m1", "m2"] {
        let note = saved.iter().find(|note| note["media"] == id).unwrap();
        assert_eq!(note["state"], "failed", "{note}");
        assert_eq!(note["reason"], "failed_before", "{note}");
    }
    // Asked for, it is made; the other media of the same file is given the same proxy.
    agent
        .result("media.make_proxy", Some(json!({ "media": "m1" })))
        .await;
    let first = agent.proxies_of(&["m1"]).await;
    assert_eq!(first.last().unwrap()["state"], "done", "{first:?}");
    agent
        .result("media.make_proxy", Some(json!({ "media": "m2" })))
        .await;
    let notes = agent.proxies_of(&["m2"]).await;
    assert_eq!(notes.last().unwrap()["state"], "done", "{notes:?}");
    let got = project(&mut agent).await;
    let media = &got["project"]["media"];
    assert_eq!(media[0]["proxy"], media[1]["proxy"], "{media}");
    let failed = std::fs::read_to_string(proxies.join("failed.json")).unwrap();
    assert!(!failed.contains(&digest), "{failed}");
    let error = agent
        .error("media.make_proxy", Some(json!({ "media": "m9" })))
        .await;
    assert_eq!(error["data"]["reason"], "missing");
    let mut files = proxy_files(dir.path());
    files.sort();
    assert_eq!(files.len(), 2, "one proxy for the two: {files:?}");
}

/// A process that a test watches, by its number, on macOS: whether one of that number is there,
/// which is enough for the few seconds that a test waits.
#[cfg(target_os = "macos")]
mod process {
    use rustix::process::{test_kill_process, Pid};

    pub struct Process(Pid);

    impl Process {
        pub fn open(pid: u32) -> Option<Self> {
            let pid = Pid::from_raw(i32::try_from(pid).ok()?)?;
            test_kill_process(pid).ok()?;
            Some(Self(pid))
        }

        pub fn running(&self) -> bool {
            test_kill_process(self.0).is_ok()
        }
    }
}

/// What tells why a process of an engine was not made to end with it: a job of the system on
/// Windows, the reaper of the engine on macOS.
#[cfg(any(windows, target_os = "macos"))]
const ENDED_WITH_ENGINE: &str = if cfg!(windows) {
    "proxy_job_object"
} else {
    "reaper_failed"
};

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn the_ffmpeg_of_an_engine_that_is_killed_ends_with_it() {
    #[cfg(windows)]
    use parent::Process;
    #[cfg(target_os = "macos")]
    use process::Process;

    let dir = project_dir();
    let Some((mut engine, mut agent)) = proxy_engine(
        dir.path(),
        &[support::Sample::Uhd],
        &["--proxy-readrate", "0.5"],
    )
    .await
    else {
        return;
    };
    // The ffmpeg that makes the proxy, once it has made a frame. Others may have been started
    // before it and have failed at once: those of NVENC, where there is no card of NVIDIA (as on
    // the CI), whose pids are logged first.
    agent
        .proxies_until(|notes| {
            notes
                .iter()
                .any(|note| note["state"] == "running" && note["progress"].as_f64() > Some(0.0))
        })
        .await;
    let deadline = Instant::now() + WAIT;
    let (pid, process) = loop {
        if let Some(started) = logged(&engine, "proxy_encoding").pop() {
            let pid = u32::try_from(started["pid"].as_u64().unwrap()).unwrap();
            if let Some(process) = Process::open(pid) {
                if process.running() {
                    break (pid, process);
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "no ffmpeg runs: {}",
            engine.stderr()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    // Killed, as by the task manager or the Activity Monitor: it has no time to stop its ffmpeg.
    engine.child.start_kill().unwrap();
    let _ = engine.child.wait().await;
    let deadline = Instant::now() + Duration::from_secs(5);
    while process.running() {
        assert!(
            Instant::now() < deadline,
            "ffmpeg {pid} goes on: {:?}",
            logged(&engine, ENDED_WITH_ENGINE)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn proxies_turned_off_while_playing_take_effect_at_the_next_seek() {
    let dir = project_dir();
    let Some((_engine, mut agent)) = proxy_engine(dir.path(), &[support::Sample::Uhd], &[]).await
    else {
        return;
    };
    agent.proxies_of(&["m1"]).await;
    agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    agent
        .source_result("transport.play", Some(json!({ "speed": 1 })))
        .await;
    agent
        .until_state("playing", |state| state["playing"] == true)
        .await;
    agent
        .source_result("transport.proxies", Some(json!({ "on": false })))
        .await;
    let (told, _) = agent
        .until_state("told", |state| state["proxies"] == false)
        .await;
    assert_eq!(
        (&told["playing"], &told["source"]),
        (&json!(true), &json!("proxy"))
    );
    agent
        .source_result("transport.seek", Some(json!({ "frame": 30 })))
        .await;
    // Told once it plays on from there, from the media itself: never paused meanwhile.
    let (sought, _) = agent
        .until_state("the media", |state| state["source"] == "original")
        .await;
    assert_eq!(sought["playing"], true, "{sought}");
    agent
        .until_state("on from 30", |state| {
            state["playing"] == true && state["frame"].as_i64().unwrap() > 35
        })
        .await;
    agent.source_result("transport.pause", None).await;
    agent
        .source_result("transport.proxies", Some(json!({ "on": true })))
        .await;
    let (on, _) = agent
        .until_state("the proxy", |state| state["source"] == "proxy")
        .await;
    assert_eq!(on["playing"], false);
}

/// The memory that a process holds (its working set on Windows, its resident set elsewhere), in
/// MiB, as the system tells it; none where it cannot be read.
fn memory_of(pid: u32) -> Option<f64> {
    if cfg!(windows) {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        // "clavilux-engine.exe","1234","Console","1","123,456 K"
        let field = text.trim().rsplit("\",\"").next()?;
        let kib: f64 = field
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .ok()?;
        Some(kib / 1024.0)
    } else {
        let output = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        let kib: f64 = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .ok()?;
        Some(kib / 1024.0)
    }
}

/// How long the proxy of the 4K file takes to make, how fast a frame sought while scrubbing it is
/// shown, how fast it plays backward, and how much memory the engine holds meanwhile: run with
/// `--ignored --nocapture`. `CLAVILUX_MEASURE_FILE` names another file to measure in its place
/// (one of 4K HEVC from a camera, for the time a proxy takes).
#[tokio::test]
#[ignore = "a measurement, not a test"]
#[allow(clippy::too_many_lines)]
async fn measure_proxies() {
    let file = match std::env::var("CLAVILUX_MEASURE_FILE") {
        Ok(file) => std::path::PathBuf::from(file),
        Err(_) => match support::media(support::Sample::Uhd) {
            Some(made) => made.path,
            None => return,
        },
    };
    let dir = project_dir();
    let ffmpeg = build_ffmpeg().expect("the ffmpeg of the build");
    // No desktop tells this engine of the user: its proxy is made unasked all the same.
    let engine = engine(
        dir.path(),
        &["--mute", "--proxy-unasked", "--proxy-ffmpeg", &ffmpeg],
    )
    .await;
    let mut agent = engine.client("agent").await;
    let started = Instant::now();
    agent
        .result(
            "media.import",
            Some(json!({ "paths": [file.to_str().unwrap()] })),
        )
        .await;
    let mut most_memory: f64 = 0.0;
    let notes = agent.proxies_of(&["m1"]).await;
    eprintln!(
        "{}: the proxy, {:?} after the import; {:?}",
        file.display(),
        started.elapsed(),
        notes.last()
    );
    for made in logged(&engine, "proxy_made") {
        eprintln!("{made}");
    }
    let loaded = agent
        .source_result("transport.load", Some(json!({ "media": "m1" })))
        .await;
    eprintln!("{loaded}");
    let last = loaded["last"].as_i64().unwrap();
    most_memory = most_memory.max(memory_of(engine.pid).unwrap_or(0.0));
    for (source, on) in [("proxy", true), ("original", false)] {
        agent
            .source_result("transport.proxies", Some(json!({ "on": on })))
            .await;
        agent
            .until_state(source, |state| state["source"] == source)
            .await;
        // Scrubbing: a seek every 1/30 s.
        let frames = numbers(9, 60, last + 1);
        let times = scrub(&mut agent, &frames).await;
        let exact = times
            .iter()
            .filter(|(_, state)| state["exact"] == true)
            .count();
        let (median, most) =
            median_and_most(&times.iter().map(|(time, _)| *time).collect::<Vec<_>>());
        most_memory = most_memory.max(memory_of(engine.pid).unwrap_or(0.0));
        eprintln!(
            "{source}: scrubbing, the first state of each seek after {median:?} (median), \
             {most:?} at most; {exact} of {} exact at once",
            times.len()
        );
        // Backward at -1 for 3 s, from the end.
        agent
            .source_result("transport.seek", Some(json!({ "frame": last })))
            .await;
        agent
            .until_state("the end", |state| state["shown"] == last)
            .await;
        agent
            .source_result("transport.play", Some(json!({ "speed": -1 })))
            .await;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(250)).await;
            most_memory = most_memory.max(memory_of(engine.pid).unwrap_or(0.0));
        }
        agent.source_result("transport.pause", None).await;
        agent
            .until_state("paused", |state| state["playing"] == false)
            .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Some(played) = logged(&engine, "transport_played").pop() {
            let presented = played["presented"].as_f64().unwrap_or(0.0);
            let seconds = played["seconds"].as_f64().unwrap_or(1.0);
            eprintln!(
                "{source}: backward at -1, {presented} frames in {seconds:.2} s: {:.1} a second",
                presented / seconds
            );
        }
        // Forward at 1, for 3 s, from the start.
        agent
            .source_result("transport.seek", Some(json!({ "frame": 0 })))
            .await;
        agent
            .source_result("transport.play", Some(json!({ "speed": 1 })))
            .await;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(250)).await;
            most_memory = most_memory.max(memory_of(engine.pid).unwrap_or(0.0));
        }
        agent.source_result("transport.pause", None).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Some(played) = logged(&engine, "transport_played").pop() {
            eprintln!("{source}: forward at 1: {played}");
        }
        eprintln!(
            "{source}: the engine held at most {most_memory:.0} MiB so far (its working set)"
        );
    }
    eprintln!(
        "the engine held at most {most_memory:.0} MiB (its working set), and {:.0} MiB at the end",
        memory_of(engine.pid).unwrap_or(0.0)
    );
}

#[tokio::test]
async fn the_viewer_allows_hdr_unless_told_otherwise_and_checks_its_params() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let mut agent = engine.client("agent").await;
    let error = agent.error("view.display", Some(json!({}))).await;
    assert_eq!(error["code"], -32600, "{error}");
    let mut desktop = engine.client("desktop").await;
    assert_eq!(
        desktop.result("view.display", Some(json!({}))).await,
        json!({ "hdr": true, "source": null, "timeline": null })
    );
    assert_eq!(
        desktop
            .result("view.display", Some(json!({ "hdr": false })))
            .await,
        json!({ "hdr": false, "source": null, "timeline": null })
    );
    assert_eq!(
        desktop.result("view.display", Some(json!({}))).await["hdr"],
        false
    );
    for params in [
        None,
        Some(json!({ "hdr": 1 })),
        Some(json!({ "monitor": "source" })),
    ] {
        let error = desktop.error("view.display", params.clone()).await;
        assert_eq!(error["code"], -32602, "{params:?}: {error}");
    }
    let other = project_dir();
    let headless = self::engine(other.path(), &["--headless"]).await;
    let mut desktop = headless.client("desktop").await;
    let error = desktop.error("view.display", Some(json!({}))).await;
    assert_eq!(error["code"], -32601, "{error}");
}

#[tokio::test]
async fn the_viewer_keeps_what_the_desktop_tells_of_its_screen_and_checks_it() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let mut agent = engine.client("agent").await;
    let error = agent.error("view.screen", Some(json!({}))).await;
    assert_eq!(error["code"], -32600, "{error}");
    let mut desktop = engine.client("desktop").await;
    // Nothing is told until the desktop tells it.
    assert_eq!(
        desktop.result("view.screen", Some(json!({}))).await,
        json!({ "edr": null })
    );
    let edr = json!({ "current": 3.2, "potential": 16.0, "reference": 0.0 });
    assert_eq!(
        desktop
            .result("view.screen", Some(json!({ "edr": edr })))
            .await,
        json!({ "edr": edr })
    );
    assert_eq!(
        desktop.result("view.screen", Some(json!({}))).await,
        json!({ "edr": edr })
    );
    // A window on no screen.
    assert_eq!(
        desktop
            .result("view.screen", Some(json!({ "edr": null })))
            .await,
        json!({ "edr": null })
    );
    for params in [
        None,
        Some(json!({ "edr": 1 })),
        Some(json!({ "edr": { "current": 1.0, "potential": 1.0 } })),
        Some(json!({ "edr": { "current": -1.0, "potential": 1.0, "reference": 0.0 } })),
        Some(json!({ "edr": { "current": 1.0, "potential": 1e9, "reference": 0.0 } })),
        Some(json!({ "edr": { "current": 1.0, "potential": 1.0, "reference": 0.0, "nits": 500 } })),
        Some(json!({ "monitor": "source" })),
    ] {
        let error = desktop.error("view.screen", params.clone()).await;
        assert_eq!(error["code"], -32602, "{params:?}: {error}");
    }
    // What is refused changes nothing.
    assert_eq!(
        desktop.result("view.screen", Some(json!({}))).await,
        json!({ "edr": null })
    );
    let other = project_dir();
    let headless = self::engine(other.path(), &["--headless"]).await;
    let mut desktop = headless.client("desktop").await;
    let error = desktop.error("view.screen", Some(json!({}))).await;
    assert_eq!(error["code"], -32601, "{error}");
}

/// Ask `view.display` until what it says of `monitor` is as `wanted` says.
#[cfg(any(windows, target_os = "macos"))]
async fn until_display(
    desktop: &mut Client,
    monitor: &str,
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + WAIT;
    loop {
        let display = desktop.result("view.display", Some(json!({}))).await;
        if wanted(&display[monitor]) {
            return display;
        }
        assert!(Instant::now() < deadline, "{monitor}: {display}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(windows)]
#[tokio::test]
async fn view_display_says_what_each_view_shows_and_keeps_it_to_sdr() {
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let parent = parent::Parent::open();
    let mut desktop = engine.client("desktop").await;
    let attach = |monitor: &str, x| json!({"monitor":monitor, "parent":parent.hwnd.to_string(), "x":x, "y":0, "width":64, "height":36});
    desktop
        .result("view.attach", Some(attach("timeline", 0)))
        .await;
    let display = until_display(&mut desktop, "timeline", |shown| !shown.is_null()).await;
    assert_eq!(display["source"], Value::Null);
    let timeline = &display["timeline"];
    // HDR is shown where the monitor has it on, as it is allowed.
    assert_eq!(timeline["hdr_shown"], timeline["hdr_on"], "{display}");
    eprintln!("the monitor of the test says: {timeline}");
    desktop
        .result("view.display", Some(json!({ "hdr": false })))
        .await;
    until_display(&mut desktop, "timeline", |shown| {
        shown["hdr_shown"] == false
    })
    .await;
    // A view attached while HDR is not allowed is not allowed it either.
    desktop
        .result("view.attach", Some(attach("source", 100)))
        .await;
    let display = until_display(&mut desktop, "source", |shown| !shown.is_null()).await;
    assert_eq!(display["source"]["hdr_shown"], false, "{display}");
    assert_eq!(display["hdr"], false);
}

/// On macOS the view takes its monitor from what the desktop tells of the screen of its window
/// (`view.screen`), told before it is attached or after: a screen of EDR has HDR, its white of SDR
/// at 100 nits and its peak as many times that as its headroom. An SDR picture is shown in SDR.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn on_macos_a_view_takes_its_monitor_from_what_the_desktop_tells_of_the_screen() {
    if clavilux_compose::gpu_for_tests().is_none() {
        return;
    }
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let mut desktop = engine.client("desktop").await;
    let edr = json!({ "current": 4.0, "potential": 16.0, "reference": 0.0 });
    desktop
        .result("view.screen", Some(json!({ "edr": edr })))
        .await;
    // The parent is a handle of the desktop's process, which the engine only checks.
    let attach = json!({"monitor": "timeline", "parent": "105553116270592", "x": 0, "y": 0, "width": 64, "height": 36});
    let attached = desktop.call("view.attach", Some(attach)).await;
    if let Some(error) = attached.get("error") {
        assert!(
            error["data"]["reason"] == "window"
                && std::env::var("CLAVILUX_REQUIRE_WINDOW_SERVER").as_deref() != Ok("1"),
            "{error}"
        );
        eprintln!("skipped: no context of Core Animation: {error}");
        return;
    }
    let display = until_display(&mut desktop, "timeline", |shown| !shown.is_null()).await;
    assert_eq!(
        display["timeline"],
        json!({ "hdr_on": true, "hdr_shown": false, "peak_nits": 400.0, "sdr_white_nits": 100.0 }),
        "{display}"
    );
    // A screen of SDR, told after: followed at once.
    let sdr = json!({ "current": 1.0, "potential": 1.0, "reference": 0.0 });
    desktop
        .result("view.screen", Some(json!({ "edr": sdr })))
        .await;
    until_display(&mut desktop, "timeline", |shown| {
        shown["hdr_on"] == false && shown["peak_nits"] == 100.0
    })
    .await;
}

/// As `view_display_says_what_each_view_shows_and_keeps_it_to_sdr`, on macOS, where a screen of
/// EDR shows only HDR pictures in HDR: the frames of an HDR timeline are shown in HDR while HDR is
/// allowed, in SDR once it is not, and in HDR again once it is; a view attached while it is not is
/// not allowed it either, though the media that it is given is HDR.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn on_macos_view_display_keeps_the_frames_of_an_hdr_timeline_to_sdr_while_hdr_is_not_allowed()
{
    if clavilux_compose::gpu_for_tests().is_none() {
        return;
    }
    let Some(pq) = support::media(support::Sample::Pq) else {
        return;
    };
    let dir = project_dir();
    let engine = engine(dir.path(), &[]).await;
    let mut desktop = engine.client("desktop").await;
    let imported = desktop
        .result(
            "media.import",
            Some(json!({ "paths": [pq.path.to_str().unwrap()] })),
        )
        .await;
    let media = imported["added"][0].clone();
    let edr = json!({ "current": 4.0, "potential": 16.0, "reference": 0.0 });
    desktop
        .result("view.screen", Some(json!({ "edr": edr })))
        .await;
    // Frames put out in PQ: the preset does not choose the output, which is sent with it.
    desktop
        .apply(json!([{"op": "set_color_settings",
            "settings": {"science": "yrgb_managed", "preset": "hdr_rec2020",
                "output": "Rec.2100 ST2084"}}]))
        .await;
    let mut color = clip("$clip", "unused", 0, 30);
    color["source"] = json!({"kind": "color", "color": "#dc5028ff"});
    let made = desktop
        .apply(json!([{"op": "add_timeline", "timeline": {
            "id": "$timeline", "name": "HDR", "width": 64, "height": 36,
            "rate": {"num": 25, "den": 1}, "sample_rate": 48000,
            "tracks": [{"id": "$track", "name": "Picture", "kind": "video", "enabled": true,
                "locked": false, "clips": [color], "transitions": []}]
        }}]))
        .await;
    let attach = |monitor: &str, x: i64| json!({"monitor": monitor, "parent": MAC_PARENT, "x": x, "y": 0, "width": 64, "height": 36});
    if attach_view(&mut desktop, attach("timeline", 0))
        .await
        .is_none()
    {
        return;
    }
    desktop
        .result(
            "transport.load",
            Some(json!({"monitor": "timeline", "timeline": made["names"]["$timeline"]})),
        )
        .await;
    until_display(&mut desktop, "timeline", |shown| {
        shown["hdr_on"] == true && shown["hdr_shown"] == true
    })
    .await;
    desktop
        .result("view.display", Some(json!({ "hdr": false })))
        .await;
    until_display(&mut desktop, "timeline", |shown| {
        shown["hdr_on"] == true && shown["hdr_shown"] == false
    })
    .await;
    // A view attached while HDR is not allowed is not allowed it either, though its media is HDR
    // (PQ). `transport.load` is answered once frame 0 is handed to the view, whose content is set
    // before; the frame is drawn after. Each `view.display` gives every view what is allowed, so
    // it is asked once the frame is drawn: `view.viewport` prepares a navigation only on a
    // picture that the view presented, and allows nothing.
    if attach_view(&mut desktop, attach("source", 100))
        .await
        .is_none()
    {
        return;
    }
    desktop
        .result(
            "transport.load",
            Some(json!({"monitor": "source", "media": media})),
        )
        .await;
    let deadline = Instant::now() + WAIT;
    loop {
        let prepared = desktop
            .call(
                "view.viewport",
                Some(json!({"monitor": "source", "operation": "prepare"})),
            )
            .await;
        if prepared.get("result").is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "no frame drawn: {prepared}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let display = desktop.result("view.display", Some(json!({}))).await;
    assert_eq!(display["source"]["hdr_shown"], false, "{display}");
    assert_eq!(display["hdr"], false);
    desktop
        .result("view.display", Some(json!({ "hdr": true })))
        .await;
    until_display(&mut desktop, "timeline", |shown| shown["hdr_shown"] == true).await;
    until_display(&mut desktop, "source", |shown| shown["hdr_shown"] == true).await;
}

#[path = "rpc/fx_processors.rs"]
mod fx_processors;

#[tokio::test]
async fn history_steps_bound_to_a_revision_never_undo_or_redo_another_clients_change() {
    let dir = project_dir();
    let engine = engine(dir.path(), &["--headless"]).await;
    let mut desktop = engine.client("desktop").await;
    let mut agent = engine.client("agent").await;
    desktop.apply(add_media("own.mp4")).await;
    agent.apply(add_media("other.mp4")).await;
    let refused = desktop
        .error("history.undo", Some(json!({"revision": 1})))
        .await;
    assert_eq!(refused["code"], -32001);
    assert_eq!(
        refused["data"],
        json!({"reason": "stale_revision", "expected": 1, "actual": 2})
    );
    let unchanged = project(&mut desktop).await;
    assert_eq!(unchanged["revision"], 2);
    assert_eq!(unchanged["project"]["media"].as_array().unwrap().len(), 2);
    let undone = agent
        .result("history.undo", Some(json!({"revision": 2})))
        .await;
    assert_eq!(undone["revision"], 3);
    assert_eq!(undone["done"], json!([{"op": "remove_media", "id": "m2"}]));
    let refused = desktop
        .error("history.redo", Some(json!({"revision": 2})))
        .await;
    assert_eq!(
        refused["data"],
        json!({"reason": "stale_revision", "expected": 2, "actual": 3})
    );
    assert_eq!(project(&mut desktop).await["revision"], 3);
    let redone = agent
        .result("history.redo", Some(json!({"revision": 3})))
        .await;
    assert_eq!(redone["revision"], 4);
    assert_eq!(
        project(&mut desktop).await["project"]["media"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
