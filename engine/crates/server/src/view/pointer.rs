//! What the pointer does on a view that takes it, told to the connection that asked
//! (`view.pointer`), as `view.pointer` notifications.
//!
//! Presses and releases are each told. Moves are told as fast as the client reads them: one is
//! queued once the one before it was written to the connection, and those that come meanwhile
//! only take the place of the one held, which is told before the next press or release, or a
//! moment later by a thread of its own (`columbina-pointer`), so that the last place the pointer
//! stopped at is always told. A client that reads slowly is told fewer moves, and is never closed
//! for them.
//!
//! A tool of the engine that runs on the picture itself (the tools of the Photo page, on the
//! photo monitor's thread) is given the pointer without a round trip through the page: its
//! [`Tap`], put on the sink that the pointer is told to, is handed every pointer before the
//! notification is made, moves not merged, for as long as the sink is that one. The tap belongs
//! to the sink, not to the monitor: once the sink is replaced, stopped or forgotten, the tap is
//! told that it lost the pointer, and the tool is unbound.
//!
//! Where the page tells the view what the pointer does over it (on macOS,
//! [`columbina_view::pointer::FROM_PAGE`]), the connection that the pointer is told to is also told
//! when the view takes the pointer for it and when it no longer does (`view.pointer_taken`): the
//! page then hands on what the pointer does over the viewer (`view.input`) and shows the cursor.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use columbina_view::{Cursor, Pointer, PointerKind};
use serde_json::json;

use super::Monitor;
use crate::queue;
use crate::rpc;

/// How often a move that is held is looked at, to be told once the one before was written.
const POLL: Duration = Duration::from_millis(4);

/// Who is told what the pointer does on each view.
#[derive(Clone)]
pub struct Pointers(Arc<Inner>);

struct Inner {
    sinks: Mutex<Sinks>,
    frames: crate::presentation::Registry,
    /// Wakes the thread that tells the moves held.
    wake: Condvar,
}

#[derive(Default)]
struct Sinks {
    instances: [Option<u64>; 2],
    sinks: [Option<Sink>; 2],
}

/// The connection told of the pointer on a view, and the cursor shown there.
struct Sink {
    connection: u64,
    sender: queue::Sender,
    cursor: Cursor,
    /// The number of the last move queued: once the writer has written as many, it is written.
    queued: Option<u64>,
    /// A move not told yet.
    held: Option<rpc::Line>,
    /// Whether the thread that tells the moves held was started.
    started: bool,
    /// What a tool of the engine bound to this pointer is given of it.
    tap: Option<Tap>,
}

/// What a tool of the engine is given of the pointer of a view while it is bound to it: every
/// pointer, and word once the pointer is no longer its own.
#[derive(Clone)]
pub struct Tap {
    /// Every pointer of the view while the sink is this one: moves not merged; never blocks.
    pub pointer: Handed,
    /// Called once, outside the sinks' lock, when the sink is replaced (`tell`), stopped (`stop`)
    /// or forgotten (`forget`): the tool is unbound then.
    pub lost: Arc<dyn Fn() + Send + Sync>,
}

/// What a tap is handed each pointer of the view by, with the instance of the view: a named
/// type, as clippy's `type_complexity` counts the whole of it as too much for a field.
pub type Handed = Arc<dyn Fn(u64, &Pointer) + Send + Sync>;

/// Tell each tap that its sink is gone: outside the sinks' lock, which a tap may take.
fn lose(taps: impl IntoIterator<Item = Tap>) {
    for tap in taps {
        (tap.lost)();
    }
}

/// Tell `sender` whether the view of `monitor` takes the pointer for it now, with `cursor`, or no
/// longer does (none), where the page tells the view what the pointer does over it.
fn tell_taken(sender: &queue::Sender, monitor: Monitor, cursor: Option<Cursor>) {
    if !columbina_view::pointer::FROM_PAGE {
        return;
    }
    let line = rpc::notification_line(
        "view.pointer_taken",
        &json!({
            "monitor": monitor,
            "on": cursor.is_some(),
            "cursor": cursor.map(Cursor::name),
        }),
    );
    let _ = sender.push(line);
}

