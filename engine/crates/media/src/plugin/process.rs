//! A plugin as it runs: its processes, started when they are first needed, watched, ended when
//! they do not answer, and started again after a wait that grows.
//!
//! # A process
//!
//! A plugin is a program of its own folder, started there by its full path, with no window. It
//! reads requests on its stdin and writes answers on its stdout ([`super::client`]); what it
//! writes on stderr is read by a thread of its own, so that it never waits to write it, and is
//! logged a line at a time, up to [`SAID_MOST`] bytes of each process. It is greeted first, and
//! what it answers is checked against its manifest ([`Hello::check`]): a plugin that greets
//! wrongly is not started again, since it would greet the same.
//!
//! Every request has a time that it may take ([`Timeouts`]). A process that does not answer
//! within it is ended at once: whether it is slow or stuck cannot be told from here, and a
//! frame that takes that long is of no use to who waits for it. So no call ever waits longer
//! than the time of its request (and that of the greeting, where it is the one to start the
//! process).
//!
//! # Its processes
//!
//! A plugin runs as one process that answers several requests at once, or, where it says that
//! it answers one at a time, as a few processes ([`Launch::pool`], and no more than it says may
//! run), each with the clips that were opened in it. A process that ended (it crashed, or was
//! ended here) is found so by the next call that needs it. That call fails, saying why; the
//! calls after it fail the same, at once, until the wait is over, and the first after that
//! starts the process again. The wait doubles with each failure in a row, from
//! [`Backoff::first`] to [`Backoff::most`], and is forgotten once a request is answered.
//!
//! # No process is left behind
//!
//! A process is ended when its plugin is stopped ([`Plugin::stop`]) or let go. Whoever starts
//! plugins also puts each process into what ends it with the engine however the engine ends
//! ([`Launch::contain`]: a job of Windows, or what watches it on macOS, where each process is
//! made the first of a process group of its own while what watches it runs, and the group is
//! killed whole: [`Launch::prepare`]); and a plugin is to end by itself when its stdin closes, as
//! it does when the engine is gone.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::client::{lock, Answer, Connection, Events, Failed, Gate};
use super::message::{self, code, request, Hello, Refusal};
use crate::raw::Cancel;
use crate::MediaError;

/// The most bytes of what a process writes on stderr, and of its events, that are logged.
pub const SAID_MOST: usize = 256 * 1024;

/// The most bytes of a line of stderr that are logged.
const LONGEST_LINE: usize = 2000;

/// How much of the end of what a process said on stderr is kept, to say why it ended.
const KEPT_TAIL: usize = 2000;

/// How long the processes of a plugin that is stopped are waited for, each.
const STOP_WITHIN: Duration = Duration::from_secs(2);

/// What puts a process that was started into what ends it with the engine.
pub type Contain = Arc<dyn Fn(&Child) + Send + Sync>;

/// What is done to the command of a process before it is started, so that what ends it with the
/// engine ([`Contain`]) ends what it starts in turn too.
pub type Prepare = Arc<dyn Fn(&mut Command) + Send + Sync>;

/// What logs: the name of what happened, and what more there is to say of it, an object of
/// JSON.
pub type Log = Arc<dyn Fn(&str, &Value) + Send + Sync>;

/// How long each request may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    /// The greeting, from the start of the process: the library of a maker may build its
    /// programs for the graphics card before it answers.
    pub hello: Duration,
    /// `probe`, `open`, `close`, and the reading and the writing of a sidecar.
    pub probe: Duration,
    /// `frame`.
    pub frame: Duration,
    /// `audio`.
    pub audio: Duration,
    /// `bye`, and the ending of the process after it.
    pub bye: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(20),
            probe: Duration::from_secs(15),
            frame: Duration::from_secs(30),
            audio: Duration::from_secs(15),
            bye: Duration::from_secs(2),
        }
    }
}

/// How long a plugin that failed is left before it is started again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    /// After its first failure.
    pub first: Duration,
    /// At most, however many times it failed in a row.
    pub most: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            first: Duration::from_millis(500),
            most: Duration::from_secs(30),
        }
    }
}

