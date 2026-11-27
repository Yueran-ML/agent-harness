//! How a version of a photo develops the camera raw that it starts from (`set_photo_raw`): kept
//! by the look of the version, written only where something is set, taken back by its inverse,
//! refused where it cannot be kept, and copied with the look.

use columbina_model::photo_settings::Settings;
use columbina_model::raw::{CameraRaw, RawValue, MOST_SETTINGS};
use columbina_model::{
    apply, apply_done, expand, Edit, EditError, Look, Media, Op, OpError, Photo, Project,
};

/// Settings of the pairs given.
fn settings(pairs: &[(&str, RawValue)]) -> CameraRaw {
    CameraRaw(
        pairs
            .iter()
            .map(|(id, value)| ((*id).to_owned(), value.clone()))
            .collect(),
    )
}

/// A custom white balance of 4300 K, a stop brighter, its highlights recovered.
fn warm() -> CameraRaw {
    settings(&[
        ("white_balance", RawValue::Choice("custom".to_owned())),
        ("temperature", RawValue::Number(4300.0)),
        ("exposure", RawValue::Number(1.0)),
        ("highlight_recovery", RawValue::Toggle(true)),
    ])
}

/// A raw file of a camera of 6000 by 4000 pixels, a still.
fn raw_still(id: &str) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    media.id = id.into();
    media.name = format!("{id}.nef");
    media.path = format!("C:/photos/{id}.nef");
    media.facts.audio = None;
    let video = media.facts.video.as_mut().unwrap();
    video.still = true;
    (video.width, video.height, video.rotation) = (6000, 4000, 0);
    video.codec = "camera_raw".into();
    media
}

/// The sample with the raw still m5 and its photo p6, of two versions, the first current.
fn studio() -> Project {
    let mut project = Project::sample();
    project.media.push(raw_still("m5").into());
    let mut photo = Photo::new("p6", "m5");
    photo.versions.push(Look::new("Version 2"));
    project.photos.push(photo.into());
    project.next_id = 10;
    let mut copy = project.clone();
    copy.validate().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(copy, project);
    project
}

fn set_raw(raw: Option<CameraRaw>) -> Op {
    Op::SetPhotoRaw {
        photo: "p6".into(),
        raw,
    }
}

/// The settings of version `index` of p6.
fn raw_of(project: &Project, index: usize) -> Option<CameraRaw> {
    let photo = project
        .photos
        .iter()
        .find(|photo| photo.id == "p6")
        .expect("p6 is there");
    photo.versions[index].raw.clone()
}

#[test]
fn a_photo_that_sets_nothing_of_its_developing_is_written_without_a_word_of_it() {
    let project = studio();
    let written = serde_json::to_string(&project).unwrap();
    assert!(!written.contains("\"raw\""), "{written}");
    let read: Project = serde_json::from_str(&written).unwrap();
    assert_eq!(read, project);
}

#[test]
fn set_photo_raw_sets_the_current_version_alone_and_its_inverse_sets_back_what_it_had() {
    let mut project = studio();
    let before = project.clone();
    let (done, inverse) = apply_done(&mut project, set_raw(Some(warm()))).unwrap();
    assert_eq!(done, set_raw(Some(warm())));
    assert_eq!(inverse, set_raw(None));
    assert_eq!(raw_of(&project, 0), Some(warm()));
    assert_eq!(raw_of(&project, 1), None, "the other version keeps its own");
    // Written and read back, they are what they were.
    let written = serde_json::to_string(&project).unwrap();
    assert!(written.contains("\"raw\""), "{written}");
    let read: Project = serde_json::from_str(&written).unwrap();
    assert_eq!(read, project);
    // Taken back, the project is as it was; the inverse of the inverse is the operation.
    let mut undone = project.clone();
    let again = apply(&mut undone, inverse).unwrap();
    assert_eq!(undone, before);
    assert_eq!(again, set_raw(Some(warm())));
    // The second version, made current, is set apart from the first.
    apply(
        &mut project,
        Op::ChooseVersion {
            photo: "p6".into(),
            index: 1,
        },
    )
    .unwrap();
    let darker = settings(&[("exposure", RawValue::Number(-0.5))]);
    let inverse = apply(&mut project, set_raw(Some(darker.clone()))).unwrap();
    assert_eq!(inverse, set_raw(None));
    assert_eq!(raw_of(&project, 0), Some(warm()));
    assert_eq!(raw_of(&project, 1), Some(darker));
}

#[test]
fn settings_of_nothing_are_none_and_null_gives_the_file_its_own_again() {
    let mut project = studio();
    apply(&mut project, set_raw(Some(warm()))).unwrap();
    let inverse = apply(&mut project, set_raw(Some(CameraRaw::default()))).unwrap();
    assert_eq!(inverse, set_raw(Some(warm())));
    assert_eq!(raw_of(&project, 0), None);
    apply(&mut project, set_raw(Some(warm()))).unwrap();
    let inverse = apply(&mut project, set_raw(None)).unwrap();
    assert_eq!(inverse, set_raw(Some(warm())));
    assert_eq!(raw_of(&project, 0), None);
}