impl Pointers {
    pub fn owner(&self, monitor: Monitor) -> Option<u64> {
        self.sinks().sinks[monitor.index()]
            .as_ref()
            .map(|s| s.connection)
    }

    pub fn new(frames: crate::presentation::Registry) -> Pointers {
        Pointers(Arc::new(Inner {
            sinks: Mutex::default(),
            frames,
            wake: Condvar::new(),
        }))
    }

    fn sinks(&self) -> MutexGuard<'_, Sinks> {
        self.0.sinks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replace the view but keep its owner/cursor. Already queued RPC lines cannot be
    /// recalled; the old instance remains on those lines for consumers to check.
    pub fn activate(&self, monitor: Monitor, instance: Option<u64>) {
        let mut sinks = self.sinks();
        sinks.instances[monitor.index()] = instance;
        if let Some(sink) = sinks.sinks[monitor.index()].as_mut() {
            sink.held = None;
            sink.queued = None;
        }
    }

    pub fn gone(&self, monitor: Monitor, instance: u64) {
        let mut sinks = self.sinks();
        if sinks.instances[monitor.index()] == Some(instance) {
            sinks.instances[monitor.index()] = None;
            if let Some(sink) = sinks.sinks[monitor.index()].as_mut() {
                sink.held = None;
                sink.queued = None;
            }
        }
    }

    /// Tell `connection` what the pointer does on the view of `monitor` from now on. A tap on the
    /// sink that this one replaces (whoever's it was) has lost the pointer.
    pub fn tell(
        &self,
        monitor: Monitor,
        connection: u64,
        sender: queue::Sender,
        cursor: Option<Cursor>,
    ) {
        self.0.frames.stop_input(monitor);
        let cursor = cursor.unwrap_or_default();
        let lost = {
            let mut sinks = self.sinks();
            let started = sinks.sinks.iter().flatten().any(|sink| sink.started);
            tell_taken(&sender, monitor, Some(cursor));
            let replaced = sinks.sinks[monitor.index()].replace(Sink {
                connection,
                sender,
                cursor,
                queued: None,
                held: None,
                started,
                tap: None,
            });
            replaced.and_then(|sink| {
                if sink.connection != connection {
                    tell_taken(&sink.sender, monitor, None);
                }
                sink.tap
            })
        };
        lose(lost);
    }

    /// Tell no one what the pointer does on the view of `monitor`; a tap on its sink has lost the
    /// pointer.
    pub fn stop(&self, monitor: Monitor) {
        let lost = self.sinks().sinks[monitor.index()].take().and_then(|sink| {
            tell_taken(&sink.sender, monitor, None);
            sink.tap
        });
        self.0.frames.stop_input(monitor);
        lose(lost);
    }

    /// Put `tap` on the sink of `monitor` where it is `connection`'s (false where it is not, or
    /// where no one is told, and nothing is put); none takes it off without calling `lost`, and a
    /// tap put in place of another takes its place without calling the other's.
    pub fn tap(&self, monitor: Monitor, connection: u64, tap: Option<Tap>) -> bool {
        let mut sinks = self.sinks();
        let Some(sink) = sinks.sinks[monitor.index()]
            .as_mut()
            .filter(|sink| sink.connection == connection)
        else {
            return false;
        };
        let before = std::mem::replace(&mut sink.tap, tap);
        drop(sinks);
        // The tap taken off is let go outside the lock, which what it holds may take.
        drop(before);
        true
    }

    /// The cursor of the view of `monitor`, where it takes the pointer.
    pub fn cursor(&self, monitor: Monitor) -> Option<Cursor> {
        self.sinks().sinks[monitor.index()]
            .as_ref()
            .map(|sink| sink.cursor)
    }

    /// Tell no more to `connection`, which ended: the monitors whose views took the pointer for
    /// it. A tap on a sink of its has lost the pointer.
    pub fn forget(&self, connection: u64) -> Vec<Monitor> {
        let mut sinks = self.sinks();
        let mut forgotten = Vec::new();
        let mut lost = Vec::new();
        for monitor in [Monitor::Source, Monitor::Timeline] {
            let slot = &mut sinks.sinks[monitor.index()];
            if slot
                .as_ref()
                .is_some_and(|sink| sink.connection == connection)
            {
                lost.extend(slot.take().and_then(|sink| sink.tap));
                forgotten.push(monitor);
            }
        }
        drop(sinks);
        for monitor in &forgotten {
            self.0.frames.stop_input(*monitor);
        }
        lose(lost);
        forgotten
    }