impl Backoff {
    /// The wait after `failures` failures in a row: the first, doubled with each failure after
    /// it, up to the most.
    #[must_use]
    pub fn after(self, failures: u32) -> Duration {
        let doubled = failures.saturating_sub(1).min(16);
        self.first.saturating_mul(1 << doubled).min(self.most)
    }
}

/// How a plugin is started: what its manifest says of it, and how the engine runs it.
#[derive(Clone)]
pub struct Launch {
    /// Its id.
    pub id: String,
    /// Its name, as it is shown.
    pub name: String,
    /// Its program: an absolute path, in its folder.
    pub executable: PathBuf,
    /// What its program is started with.
    pub args: Vec<String>,
    /// Its folder, which it is started in.
    pub directory: PathBuf,
    /// The extensions that its manifest claims, in lowercase, without their dots.
    pub extensions: Vec<String>,
    /// Whether it may develop on the graphics card.
    pub gpu: bool,
    /// How long each request may take.
    pub timeouts: Timeouts,
    /// How long it is left after a failure.
    pub backoff: Backoff,
    /// The most processes of it that the engine runs at once.
    pub pool: u32,
    /// What puts each of its processes into what ends it with the engine.
    pub contain: Option<Contain>,
    /// What is done to the command of each of its processes before it is started: on macOS,
    /// where what [`Launch::contain`] puts it into kills its process group with it, it is made
    /// the first of a group of its own, which holds what it starts in turn. Where nothing
    /// prepares it, it is left in the group of whoever started it, so that what ends that group
    /// ends it too.
    pub prepare: Option<Prepare>,
    /// What logs.
    pub log: Option<Log>,
}

impl Launch {
    /// A plugin of `id` whose program is `executable`, in `directory`, with the times and the
    /// pool of the engine, that claims no extension, may use the graphics card, and logs
    /// nothing.
    #[must_use]
    pub fn new(id: &str, executable: PathBuf, directory: PathBuf) -> Launch {
        Launch {
            id: id.to_owned(),
            name: id.to_owned(),
            executable,
            args: Vec::new(),
            directory,
            extensions: Vec::new(),
            gpu: true,
            timeouts: Timeouts::default(),
            backoff: Backoff::default(),
            pool: 3,
            contain: None,
            prepare: None,
            log: None,
        }
    }

    fn log(&self, event: &str, fields: &Value) {
        if let Some(log) = &self.log {
            log(event, fields);
        }
    }
}

/// What a process says, logged up to a measure.
struct Voice {
    log: Option<Log>,
    plugin: String,
    pid: u32,
    /// How many bytes may still be logged.
    left: AtomicUsize,
    capped: AtomicBool,
    /// The end of what it said on stderr.
    tail: Mutex<String>,
}

impl Voice {
    /// Log `fields` of `size` bytes as `event`, while the measure lasts; once it is spent, say
    /// so, once.
    fn say(&self, event: &str, size: usize, fields: &Value) {
        let Some(log) = &self.log else {
            return;
        };
        let spent = self
            .left
            .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(size)
            })
            .is_err();
        if spent {
            if !self.capped.swap(true, Ordering::AcqRel) {
                let message =
                    format!("it said more than {SAID_MOST} bytes, and the rest is not logged");
                log(
                    "plugin_said_no_more",
                    &json!({ "plugin": self.plugin, "pid": self.pid, "message": message }),
                );
            }
        } else {
            log(event, fields);
        }
    }

    /// A line that it wrote on stderr.
    fn line(&self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let line: String = text.trim_end().chars().take(LONGEST_LINE).collect();
        if line.is_empty() {
            return;
        }
        {
            let mut tail = lock(&self.tail);
            tail.push_str(&line);
            tail.push('\n');
            if tail.len() > 2 * KEPT_TAIL {
                let cut = (tail.len() - KEPT_TAIL..tail.len())
                    .find(|&at| tail.is_char_boundary(at))
                    .unwrap_or(0);
                tail.drain(..cut);
            }
        }
        self.say(
            "plugin_said",
            line.len(),
            &json!({ "plugin": self.plugin, "pid": self.pid, "line": line }),
        );
    }
}

