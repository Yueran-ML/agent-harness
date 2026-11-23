//! The editing of a large project through the engine's own path, counted: how often the whole
//! project is copied for each transaction, and how many bytes every client is told, as
//! numbers that do not depend on how busy the machine is.
//!
//! It is the state of an engine with a saver and one client that reads nothing until it is
//! asked, and no view: so the copy that the monitor of a timeline takes of every change
//! (`play/timeline.rs`, one more for each transaction while a timeline is loaded) and that of
//! the monitor of photos (`play/mod.rs`, one more while a photo is shown) are not counted
//! here. Each change is applied as `transaction.apply` applies it, and each undo and redo as
//! `history.undo` and `history.redo` do.
//!
//! The numbers of today are upper bounds, in the table [`Today`], each with the task of phase 6
//! that is to lower it and what it is to come to. The test of the middle size runs with the
//! others; that of a film (`L`) copies more than a gigabyte for every change today, and is run
//! by name, in a release build:
//!
//! ```text
//! cargo test --release -p columbina-server --bin columbina-engine session::counts -- --include-ignored --nocapture
//! ```

use columbina_model::count;
use columbina_model::samples::bounds::Bounds;
use columbina_model::samples::large::{Size, Spec, Unshared};
use columbina_model::samples::session::{session, Step, WHEEL};
use columbina_store::samples::write_large;

use super::*;

/// The seed of the projects of the benchmarks.
const SEED: u64 = 6;

/// Today's numbers for one size: each the most that the test may measure.
struct Today {
    /// Copies of the whole project for one transaction: one that it can be taken back by,
    /// and one for the saver. P2 (snapshot sharing): 1, the saver and every reader sharing
    /// what the history holds.
    copies_a_change: u64,
    /// Copies of the whole project for an undo or a redo: as for a transaction. P2: 1.
    copies_a_step_back: u64,
    /// Bytes of the notification of a trim. Small today: to be kept so.
    told_a_trim: u64,
    /// Bytes of the notification of a ripple delete, which carries each clip that it cuts in
    /// two. To be kept.
    told_a_ripple: u64,
    /// Bytes of the notification of a move. To be kept.
    told_a_move: u64,
    /// Bytes of all the notifications of the drag of the wheel, 60 transactions, however many
    /// lines they are told in. To be kept.
    told_the_wheel: u64,
    /// Bytes of the notification of the undo of the whole drag, and of its redo. To be kept.
    told_a_step_back: u64,
    /// Timelines, tracks and clips of the project after a trim, a move, the whole drag of the
    /// wheel, an undo or a redo that are not those of the project before it, the same in
    /// memory (P7, structure sharing): the path that the change took, a handful whatever the
    /// size of the project. Before P7, every one.
    unshared_a_change: u64,
    /// As `unshared_a_change`, after the ripple delete, which moves every clip after the cut.
    unshared_a_ripple: u64,
    /// Media and photos not shared after any step: none, since no step changes them.
    unshared_media: u64,
}

/// The middle size.
const M: Today = Today {
    copies_a_change: 1,       // 1 at the first run (2026-11-21)
    copies_a_step_back: 1,    // 1 at the first run (2026-11-21)
    told_a_trim: 2_500,       // from reading, to be set by the first run
    told_a_ripple: 600_000,   // from reading, to be set by the first run
    told_a_move: 6_000,       // 4680 at the first run (2026-11-21)
    told_the_wheel: 80_000,   // from reading, to be set by the first run
    told_a_step_back: 70_000, // from reading, to be set by the first run
    unshared_a_change: 8,     // a guess from reading, to be set by the first run
    unshared_a_ripple: 1_600, // a guess from reading, to be set by the first run
    unshared_media: 0,        // a guess from reading, to be set by the first run
};

/// A film.
const L: Today = Today {
    copies_a_change: 2,       // from reading, to be set by the first run
    copies_a_step_back: 2,    // from reading, to be set by the first run
    told_a_trim: 2_500,       // from reading, to be set by the first run
    told_a_ripple: 1_600_000, // from reading, to be set by the first run
    told_a_move: 2_500,       // from reading, to be set by the first run
    told_the_wheel: 80_000,   // from reading, to be set by the first run
    told_a_step_back: 70_000, // from reading, to be set by the first run
    unshared_a_change: 8,     // a guess from reading, to be set by the first run
    unshared_a_ripple: 6_000, // a guess from reading, to be set by the first run
    unshared_media: 0,        // a guess from reading, to be set by the first run
};