    /// What the pointer did on the view of `monitor`: given first to the tap of its sink, if it
    /// has one, as it is; then told to whoever asked, if anyone did. It is called on the view's
    /// thread of its window, and never waits.
    pub fn told(&self, monitor: Monitor, instance: u64, pointer: &Pointer) {
        let (owner, tap) = {
            let sinks = self.sinks();
            if sinks.instances[monitor.index()] != Some(instance) {
                return;
            }
            let Some(sink) = &sinks.sinks[monitor.index()] else {
                return;
            };
            (
                sink.connection,
                sink.tap.as_ref().map(|tap| Arc::clone(&tap.pointer)),
            )
        };
        // Outside the lock, every pointer: what the notifications merge, a tool of the engine
        // takes whole.
        if let Some(tap) = tap {
            tap(instance, pointer);
        }
        let snapshot = self
            .0
            .frames
            .observe(monitor, instance, pointer.presentation);
        let sequence = self
            .0
            .frames
            .input(monitor, owner, instance, *pointer, snapshot.clone());
        let mut value = written(monitor, instance, pointer, snapshot.as_deref());
        value["event"] = json!(sequence);
        let line = rpc::notification_line("view.pointer", &value);
        let mut sinks = self.sinks();
        if sinks.instances[monitor.index()] != Some(instance) {
            return;
        }
        let Some(sink) = sinks.sinks[monitor.index()].as_mut() else {
            return;
        };
        if sink.connection != owner {
            return;
        }
        if pointer.kind == PointerKind::Move {
            if sink
                .queued
                .is_none_or(|queued| sink.sender.written_count() >= queued)
            {
                sink.held = None;
                sink.queued = sink.sender.push_counted(line).ok();
            } else {
                sink.held = Some(line);
                if !sink.started {
                    sink.started = true;
                    drop(sinks);
                    self.start();
                    return;
                }
                drop(sinks);
                self.0.wake.notify_all();
            }
            return;
        }
        if let Some(held) = sink.held.take() {
            let _ = sink.sender.push(held);
        }
        sink.queued = None;
        let _ = sink.sender.push(line);
    }

    /// Start the thread that tells the moves held, once their turn comes.
    fn start(&self) {
        let inner = Arc::downgrade(&self.0);
        let _ = std::thread::Builder::new()
            .name("columbina-pointer".into())
            .spawn(move || loop {
                let Some(inner) = inner.upgrade() else { return };
                let mut sinks = inner.sinks.lock().unwrap_or_else(PoisonError::into_inner);
                let mut waiting = false;
                for sink in sinks.sinks.iter_mut().flatten() {
                    let Some(held) = sink.held.take() else {
                        continue;
                    };
                    if sink
                        .queued
                        .is_none_or(|queued| sink.sender.written_count() >= queued)
                    {
                        sink.queued = sink.sender.push_counted(held).ok();
                    } else {
                        sink.held = Some(held);
                        waiting = true;
                    }
                }
                let wait = if waiting {
                    POLL
                } else {
                    Duration::from_secs(1)
                };
                drop(
                    inner
                        .wake
                        .wait_timeout(sinks, wait)
                        .unwrap_or_else(PoisonError::into_inner),
                );
            });
    }
}

