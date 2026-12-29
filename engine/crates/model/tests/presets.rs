//! Presets of the Photo page applied to photos (`apply_photo_preset`) and their amount moved
//! (`set_photo_preset_amount`): what each makes of the grade and of the version, that a batch is
//! one step taken back whole, that a drag of the amount is one step, what they refuse, and that
//! a version keeps its preset through a copy, an operation and a project read.

#![allow(
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    reason = "an edit is given as a client gives it; a chain of steps, or refusals"
)]

use clavilux_model::grade::{Basic, BasicChange, Link, Node, NodeKind, Param};
use clavilux_model::photo_preset::builtin;
use clavilux_model::photo_preset::{is_live, Preset, PresetLook, FULL};
use clavilux_model::{
    apply_done, AppliedPreset, Change, Edit, EditError, Grade, History, Media, Op, OpError, Photo,
    PhotoPlace, Project, Target, TransactionError,
};

/// A still of 600 by 400.
fn still(id: &str) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    media.id = id.into();
    media.name = format!("{id}.jpg");
    media.path = format!("C:/photos/{id}.jpg");
    media.facts.audio = None;
    let video = media.facts.video.as_mut().unwrap();
    video.still = true;
    (video.width, video.height, video.rotation) = (600, 400, 0);
    video.codec = "mjpeg".into();
    media
}

/// The sample project with three photos: p10 that nobody adjusted, p11 with Exposure 0.25 and a
/// corrector of its own, and p12 that nobody adjusted.
fn studio() -> Project {
    let mut project = Project::sample();
    project.media.push(still("m5").into());
    project.next_id = 10;
    let photos = (0..3)
        .map(|_| PhotoPlace {
            photo: Photo::new("", "m5"),
            index: None,
            albums: vec![],
        })
        .collect();
    clavilux_model::apply(&mut project, Op::AddPhotos { photos }).unwrap();
    let mut history = History::new(project);
    history
        .edit(
            vec![Edit::SetPhotoBasic {
                photo: "p11".into(),
                settings: BasicChange {
                    exposure: Some(0.25),
                    ..BasicChange::default()
                },
                layer: None,
            }],
            "test",
        )
        .unwrap();
    let mut project = history.project().clone();
    let mut grade = project.photos[1].versions[0].grade.clone();
    let mut own = Node::corrector("n20");
    if let NodeKind::Corrector(c) = &mut own.kind {
        c.primaries.saturation = Param::Fixed(60.0);
    }
    let tab = grade.nodes[0].id.clone();
    grade.links.retain(|link| link.from != tab);
    grade.links.push(Link::rgb(tab.as_str(), "n20"));
    grade.links.push(Link::rgb("n20", "output"));
    grade.nodes.push(own);
    grade.sort_links();
    project.next_id = 21;
    clavilux_model::apply(
        &mut project,
        Op::SetGrade {
            grade: photo_target("p11"),
            value: grade,
        },
    )
    .unwrap();
    valid(&project);
    project
}

fn photo_target(photo: &str) -> Target {
    Target::Photo {
        photo: photo.into(),
    }
}

/// Check that `project` is one that is read as it is.
fn valid(project: &Project) {
    let mut copy = project.clone();
    copy.validate().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(&copy, project);
    let text = serde_json::to_string(project).unwrap();
    assert_eq!(
        &Project::from_value(serde_json::from_str(&text).unwrap()).unwrap(),
        project
    );
}

fn film() -> Preset {
    let preset = builtin::find("builtin:film_warm").unwrap();
    Preset {
        id: preset.id(),
        name: preset.name.into(),
        look: preset.look,
    }
}

fn mono() -> Preset {
    let preset = builtin::find("builtin:bw_selenium").unwrap();
    Preset {
        id: preset.id(),
        name: preset.name.into(),
        look: preset.look,
    }
}

fn apply_preset(photos: &[&str], preset: Preset, amount: f64) -> Edit {
    Edit::ApplyPhotoPreset {
        photos: photos.iter().map(|p| (*p).to_owned()).collect(),
        preset,
        amount,
    }
}

fn amount(photos: &[&str], amount: f64) -> Edit {
    Edit::SetPhotoPresetAmount {
        photos: photos.iter().map(|p| (*p).to_owned()).collect(),
        amount,
    }
}

fn version<'a>(project: &'a Project, photo: &str) -> &'a clavilux_model::Look {
    project
        .photos
        .iter()
        .find(|p| p.id == photo)
        .unwrap()
        .current()
        .unwrap()
}

