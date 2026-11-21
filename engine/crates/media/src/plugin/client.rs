//! A connection to a plugin: requests written to it, and its answers read, each given to who
//! asked, however many are asked at once.
//!
//! Two threads serve a connection. One writes: whoever asks hands it the bytes of a request
//! and never waits for the pipe, so that a plugin that does not read holds no thread of the
//! engine but that one. The other reads: each answer goes to who waits for the request of its
//! id. Nothing that is read is trusted. A body may be of [`wire::LONGEST_BODY`] bytes at most;
//! the payload of an answer may be as long as who asked said it may be, and no longer; an answer
//! to a request that was never made, or bytes that are no message, end the connection, since
//! nothing after them can be told apart. Once it has ended, everyone who waits is told why, and
//! every later request is refused with it.
//!
//! A request that is given up (its time ran out, or it was cancelled) stays known until its
//! answer comes, so that the answer is read within the bounds that were said for it, and let
//! go.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::message::code;
use super::wire::{self, Kind, WireError};
use crate::raw::Cancel;

/// How often a call that can be cancelled looks whether it was.
const CANCEL_EVERY: Duration = Duration::from_millis(5);

/// The most bytes of payload that are read of a message that carries none by the protocol of
/// this version (an error, an event, a request of the plugin's, a kind of a later version).
const SPARE_PAYLOAD: u64 = 64 * 1024;

/// Lock a mutex; what a thread that panicked left in it is as good as any.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many requests may be with a plugin at once.
pub(crate) struct Gate {
    free: Mutex<u32>,
    freed: Condvar,
}

/// A place among the requests that are with a plugin, given back when it is dropped.
pub(crate) struct Permit(Arc<Gate>);

impl Gate {
    /// A gate that lets `most` requests through at once.
    pub(crate) fn new(most: u32) -> Arc<Gate> {
        Arc::new(Gate {
            free: Mutex::new(most.max(1)),
            freed: Condvar::new(),
        })
    }

    /// Wait for a place until `deadline`, or until `cancel` is cancelled.
    pub(crate) fn enter(
        self: &Arc<Gate>,
        deadline: Instant,
        cancel: Option<&Cancel>,
    ) -> Result<Permit, Failed> {
        let mut free = lock(&self.free);
        loop {
            if *free > 0 {
                *free -= 1;
                return Ok(Permit(Arc::clone(self)));
            }
            if cancel.is_some_and(Cancel::is_cancelled) {
                return Err(Failed::Cancelled);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failed::Busy);
            }
            let wait = if cancel.is_some() {
                left.min(CANCEL_EVERY)
            } else {
                left
            };
            free = self
                .freed
                .wait_timeout(free, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        *lock(&self.0.free) += 1;
        self.0.freed.notify_one();
    }
}

/// What a plugin answered a request with.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    /// The body of the reply: JSON.
    pub body: Vec<u8>,
    /// Its payload.
    pub payload: Vec<u8>,
}

/// Why a request was not answered with a reply.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    /// The plugin answered with an error: the body of it.
    Refused(Vec<u8>),
    /// It did not answer in time.
    TimedOut,
    /// Too many requests were with it for the whole time that this one could wait.
    Busy,
    /// Whoever asked cancelled.
    Cancelled,
    /// The connection has ended, and why.
    Closed(String),
}

enum Outcome {
    Reply(Answer),
    Error(Vec<u8>),
    Closed(String),
}

/// A request that is not answered yet.
struct Waiting {
    /// The most bytes that the payload of its reply may be.
    most: u64,
    /// Who waits for the answer; no one once the request was given up.
    answer: Option<SyncSender<Outcome>>,
    /// Its place among the requests that are with the plugin, kept until it is answered.
    _permit: Option<Permit>,
}

#[derive(Default)]
struct Table {
    /// The id of the last request.
    last: u64,
    waiting: HashMap<u64, Waiting>,
    /// Why the connection has ended, once it has.
    closed: Option<String>,
    /// What is handed to the thread that writes; none once the connection has ended.
    out: Option<Sender<Vec<u8>>>,
}