#[test]
fn settings_that_cannot_be_kept_are_refused_and_the_project_is_left_as_it_was() {
    let mut project = studio();
    let before = project.clone();
    let too_many = CameraRaw(
        (0..=MOST_SETTINGS)
            .map(|n| (format!("s{n}"), RawValue::Toggle(true)))
            .collect(),
    );
    for raw in [
        settings(&[("exposure", RawValue::Number(f64::NAN))]),
        settings(&[("White Balance", RawValue::Choice("custom".to_owned()))]),
        settings(&[("white_balance", RawValue::Choice(String::new()))]),
        too_many,
    ] {
        assert_eq!(
            apply(&mut project, set_raw(Some(raw))),
            Err(OpError::OutOfRange { what: "raw" })
        );
        assert_eq!(project, before);
    }
    assert_eq!(
        apply(
            &mut project,
            Op::SetPhotoRaw {
                photo: "p99".into(),
                raw: Some(warm()),
            }
        ),
        Err(OpError::Missing {
            what: "photo",
            id: "p99".into(),
        })
    );
    assert_eq!(project, before);
}

#[test]
fn a_version_added_as_a_copy_keeps_how_its_raw_is_developed_and_a_look_that_cannot_be_kept_is_refused(
) {
    let mut project = studio();
    apply(&mut project, set_raw(Some(warm()))).unwrap();
    apply(
        &mut project,
        Op::AddVersion {
            photo: "p6".into(),
            look: None,
            index: None,
        },
    )
    .unwrap();
    assert_eq!(raw_of(&project, 2), Some(warm()));
    let before = project.clone();
    let broken = Look {
        raw: Some(settings(&[("exposure", RawValue::Number(f64::INFINITY))])),
        ..Look::new("Broken")
    };
    assert_eq!(
        apply(
            &mut project,
            Op::AddVersion {
                photo: "p6".into(),
                look: Some(broken),
                index: None,
            }
        ),
        Err(OpError::OutOfRange { what: "raw" })
    );
    assert_eq!(project, before);
}

#[test]
fn the_operation_is_read_as_a_client_writes_it_and_its_settings_must_be_written() {
    let op: Op = serde_json::from_value(serde_json::json!({
        "op": "set_photo_raw", "photo": "p6",
        "raw": {"white_balance": "custom", "temperature": 4300, "exposure": 1.0,
                "highlight_recovery": true},
    }))
    .unwrap();
    assert_eq!(op, set_raw(Some(warm())));
    let none: Op = serde_json::from_value(
        serde_json::json!({"op": "set_photo_raw", "photo": "p6", "raw": null}),
    )
    .unwrap();
    assert_eq!(none, set_raw(None));
    assert!(serde_json::from_value::<Op>(
        serde_json::json!({"op": "set_photo_raw", "photo": "p6"})
    )
    .is_err());
}

#[test]
fn paste_photo_settings_pastes_how_the_raw_is_developed_whole_and_null_takes_it_away() {
    let mut project = studio();
    let mut other = Photo::new("p7", "m5");
    other.versions[0].raw = Some(settings(&[("tint", RawValue::Number(5.0))]));
    project.photos.push(other.into());
    let paste = |raw: Option<CameraRaw>| Edit::PastePhotoSettings {
        photos: vec!["p6".into(), "p7".into()],
        settings: Box::new(Settings {
            raw: Some(raw),
            ..Settings::default()
        }),
    };
    let pasted = expand(&mut project, paste(Some(warm()))).unwrap();
    let on_p7 = |raw: Option<CameraRaw>| Op::SetPhotoRaw {
        photo: "p7".into(),
        raw,
    };
    assert_eq!(pasted.done, [set_raw(Some(warm())), on_p7(Some(warm()))]);
    assert_eq!(
        pasted.inverse,
        [
            set_raw(None),
            on_p7(Some(settings(&[("tint", RawValue::Number(5.0))])))
        ]
    );
    assert_eq!(raw_of(&project, 0), Some(warm()));
    // What the photos have already changes nothing.
    let again = expand(&mut project, paste(Some(warm()))).unwrap();
    assert_eq!(again.done, [] as [Op; 0]);
    // `null`, and settings of nothing, develop them as their files say.
    let none = expand(&mut project, paste(Some(CameraRaw::default()))).unwrap();
    assert_eq!(none.done, [set_raw(None), on_p7(None)]);
    // Settings that cannot be kept are refused, and nothing is changed.
    let before = project.clone();
    let broken = settings(&[("exposure", RawValue::Number(f64::NAN))]);
    assert_eq!(
        expand(&mut project, paste(Some(broken))).map(|_| ()),
        Err(EditError::Op(OpError::OutOfRange { what: "raw" }))
    );
    assert_eq!(project, before);
}