fn basic_of(grade: &Grade) -> Basic {
    match &grade.photo_node().expect("a node of the Photo tab").kind {
        NodeKind::Photo(basic) => (**basic).clone(),
        _ => unreachable!(),
    }
}

/// Work `edit` out, which is refused, and check that it changed nothing; give why.
fn refused(project: &Project, edit: Edit) -> OpError {
    let mut tried = project.clone();
    let Err(error) = clavilux_model::expand(&mut tried, edit.clone()) else {
        panic!("{edit:?} is refused")
    };
    assert_eq!(&tried, project, "{edit:?}");
    match error {
        EditError::Op(error) => error,
        other => panic!("{edit:?}: {other}"),
    }
}

#[test]
fn a_preset_applied_to_photos_chosen_is_one_step_and_undone_whole() {
    let before = studio();
    let mut history = History::new(before.clone());
    let changed = history
        .edit(
            vec![apply_preset(&["p10", "p11", "p12"], film(), FULL)],
            "desktop",
        )
        .unwrap();
    let after = history.project().clone();
    valid(&after);
    // A set_grade and a set_version of each photo.
    let kinds: Vec<&str> = changed
        .applied
        .done
        .iter()
        .map(|op| match op {
            Op::SetGrade { .. } => "set_grade",
            Op::SetVersion { .. } => "set_version",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["set_grade", "set_version"].repeat(3));
    let look = film().look;
    for photo in ["p10", "p11", "p12"] {
        let version = version(&after, photo);
        let kept = version
            .preset
            .as_ref()
            .expect("the version keeps the preset");
        assert_eq!(kept.preset, "builtin:film_warm");
        assert_eq!(kept.name, "Warm Film");
        assert_eq!(kept.amount, FULL);
        assert!(is_live(&version.grade, kept));
        // At 100, the sliders are the preset's own, and its corrector is as it is in the preset.
        let basic = basic_of(&version.grade);
        let given = look.basic.clone().unwrap();
        assert_eq!(
            basic.temperature.to_bits(),
            given.temperature.unwrap().to_bits()
        );
        assert_eq!(
            basic.saturation.to_bits(),
            given.saturation.unwrap().to_bits()
        );
        let preset_node = &version.grade.nodes.last().unwrap();
        assert_eq!(preset_node.kind, look.grade.as_ref().unwrap().nodes[0].kind);
        assert!(preset_node.id.starts_with('n'));
        assert!(version.grade.is_complete());
    }
    // p11 keeps its Exposure and its own corrector, before the preset's.
    let p11 = version(&after, "p11");
    assert_eq!(basic_of(&p11.grade).exposure, 0.25);
    assert_eq!(p11.grade.nodes[1].id, "n20");
    assert_eq!(
        p11.preset.as_ref().unwrap().base,
        BasicChange {
            temperature: Some(0.0),
            tint: Some(0.0),
            contrast: Some(0.0),
            highlights: Some(0.0),
            shadows: Some(0.0),
            saturation: Some(0.0),
            ..BasicChange::default()
        }
    );
    // One undo takes all three back, to the bit; one redo does them again.
    history.undo("desktop").unwrap().unwrap();
    assert_eq!(
        history.project(),
        &Project {
            next_id: after.next_id,
            ..before.clone()
        }
    );
    assert!(!history.can_undo());
    history.redo("desktop").unwrap().unwrap();
    assert_eq!(history.project(), &after);
}

#[test]
fn at_0_a_photo_is_as_it_was_and_at_100_as_the_preset_makes_it() {
    let before = studio();
    let mut at_zero = before.clone();
    clavilux_model::expand(&mut at_zero, apply_preset(&["p11"], film(), 0.0)).unwrap();
    assert_eq!(
        version(&at_zero, "p11").grade,
        version(&before, "p11").grade
    );
    assert_eq!(
        version(&at_zero, "p11").preset.as_ref().unwrap().amount,
        0.0
    );
    // A photo that nobody adjusted keeps a grade of no node.
    let mut plain = before.clone();
    clavilux_model::expand(&mut plain, apply_preset(&["p10"], film(), 0.0)).unwrap();
    assert_eq!(version(&plain, "p10").grade, Grade::default());
}

#[test]
fn the_amount_is_moved_in_a_drag_as_one_step_and_lands_where_applying_there_does() {
    let mut history = History::new(studio());
    history
        .edit(vec![apply_preset(&["p11", "p12"], film(), FULL)], "desktop")
        .unwrap();
    let applied = history.project().clone();
    for (k, value) in [80.0, 55.5, 0.0, 30.0, 42.0].into_iter().enumerate() {
        history
            .change_in_gesture(
                vec![Change::Edit(amount(&["p11", "p12"], value))],
                "desktop",
                &mut |change, _: &[Op]| change,
                "amount",
                k == 4,
            )
            .unwrap();
    }
    let moved = history.project().clone();
    valid(&moved);
    // As the preset applied at 42 straight away, with the same ids.
    for photo in ["p11", "p12"] {
        let from = &version(&studio(), photo).grade.clone();
        let version = version(&moved, photo);
        let kept = version.preset.as_ref().unwrap();
        assert_eq!(kept.amount, 42.0);
        assert!(is_live(&version.grade, kept));
        let (expected, _) = clavilux_model::photo_preset::applied(
            from,
            None,
            (&kept.preset, &kept.name, &kept.look),
            42.0,
            &version
                .grade
                .photo_node()
                .map_or_else(String::new, |node| node.id.clone()),
        );
        assert_eq!(version.grade, expected, "{photo}");
    }
    // The drag is one step.
    history.undo("desktop").unwrap().unwrap();
    assert_eq!(history.project().photos, applied.photos);
}

#[test]
fn a_preset_is_put_in_place_of_the_last_while_that_one_is_as_it_left_it() {
    let mut project = studio();
    clavilux_model::expand(&mut project, apply_preset(&["p11"], film(), FULL)).unwrap();
    clavilux_model::expand(&mut project, apply_preset(&["p11"], mono(), FULL)).unwrap();
    let version = version(&project, "p11");
    // The film's corrector is gone and its sliders back where they were; the toning's is there.
    let ids: Vec<&str> = version.grade.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert_eq!(ids[1], "n20");
    let basic = basic_of(&version.grade);
    assert_eq!(
        (basic.exposure, basic.temperature, basic.saturation),
        (0.25, 0.0, -100.0)
    );
    assert_eq!(
        version.preset.as_ref().unwrap().preset,
        "builtin:bw_selenium"
    );
    // A changed slider is the next preset's baseline. Replace the untouched
    // toning node, while keeping the user's own corrector.
    let toning = ids[2].to_owned();
    clavilux_model::expand(
        &mut project,
        Edit::SetPhotoBasic {
            photo: "p11".into(),
            settings: BasicChange {
                contrast: Some(5.0),
                ..BasicChange::default()
            },
            layer: None,
        },
    )
    .unwrap();
    assert!(!is_live(
        &version_of(&project, "p11").grade,
        version_of(&project, "p11").preset.as_ref().unwrap()
    ));
    clavilux_model::expand(&mut project, apply_preset(&["p11"], film(), FULL)).unwrap();
    let current = version_of(&project, "p11");
    assert_eq!(current.grade.nodes.len(), 3);
    assert!(current.grade.node("n20").is_some());
    assert!(current.grade.node(&toning).is_none());
    assert_eq!(current.preset.as_ref().unwrap().base.contrast, Some(5.0));
    valid(&project);
}

fn version_of<'a>(project: &'a Project, photo: &str) -> &'a clavilux_model::Look {
    version(project, photo)
}