/// Read what a process writes on stderr until it ends, a line at a time.
fn drain(stderr: &mut ChildStderr, voice: &Voice) {
    let mut waiting: Vec<u8> = Vec::new();
    let mut buffer = [0_u8; 4096];
    while let Ok(read @ 1..) = stderr.read(&mut buffer) {
        waiting.extend_from_slice(&buffer[..read]);
        while let Some(end) = waiting.iter().position(|&byte| byte == b'\n') {
            voice.line(&waiting[..end]);
            waiting.drain(..=end);
        }
        // What goes on without the end of a line is taken a piece at a time.
        if waiting.len() > 4 * LONGEST_LINE {
            voice.line(&waiting);
            waiting.clear();
        }
    }
    voice.line(&waiting);
}

/// Why a plugin could not be started.
pub(crate) enum NotStarted {
    /// It may be started again later: its program did not start, or did not greet in time.
    Failed(String),
    /// It is not to be started again: it greeted, and is not what its manifest says, or speaks
    /// no version of the protocol that the engine does.
    Unusable(String),
}

/// A process of a plugin that was greeted.
pub(crate) struct Process {
    child: Mutex<Child>,
    pid: u32,
    connection: Connection,
    gate: Arc<Gate>,
    hello: Arc<Hello>,
    voice: Arc<Voice>,
    timeouts: Timeouts,
}

/// What is known of a plugin before it is greeted: its id, and nothing that it can do.
fn not_greeted(id: &str) -> Hello {
    Hello {
        protocol: message::Version {
            major: message::MAJOR,
            minor: message::MINOR,
        },
        plugin: message::Described {
            id: id.to_owned(),
            ..message::Described::default()
        },
        formats: Vec::new(),
        requests: Vec::new(),
        tiers: Vec::new(),
        pixel_formats: Vec::new(),
        gpu: message::Gpu::default(),
        concurrency: message::Concurrency::default(),
        settings: Vec::new(),
        targets: Vec::new(),
    }
}