/// What is told of an event of a plugin: its body, as JSON.
pub(crate) type Events = Arc<dyn Fn(&Value) + Send + Sync>;

struct Shared {
    table: Mutex<Table>,
    events: Option<Events>,
}

impl Shared {
    /// End the connection, for the first reason that it is ended for: everyone who waits is
    /// told, and nothing more is written.
    fn close(&self, why: &str) {
        let mut table = lock(&self.table);
        if table.closed.is_some() {
            return;
        }
        table.closed = Some(why.to_owned());
        table.out = None;
        for (_, waiting) in table.waiting.drain() {
            if let Some(answer) = waiting.answer {
                let _ = answer.try_send(Outcome::Closed(why.to_owned()));
            }
        }
    }

    /// Hand bytes to the thread that writes.
    fn hand(&self, bytes: Vec<u8>) {
        if let Some(out) = &lock(&self.table).out {
            let _ = out.send(bytes);
        }
    }
}

/// A request that was written, and whose answer is waited for.
pub(crate) struct Ticket {
    /// Its id.
    pub id: u64,
    answers: Receiver<Outcome>,
}

/// A connection to a plugin (see the module).
pub(crate) struct Connection {
    shared: Arc<Shared>,
}

impl Connection {
    /// Speak with a plugin whose answers are read from `input` and that reads its requests from
    /// `output`; `events` is told what it says that was not asked for.
    pub(crate) fn open(
        input: impl Read + Send + 'static,
        output: impl Write + Send + 'static,
        events: Option<Events>,
    ) -> Connection {
        let (out, written) = mpsc::channel::<Vec<u8>>();
        let shared = Arc::new(Shared {
            table: Mutex::new(Table {
                out: Some(out),
                ..Table::default()
            }),
            events,
        });
        let writer = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("columbina-plugin-write".into())
                .spawn(move || {
                    let mut output = output;
                    write_all(&mut output, &written, &shared);
                })
        };
        let reader = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("columbina-plugin-read".into())
                .spawn(move || {
                    let mut input = input;
                    let why = read_all(&mut input, &shared);
                    shared.close(&why);
                })
        };
        if writer.is_err() || reader.is_err() {
            shared.close("the engine could not start a thread for it");
        }
        Connection { shared }
    }

    /// Why the connection has ended, if it has.
    pub(crate) fn closed(&self) -> Option<String> {
        lock(&self.shared.table).closed.clone()
    }

    /// End the connection: nothing more is written, and the plugin, which reads the end of its
    /// requests, is to end.
    pub(crate) fn close(&self, why: &str) {
        self.shared.close(why);
    }

    /// Write a request, whose reply may carry a payload of `most` bytes at most. `permit` is
    /// its place among the requests that are with the plugin, kept until it is answered.
    pub(crate) fn send(
        &self,
        method: &str,
        params: &Value,
        payload: &[u8],
        most: u64,
        permit: Option<Permit>,
    ) -> Result<Ticket, Failed> {
        let body = json!({ "method": method, "params": params }).to_string();
        let (answer, answers) = mpsc::sync_channel(1);
        let mut table = lock(&self.shared.table);
        if let Some(why) = &table.closed {
            return Err(Failed::Closed(why.clone()));
        }
        table.last += 1;
        let id = table.last;
        let bytes = wire::encode(Kind::Request, id, body.as_bytes(), payload)
            .map_err(|error| Failed::Closed(error.to_string()))?;
        table.waiting.insert(
            id,
            Waiting {
                most,
                answer: Some(answer),
                _permit: permit,
            },
        );
        let handed = table
            .out
            .as_ref()
            .is_some_and(|out| out.send(bytes).is_ok());
        if !handed {
            table.waiting.remove(&id);
            return Err(Failed::Closed("nothing writes to it any more".into()));
        }
        Ok(Ticket { id, answers })
    }

    /// Give a request up: its answer is read and let go when it comes.
    pub(crate) fn give_up(&self, id: u64) {
        if let Some(waiting) = lock(&self.shared.table).waiting.get_mut(&id) {
            waiting.answer = None;
        }
    }

    /// Wait for the answer to a request until `deadline`, or until `cancel` is cancelled. A
    /// request whose answer did not come is given up.
    pub(crate) fn wait(
        &self,
        ticket: &Ticket,
        deadline: Instant,
        cancel: Option<&Cancel>,
    ) -> Result<Answer, Failed> {
        loop {
            if cancel.is_some_and(Cancel::is_cancelled) {
                self.give_up(ticket.id);
                return Err(Failed::Cancelled);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let wait = if cancel.is_some() {
                left.min(CANCEL_EVERY)
            } else {
                left
            };
            match ticket.answers.recv_timeout(wait) {
                Ok(Outcome::Reply(answer)) => return Ok(answer),
                Ok(Outcome::Error(body)) => return Err(Failed::Refused(body)),
                Ok(Outcome::Closed(why)) => return Err(Failed::Closed(why)),
                Err(RecvTimeoutError::Timeout) if !left.is_zero() && left > wait => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.give_up(ticket.id);
                    return Err(Failed::TimedOut);
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let why = self.closed().unwrap_or_else(|| "it was closed".into());
                    return Err(Failed::Closed(why));
                }
            }
        }
    }

    /// Write a request whose answer no one waits for: it is read and let go.
    pub(crate) fn tell(&self, method: &str, params: &Value) {
        if let Ok(ticket) = self.send(method, params, &[], 0, None) {
            self.give_up(ticket.id);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.shared.close("it was let go");
    }
}

