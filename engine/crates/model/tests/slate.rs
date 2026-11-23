//! The camera, angle, scene, shot and take of media: written only where set, set by one
//! operation for any of them, and taken back whole.
use columbina_model::slate::LONGEST_FIELD;
use columbina_model::{apply, Change, History, Op, OpError, Project, Slate, TransactionError};
use serde_json::{json, Value};

fn op(value: Value) -> Op {
    serde_json::from_value(value).unwrap()
}

/// The sample with a second media beside `m1`, and the id that the engine gave it.
fn two_media() -> (Project, String) {
    let mut project = Project::sample();
    let mut second = columbina_model::Media::clone(&project.media[0]);
    second.id = String::new();
    second.path = "C:/media/second.mp4".into();
    second.name = "second.mp4".into();
    apply(
        &mut project,
        Op::AddMedia {
            media: second,
            index: None,
        },
    )
    .unwrap();
    let id = project.media[1].id.clone();
    (project, id)
}

fn written_media(project: &Project, index: usize) -> Value {
    serde_json::to_value(project).unwrap()["media"][index].clone()
}

#[test]
fn the_fields_that_are_set_are_written_and_read_back_and_the_others_are_not_written() {
    let mut project = Project::sample();
    apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m1", "camera": "A", "scene": "12", "take": "3"})),
    )
    .unwrap();
    assert_eq!(
        written_media(&project, 0)["slate"],
        json!({"camera": "A", "scene": "12", "take": "3"})
    );
    let read = Project::from_value(serde_json::to_value(&project).unwrap()).unwrap();
    assert_eq!(read, project);
    assert_eq!(
        read.media[0].slate,
        Slate {
            camera: Some("A".into()),
            scene: Some("12".into()),
            take: Some("3".into()),
            ..Slate::default()
        }
    );
}

#[test]
fn a_project_that_sets_none_of_the_fields_is_written_byte_for_byte_as_before() {
    let before = Project::sample();
    let bytes = serde_json::to_string(&before).unwrap();
    assert!(written_media(&before, 0).get("slate").is_none());
    assert!(!bytes.contains("\"slate\""));
    // Set and taken away again, nothing of them is left in what is written.
    let mut project = before.clone();
    apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m1", "angle": "Wide"})),
    )
    .unwrap();
    assert_ne!(serde_json::to_string(&project).unwrap(), bytes);
    apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m1", "angle": null})),
    )
    .unwrap();
    assert_eq!(serde_json::to_string(&project).unwrap(), bytes);
    // And a project written before the fields were is read as one with none.
    let read = Project::from_value(serde_json::from_str(&bytes).unwrap()).unwrap();
    assert_eq!(read.media[0].slate, Slate::default());
}

#[test]
fn a_field_left_out_stays_and_null_takes_it_away_and_the_inverse_sets_only_what_was_set() {
    let mut project = Project::sample();
    apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m1", "camera": "A", "shot": "4b"})),
    )
    .unwrap();
    let inverse = apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m1", "camera": null, "angle": "2"})),
    )
    .unwrap();
    assert_eq!(
        written_media(&project, 0)["slate"],
        json!({"angle": "2", "shot": "4b"})
    );
    assert_eq!(
        serde_json::to_value(&inverse).unwrap(),
        json!({"op": "set_media_slate", "id": "m1", "camera": "A", "angle": null})
    );
    apply(&mut project, inverse).unwrap();
    assert_eq!(
        written_media(&project, 0)["slate"],
        json!({"camera": "A", "shot": "4b"})
    );
}

#[test]
fn many_media_set_in_one_transaction_are_one_step_that_one_undo_takes_back() {
    let (before, second) = two_media();
    let mut history = History::new(before.clone());
    history
        .apply(
            vec![
                op(json!({"op": "set_media_slate", "id": "m1", "camera": "A", "scene": "7"})),
                op(json!({"op": "set_media_slate", "id": second, "camera": "B", "scene": "7"})),
            ],
            "test",
        )
        .unwrap();
    let cameras: Vec<Option<&str>> = history
        .project()
        .media
        .iter()
        .map(|media| media.slate.camera.as_deref())
        .collect();
    assert_eq!(cameras, [Some("A"), Some("B")]);
    assert_eq!(history.project().timelines, before.timelines);
    history.undo("test").unwrap().unwrap();
    assert_eq!(history.project().media, before.media);
    assert!(!history.can_undo());
    history.redo("test").unwrap().unwrap();
    assert_eq!(history.project().media[1].slate.scene.as_deref(), Some("7"));
}

#[test]
fn setting_the_fields_to_what_they_are_already_makes_no_step() {
    let mut project = Project::sample();
    apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m1", "take": "1"})),
    )
    .unwrap();
    let mut history = History::new(project);
    let same = op(json!({"op": "set_media_slate", "id": "m1", "take": "1", "shot": null}));
    let error = history
        .change(vec![Change::Op(same)], "test", |change, _| change)
        .unwrap_err();
    assert!(matches!(error, TransactionError::Empty), "{error:?}");
    assert!(!history.can_undo());
    let other = op(json!({"op": "set_media_slate", "id": "m1", "take": "2"}));
    history
        .change(vec![Change::Op(other)], "test", |change, _| change)
        .unwrap();
    assert!(history.can_undo());
}

#[test]
fn an_empty_or_too_long_field_unknown_media_and_an_unknown_field_are_refused() {
    let mut project = Project::sample();
    let before = project.clone();
    for (field, text) in [
        ("camera", String::new()),
        ("angle", "x".repeat(LONGEST_FIELD + 1)),
        ("scene", String::new()),
        ("shot", "é".repeat(LONGEST_FIELD + 1)),
        ("take", String::new()),
    ] {
        let mut change = json!({"op": "set_media_slate", "id": "m1"});
        change[field] = json!(text);
        let error = apply(&mut project, op(change)).unwrap_err();
        assert_eq!(error, OpError::OutOfRange { what: field }, "{field}");
        assert_eq!(project, before, "{field}");
    }
    // The longest that is allowed counts characters, not bytes.
    apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m1", "shot": "é".repeat(LONGEST_FIELD)})),
    )
    .unwrap();
    let error = apply(
        &mut project,
        op(json!({"op": "set_media_slate", "id": "m99", "camera": "A"})),
    )
    .unwrap_err();
    assert_eq!(
        error,
        OpError::Missing {
            what: "media",
            id: "m99".into()
        }
    );
    assert!(serde_json::from_value::<Op>(
        json!({"op": "set_media_slate", "id": "m1", "roll": "A001"})
    )
    .is_err());
    // What is read is checked as what is set is.
    let mut written = serde_json::to_value(&before).unwrap();
    written["media"][0]["slate"] = json!({"camera": ""});
    assert!(Project::from_value(written.clone()).is_err());
    written["media"][0]["slate"] = json!({"roll": "A001"});
    assert!(Project::from_value(written).is_err());
}