/// A command that shows no window, prepared to end with the engine as the launch says
/// ([`Launch::prepare`]).
fn command(launch: &Launch) -> Command {
    let mut command = Command::new(&launch.executable);
    command
        .args(&launch.args)
        .current_dir(&launch.directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW`.
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    if let Some(prepare) = &launch.prepare {
        prepare(&mut command);
    }
    command
}

impl Process {
    /// Start the program of a plugin, and greet it.
    #[allow(
        clippy::too_many_lines,
        reason = "a process started, and each way that its start fails"
    )]
    pub(crate) fn start(launch: &Launch) -> Result<Process, NotStarted> {
        let mut child = command(launch).spawn().map_err(|error| {
            NotStarted::Failed(format!(
                "{} cannot be started: {error}",
                launch.executable.display()
            ))
        })?;
        if let Some(contain) = &launch.contain {
            contain(&child);
        }
        let pid = child.id();
        let (stdin, stdout, stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(NotStarted::Failed("its pipes could not be made".into()));
        };
        let voice = Arc::new(Voice {
            log: launch.log.clone(),
            plugin: launch.id.clone(),
            pid,
            left: AtomicUsize::new(SAID_MOST),
            capped: AtomicBool::new(false),
            tail: Mutex::new(String::new()),
        });
        let draining = {
            let voice = Arc::clone(&voice);
            std::thread::Builder::new()
                .name("columbina-plugin-stderr".into())
                .spawn(move || {
                    let mut stderr = stderr;
                    drain(&mut stderr, &voice);
                })
        };
        let events: Events = {
            let voice = Arc::clone(&voice);
            Arc::new(move |event: &Value| {
                let size = event.to_string().len();
                voice.say(
                    "plugin_event",
                    size,
                    &json!({ "plugin": voice.plugin, "pid": voice.pid, "said": event }),
                );
            })
        };
        let mut process = Process {
            child: Mutex::new(child),
            pid,
            connection: Connection::open(stdout, stdin, Some(events)),
            gate: Gate::new(1),
            hello: Arc::new(not_greeted(&launch.id)),
            voice,
            timeouts: launch.timeouts,
        };
        if draining.is_err() {
            process.kill("the engine could not start a thread for it");
            return Err(NotStarted::Failed(
                "the engine could not start a thread for it".into(),
            ));
        }
        let greeting = json!({
            "protocol": { "major": message::MAJOR, "minor": message::MINOR },
            "majors": message::MAJORS,
            "engine": env!("CARGO_PKG_VERSION"),
            "gpu": launch.gpu,
        });
        let greeted = process.call(
            request::HELLO,
            &greeting,
            &[],
            0,
            launch.timeouts.hello,
            None,
        );
        let answer = match greeted {
            Ok(answer) => answer,
            Err(Failed::Refused(body)) => {
                let refusal = Refusal::read(&body);
                process.kill("it refused the greeting");
                return Err(NotStarted::Unusable(format!(
                    "it refused the greeting of this engine: {}",
                    refusal.message
                )));
            }
            Err(failed) => {
                let why = process.failure(request::HELLO, &failed);
                process.kill(&why);
                return Err(NotStarted::Failed(why));
            }
        };
        let hello =
            Hello::read(&answer.body).and_then(|hello| hello.check(&launch.id, &launch.extensions));
        match hello {
            Ok(hello) => {
                process.gate = Gate::new(hello.concurrency.requests);
                process.hello = Arc::new(hello);
                Ok(process)
            }
            Err(why) => {
                process.kill(&why);
                Err(NotStarted::Unusable(why))
            }
        }
    }

    /// What it said of itself as it was greeted.
    pub(crate) fn hello(&self) -> &Arc<Hello> {
        &self.hello
    }

    /// The id of its process.
    pub(crate) fn pid(&self) -> u32 {
        self.pid
    }

    /// How long each request may take.
    pub(crate) fn timeouts(&self) -> Timeouts {
        self.timeouts
    }

    /// Whether it runs, and can be asked.
    pub(crate) fn alive(&self) -> bool {
        self.connection.closed().is_none() && matches!(lock(&self.child).try_wait(), Ok(None))
    }

    /// End it now.
    pub(crate) fn kill(&self, why: &str) {
        self.connection.close(why);
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Ask it to end, and end it if it has not within the time of `bye`.
    pub(crate) fn stop(&self) {
        if self.alive() {
            let _ = self.call(request::BYE, &json!({}), &[], 0, self.timeouts.bye, None);
        }
        // Its stdin is closed, which a plugin ends by too.
        self.connection.close("it was stopped");
        let deadline = Instant::now() + self.timeouts.bye;
        while Instant::now() < deadline {
            if !matches!(lock(&self.child).try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.kill("it was stopped");
    }

    /// Why it does not run any more: why its connection ended, how its process ended, and the
    /// last of what it said on stderr.
    pub(crate) fn why(&self) -> String {
        let closed = self
            .connection
            .closed()
            .unwrap_or_else(|| "it ended".to_owned());
        let ended = match lock(&self.child).try_wait() {
            Ok(Some(status)) if !status.success() => format!(" ({status})"),
            _ => String::new(),
        };
        let tail = lock(&self.voice.tail);
        let said = tail
            .lines()
            .next_back()
            .map(|last| format!("; the last that it said: {last}"))
            .unwrap_or_default();
        format!("{closed}{ended}{said}")
    }

    /// Ask it something whose answer no one waits for.
    pub(crate) fn tell(&self, method: &str, params: &Value) {
        self.connection.tell(method, params);
    }

    /// What a request that was not answered with a reply is told as.
    fn failure(&self, method: &str, failed: &Failed) -> String {
        match failed {
            Failed::Refused(body) => Refusal::read(body).message,
            Failed::TimedOut => {
                format!("it did not answer {method} in time, and was ended")
            }
            Failed::Busy => format!("it is busy: {method} waited its whole time to be asked"),
            Failed::Cancelled => "it was cancelled".to_owned(),
            Failed::Closed(_) => self.why(),
        }
    }

    /// Ask it something, and wait for its answer for `within` at most. A process that does not
    /// answer in time is ended; a request that is cancelled is cancelled in the plugin too.
    pub(crate) fn call(
        &self,
        method: &str,
        params: &Value,
        payload: &[u8],
        most: u64,
        within: Duration,
        cancel: Option<&Cancel>,
    ) -> Result<Answer, Failed> {
        let deadline = Instant::now() + within;
        let permit = self.gate.enter(deadline, cancel)?;
        let ticket = self
            .connection
            .send(method, params, payload, most, Some(permit))?;
        let answered = self.connection.wait(&ticket, deadline, cancel);
        match &answered {
            Err(Failed::TimedOut) => {
                self.kill(&format!(
                    "it did not answer {method} in time, and was ended"
                ));
            }
            Err(Failed::Cancelled) if self.hello.answers(request::CANCEL) => {
                self.connection
                    .tell(request::CANCEL, &json!({ "id": ticket.id }));
            }
            // What wrote what is no message is not left to run on.
            Err(Failed::Closed(why)) => self.kill(why),
            _ => {}
        }
        answered
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill("it was let go");
    }
}

/// A place for a process of a plugin: the clips that are opened through it are of its process.
pub(crate) struct Slot {
    state: Mutex<SlotState>,
    /// How many times in a row its process failed, with no request answered since.
    failures: AtomicU32,
}

#[derive(Default)]
struct SlotState {
    process: Option<Arc<Process>>,
    /// Before when no process is started.
    retry_at: Option<Instant>,
    /// Why its process failed last.
    last: Option<String>,
}

impl Slot {
    fn new() -> Arc<Slot> {
        Arc::new(Slot {
            state: Mutex::new(SlotState::default()),
            failures: AtomicU32::new(0),
        })
    }
}

struct Inner {
    slots: Vec<Arc<Slot>>,
    /// What it said of itself when a process of it was last greeted.
    hello: Option<Arc<Hello>>,
    /// Why it is not started again.
    unusable: Option<String>,
    stopped: bool,
    /// Which slot the next clip is opened through.
    turn: usize,
}

/// How a plugin is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It was never needed, and does not run.
    Installed,
    /// A process of it is being started.
    Starting,
    /// It runs.
    Running,
    /// It failed, and is started again when it is needed, once its wait is over.
    Failed,
    /// It cannot be used: it is not what its manifest says, or speaks another protocol.
    Unusable,
    /// It was stopped, as the engine ends.
    Stopped,
}

impl State {
    /// Its name, as the engine's protocol writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Failed => "failed",
            Self::Unusable => "unusable",
            Self::Stopped => "stopped",
        }
    }
}

/// How a plugin is, and what is known of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// How it is.
    pub state: State,
    /// Why it failed or cannot be used.
    pub problem: Option<String>,
    /// The ids of its processes that run.
    pub pids: Vec<u32>,
    /// What it said of itself when it was last greeted, by this engine.
    pub hello: Option<Arc<Hello>>,
}

/// A plugin, and its processes (see the module).
pub struct Plugin {
    launch: Launch,
    inner: Mutex<Inner>,
}

/// Lock a mutex if no one holds it.
fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

impl Plugin {
    /// A plugin that is started when it is first needed.
    #[must_use]
    pub fn new(launch: Launch) -> Arc<Plugin> {
        Arc::new(Plugin {
            launch,
            inner: Mutex::new(Inner {
                slots: vec![Slot::new()],
                hello: None,
                unusable: None,
                stopped: false,
                turn: 0,
            }),
        })
    }

    /// How it is started.
    #[must_use]
    pub fn launch(&self) -> &Launch {
        &self.launch
    }

    /// The error of something that it did, or did not do.
    pub(crate) fn error(&self, message: impl Into<String>) -> MediaError {
        MediaError::Plugin {
            plugin: self.launch.id.clone(),
            message: message.into(),
        }
    }

    /// What it said of itself when a process of it was last greeted; none before one was.
    #[must_use]
    pub fn hello(&self) -> Option<Arc<Hello>> {
        lock(&self.inner).hello.clone()
    }

    /// How it is, without waiting for anything.
    #[must_use]
    pub fn status(&self) -> Status {
        let (slots, hello, unusable, stopped) = {
            let inner = lock(&self.inner);
            (
                inner.slots.clone(),
                inner.hello.clone(),
                inner.unusable.clone(),
                inner.stopped,
            )
        };
        let mut status = Status {
            state: State::Installed,
            problem: None,
            pids: Vec::new(),
            hello,
        };
        if let Some(why) = unusable {
            status.state = State::Unusable;
            status.problem = Some(why);
            return status;
        }
        if stopped {
            status.state = State::Stopped;
            return status;
        }
        let mut starting = false;
        for slot in &slots {
            let Some(state) = try_lock(&slot.state) else {
                // Whoever holds it is starting its process.
                starting = true;
                continue;
            };
            match &state.process {
                Some(process) if process.alive() => status.pids.push(process.pid()),
                Some(process) => status.problem = Some(process.why()),
                None => {
                    if let Some(last) = &state.last {
                        status.problem = Some(last.clone());
                    }
                }
            }
        }
        status.state = match (status.pids.is_empty(), starting, status.problem.is_some()) {
            (false, _, _) => State::Running,
            (true, true, _) => State::Starting,
            (true, false, true) => State::Failed,
            (true, false, false) => State::Installed,
        };
        if status.state == State::Running {
            status.problem = None;
        }
        status
    }

    /// Start it, if it does not run, and give what it says of itself. This blocks, for the time
    /// of the greeting at most.
    ///
    /// # Errors
    /// It cannot be started, or cannot be used, or waits to be started again
    /// ([`MediaError::Plugin`], which says why).
    pub fn start(&self) -> Result<Arc<Hello>, MediaError> {
        let slot = Arc::clone(&lock(&self.inner).slots[0]);
        let process = self.process(&slot)?;
        Ok(Arc::clone(process.hello()))
    }

    /// End its processes: each is asked to end, and ended if it has not in a moment. Nothing of
    /// it is started afterwards. This blocks, for a few seconds at most.
    pub fn stop(&self) {
        let slots = {
            let mut inner = lock(&self.inner);
            inner.stopped = true;
            inner.slots.clone()
        };
        for slot in slots {
            let deadline = Instant::now() + STOP_WITHIN;
            let process = loop {
                if let Some(mut state) = try_lock(&slot.state) {
                    break state.process.take();
                }
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            if let Some(process) = process {
                process.stop();
                self.launch.log(
                    "plugin_stopped",
                    &json!({ "plugin": self.launch.id, "pid": process.pid() }),
                );
            }
        }
    }

    /// The slot that the next clip is opened through: each in its turn.
    pub(crate) fn slot(&self) -> Arc<Slot> {
        let mut inner = lock(&self.inner);
        let slot = Arc::clone(&inner.slots[inner.turn % inner.slots.len()]);
        inner.turn = inner.turn.wrapping_add(1);
        slot
    }

    /// Count a failure of the process of a slot, and set the wait before the next is started.
    fn failed(&self, slot: &Slot, state: &mut SlotState, why: &str) {
        let failures = slot
            .failures
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        let wait = self.launch.backoff.after(failures);
        state.retry_at = Some(Instant::now() + wait);
        state.last = Some(why.to_owned());
        self.launch.log(
            "plugin_failed",
            &json!({
                "plugin": self.launch.id,
                "message": why,
                "failures": failures,
                "again_in_ms": u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
            }),
        );
    }

    /// The process of a slot, started if none runs and none is waited for.
    ///
    /// # Errors
    /// The plugin cannot be used, or was stopped; its process ended, or cannot be started, or
    /// waits to be started again.
    pub(crate) fn process(&self, slot: &Slot) -> Result<Arc<Process>, MediaError> {
        let mut state = lock(&slot.state);
        if let Some(process) = &state.process {
            if process.alive() {
                return Ok(Arc::clone(process));
            }
            let why = process.why();
            state.process = None;
            self.failed(slot, &mut state, &why);
        }
        {
            let inner = lock(&self.inner);
            if inner.stopped {
                return Err(self.error("it was stopped, as the engine ends"));
            }
            if let Some(why) = &inner.unusable {
                return Err(self.error(format!("it cannot be used: {why}")));
            }
        }
        if let Some(left) = state
            .retry_at
            .map(|at| at.saturating_duration_since(Instant::now()))
            .filter(|left| !left.is_zero())
        {
            let last = state.last.as_deref().unwrap_or("it failed");
            return Err(self.error(format!(
                "{last}; it is started again in {:.1} s",
                left.as_secs_f64()
            )));
        }
        match Process::start(&self.launch) {
            Ok(process) => {
                let process = Arc::new(process);
                state.process = Some(Arc::clone(&process));
                state.retry_at = None;
                let hello = Arc::clone(process.hello());
                self.launch.log(
                    "plugin_started",
                    &json!({
                        "plugin": self.launch.id,
                        "pid": process.pid(),
                        "version": hello.plugin.version,
                        "gpu": hello.gpu.active,
                    }),
                );
                let mut inner = lock(&self.inner);
                // A plugin that answers one request at a time runs as a few processes.
                let pool = if hello.concurrency.requests > 1 {
                    1
                } else {
                    hello.concurrency.processes.min(self.launch.pool).max(1)
                };
                while inner.slots.len() < pool as usize {
                    inner.slots.push(Slot::new());
                }
                inner.hello = Some(hello);
                Ok(process)
            }
            Err(NotStarted::Failed(why)) => {
                self.failed(slot, &mut state, &why);
                Err(self.error(why))
            }
            Err(NotStarted::Unusable(why)) => {
                lock(&self.inner).unusable = Some(why.clone());
                self.launch.log(
                    "plugin_unusable",
                    &json!({ "plugin": self.launch.id, "message": why }),
                );
                Err(self.error(format!("it cannot be used: {why}")))
            }
        }
    }

    /// Ask a process of a slot something. `at` is the frame or the sample that is asked for,
    /// for the error of one that is not there.
    ///
    /// # Errors
    /// The plugin answered with an error, which is the error of media that it names; it did not
    /// answer in time, or ended ([`MediaError::Plugin`]); or the request was cancelled.
    #[allow(
        clippy::too_many_arguments,
        reason = "one request, and all that is said of it"
    )]
    pub(crate) fn call(
        &self,
        slot: &Slot,
        process: &Process,
        method: &str,
        params: &Value,
        payload: &[u8],
        most: u64,
        within: Duration,
        at: i64,
        cancel: Option<&Cancel>,
    ) -> Result<Answer, MediaError> {
        match process.call(method, params, payload, most, within, cancel) {
            Ok(answer) => {
                slot.failures.store(0, Ordering::Release);
                Ok(answer)
            }
            Err(Failed::Cancelled) => Err(MediaError::Cancelled),
            Err(Failed::Refused(body)) => {
                // It answers, so it runs.
                slot.failures.store(0, Ordering::Release);
                Err(self.refused(&Refusal::read(&body), at))
            }
            Err(failed) => Err(self.error(process.failure(method, &failed))),
        }
    }

    /// The error of media that an error of the plugin is.
    fn refused(&self, refusal: &Refusal, at: i64) -> MediaError {
        let message = if refusal.message.is_empty() {
            format!("the plugin {} says {:?}", self.launch.id, refusal.code)
        } else {
            refusal.message.clone()
        };
        let io = |kind| MediaError::Io(std::io::Error::new(kind, message.clone()));
        match refusal.code.as_str() {
            code::NOT_FOUND => io(std::io::ErrorKind::NotFound),
            code::UNREADABLE => io(std::io::ErrorKind::PermissionDenied),
            code::NOT_MEDIA => MediaError::Open(message),
            code::UNSUPPORTED | code::INVALID => MediaError::Unsupported(message),
            code::OUT_OF_RANGE => MediaError::OutOfRange {
                frame: at,
                last: refusal.last,
            },
            code::DECODE => MediaError::Decode(message),
            code::WRITE => MediaError::Write(message),
            code::CANCELLED => MediaError::Cancelled,
            _ => self.error(message),
        }
    }

    /// End a process that answered what it was not asked: nothing more of it can be believed.
    pub(crate) fn distrust(&self, process: &Process, what: &str) -> MediaError {
        let why = format!("it answered what it was not asked ({what}), and was ended");
        process.kill(&why);
        self.error(why)
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_doubles_with_each_failure_up_to_the_most() {
        let backoff = Backoff::default();
        let waits: Vec<u128> = (0..9).map(|n| backoff.after(n).as_millis()).collect();
        assert_eq!(
            waits,
            [500, 500, 1000, 2000, 4000, 8000, 16000, 30000, 30000]
        );
        assert_eq!(backoff.after(u32::MAX), Duration::from_secs(30));
    }

    /// On macOS a process of a plugin is the first of a process group of its own only where it is
    /// prepared to be ([`Launch::prepare`]), as the engine prepares it where what kills that group
    /// with the engine runs: one that nothing prepares is left in the group of whoever started
    /// it, so that what ends that group ends it too.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_process_is_the_first_of_a_group_of_its_own_only_where_it_is_prepared_to_be() {
        use std::os::unix::process::CommandExt;

        /// The process group of the process `pid`, as `ps` tells it.
        fn group(pid: u32) -> u32 {
            let said = Command::new("/bin/ps")
                .args(["-o", "pgid=", "-p", &pid.to_string()])
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&said.stdout);
            said.trim().parse().unwrap_or_else(|_| panic!("{said:?}"))
        }
        let started = |launch: &Launch| {
            let mut child = command(launch).spawn().unwrap();
            let (pid, its) = (child.id(), group(child.id()));
            let _ = child.kill();
            let _ = child.wait();
            (pid, its)
        };
        let mut launch = Launch::new("sleeper", PathBuf::from("/bin/sleep"), std::env::temp_dir());
        launch.args = vec!["30".to_owned()];
        let (_, its) = started(&launch);
        assert_eq!(its, group(std::process::id()), "nothing prepares it");
        launch.prepare = Some(Arc::new(|command: &mut Command| {
            command.process_group(0);
        }));
        let (pid, its) = started(&launch);
        assert_eq!(its, pid, "it is prepared to be the first of a group");
    }

    #[test]
    fn a_plugin_whose_program_is_not_there_fails_and_waits_without_a_panic() {
        let directory = std::env::temp_dir();
        let mut launch = Launch::new(
            "missing",
            directory.join("columbina-no-such-plugin.exe"),
            directory,
        );
        launch.backoff = Backoff {
            first: Duration::from_secs(60),
            most: Duration::from_secs(60),
        };
        let logged = Arc::new(Mutex::new(Vec::new()));
        launch.log = Some({
            let logged = Arc::clone(&logged);
            Arc::new(move |event: &str, _: &Value| lock(&logged).push(event.to_owned()))
        });
        let plugin = Plugin::new(launch);
        assert_eq!(plugin.status().state, State::Installed);
        let first = plugin.start().unwrap_err();
        assert_eq!(first.reason(), "plugin");
        assert!(
            first.to_string().starts_with("the plugin missing failed: ")
                && first.to_string().contains("cannot be started"),
            "{first}"
        );
        // Asked again within its wait, it is not started, and says when it will be.
        let second = plugin.start().unwrap_err();
        assert!(
            second.to_string().contains("it is started again in "),
            "{second}"
        );
        let status = plugin.status();
        assert_eq!((status.state, status.pids.len()), (State::Failed, 0));
        assert!(status.problem.unwrap().contains("cannot be started"));
        assert_eq!(*lock(&logged), ["plugin_failed"]);
        // Stopped, nothing of it is started.
        plugin.stop();
        assert_eq!(plugin.status().state, State::Stopped);
        assert!(plugin
            .start()
            .unwrap_err()
            .to_string()
            .contains("it was stopped"));
    }

    #[test]
    fn what_a_process_says_is_logged_up_to_its_measure_and_its_end_is_kept() {
        let logged = Arc::new(Mutex::new(Vec::new()));
        let log: Log = {
            let logged = Arc::clone(&logged);
            Arc::new(move |event: &str, fields: &Value| {
                lock(&logged).push((event.to_owned(), fields.clone()));
            })
        };
        let voice = Voice {
            log: Some(log),
            plugin: "fake".into(),
            pid: 7,
            left: AtomicUsize::new(30),
            capped: AtomicBool::new(false),
            tail: Mutex::new(String::new()),
        };
        voice.line(b"twenty bytes of text\r\n");
        voice.line(b"   \n");
        voice.line(b"and twenty bytes more");
        voice.line(b"and more");
        voice.line(b"the last \xff line");
        let logged = lock(&logged);
        let events: Vec<&str> = logged.iter().map(|(event, _)| event.as_str()).collect();
        assert_eq!(
            events,
            ["plugin_said", "plugin_said_no_more", "plugin_said"]
        );
        assert_eq!(
            logged[0].1,
            json!({"plugin": "fake", "pid": 7, "line": "twenty bytes of text"})
        );
        // What is short enough for what is left of the measure is still logged.
        assert_eq!(logged[2].1["line"], "and more");
        // The end of it all is kept, logged or not.
        assert_eq!(
            lock(&voice.tail).lines().next_back(),
            Some("the last \u{fffd} line")
        );
    }
}