/// Write what is handed over until there is no more, or until it cannot be written; then let
/// the pipe go, which the plugin reads as the end of its requests.
fn write_all(output: &mut impl Write, written: &Receiver<Vec<u8>>, shared: &Shared) {
    for bytes in written {
        if let Err(error) = output.write_all(&bytes).and_then(|()| output.flush()) {
            shared.close(&format!("it cannot be written to: {error}"));
            break;
        }
    }
}

/// Read answers until the connection ends; why it ended.
fn read_all(input: &mut impl Read, shared: &Shared) -> String {
    loop {
        match read_one(input, shared) {
            Ok(()) => {}
            Err(WireError::Closed) => return "it ended".into(),
            Err(error) => return format!("it wrote what is no message of the protocol: {error}"),
        }
    }
}

/// The error of a payload that is longer than it may be.
fn too_long(length: u64, most: u64) -> WireError {
    WireError::Payload { length, most }
}

/// Read one message and give it to who waits for it.
fn read_one(input: &mut impl Read, shared: &Shared) -> Result<(), WireError> {
    let header = wire::read_header(input)?;
    if header.body > wire::LONGEST_BODY {
        return Err(WireError::Body {
            length: u64::from(header.body),
            most: u64::from(wire::LONGEST_BODY),
        });
    }
    let answer = matches!(header.kind, Some(Kind::Reply | Kind::Error));
    if !answer {
        // An event, a request of the plugin's own, or a message of a later version: read within
        // bounds, and none of them is waited for.
        if header.payload > SPARE_PAYLOAD {
            return Err(too_long(header.payload, SPARE_PAYLOAD));
        }
        let body = wire::read_exactly(input, u64::from(header.body))?;
        wire::skip(input, header.payload)?;
        match header.kind {
            Some(Kind::Event) => {
                if let (Some(events), Ok(event)) =
                    (&shared.events, serde_json::from_slice::<Value>(&body))
                {
                    events(&event);
                }
            }
            Some(Kind::Request) => {
                // The engine answers no request in this version of the protocol.
                let refusal = json!({
                    "code": code::UNSUPPORTED,
                    "message": "the engine answers no requests",
                })
                .to_string();
                if let Ok(bytes) = wire::encode(Kind::Error, header.id, refusal.as_bytes(), &[]) {
                    shared.hand(bytes);
                }
            }
            _ => {}
        }
        return Ok(());
    }
    // The bounds of the answer are those of its request; an answer to none is no answer.
    let most = match lock(&shared.table).waiting.get(&header.id) {
        Some(waiting) if header.kind == Some(Kind::Reply) => waiting.most,
        Some(_) => SPARE_PAYLOAD,
        None => {
            return Err(WireError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("an answer to the request {}, which was not made", header.id),
            )));
        }
    };
    if header.payload > most {
        return Err(too_long(header.payload, most));
    }
    let body = wire::read_exactly(input, u64::from(header.body))?;
    let payload = wire::read_exactly(input, header.payload)?;
    let waiting = lock(&shared.table).waiting.remove(&header.id);
    if let Some(answer) = waiting.and_then(|waiting| waiting.answer) {
        let outcome = if header.kind == Some(Kind::Reply) {
            Outcome::Reply(Answer { body, payload })
        } else {
            Outcome::Error(body)
        };
        let _ = answer.try_send(outcome);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// What the engine wrote, to be looked at.
    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Written {
        /// The messages that were written, once `count` of them were.
        fn messages(&self, count: usize) -> Vec<wire::Message> {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let bytes = lock(&self.0).clone();
                let mut input = Cursor::new(&bytes);
                let mut messages = Vec::new();
                while let Ok(message) = wire::read(&mut input, wire::LONGEST_BODY, 1 << 20) {
                    messages.push(message);
                }
                if messages.len() >= count {
                    return messages;
                }
                assert!(Instant::now() < deadline, "{count} messages are written");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// A pipe of the test's own: what is written into one end is read from the other, and the
    /// reader is told the end once the writer is dropped.
    fn pipe() -> (PipeWriter, PipeReader) {
        let (send, receive) = mpsc::channel::<Vec<u8>>();
        (
            PipeWriter(send),
            PipeReader {
                receive,
                left: Vec::new(),
            },
        )
    }

    struct PipeWriter(Sender<Vec<u8>>);

    impl PipeWriter {
        fn message(&self, kind: Kind, id: u64, body: &str, payload: &[u8]) {
            let bytes = wire::encode(kind, id, body.as_bytes(), payload).unwrap();
            self.0.send(bytes).unwrap();
        }
    }

    struct PipeReader {
        receive: Receiver<Vec<u8>>,
        left: Vec<u8>,
    }

    impl Read for PipeReader {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            if self.left.is_empty() {
                match self.receive.recv() {
                    Ok(bytes) => self.left = bytes,
                    Err(_) => return Ok(0),
                }
            }
            let count = into.len().min(self.left.len());
            into[..count].copy_from_slice(&self.left[..count]);
            self.left.drain(..count);
            Ok(count)
        }
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    #[test]
    fn a_request_is_written_with_its_id_and_answered_by_the_reply_of_that_id() {
        let (plugin, input) = pipe();
        let written = Written::default();
        let connection = Connection::open(input, written.clone(), None);
        let first = connection
            .send("probe", &json!({"path": "a.fraw"}), &[], 0, None)
            .unwrap();
        let second = connection
            .send("frame", &json!({"clip": 1, "frame": 2}), &[1, 2], 16, None)
            .unwrap();
        assert_eq!((first.id, second.id), (1, 2));
        let messages = written.messages(2);
        assert_eq!(messages[0].header.kind, Some(Kind::Request));
        assert_eq!(
            serde_json::from_slice::<Value>(&messages[1].body).unwrap(),
            json!({"method": "frame", "params": {"clip": 1, "frame": 2}})
        );
        assert_eq!(messages[1].payload, [1, 2]);
        // Answered in the other order, each answer goes to its request.
        plugin.message(Kind::Reply, 2, r#"{"frame": 2}"#, &[7; 16]);
        plugin.message(Kind::Reply, 1, r#"{"format": "fraw"}"#, &[]);
        let answer = connection.wait(&first, soon(), None).unwrap();
        assert_eq!(answer.body, br#"{"format": "fraw"}"#);
        let answer = connection.wait(&second, soon(), None).unwrap();
        assert_eq!(
            (answer.body.as_slice(), answer.payload.len()),
            (&br#"{"frame": 2}"#[..], 16)
        );
    }

    #[test]
    fn an_error_is_given_to_who_asked_and_the_connection_goes_on() {
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let ticket = connection.send("open", &json!({}), &[], 0, None).unwrap();
        plugin.message(Kind::Error, 1, r#"{"code": "not_found"}"#, &[]);
        assert_eq!(
            connection.wait(&ticket, soon(), None),
            Err(Failed::Refused(br#"{"code": "not_found"}"#.to_vec()))
        );
        let ticket = connection.send("open", &json!({}), &[], 0, None).unwrap();
        plugin.message(Kind::Reply, 2, "{}", &[]);
        assert!(connection.wait(&ticket, soon(), None).is_ok());
        assert_eq!(connection.closed(), None);
    }

    #[test]
    fn a_request_that_is_not_answered_in_time_is_given_up_and_its_late_answer_let_go() {
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let late = connection.send("frame", &json!({}), &[], 8, None).unwrap();
        let deadline = Instant::now() + Duration::from_millis(30);
        assert_eq!(
            connection.wait(&late, deadline, None),
            Err(Failed::TimedOut)
        );
        // The late answer, with its payload, is read and let go; the next request is answered.
        plugin.message(Kind::Reply, 1, "{}", &[0; 8]);
        let next = connection.send("frame", &json!({}), &[], 8, None).unwrap();
        plugin.message(Kind::Reply, 2, r#"{"frame": 5}"#, &[1; 8]);
        let answer = connection.wait(&next, soon(), None).unwrap();
        assert_eq!(answer.payload, [1; 8]);
        assert_eq!(connection.closed(), None);
    }

    #[test]
    fn a_request_that_is_cancelled_ends_at_once() {
        let (_plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let ticket = connection.send("frame", &json!({}), &[], 8, None).unwrap();
        let cancel = Cancel::new();
        let canceller = {
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                cancel.cancel();
            })
        };
        let started = Instant::now();
        assert_eq!(
            connection.wait(&ticket, soon(), Some(&cancel)),
            Err(Failed::Cancelled)
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        canceller.join().unwrap();
    }

    #[test]
    fn a_payload_over_what_was_asked_ends_the_connection_and_everyone_is_told() {
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let lied_to = connection.send("frame", &json!({}), &[], 8, None).unwrap();
        let other = connection.send("probe", &json!({}), &[], 0, None).unwrap();
        // 9 bytes where 8 were asked: nothing of the payload is read.
        plugin.message(Kind::Reply, 1, "{}", &[0; 9]);
        let why = "it wrote what is no message of the protocol: a payload of 9 bytes, where 8 is \
                   the most";
        assert_eq!(
            connection.wait(&lied_to, soon(), None),
            Err(Failed::Closed(why.into()))
        );
        assert_eq!(
            connection.wait(&other, soon(), None),
            Err(Failed::Closed(why.into()))
        );
        assert_eq!(connection.closed().as_deref(), Some(why));
        assert_eq!(
            connection.send("probe", &json!({}), &[], 0, None).err(),
            Some(Failed::Closed(why.into()))
        );
    }

    #[test]
    fn what_is_no_message_or_answers_no_request_ends_the_connection() {
        // A line of text where a message is to be.
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let ticket = connection.send("probe", &json!({}), &[], 0, None).unwrap();
        plugin
            .0
            .send(b"Initialising OpenCL on device 0...\n".to_vec())
            .unwrap();
        let Err(Failed::Closed(why)) = connection.wait(&ticket, soon(), None) else {
            panic!("the connection goes on");
        };
        assert!(
            why.starts_with(
                "it wrote what is no message of the protocol: what was read is no message"
            ),
            "{why}"
        );
        // An answer to a request that was never made.
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let ticket = connection.send("probe", &json!({}), &[], 0, None).unwrap();
        plugin.message(Kind::Reply, 77, "{}", &[]);
        let Err(Failed::Closed(why)) = connection.wait(&ticket, soon(), None) else {
            panic!("the connection goes on");
        };
        assert!(
            why.ends_with("an answer to the request 77, which was not made"),
            "{why}"
        );
        // A body beyond any body.
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let ticket = connection.send("probe", &json!({}), &[], 0, None).unwrap();
        let mut lying = wire::encode(Kind::Reply, 1, b"", b"").unwrap();
        lying[16..20].copy_from_slice(&(wire::LONGEST_BODY + 1).to_le_bytes());
        plugin.0.send(lying).unwrap();
        let Err(Failed::Closed(why)) = connection.wait(&ticket, soon(), None) else {
            panic!("the connection goes on");
        };
        assert!(why.contains("a body of 4194305 bytes"), "{why}");
    }

    #[test]
    fn a_plugin_that_ends_is_told_to_everyone_who_waits() {
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let ticket = connection.send("frame", &json!({}), &[], 8, None).unwrap();
        drop(plugin);
        assert_eq!(
            connection.wait(&ticket, soon(), None),
            Err(Failed::Closed("it ended".into()))
        );
    }

    #[test]
    fn events_are_told_and_what_a_later_version_sends_is_let_go() {
        let (plugin, input) = pipe();
        let told = Arc::new(Mutex::new(Vec::new()));
        let events: Events = {
            let told = Arc::clone(&told);
            Arc::new(move |event: &Value| lock(&told).push(event.clone()))
        };
        let written = Written::default();
        let connection = Connection::open(input, written.clone(), Some(events));
        let ticket = connection.send("probe", &json!({}), &[], 0, None).unwrap();
        plugin.message(
            Kind::Event,
            0,
            r#"{"event": "log", "message": "on CUDA"}"#,
            &[],
        );
        // A kind of a later version, with a payload; and a request of the plugin's own.
        let mut later = wire::encode(Kind::Event, 0, b"{}", &[1, 2, 3]).unwrap();
        later[4] = 9;
        plugin.0.send(later).unwrap();
        plugin.message(Kind::Request, 5, r#"{"method": "engine.info"}"#, &[]);
        plugin.message(Kind::Reply, 1, "{}", &[]);
        assert!(connection.wait(&ticket, soon(), None).is_ok());
        assert_eq!(
            *lock(&told),
            [json!({"event": "log", "message": "on CUDA"})]
        );
        // The request of the plugin is answered as one that is not known.
        let messages = written.messages(2);
        assert_eq!(
            (messages[1].header.kind, messages[1].header.id),
            (Some(Kind::Error), 5)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&messages[1].body).unwrap()["code"],
            "unsupported"
        );
        assert_eq!(connection.closed(), None);
    }

    #[test]
    fn no_more_requests_are_with_a_plugin_at_once_than_its_gate_lets_through() {
        let gate = Gate::new(2);
        let first = gate.enter(soon(), None).unwrap();
        let _second = gate.enter(soon(), None).unwrap();
        // A third waits for its time, and is told that the plugin is busy.
        let deadline = Instant::now() + Duration::from_millis(20);
        assert!(matches!(gate.enter(deadline, None), Err(Failed::Busy)));
        // Or is cancelled.
        let cancel = Cancel::new();
        cancel.cancel();
        assert!(matches!(
            gate.enter(soon(), Some(&cancel)),
            Err(Failed::Cancelled)
        ));
        // It goes through once another is done; and a request that was given up keeps its
        // place until its answer has come.
        let entered = Arc::new(AtomicUsize::new(0));
        let waiter = {
            let (gate, entered) = (Arc::clone(&gate), Arc::clone(&entered));
            std::thread::spawn(move || {
                let _permit = gate.enter(soon(), None).unwrap();
                entered.store(1, Ordering::Release);
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(entered.load(Ordering::Acquire), 0);
        drop(first);
        waiter.join().unwrap();
        assert_eq!(entered.load(Ordering::Acquire), 1);
    }

    #[test]
    fn a_request_that_was_given_up_keeps_its_place_until_its_answer_has_come() {
        let (plugin, input) = pipe();
        let connection = Connection::open(input, Written::default(), None);
        let gate = Gate::new(1);
        let permit = gate.enter(soon(), None).unwrap();
        let ticket = connection
            .send("frame", &json!({}), &[], 0, Some(permit))
            .unwrap();
        connection.give_up(ticket.id);
        let deadline = Instant::now() + Duration::from_millis(20);
        assert!(matches!(gate.enter(deadline, None), Err(Failed::Busy)));
        plugin.message(Kind::Error, 1, r#"{"code": "cancelled"}"#, &[]);
        assert!(gate.enter(soon(), None).is_ok());
    }
}
