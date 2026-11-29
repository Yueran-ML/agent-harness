//! The settings of the developing of camera raw, as a project keeps them: of a clip of a
//! timeline, of media, and of the project for a source.

use std::collections::BTreeMap;

use columbina_model::raw::{in_force, levels, CameraRaw, RawLevel, RawValue, MOST_SETTINGS};
use columbina_model::super_scale::SuperScale;
use columbina_model::{apply, Op, OpError, Project};

/// Settings of the pairs given.
fn settings(pairs: &[(&str, RawValue)]) -> CameraRaw {
    CameraRaw(
        pairs
            .iter()
            .map(|(id, value)| ((*id).to_owned(), value.clone()))
            .collect(),
    )
}

/// The sample, and the ids of its first timeline, of the first clip of it and of the media
/// that the clip is cut from.
fn sample() -> (Project, String, String, String) {
    let project = Project::sample();
    let timeline = &project.timelines[0];
    let clip = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.media().is_some())
        .expect("the sample has a clip of media");
    let media = clip.media().expect("it was found by its media").to_owned();
    let ids = (timeline.id.clone(), clip.id.clone(), media);
    (project, ids.0, ids.1, ids.2)
}

fn clip_raw(project: &Project, clip: &str) -> Option<CameraRaw> {
    columbina_model::raw::clip_of(project, clip)
        .expect("the clip is there")
        .raw
        .clone()
}

fn set_clip(timeline: &str, clip: &str, raw: Option<CameraRaw>) -> Op {
    Op::SetClipRaw {
        timeline: timeline.to_owned(),
        clip: clip.to_owned(),
        raw,
    }
}

#[test]
fn a_project_that_sets_nothing_of_camera_raw_is_written_without_a_word_of_it() {
    let project = Project::sample();
    let written = serde_json::to_string(&project).unwrap();
    assert!(!written.contains("\"raw\""), "{written}");
    let read: Project = serde_json::from_str(&written).unwrap();
    assert_eq!(read, project);
}

#[test]
fn the_settings_of_a_clip_are_written_read_back_and_taken_back_by_their_inverse() {
    let (mut project, timeline, clip, _) = sample();
    let before = project.clone();
    let warm = settings(&[
        ("white_balance_kelvin", RawValue::Number(5600.0)),
        ("highlight_recovery", RawValue::Toggle(true)),
        ("gamma", RawValue::Choice("film".to_owned())),
    ]);
    let inverse = apply(&mut project, set_clip(&timeline, &clip, Some(warm.clone()))).unwrap();
    assert_eq!(inverse, set_clip(&timeline, &clip, None));
    assert_eq!(clip_raw(&project, &clip), Some(warm.clone()));
    // Written and read, they are what they were: a whole number is read as the number.
    let written = serde_json::to_string(&project).unwrap();
    let read: Project = serde_json::from_str(&written).unwrap();
    assert_eq!(read, project);
    assert_eq!(clip_raw(&read, &clip), Some(warm.clone()));
    // The inverse of the inverse is the operation.
    let again = apply(&mut project, inverse).unwrap();
    assert_eq!(again, set_clip(&timeline, &clip, Some(warm)));
    assert_eq!(project, before);
}