/// A pointer as `view.pointer` tells it.
fn written(
    monitor: Monitor,
    instance: u64,
    pointer: &Pointer,
    snapshot: Option<&crate::presentation::FrameSnapshot>,
) -> serde_json::Value {
    let buttons: Vec<&str> = [(1, "left"), (2, "right"), (4, "middle")]
        .into_iter()
        .filter(|(bit, _)| pointer.buttons & bit != 0)
        .map(|(_, name)| name)
        .collect();
    json!({
        "monitor": monitor,
        "instance": instance,
        "presentation": crate::presentation::written(pointer.presentation),
        "snapshot": snapshot.map(crate::presentation::FrameSnapshot::written),
        "kind": pointer.kind.name(),
        "button": pointer.button.map(columbina_view::Button::name),
        "buttons": buttons,
        "delta": pointer.delta,
        "clicks": pointer.clicks,
        "middle_moved": pointer.middle_moved,
        "x": pointer.picture.map(|(x, _)| x),
        "y": pointer.picture.map(|(_, y)| y),
        "inside": pointer.inside,
        "window": { "x": pointer.window.0, "y": pointer.window.1 },
        "shift": pointer.shift,
        "ctrl": pointer.ctrl,
        "alt": pointer.alt,
        "pen": pointer.pen.map(|pen| json!({
            "pressure": pen.pressure,
            "tilt": pen.tilt,
            "eraser": pen.eraser,
            "barrel": pen.barrel,
        })),
    })
}

#[cfg(test)]
mod tests {
    // Values of these tests that are guesses until they are run:
    //
    // | test                                   | guessed                                       |
    // |----------------------------------------|-----------------------------------------------|
    // | a_tap_is_given_every_pointer_...,      | 5 s (`tap_into`): how long the sinks may      |
    // | a_tap_is_lost_once_...                 | stay locked by another thread before a call   |
    // |                                        | of the tap counts as made under the lock      |

    use super::*;
    use columbina_view::{Button, Pen};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    fn pointer(kind: PointerKind, x: f64) -> Pointer {
        Pointer {
            presentation: None,
            kind,
            button: (kind != PointerKind::Move).then_some(Button::Left),
            buttons: u8::from(kind != PointerKind::Up),
            delta: 0,
            clicks: u8::from(kind == PointerKind::Down),
            middle_moved: false,
            picture: Some((x, 2.5)),
            inside: true,
            window: (1, 2),
            shift: true,
            ctrl: false,
            alt: false,
            pen: None,
        }
    }

    /// The pointers told, but whether the view takes the pointer ([`taken`] has that).
    fn read(receiver: &mut queue::Receiver) -> Vec<serde_json::Value> {
        let mut read = Vec::new();
        while let Some(line) = receiver.try_recv() {
            let value: serde_json::Value = serde_json::from_slice(line.as_ref()).unwrap();
            if value["method"] == "view.pointer_taken" {
                continue;
            }
            assert_eq!(value["method"], "view.pointer");
            read.push(value["params"].clone());
        }
        read
    }

    /// What was told of whether the view takes the pointer, and nothing else.
    fn taken(receiver: &mut queue::Receiver) -> Vec<serde_json::Value> {
        let mut taken = Vec::new();
        while let Some(line) = receiver.try_recv() {
            let value: serde_json::Value = serde_json::from_slice(line.as_ref()).unwrap();
            assert_eq!(value["method"], "view.pointer_taken");
            taken.push(value["params"].clone());
        }
        taken
    }

    #[test]
    fn where_the_page_tells_the_pointer_its_owner_is_told_when_the_view_takes_it() {
        let limits = queue::Limits {
            messages: 100,
            bytes: 1 << 20,
        };
        let (first, mut first_told) = queue::queue(limits);
        let (second, mut second_told) = queue::queue(limits);
        let pointers = Pointers::new(crate::presentation::Registry::default());
        let on = |cursor: &str| json!({"monitor": "timeline", "on": true, "cursor": cursor});
        let off = json!({"monitor": "timeline", "on": false, "cursor": null});
        let told = |first: &mut queue::Receiver, second: &mut queue::Receiver| {
            (taken(first), taken(second))
        };
        let nothing = Vec::<serde_json::Value>::new;
        pointers.tell(Monitor::Timeline, 7, first.clone(), Some(Cursor::Crosshair));
        let expected = if columbina_view::pointer::FROM_PAGE {
            (vec![on("crosshair")], nothing())
        } else {
            (nothing(), nothing())
        };
        assert_eq!(told(&mut first_told, &mut second_told), expected);
        // Its cursor changed for the same connection: told the new one, and nothing else.
        pointers.tell(Monitor::Timeline, 7, first.clone(), None);
        let expected = if columbina_view::pointer::FROM_PAGE {
            (vec![on("arrow")], nothing())
        } else {
            (nothing(), nothing())
        };
        assert_eq!(told(&mut first_told, &mut second_told), expected);
        // Taken for another connection: the one before is told that it is no longer its own.
        pointers.tell(Monitor::Timeline, 8, second.clone(), Some(Cursor::None));
        let expected = if columbina_view::pointer::FROM_PAGE {
            (vec![off.clone()], vec![on("none")])
        } else {
            (nothing(), nothing())
        };
        assert_eq!(told(&mut first_told, &mut second_told), expected);
        // Let go.
        pointers.stop(Monitor::Timeline);
        let expected = if columbina_view::pointer::FROM_PAGE {
            (nothing(), vec![off])
        } else {
            (nothing(), nothing())
        };
        assert_eq!(told(&mut first_told, &mut second_told), expected);
        // A connection that ended is told nothing.
        pointers.tell(Monitor::Timeline, 8, second, None);
        taken(&mut second_told);
        assert_eq!(pointers.forget(8), vec![Monitor::Timeline]);
        assert_eq!(
            told(&mut first_told, &mut second_told),
            (nothing(), nothing())
        );
    }

