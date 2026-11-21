//! The project as the state shares it: what saves it and what reads it hold the pointer that
//! the history publishes each revision behind, and never a copy of the project.

use super::tests::state;
use super::*;

/// The operation that names V1 of t1 `name`.
fn rename(name: &str) -> Value {
    json!({"op":"set_track", "timeline":"t1", "id":"V1", "name":name})
}

/// Name V1 `name`, as a transaction that the engine worked out.
fn apply(state: &mut State, name: &str) {
    state
        .apply_worked_out_locked(Kind::Desktop, None, None, Instant::now(), |_| {
            Ok(vec![rename(name)])
        })
        .unwrap();
}

/// Undo or redo, and tell of it as `history.undo` and `history.redo` do.
fn step(state: &mut State, undo: bool) {
    let applied = if undo {
        state.history.undo("desktop")
    } else {
        state.history.redo("desktop")
    };
    let applied = applied.unwrap().unwrap();
    state.publish(&applied);
}

/// The name of V1 in `project`.
fn name_of(project: &Project) -> &str {
    &project.timelines[0].tracks[0].name
}

/// The project that is saved in `dir`, read without opening its store.
fn saved(dir: &Path) -> Project {
    let bytes = std::fs::read(dir.join(columbina_store::PROJECT_FILE)).unwrap();
    Project::from_value(serde_json::from_slice(&bytes).unwrap()).unwrap()
}

#[test]
fn what_took_the_project_goes_on_reading_its_revision_through_an_edit_an_undo_and_a_redo() {
    let mut state = state();
    // As a method that only reads takes it: the pointer, the same each time until a change.
    let before = state.history.snapshot();
    assert!(Arc::ptr_eq(&before, &state.history.snapshot()));
    apply(&mut state, "edited");
    let edited = state.history.snapshot();
    step(&mut state, true);
    let back = state.history.snapshot();
    step(&mut state, false);
    let again = state.history.snapshot();

    // Each reader still sees the revision that it took, whatever was done after.
    assert_eq!(*before, Project::sample());
    assert_eq!(name_of(&edited), "edited");
    assert_eq!(name_of(&back), "V1");
    assert_eq!(back, before);
    assert_eq!(again, edited);
    // Each revision is a project of its own, and the state holds the latest alone: the
    // readers are all that keep the others.
    assert!(!Arc::ptr_eq(&before, &back));
    assert!(!Arc::ptr_eq(&edited, &again));
    assert!(Arc::ptr_eq(&again, &state.history.snapshot()));
    assert_eq!(Arc::strong_count(&before), 1);
    assert_eq!(Arc::strong_count(&edited), 1);
    assert_eq!(Arc::strong_count(&back), 1);
    assert_eq!(Arc::strong_count(&again), 2);
}

#[test]
fn a_change_that_is_refused_publishes_nothing_and_the_project_stays_the_very_one() {
    let mut state = state();
    apply(&mut state, "kept");
    let held = state.history.snapshot();
    // A track that is not there, after one that is: the first was done to the candidate.
    let gone = json!({"op":"set_track", "timeline":"t1", "id":"V9", "name":"gone"});
    let refused = state.apply_worked_out_locked(Kind::Desktop, None, None, Instant::now(), |_| {
        Ok(vec![rename("lost"), gone])
    });
    assert!(refused.is_err());
    assert!(Arc::ptr_eq(&held, &state.history.snapshot()));
    assert_eq!(name_of(&held), "kept");
    assert_eq!(state.history.revision(), 1);
    // The state and this test: nothing was kept of what was tried.
    assert_eq!(Arc::strong_count(&held), 2);
}

#[test]
fn the_saver_is_given_the_project_that_was_published_and_saves_it_whatever_is_done_after() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = columbina_store::Store::open(dir.path()).unwrap();
    let saver = Saver::with_period(store, Duration::from_secs(3600), |_| {}).unwrap();
    let mut state = state();
    state.saver = Some(saver);
    // The first save is made at once, by the thread of the saver or by the flush; none after
    // it is made within the hour but by a flush, so what waits below waits until one.
    apply(&mut state, "first");
    state.saver.as_ref().unwrap().flush().unwrap();
    assert_eq!(name_of(&saved(dir.path())), "first");

    apply(&mut state, "second");
    let second = state.history.snapshot();
    // The history, the saver and this test hold it: the saver was given its pointer.
    assert_eq!(Arc::strong_count(&second), 3);
    // An undo publishes another project: the saver is given that one, and lets this one go.
    step(&mut state, true);
    let third = state.history.snapshot();
    assert_eq!(Arc::strong_count(&second), 1);
    assert_eq!(Arc::strong_count(&third), 3);
    state.saver.as_ref().unwrap().flush().unwrap();
    assert_eq!(saved(dir.path()), *third);
    assert_eq!(Arc::strong_count(&third), 2);

    // A redo while nothing is saved: what is on the disk is still what was saved, and what
    // the saver saves as it ends is the project that the redo published.
    step(&mut state, false);
    let fourth = state.history.snapshot();
    assert_eq!(saved(dir.path()), *third);
    drop(state.saver.take());
    assert_eq!(saved(dir.path()), *fourth);
    assert_eq!(name_of(&second), "second");
    assert_eq!(name_of(&third), "first");
    assert_eq!(name_of(&fourth), "second");
    assert_eq!(Arc::strong_count(&fourth), 2);
}

#[test]
fn a_change_of_the_state_is_kept_by_a_record_of_the_journal_and_the_project_is_opened_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = columbina_store::Store::open(dir.path()).unwrap();
    store.save(&Project::sample()).unwrap();
    let file = std::fs::read(dir.path().join(columbina_store::PROJECT_FILE)).unwrap();
    let saver = Saver::with_period(store, Duration::from_millis(1), |_| {}).unwrap();
    let mut state = state();
    state.saver = Some(saver);

    // A transaction, a step back, a step forth and another transaction: four revisions.
    apply(&mut state, "edited");
    step(&mut state, true);
    step(&mut state, false);
    apply(&mut state, "again");
    let saver = state.saver.as_ref().unwrap();
    assert!(saver.settle());

    // The file of the project was written for none of them: each is a record of the journal.
    assert_eq!(saver.saves(), 0);
    assert_ne!(saver.appends(), 0);
    assert_eq!(
        std::fs::read(dir.path().join(columbina_store::PROJECT_FILE)).unwrap(),
        file
    );
    let (_, opened) = columbina_store::Store::open(dir.path()).unwrap();
    assert_eq!(opened, *state.history.snapshot());
    assert_eq!(name_of(&opened), "again");

    // As the engine ends, the project is written whole, as it always was.
    drop(state.saver.take());
    assert_eq!(saved(dir.path()), *state.history.snapshot());
}