#[test]
fn applying_and_moving_refuse_what_they_cannot_do_and_change_nothing() {
    let mut project = studio();
    let range = |what| OpError::OutOfRange { what };
    assert_eq!(
        refused(&project, apply_preset(&[], film(), FULL)),
        range("photos")
    );
    assert_eq!(
        refused(&project, apply_preset(&["p10", "p10"], film(), FULL)),
        range("photos")
    );
    assert_eq!(
        refused(&project, apply_preset(&["p10", "p99"], film(), FULL)),
        OpError::Missing {
            what: "photo",
            id: "p99".into()
        }
    );
    assert_eq!(
        refused(&project, apply_preset(&["p10"], film(), 100.5)),
        range("amount")
    );
    assert_eq!(
        refused(&project, apply_preset(&["p10"], film(), -1.0)),
        range("amount")
    );
    let mut no_id = film();
    no_id.id = String::new();
    assert_eq!(
        refused(&project, apply_preset(&["p10"], no_id, FULL)),
        range("preset")
    );
    let mut nothing = film();
    nothing.look = PresetLook::default();
    assert_eq!(
        refused(&project, apply_preset(&["p10"], nothing, FULL)),
        range("look")
    );
    // Moving: a photo with no preset, or one whose preset was changed by hand.
    assert_eq!(
        refused(&project, amount(&["p10"], 50.0)),
        OpError::Missing {
            what: "preset",
            id: "p10".into()
        }
    );
    clavilux_model::expand(&mut project, apply_preset(&["p10"], film(), FULL)).unwrap();
    assert_eq!(refused(&project, amount(&["p10"], 101.0)), range("amount"));
    let preset_node = version(&project, "p10")
        .grade
        .nodes
        .last()
        .unwrap()
        .id
        .clone();
    clavilux_model::apply(
        &mut project,
        Op::SetNode {
            grade: photo_target("p10"),
            id: preset_node.clone(),
            label: None,
            enabled: None,
            locked: None,
            pos: None,
            params: Some(serde_json::json!({"primaries": {"saturation": 10.0}})),
        },
    )
    .unwrap();
    assert_eq!(
        refused(&project, amount(&["p10"], 50.0)),
        range("preset_changed")
    );
    // A locked node's settings are not set.
    let mut locked = studio();
    clavilux_model::expand(&mut locked, apply_preset(&["p11"], film(), FULL)).unwrap();
    let node = version(&locked, "p11")
        .grade
        .nodes
        .last()
        .unwrap()
        .id
        .clone();
    clavilux_model::apply(
        &mut locked,
        Op::SetNode {
            grade: photo_target("p11"),
            id: node.clone(),
            label: None,
            enabled: None,
            locked: Some(true),
            pos: None,
            params: None,
        },
    )
    .unwrap();
    assert_eq!(
        refused(&locked, amount(&["p11"], 50.0)),
        OpError::NodeLocked { node }
    );
    let tab = version(&locked, "p11").grade.nodes[0].id.clone();
    let mut tab_locked = studio();
    clavilux_model::apply(
        &mut tab_locked,
        Op::SetNode {
            grade: photo_target("p11"),
            id: tab.clone(),
            label: None,
            enabled: None,
            locked: Some(true),
            pos: None,
            params: None,
        },
    )
    .unwrap();
    assert_eq!(
        refused(&tab_locked, apply_preset(&["p11"], film(), FULL)),
        OpError::NodeLocked { node: tab }
    );
    // Moving to where it is changes nothing, which is no step.
    let mut history = History::new(project.clone());
    history
        .edit(vec![apply_preset(&["p12"], film(), 60.0)], "desktop")
        .unwrap();
    assert_eq!(
        history
            .edit(vec![amount(&["p12"], 60.0)], "desktop")
            .unwrap_err(),
        TransactionError::Empty
    );
}