#[test]
fn an_operation_reads_a_whole_number_and_refuses_settings_that_are_left_out() {
    let op: Op = serde_json::from_str(
        r#"{"op": "set_media_raw", "id": "m1", "raw": {"iso": 800, "recover": false}}"#,
    )
    .unwrap();
    assert_eq!(
        op,
        Op::SetMediaRaw {
            id: "m1".to_owned(),
            raw: Some(settings(&[
                ("iso", RawValue::Number(800.0)),
                ("recover", RawValue::Toggle(false)),
            ])),
        }
    );
    let none: Op =
        serde_json::from_str(r#"{"op": "set_media_raw", "id": "m1", "raw": null}"#).unwrap();
    assert_eq!(
        none,
        Op::SetMediaRaw {
            id: "m1".to_owned(),
            raw: None,
        }
    );
    // What is to be set is always said: null is none, and nothing is not null.
    assert!(serde_json::from_str::<Op>(r#"{"op": "set_media_raw", "id": "m1"}"#).is_err());
    assert!(serde_json::from_str::<Op>(
        r#"{"op": "set_media_raw", "id": "m1", "raw": {"curve": [1, 2]}}"#
    )
    .is_err());
}

#[test]
fn the_settings_in_force_are_those_of_the_clip_over_the_medias_over_the_projects() {
    let (mut project, timeline, clip, media) = sample();
    let source = "fake-raw";
    for op in [
        Op::SetRawDefault {
            source: source.to_owned(),
            raw: Some(settings(&[
                ("exposure", RawValue::Number(0.5)),
                ("iso", RawValue::Number(400.0)),
                ("gamma", RawValue::Choice("video".to_owned())),
            ])),
        },
        Op::SetMediaRaw {
            id: media.clone(),
            raw: Some(settings(&[
                ("iso", RawValue::Number(800.0)),
                ("gamma", RawValue::Choice("film".to_owned())),
            ])),
        },
        set_clip(
            &timeline,
            &clip,
            Some(settings(&[(
                "gamma",
                RawValue::Choice("linear".to_owned()),
            )])),
        ),
    ] {
        apply(&mut project, op).unwrap();
    }
    let of_media = project.media.iter().find(|m| m.id == media).unwrap();
    let of_clip = columbina_model::raw::clip_of(&project, &clip);
    assert_eq!(
        in_force(&project, of_media, of_clip, source),
        settings(&[
            ("exposure", RawValue::Number(0.5)),
            ("iso", RawValue::Number(800.0)),
            ("gamma", RawValue::Choice("linear".to_owned())),
        ])
    );
    let mut expected = BTreeMap::new();
    expected.insert("exposure".to_owned(), RawLevel::Project);
    expected.insert("iso".to_owned(), RawLevel::Media);
    expected.insert("gamma".to_owned(), RawLevel::Clip);
    assert_eq!(levels(&project, of_media, of_clip, source), expected);
    // The media itself, with no clip: its own over the project's.
    assert_eq!(
        in_force(&project, of_media, None, source),
        settings(&[
            ("exposure", RawValue::Number(0.5)),
            ("iso", RawValue::Number(800.0)),
            ("gamma", RawValue::Choice("film".to_owned())),
        ])
    );
    // Another source has no default here: only what the media and the clip set.
    assert_eq!(
        in_force(&project, of_media, of_clip, "another-raw"),
        settings(&[
            ("iso", RawValue::Number(800.0)),
            ("gamma", RawValue::Choice("linear".to_owned())),
        ])
    );
}

#[test]
fn settings_of_nothing_are_none_and_the_default_of_a_source_is_taken_away_by_null() {
    let (mut project, timeline, clip, media) = sample();
    let before = project.clone();
    apply(
        &mut project,
        set_clip(&timeline, &clip, Some(CameraRaw::default())),
    )
    .unwrap();
    apply(
        &mut project,
        Op::SetMediaRaw {
            id: media,
            raw: Some(CameraRaw::default()),
        },
    )
    .unwrap();
    assert_eq!(project, before);
    let default = settings(&[("exposure", RawValue::Number(1.0))]);
    let inverse = apply(
        &mut project,
        Op::SetRawDefault {
            source: "fake-raw".to_owned(),
            raw: Some(default.clone()),
        },
    )
    .unwrap();
    assert_eq!(project.raw.get("fake-raw"), Some(&default));
    assert_eq!(
        inverse,
        Op::SetRawDefault {
            source: "fake-raw".to_owned(),
            raw: None,
        }
    );
    apply(&mut project, inverse).unwrap();
    assert_eq!(project, before);
}

#[test]
fn settings_that_cannot_be_kept_are_refused_and_the_project_is_left_as_it_was() {
    let (mut project, timeline, clip, media) = sample();
    let before = project.clone();
    let many: Vec<(String, RawValue)> = (0..=MOST_SETTINGS)
        .map(|n| (format!("s{n}"), RawValue::Toggle(true)))
        .collect();
    let refused = [
        settings(&[("exposure", RawValue::Number(f64::NAN))]),
        settings(&[("exposure", RawValue::Number(f64::INFINITY))]),
        settings(&[("Exposure", RawValue::Number(0.0))]),
        settings(&[("", RawValue::Number(0.0))]),
        settings(&[("gamma", RawValue::Choice(String::new()))]),
        CameraRaw(many.into_iter().collect()),
    ];
    for raw in refused {
        let error = apply(&mut project, set_clip(&timeline, &clip, Some(raw.clone()))).unwrap_err();
        assert!(
            matches!(error, OpError::OutOfRange { what: "raw" }),
            "{error}"
        );
        let error = apply(
            &mut project,
            Op::SetMediaRaw {
                id: media.clone(),
                raw: Some(raw),
            },
        )
        .unwrap_err();
        assert!(
            matches!(error, OpError::OutOfRange { what: "raw" }),
            "{error}"
        );
    }
    let error = apply(
        &mut project,
        Op::SetRawDefault {
            source: "Not A Source".to_owned(),
            raw: None,
        },
    )
    .unwrap_err();
    assert!(
        matches!(error, OpError::OutOfRange { what: "raw_source" }),
        "{error}"
    );
    let error = apply(&mut project, set_clip(&timeline, "c999", None)).unwrap_err();
    assert!(
        matches!(error, OpError::Missing { what: "clip", .. }),
        "{error}"
    );
    let error = apply(
        &mut project,
        Op::SetMediaRaw {
            id: "m999".to_owned(),
            raw: None,
        },
    )
    .unwrap_err();
    assert!(
        matches!(error, OpError::Missing { what: "media", .. }),
        "{error}"
    );
    assert_eq!(project, before);
}

#[test]
fn media_is_refused_settings_only_while_it_has_a_super_scale_of_its_own() {
    let (mut project, _, _, media) = sample();
    let set_scale = |super_scale: Option<SuperScale>| Op::SetMediaAi {
        id: media.clone(),
        transcript: None,
        people: None,
        sound: None,
        beats: None,
        super_scale: Some(super_scale),
        scaled: None,
    };
    let set_raw = |raw: Option<CameraRaw>| Op::SetMediaRaw {
        id: media.clone(),
        raw,
    };
    let brighter = settings(&[("exposure", RawValue::Number(0.5))]);
    apply(&mut project, set_scale(Some(SuperScale::new(2)))).unwrap();
    let before = project.clone();
    // A project whose media had both would not be read again.
    let error = apply(&mut project, set_raw(Some(brighter.clone()))).unwrap_err();
    assert_eq!(
        error,
        OpError::OutOfRange {
            what: "super_scale"
        }
    );
    // What is told says so, and not only how a Super Scale itself may be wrong.
    let told = error.to_string();
    assert!(told.contains("has a Super Scale of its own"), "{told}");
    assert_eq!(project, before);
    // Null, and settings of nothing, are taken as of any media.
    for none in [None, Some(CameraRaw::default())] {
        apply(&mut project, set_raw(none)).unwrap();
        assert_eq!(project, before);
    }
    project.validate().unwrap();
    // Once its Super Scale is taken away, the same settings are taken.
    apply(&mut project, set_scale(None)).unwrap();
    apply(&mut project, set_raw(Some(brighter.clone()))).unwrap();
    project.validate().unwrap();
    let of_media = project.media.iter().find(|m| m.id == media).unwrap();
    assert_eq!(of_media.raw, Some(brighter));
}