/// The bytes of the lines that wait for the client, which are then taken off its queue.
fn told(client: &mut queue::Receiver) -> u64 {
    let mut bytes = 0;
    while let Some(line) = client.try_recv() {
        bytes += u64::try_from(line.len()).unwrap();
    }
    bytes
}

/// Apply one change as `transaction.apply` does, as part of the gesture `gesture` if one is
/// given, which it ends where it says so.
fn apply(state: &mut State, change: &Value, gesture: Option<(&str, bool)>) {
    let mut inputs: Vec<names::Input> = vec![serde_json::from_value(change.clone()).unwrap()];
    let names = names::prepare(&mut inputs).unwrap();
    let changes = inputs.into_iter().map(|input| input.change).collect();
    let now = Instant::now();
    state.end_idle_gesture(now);
    state
        .apply_prepared(changes, names, Kind::Desktop, gesture, now)
        .unwrap();
}

/// Take a step back or forth as `history.undo` and `history.redo` do.
fn step_back(state: &mut State, undo: bool) {
    let step = if undo {
        state.history.undo("desktop")
    } else {
        state.history.redo("desktop")
    };
    state.gesture_last = None;
    state.flush();
    let applied = step.expect("a step to take").unwrap();
    state.publish(&applied);
}

/// Do the session on a project of `size` in the state of an engine, and hold each step to
/// `today`.
fn edit(size: Size, today: &Today) {
    let dir = tempfile::tempdir().unwrap();
    let (store, project) = write_large(dir.path(), &Spec::of(size), SEED).unwrap();
    let steps = session(&project);
    let saver = Saver::new(store, |_| {}).unwrap();
    let limits = Limits {
        messages: 4096,
        bytes: 256 << 20,
    };
    let (sender, mut client) = queue::queue(limits);
    let (stop, _stopped) = watch::channel(false);
    let peer = Peer {
        kind: Kind::Desktop,
        queue: sender,
        stop,
    };
    let mut state = State {
        history: History::new(project),
        saver: Some(saver),
        peers: HashMap::from([(1, peer)]),
        ..super::tests::state()
    };
    let mut bounds = Bounds::of(format!("engine: the session on {}", size.name()));
    for step in &steps {
        // The project before the step, to count what the step leaves shared with it.
        let earlier = state.history.snapshot();
        let before = count::here();
        let (name, copies_most, told_most) = match step {
            Step::Change { name, change } => {
                apply(&mut state, change, None);
                let most = match *name {
                    "trim" => today.told_a_trim,
                    "ripple" => today.told_a_ripple,
                    _ => today.told_a_move,
                };
                (*name, today.copies_a_change, most)
            }
            Step::Gesture { name, changes } => {
                for (at, change) in changes.iter().enumerate() {
                    let end = at + 1 == changes.len();
                    apply(&mut state, change, Some(("1:wheel", end)));
                }
                let turns = u64::from(WHEEL);
                (*name, turns * today.copies_a_change, today.told_the_wheel)
            }
            Step::Undo | Step::Redo => {
                step_back(&mut state, *step == Step::Undo);
                (
                    step.name(),
                    today.copies_a_step_back,
                    today.told_a_step_back,
                )
            }
            // The saver keeps the latest project as each change is made: what a save writes
            // is counted by the store.
            Step::Save => continue,
        };
        let copies = count::here().since(before).copies;
        bounds.hold(format!("copies of the {name}"), copies, copies_most);
        let unshared = Unshared::of(&earlier, state.history.project());
        let unshared_most = if name == "ripple" {
            today.unshared_a_ripple
        } else {
            today.unshared_a_change
        };
        bounds.hold(
            format!("timelines, tracks and clips not shared after the {name}"),
            unshared.of_timelines(),
            unshared_most,
        );
        bounds.hold(
            format!("media and photos not shared after the {name}"),
            unshared.media + unshared.photos,
            today.unshared_media,
        );
        bounds.hold(
            format!("bytes told of the {name}"),
            told(&mut client),
            told_most,
        );
    }
    assert_eq!(state.history.revision(), 65);
    // The saver saves what is left as it is let go, before the directory is.
    drop(state);
    bounds.finish();
}

#[test]
fn the_engine_copies_and_tells_no_more_than_today_for_the_session_on_the_middle_size() {
    edit(Size::M, &M);
}

#[test]
#[ignore = "a film is copied whole twice for every change today: run by name, in a release build"]
fn the_engine_copies_and_tells_no_more_than_today_for_the_session_on_a_film() {
    edit(Size::L, &L);
}