#[test]
fn a_version_keeps_its_preset_through_a_copy_an_operation_and_a_read() {
    let mut project = studio();
    clavilux_model::expand(&mut project, apply_preset(&["p11"], film(), 70.0)).unwrap();
    let kept = version(&project, "p11").preset.clone().unwrap();
    // A copy of the version keeps it, and its amount can be moved there too.
    clavilux_model::apply(
        &mut project,
        Op::AddVersion {
            photo: "p11".into(),
            look: None,
            index: None,
        },
    )
    .unwrap();
    let photo = project.photos.iter().find(|p| p.id == "p11").unwrap();
    assert_eq!(photo.versions[1].preset.as_ref(), Some(&kept));
    valid(&project);
    // set_version of it, whole, and taken away; each taken back by its inverse.
    let set = |preset: Option<AppliedPreset>| Op::SetVersion {
        photo: "p11".into(),
        index: 1,
        name: None,
        media: None,
        live_video: None,
        preset: Some(preset),
    };
    let before = project.clone();
    let (done, inverse) = apply_done(&mut project, set(None)).unwrap();
    assert_eq!(done, set(None));
    assert_eq!(inverse, set(Some(kept.clone())));
    valid(&project);
    clavilux_model::apply(&mut project, inverse).unwrap();
    assert_eq!(project, before);
    // A preset that is not one, or whose nodes have ids that the engine has not made, is refused.
    let mut wrong = kept.clone();
    wrong.amount = 120.0;
    assert_eq!(
        clavilux_model::apply(&mut project, set(Some(wrong))).unwrap_err(),
        OpError::OutOfRange { what: "amount" }
    );
    let mut unmade = kept.clone();
    unmade.look = unmade.look.with_node_ids(&["n9999".to_owned()]);
    assert_eq!(
        clavilux_model::apply(&mut project, set(Some(unmade))).unwrap_err(),
        OpError::Reserved { id: "n9999".into() }
    );
    // The project reads its presets back, and refuses one that is not one.
    let mut written = serde_json::to_value(&project).unwrap();
    written["photos"][1]["versions"][0]["preset"]["base"] = serde_json::json!({});
    assert!(Project::from_value(written).is_err());
    // A new photo is written with no preset.
    let fresh = serde_json::to_value(Photo::new("p1", "m5")).unwrap();
    assert!(fresh["versions"][0].get("preset").is_none());
}
