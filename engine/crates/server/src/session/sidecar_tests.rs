//! The sidecars of camera raw as the session has them written: a revision that sets what media
//! sets writes its sidecar once, after the quiet time; with the switch off, none is written; a
//! change of the agent writes none; a sidecar that cannot be written is told to every client
//! once. None of these has been run yet.
//!
//! The one time of these tests is [`SHORT`], the quiet time of the writer, as in the tests of
//! the writer itself (`sidecars_tests.rs`): a guess until they are run on a machine that is busy.

use columbina_model::raw::CameraRaw;

use crate::sidecars::Sidecars;

use super::*;

/// The quiet time of the tests.
const SHORT: Duration = Duration::from_millis(200);

/// What was written: the file, and the settings, in the order that they were written in.
type Written = Arc<std::sync::Mutex<Vec<(PathBuf, CameraRaw)>>>;

/// What writes the sidecars in these tests: it keeps what it would have written, or fails with
/// `fails` as a volume that cannot be written to does; and what it wrote.
fn writer(fails: bool) -> (Box<crate::sidecars::Write>, Written) {
    let written = Written::default();
    let write = {
        let written = Arc::clone(&written);
        move |path: &Path, settings: &CameraRaw| {
            if fails {
                return Err(MediaError::Io(std::io::Error::from(
                    std::io::ErrorKind::PermissionDenied,
                )));
            }
            written
                .lock()
                .unwrap()
                .push((path.to_owned(), settings.clone()));
            Ok(())
        }
    };
    (Box::new(write), written)
}

/// The state of a session on the sample, without workers, whose sidecars are written with
/// `write` and of which nothing is told.
fn state_writing(write: Box<crate::sidecars::Write>) -> State {
    let sidecars = Sidecars::new(SHORT, write, Box::new(|_: crate::sidecars::Failed| {})).unwrap();
    State {
        sidecars: Some(sidecars),
        ..super::tests::state()
    }
}

/// Have the client of the kind `kind` set what the first media of the project sets, as
/// `transaction.apply` does; and give the id of that media.
fn set_exposure(state: &mut State, kind: Kind, exposure: f64) -> String {
    let media = state.history.project().media[0].id.clone();
    let op = json!({"op": "set_media_raw", "id": media, "raw": {"exposure": exposure}});
    state
        .apply_worked_out_locked(kind, None, None, Instant::now(), |_| Ok(vec![op]))
        .unwrap();
    media
}

/// Wait until the sidecars of `state` have written what is due.
fn settle(state: &State) {
    state.sidecars.as_ref().unwrap().settle();
}

#[test]
fn a_revision_that_sets_what_media_sets_writes_its_sidecar_once_after_the_quiet_time() {
    let (write, written) = writer(false);
    let mut state = state_writing(write);

    // Three changes one after another, as a control that is dragged sends them.
    let at = Instant::now();
    for step in 1..=3 {
        set_exposure(&mut state, Kind::Desktop, f64::from(step) / 2.0);
    }
    settle(&state);

    let path = PathBuf::from(&state.history.project().media[0].path);
    let written = written.lock().unwrap();
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(written[0].0, path);
    assert_eq!(
        written[0].1,
        serde_json::from_value::<CameraRaw>(json!({"exposure": 1.5})).unwrap()
    );
    // Not before the quiet time had passed since the last of them.
    assert!(at.elapsed() >= SHORT);
}

#[test]
fn a_step_back_that_changes_what_media_sets_writes_its_sidecar_again() {
    let (write, written) = writer(false);
    let mut state = state_writing(write);
    set_exposure(&mut state, Kind::Desktop, 0.5);
    settle(&state);

    let step = state.history.undo("desktop").unwrap().unwrap();
    state.publish(&step);
    settle(&state);

    let written = written.lock().unwrap();
    assert_eq!(written.len(), 2, "{written:?}");
    // The sample sets nothing of its media: the sidecar then says none.
    assert_eq!(written[1].1, CameraRaw::default());
}

#[test]
fn with_the_switch_off_no_sidecar_is_written() {
    let (write, written) = writer(false);
    let mut state = state_writing(write);
    assert!(state.configure_sidecars(None));

    assert!(!state.configure_sidecars(Some(false)));
    set_exposure(&mut state, Kind::Desktop, 0.5);
    settle(&state);
    std::thread::sleep(SHORT * 3);
    assert_eq!(written.lock().unwrap().len(), 0);

    // On again, the next change is written.
    assert!(state.configure_sidecars(Some(true)));
    set_exposure(&mut state, Kind::Desktop, 1.0);
    settle(&state);
    assert_eq!(written.lock().unwrap().len(), 1);
}

#[test]
fn a_change_of_the_agent_or_of_the_command_line_writes_no_sidecar() {
    let (write, written) = writer(false);
    let mut state = state_writing(write);

    let media = set_exposure(&mut state, Kind::Agent, 0.5);
    set_exposure(&mut state, Kind::Cli, 1.0);
    settle(&state);
    std::thread::sleep(SHORT * 3);

    assert_eq!(written.lock().unwrap().len(), 0);
    // The project holds what they set all the same.
    let kept = state.history.project().media.iter().find(|m| m.id == media);
    assert_eq!(
        kept.and_then(|media| media.raw.clone()),
        Some(serde_json::from_value::<CameraRaw>(json!({"exposure": 1.0})).unwrap())
    );
}

#[test]
fn an_engine_without_a_writer_of_sidecars_says_that_none_are_written() {
    let mut state = super::tests::state();
    assert!(!state.configure_sidecars(Some(true)));
    // A change of media is done all the same.
    set_exposure(&mut state, Kind::Desktop, 0.5);
}

#[test]
fn a_sidecar_that_cannot_be_written_is_told_to_every_client_once() {
    let limits = Limits {
        messages: 100,
        bytes: 1_000_000,
    };
    let (sender, mut client) = queue::queue(limits);
    let peer = Peer {
        kind: Kind::Desktop,
        queue: sender,
        stop: watch::channel(false).0,
    };
    let state = Arc::new(Mutex::new(State {
        peers: HashMap::from([(1, peer)]),
        ..super::tests::state()
    }));
    let (write, _) = writer(true);
    let sidecars = Sidecars::new(SHORT, write, sidecar_report(&state, limits)).unwrap();
    state.blocking_lock().sidecars = Some(sidecars);

    let mut media = String::new();
    for step in 1..=3 {
        media = set_exposure(&mut state.blocking_lock(), Kind::Desktop, f64::from(step));
        // Settled with the state let go: what tells of the failure locks it.
        let sidecars = state.blocking_lock().sidecars.take().unwrap();
        sidecars.settle();
        state.blocking_lock().sidecars = Some(sidecars);
    }

    let mut told = Vec::new();
    while let Some(line) = client.try_recv() {
        let message: Value = serde_json::from_slice(&line).unwrap();
        if message["method"] == "engine.error" {
            told.push(message["params"].clone());
        }
    }
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["kind"], "sidecar");
    assert_eq!(told[0]["media"], json!(media));
    assert_ne!(told[0]["message"], json!(""));
}