    #[test]
    fn pointer_keeps_the_successful_presentation_identity_and_map() {
        let mut event = pointer(PointerKind::Down, 2.0);
        event.presentation = Some(columbina_view::Presentation {
            serial: 19,
            tag: Some(71),
            map: columbina_view::Viewport::Fit.map((320, 180), (640, 360), 0),
        });
        let value = written(Monitor::Timeline, 3, &event, None);
        assert_eq!(value["presentation"]["serial"], 19);
        assert_eq!(value["presentation"]["tag"], 71);
        assert_eq!(value["presentation"]["map"]["picture"], json!([640, 360]));
        assert_eq!(value["x"], 2.0);
        assert_eq!(value["instance"], 3);
        assert_eq!(value["snapshot"], serde_json::Value::Null);
    }

    #[test]
    fn a_wheel_flushes_the_last_held_move_and_never_loses_high_precision_deltas() {
        let pointers = Pointers::new(crate::presentation::Registry::default());
        let (sender, mut receiver) = queue::queue(queue::Limits {
            messages: 100,
            bytes: 1 << 20,
        });
        pointers.activate(Monitor::Timeline, Some(1));
        pointers.tell(Monitor::Timeline, 7, sender, None);
        let mut event = pointer(PointerKind::Down, 10.0);
        event.button = Some(Button::Middle);
        event.buttons = 4;
        pointers.told(Monitor::Timeline, 1, &event);
        event.kind = PointerKind::Move;
        event.button = None;
        event.middle_moved = true;
        event.picture = Some((20.0, 2.5));
        pointers.told(Monitor::Timeline, 1, &event);
        event.picture = Some((30.0, 2.5));
        pointers.told(Monitor::Timeline, 1, &event);
        event.picture = Some((10.0, 2.5));
        pointers.told(Monitor::Timeline, 1, &event);
        event.kind = PointerKind::Wheel;
        for delta in [30, -30, 120, -120] {
            event.delta = delta;
            pointers.told(Monitor::Timeline, 1, &event);
        }
        event.kind = PointerKind::Up;
        event.button = Some(Button::Middle);
        event.buttons = 0;
        pointers.told(Monitor::Timeline, 1, &event);
        let told = read(&mut receiver);
        assert_eq!(
            told.iter()
                .map(|p| p["kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["down", "move", "move", "wheel", "wheel", "wheel", "wheel", "up"]
        );
        assert_eq!(told[2]["x"], 10.0);
        assert_eq!(told[2]["middle_moved"], true);
        assert_eq!(told.last().unwrap()["middle_moved"], true);
        assert_eq!(
            told[3..7]
                .iter()
                .map(|p| p["delta"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [30, -30, 120, -120]
        );
    }

    #[test]
    fn old_reporters_and_held_moves_cannot_enter_the_new_instance() {
        let pointers = Pointers::new(crate::presentation::Registry::default());
        let (sender, mut receiver) = queue::queue(queue::Limits {
            messages: 100,
            bytes: 1 << 20,
        });
        pointers.activate(Monitor::Timeline, Some(1));
        pointers.tell(Monitor::Timeline, 7, sender, None);
        pointers.told(Monitor::Timeline, 1, &pointer(PointerKind::Move, 1.0));
        pointers.told(Monitor::Timeline, 1, &pointer(PointerKind::Move, 2.0));
        // The already queued first move remains honestly attributed to the old instance.
        pointers.activate(Monitor::Timeline, Some(2));
        pointers.gone(Monitor::Timeline, 1);
        pointers.told(Monitor::Timeline, 1, &pointer(PointerKind::Down, 3.0));
        pointers.told(Monitor::Timeline, 2, &pointer(PointerKind::Down, 4.0));
        let told = read(&mut receiver);
        assert_eq!(told.len(), 2);
        assert_eq!(told[0]["instance"], 1);
        assert_eq!(told[1]["instance"], 2);
        assert_eq!(told[1]["x"], 4.0);
    }

    #[test]
    fn moves_wait_for_the_one_before_to_be_written_and_the_last_is_always_told() {
        let (sender, mut receiver) = queue::queue(queue::Limits {
            messages: 100,
            bytes: 1 << 20,
        });
        let pointers = Pointers::new(crate::presentation::Registry::default());
        pointers.activate(Monitor::Timeline, Some(3));
        pointers.activate(Monitor::Source, Some(4));
        // No one asked: nothing is told.
        pointers.told(Monitor::Timeline, 3, &pointer(PointerKind::Down, 1.0));
        pointers.tell(Monitor::Timeline, 7, sender, Some(Cursor::Crosshair));
        assert_eq!(pointers.cursor(Monitor::Timeline), Some(Cursor::Crosshair));
        pointers.told(Monitor::Timeline, 3, &pointer(PointerKind::Down, 1.0));
        for x in 2..10 {
            pointers.told(
                Monitor::Timeline,
                3,
                &pointer(PointerKind::Move, f64::from(x)),
            );
        }
        // The press, and the first move: the others wait for it to be written.
        let told = read(&mut receiver);
        assert_eq!(told.len(), 2);
        assert_eq!(told[0]["kind"], "down");
        assert_eq!(told[0]["button"], "left");
        assert_eq!(told[0]["buttons"], json!(["left"]));
        assert_eq!(told[0]["shift"], true);
        assert_eq!(told[1]["kind"], "move");
        assert_eq!(told[1]["x"], 2.0);
        assert_eq!(told[1]["button"], serde_json::Value::Null);
        // The release tells the move held, the last one, first.
        pointers.told(Monitor::Timeline, 3, &pointer(PointerKind::Up, 9.5));
        let told = read(&mut receiver);
        assert_eq!(told.len(), 2);
        assert_eq!(
            (told[0]["kind"].clone(), told[0]["x"].clone()),
            (json!("move"), json!(9.0))
        );
        assert_eq!(told[1]["kind"], "up");
        assert_eq!(told[1]["buttons"], json!([]));
        assert_eq!(told[1]["monitor"], "timeline");
        // Another monitor, and a connection forgotten.
        pointers.told(Monitor::Source, 4, &pointer(PointerKind::Down, 1.0));
        assert_eq!(read(&mut receiver), Vec::<serde_json::Value>::new());
        assert_eq!(pointers.forget(8), Vec::<Monitor>::new());
        assert_eq!(pointers.forget(7), vec![Monitor::Timeline]);
        pointers.told(Monitor::Timeline, 3, &pointer(PointerKind::Down, 1.0));
        assert_eq!(read(&mut receiver), Vec::<serde_json::Value>::new());
    }

    #[test]
    fn a_pointer_is_written_with_what_its_pen_told_and_null_for_the_mouse() {
        let mut event = pointer(PointerKind::Move, 2.0);
        assert_eq!(
            written(Monitor::Timeline, 3, &event, None)["pen"],
            serde_json::Value::Null
        );
        event.pen = Some(Pen {
            pressure: 0.25,
            tilt: [-30.0, 45.0],
            eraser: true,
            barrel: false,
        });
        assert_eq!(
            written(Monitor::Timeline, 3, &event, None)["pen"],
            json!({"pressure": 0.25, "tilt": [-30.0, 45.0], "eraser": true, "barrel": false})
        );
        event.pen = Some(Pen::TOUCH);
        assert_eq!(
            written(Monitor::Timeline, 3, &event, None)["pen"],
            json!({"pressure": 1.0, "tilt": [0.0, 0.0], "eraser": false, "barrel": false})
        );
    }

    /// What a tap was given and told: the instance and the pointer of each call, in order; how
    /// many times it lost the pointer; and how many of its calls came while the sinks were
    /// locked, which is to be none.
    #[derive(Default)]
    struct Taken {
        given: Mutex<Vec<(u64, Pointer)>>,
        lost: AtomicUsize,
        locked: AtomicUsize,
    }

    /// The instance, the kind and the place of each pointer that a tap was given.
    type Given = Vec<(u64, PointerKind, Option<(f64, f64)>)>;

    impl Taken {
        fn given(&self) -> Given {
            self.given
                .lock()
                .unwrap()
                .iter()
                .map(|(instance, pointer)| (*instance, pointer.kind, pointer.picture))
                .collect()
        }

        fn lost(&self) -> usize {
            self.lost.load(Ordering::SeqCst)
        }
    }

    /// A tap that keeps in `taken` what it is given and told.
    fn tap_into(pointers: &Pointers, taken: &Arc<Taken>) -> Tap {
        let inner = Arc::downgrade(&pointers.0);
        // Whether the sinks stay locked: the thread that tells the moves held takes the lock for
        // a moment now and then, which may be long on a busy machine, and the caller's thread for
        // as long as it calls.
        let locked = move || {
            inner.upgrade().is_some_and(|inner| {
                let until = Instant::now() + Duration::from_secs(5);
                while inner.sinks.try_lock().is_err() {
                    if Instant::now() >= until {
                        return true;
                    }
                    std::thread::yield_now();
                }
                false
            })
        };
        let pointer = {
            let taken = Arc::clone(taken);
            let locked = locked.clone();
            move |instance: u64, pointer: &Pointer| {
                if locked() {
                    taken.locked.fetch_add(1, Ordering::SeqCst);
                }
                taken.given.lock().unwrap().push((instance, *pointer));
            }
        };
        let lost = {
            let taken = Arc::clone(taken);
            move || {
                if locked() {
                    taken.locked.fetch_add(1, Ordering::SeqCst);
                }
                taken.lost.fetch_add(1, Ordering::SeqCst);
            }
        };
        Tap {
            pointer: Arc::new(pointer),
            lost: Arc::new(lost),
        }
    }

    #[test]
    fn a_tap_is_given_every_pointer_outside_the_lock_while_the_notifications_merge_moves() {
        let pointers = Pointers::new(crate::presentation::Registry::default());
        let (sender, mut receiver) = queue::queue(queue::Limits {
            messages: 100,
            bytes: 1 << 20,
        });
        pointers.activate(Monitor::Timeline, Some(3));
        pointers.tell(Monitor::Timeline, 7, sender, Some(Cursor::None));
        assert_eq!(pointers.cursor(Monitor::Timeline), Some(Cursor::None));
        let taken = Arc::new(Taken::default());
        assert!(pointers.tap(Monitor::Timeline, 7, Some(tap_into(&pointers, &taken))));
        pointers.told(Monitor::Timeline, 3, &pointer(PointerKind::Down, 1.0));
        for x in 2..10 {
            pointers.told(
                Monitor::Timeline,
                3,
                &pointer(PointerKind::Move, f64::from(x)),
            );
        }
        pointers.told(Monitor::Timeline, 3, &pointer(PointerKind::Up, 9.5));
        // A pointer of a view that was replaced is no one's.
        pointers.told(Monitor::Timeline, 2, &pointer(PointerKind::Move, 20.0));
        // The tap: each pointer of the view, in order, with its instance.
        let mut wanted: Given = vec![(3, PointerKind::Down, Some((1.0, 2.5)))];
        wanted.extend((2..10).map(|x| (3, PointerKind::Move, Some((f64::from(x), 2.5)))));
        wanted.push((3, PointerKind::Up, Some((9.5, 2.5))));
        assert_eq!(taken.given(), wanted);
        assert_eq!(taken.lost(), 0);
        assert_eq!(taken.locked.load(Ordering::SeqCst), 0);
        // The notifications: the press, the first move, the last move held, the release.
        let told: Vec<_> = read(&mut receiver)
            .iter()
            .map(|told| (told["kind"].clone(), told["x"].clone()))
            .collect();
        assert_eq!(
            told,
            [
                (json!("down"), json!(1.0)),
                (json!("move"), json!(2.0)),
                (json!("move"), json!(9.0)),
                (json!("up"), json!(9.5)),
            ]
        );
    }

    #[test]
    fn a_tap_is_lost_once_as_its_sink_is_replaced_stopped_or_forgotten_and_never_taken_off() {
        let pointers = Pointers::new(crate::presentation::Registry::default());
        let (sender, _receiver) = queue::queue(queue::Limits {
            messages: 100,
            bytes: 1 << 20,
        });
        pointers.activate(Monitor::Timeline, Some(1));
        let taken = Arc::new(Taken::default());
        let nothing = Given::new();
        // Where no one is told, or the sink is another connection's, nothing is put.
        assert!(!pointers.tap(Monitor::Timeline, 7, Some(tap_into(&pointers, &taken))));
        pointers.tell(Monitor::Timeline, 7, sender.clone(), Some(Cursor::None));
        assert!(!pointers.tap(Monitor::Timeline, 8, Some(tap_into(&pointers, &taken))));
        assert!(!pointers.tap(Monitor::Source, 7, Some(tap_into(&pointers, &taken))));
        pointers.told(Monitor::Timeline, 1, &pointer(PointerKind::Down, 1.0));
        assert_eq!(taken.given(), nothing);
        assert_eq!(taken.lost(), 0);
        // Another connection's view.pointer (or window.bind) replaces the sink: lost, once.
        assert!(pointers.tap(Monitor::Timeline, 7, Some(tap_into(&pointers, &taken))));
        pointers.tell(Monitor::Timeline, 8, sender.clone(), None);
        assert_eq!(taken.lost(), 1);
        // The new sink has no tap; the same connection asking again replaces it as well.
        pointers.told(Monitor::Timeline, 1, &pointer(PointerKind::Move, 2.0));
        assert_eq!(taken.given(), nothing);
        assert!(pointers.tap(Monitor::Timeline, 8, Some(tap_into(&pointers, &taken))));
        pointers.tell(Monitor::Timeline, 8, sender.clone(), None);
        assert_eq!(taken.lost(), 2);
        // Stopped: lost once; stopped again, nothing more.
        assert!(pointers.tap(Monitor::Timeline, 8, Some(tap_into(&pointers, &taken))));
        pointers.stop(Monitor::Timeline);
        pointers.stop(Monitor::Timeline);
        assert_eq!(taken.lost(), 3);
        // Forgotten with its connection, once; another connection's end loses nothing.
        pointers.tell(Monitor::Timeline, 9, sender.clone(), None);
        assert!(pointers.tap(Monitor::Timeline, 9, Some(tap_into(&pointers, &taken))));
        assert_eq!(pointers.forget(7), Vec::<Monitor>::new());
        assert_eq!(taken.lost(), 3);
        assert_eq!(pointers.forget(9), vec![Monitor::Timeline]);
        assert_eq!(taken.lost(), 4);
        // Put in place of another, or taken off: never lost, and given nothing once off.
        pointers.tell(Monitor::Timeline, 9, sender, None);
        assert!(pointers.tap(Monitor::Timeline, 9, Some(tap_into(&pointers, &taken))));
        assert!(pointers.tap(Monitor::Timeline, 9, Some(tap_into(&pointers, &taken))));
        assert!(pointers.tap(Monitor::Timeline, 9, None));
        pointers.told(Monitor::Timeline, 1, &pointer(PointerKind::Move, 3.0));
        pointers.stop(Monitor::Timeline);
        assert_eq!(taken.lost(), 4);
        assert_eq!(taken.given(), nothing);
        // Each call came with the sinks let go.
        assert_eq!(taken.locked.load(Ordering::SeqCst), 0);
    }
}
