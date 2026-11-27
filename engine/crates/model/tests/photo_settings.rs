//! Settings of a photo pasted onto others (`paste_photo_settings`): Copy Settings, Paste Settings
//! and Sync Settings of the Photo page, and Reset Settings. What each part makes of the version
//! and of the photo, that a batch is one step taken back whole, that a node of the grade given is
//! named anew where it must be and the last preset given with it, and what it refuses.

#![allow(
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    reason = "an edit is given as a client gives it; a chain of steps, or refusals"
)]

use columbina_model::grade::{Basic, BasicChange, Link, Node, NodeKind, Param};
use columbina_model::photo_preset::{builtin, is_live, Preset};
use columbina_model::photo_settings::{CopiedFrame, Settings, Size};
use columbina_model::{
    AppliedPreset, Edit, EditError, Flag, Frame, Grade, History, Label, Media, Op, OpError, Photo,
    PhotoPlace, Project, Rect, Target,
};

/// A still of `width` by `height`.
fn still(id: &str, width: u32, height: u32) -> Media {
    let mut media = Media::clone(&Project::sample().media[0]);
    media.id = id.into();
    media.name = format!("{id}.jpg");
    media.path = format!("C:/photos/{id}.jpg");
    media.facts.audio = None;
    let video = media.facts.video.as_mut().unwrap();
    video.still = true;
    (video.width, video.height, video.rotation) = (width, height, 0);
    video.codec = "mjpeg".into();
    media
}

/// The sample project with four photos: p10 that nobody touched; p11 with Exposure 0.25, its
/// corrector n20, a crop and the preset Warm Film at 60, rated 4, picked, labelled teal, with a
/// keyword, a title and a caption; p12 that nobody touched; all three of m5 (600 by 400); and p13
/// of m6 (200 by 300), which nobody touched.
fn studio() -> Project {
    let mut project = Project::sample();
    project.media.push(still("m5", 600, 400).into());
    project.media.push(still("m6", 200, 300).into());
    project.next_id = 10;
    let photos = ["m5", "m5", "m5", "m6"]
        .iter()
        .map(|media| PhotoPlace {
            photo: Photo::new("", *media),
            index: None,
            albums: vec![],
        })
        .collect();
    columbina_model::apply(&mut project, Op::AddPhotos { photos }).unwrap();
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
    let mut grade = version(&project, "p11").grade.clone();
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
    columbina_model::apply(
        &mut project,
        Op::SetGrade {
            grade: photo_target("p11"),
            value: grade,
        },
    )
    .unwrap();
    columbina_model::expand(
        &mut project,
        Edit::ApplyPhotoPreset {
            photos: vec!["p11".into()],
            preset: film(),
            amount: 60.0,
        },
    )
    .unwrap();
    columbina_model::apply(
        &mut project,
        Op::SetPhotoFrame {
            photo: "p11".into(),
            frame: Frame {
                crop: Some(Rect {
                    x: 60.0,
                    y: 40.0,
                    width: 300.0,
                    height: 200.0,
                }),
                angle: 2.5,
                turns: 0,
                flip_horizontal: true,
                flip_vertical: false,
            },
        },
    )
    .unwrap();
    let mut written = columbina_model::PhotoChange::of("p11");
    written.rating = Some(4);
    written.flag = Some(Flag::Pick);
    written.label = Some(Some(Label::Teal));
    written.keywords = Some(vec!["Harbour".into()]);
    written.title = Some("Evening".into());
    written.caption = Some("From the pier".into());
    columbina_model::apply(
        &mut project,
        Op::SetPhotos {
            photos: vec![written],
        },
    )
    .unwrap();
    valid(&project);
    project
}

fn film() -> Preset {
    let preset = builtin::find("builtin:film_warm").unwrap();
    Preset {
        id: preset.id(),
        name: preset.name.into(),
        look: preset.look,
    }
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
}

fn photo<'a>(project: &'a Project, id: &str) -> &'a Photo {
    project.photos.iter().find(|p| p.id == id).unwrap()
}

fn version<'a>(project: &'a Project, id: &str) -> &'a columbina_model::Look {
    photo(project, id).current().unwrap()
}

fn basic_of(grade: &Grade) -> Basic {
    match &grade.photo_node().expect("a node of the Photo tab").kind {
        NodeKind::Photo(basic) => (**basic).clone(),
        _ => unreachable!(),
    }
}

/// Every setting of photo `id` of `project`, as a client copies them.
fn copied(project: &Project, id: &str) -> Settings {
    let photo = photo(project, id);
    let look = photo.current().unwrap();
    let basic = look
        .grade
        .photo_node()
        .map_or_else(Basic::default, |node| match &node.kind {
            NodeKind::Photo(basic) => (**basic).clone(),
            _ => unreachable!(),
        });
    let mut sliders = BasicChange::default();
    for (name, value) in columbina_model::grade::basic::SETTINGS
        .iter()
        .map(|(name, _)| *name)
        .zip(basic.values())
    {
        *sliders.setting_mut(name).unwrap() = Some(value);
    }
    let media = project.media.iter().find(|m| m.id == photo.media).unwrap();
    let video = media.facts.video.as_ref().unwrap();
    Settings {
        frame: Some(CopiedFrame::of(&look.frame, video.width, video.height)),
        basic: Some(sliders),
        grade: Some(look.grade.without_photo_node()),
        preset: Some(look.preset.clone()),
        raw: Some(look.raw.clone()),
        lens: None,
        effects: None,
        beauty: None,
        reshape: None,
        rating: Some(photo.rating),
        flag: Some(photo.flag),
        label: Some(photo.label),
        keywords: Some(photo.keywords.clone()),
        title: Some(photo.title.clone()),
        caption: Some(photo.caption.clone()),
    }
}

fn paste(photos: &[&str], settings: Settings) -> Edit {
    Edit::PastePhotoSettings {
        photos: photos.iter().map(|p| (*p).to_owned()).collect(),
        settings: Box::new(settings),
    }
}

/// Work `edit` out, which is refused, and check that it changed nothing; give why.
fn refused(project: &Project, edit: Edit) -> OpError {
    let mut tried = project.clone();
    let Err(error) = columbina_model::expand(&mut tried, edit.clone()) else {
        panic!("{edit:?} is refused")
    };
    assert_eq!(&tried, project, "{edit:?}");
    match error {
        EditError::Op(error) => error,
        other => panic!("{edit:?}: {other}"),
    }
}

#[test]
fn every_setting_pasted_onto_photos_makes_them_look_as_the_one_copied_in_one_step() {
    let before = studio();
    let settings = copied(&before, "p11");
    let mut history = History::new(before.clone());
    let changed = history
        .edit(vec![paste(&["p10", "p12"], settings)], "desktop")
        .unwrap();
    let after = history.project().clone();
    valid(&after);
    let kinds: Vec<&str> = changed
        .applied
        .done
        .iter()
        .map(|op| match op {
            Op::SetGrade { .. } => "set_grade",
            Op::SetVersion { .. } => "set_version",
            Op::SetPhotoFrame { .. } => "set_photo_frame",
            Op::SetPhotos { .. } => "set_photos",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "set_grade",
            "set_version",
            "set_photo_frame",
            "set_grade",
            "set_version",
            "set_photo_frame",
            "set_photos"
        ]
    );
    let source = version(&before, "p11");
    for id in ["p10", "p12"] {
        let look = version(&after, id);
        // Its node of the Photo tab is its own, made first, with the sliders copied; the
        // corrector and the preset's node keep their ids, which the project can take.
        assert_eq!(basic_of(&look.grade), basic_of(&source.grade));
        assert_ne!(look.grade.nodes[0].id, "");
        let ids: Vec<&str> = look.grade.nodes[1..]
            .iter()
            .map(|n| n.id.as_str())
            .collect();
        let source_ids: Vec<&str> = source.grade.nodes[1..]
            .iter()
            .map(|n| n.id.as_str())
            .collect();
        assert_eq!(ids, source_ids);
        assert_eq!(look.grade.nodes[1..], source.grade.nodes[1..]);
        assert!(look.grade.is_complete());
        // The preset comes with them, and its amount can be moved there.
        let kept = look.preset.as_ref().unwrap();
        assert_eq!(kept, source.preset.as_ref().unwrap());
        assert!(is_live(&look.grade, kept));
        assert_eq!(look.frame, source.frame);
        let written = photo(&after, id);
        assert_eq!(
            (written.rating, written.flag, written.label),
            (4, Flag::Pick, Some(Label::Teal))
        );
        assert_eq!(written.keywords, ["Harbour"]);
        assert_eq!(
            (written.title.as_str(), written.caption.as_str()),
            ("Evening", "From the pier")
        );
    }
    // One undo takes both back; a redo does them again.
    history.undo("desktop").unwrap().unwrap();
    assert_eq!(history.project().photos, before.photos);
    assert!(!history.can_undo());
    history.redo("desktop").unwrap().unwrap();
    assert_eq!(history.project(), &after);
    // Moving the amount on a photo pasted onto works there as on the one copied.
    columbina_model::expand(
        &mut history.project().clone(),
        Edit::SetPhotoPresetAmount {
            photos: vec!["p10".into(), "p11".into()],
            amount: 20.0,
        },
    )
    .unwrap();
}

#[test]
fn settings_pasted_onto_the_photo_they_were_copied_from_change_nothing() {
    let before = studio();
    let mut project = before.clone();
    let done =
        columbina_model::expand(&mut project, paste(&["p11"], copied(&before, "p11"))).unwrap();
    assert!(done.done.is_empty(), "{:?}", done.done);
    assert_eq!(project, before);
}

#[test]
fn a_node_given_whose_id_the_photo_holds_is_named_anew_with_the_preset_given() {
    let mut before = studio();
    let source = version(&before, "p11").clone();
    // p12 has a node of the Photo tab whose id is that of the preset's node in p11's grade.
    let taken = source.grade.nodes.last().unwrap().id.clone();
    let mut tab = Node::new(taken.as_str(), columbina_model::grade::Kind::Photo);
    if let NodeKind::Photo(basic) = &mut tab.kind {
        basic.clarity = 30.0;
    }
    let grade = Grade {
        nodes: vec![tab],
        links: vec![
            Link::rgb("source", taken.as_str()),
            Link::rgb(taken.as_str(), "output"),
        ],
    };
    columbina_model::apply(
        &mut before,
        Op::SetGrade {
            grade: photo_target("p12"),
            value: grade,
        },
    )
    .unwrap();
    let settings = Settings {
        grade: Some(source.grade.without_photo_node()),
        preset: Some(source.preset.clone()),
        ..Settings::default()
    };
    let mut project = before.clone();
    columbina_model::expand(&mut project, paste(&["p12"], settings)).unwrap();
    valid(&project);
    let look = version(&project, "p12");
    // Its own node of the Photo tab stays first, with its own sliders; the corrector keeps its id.
    let ids: Vec<&str> = look.grade.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert_eq!((ids[0], ids[1]), (taken.as_str(), "n20"));
    assert_eq!(basic_of(&look.grade).clarity, 30.0);
    assert_ne!(ids[2], taken);
    assert_eq!(look.grade.nodes[2].kind, source.grade.nodes[2].kind);
    assert!(look.grade.is_complete());
    // The preset names its node as it is named there now.
    let kept = look.preset.as_ref().unwrap();
    assert_eq!(kept.look.grade.as_ref().unwrap().nodes[0].id, ids[2]);
    assert_eq!(kept.amount, 60.0);
}

#[test]
fn a_crop_pasted_onto_a_picture_of_another_size_keeps_its_place_and_shape() {
    let before = studio();
    let settings = Settings {
        frame: copied(&before, "p11").frame,
        ..Settings::default()
    };
    let mut project = before.clone();
    columbina_model::expand(&mut project, paste(&["p13"], settings)).unwrap();
    let frame = &version(&project, "p13").frame;
    assert_eq!(frame.angle, 2.5);
    assert!(frame.flip_horizontal);
    let crop = frame.crop.unwrap();
    // Of 3:2, as wide as its share (a half) of 200 allows, its middle at the same share.
    assert!((crop.width - 100.0).abs() < 1e-9 && (crop.height - 100.0 / 1.5).abs() < 1e-9);
    assert!((crop.x + crop.width / 2.0 - 70.0).abs() < 1e-9);
    assert!((crop.y + crop.height / 2.0 - 105.0).abs() < 1e-9);
    valid(&project);
}

#[test]
fn reset_settings_take_the_photo_back_to_where_nobody_touched_it_but_its_node_of_the_photo_tab() {
    let before = studio();
    let mut zeros = BasicChange::default();
    for (name, _) in columbina_model::grade::basic::SETTINGS {
        *zeros.setting_mut(name).unwrap() = Some(0.0);
    }
    let reset = Settings {
        frame: Some(CopiedFrame::of(&Frame::default(), 1, 1)),
        basic: Some(zeros),
        grade: Some(Grade::default()),
        preset: Some(None),
        raw: Some(None),
        lens: None,
        effects: None,
        beauty: None,
        reshape: None,
        rating: Some(0),
        flag: Some(Flag::None),
        label: Some(None),
        keywords: Some(vec![]),
        title: Some(String::new()),
        caption: Some(String::new()),
    };
    let mut history = History::new(before.clone());
    history
        .edit(vec![paste(&["p10", "p11"], reset)], "desktop")
        .unwrap();
    let after = history.project().clone();
    valid(&after);
    let look = version(&after, "p11");
    assert_eq!(look.grade.nodes.len(), 1);
    assert!(basic_of(&look.grade).is_neutral());
    assert_eq!(look.preset, None);
    assert_eq!(look.frame, Frame::default());
    let photo = photo(&after, "p11");
    assert_eq!(
        (photo.rating, photo.flag, photo.label),
        (0, Flag::None, None)
    );
    assert!(photo.keywords.is_empty() && photo.title.is_empty() && photo.caption.is_empty());
    // p10, which nobody touched, keeps a grade of no node.
    assert_eq!(version(&after, "p10").grade, Grade::default());
    history.undo("desktop").unwrap().unwrap();
    assert_eq!(history.project().photos, before.photos);
}

#[test]
fn the_last_preset_taken_away_alone_puts_back_what_it_changed() {
    let before = studio();
    let mut project = before.clone();
    let settings = Settings {
        preset: Some(None),
        ..Settings::default()
    };
    columbina_model::expand(&mut project, paste(&["p11"], settings)).unwrap();
    let look = version(&project, "p11");
    assert_eq!(look.preset, None);
    // Its sliders are back where they were, and its node is gone; the photo's own stay.
    let basic = basic_of(&look.grade);
    assert_eq!((basic.exposure, basic.temperature), (0.25, 0.0));
    let ids: Vec<&str> = look.grade.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[1], "n20");
    // One whose look was changed by hand is only forgotten.
    let mut changed = before.clone();
    columbina_model::expand(
        &mut changed,
        Edit::SetPhotoBasic {
            photo: "p11".into(),
            settings: BasicChange {
                temperature: Some(1.0),
                ..BasicChange::default()
            },
            layer: None,
        },
    )
    .unwrap();
    let grade = version(&changed, "p11").grade.clone();
    let settings = Settings {
        preset: Some(None),
        ..Settings::default()
    };
    columbina_model::expand(&mut changed, paste(&["p11"], settings)).unwrap();
    assert_eq!(version(&changed, "p11").grade, grade);
    assert_eq!(version(&changed, "p11").preset, None);
}

#[test]
fn what_is_written_of_photos_is_one_set_photos_of_those_that_change() {
    let before = studio();
    let settings = Settings {
        rating: Some(4),
        keywords: Some(vec!["Harbour".into()]),
        ..Settings::default()
    };
    let mut project = before.clone();
    let done =
        columbina_model::expand(&mut project, paste(&["p10", "p11", "p12"], settings)).unwrap();
    let [Op::SetPhotos { photos }] = &done.done[..] else {
        panic!("{:?}", done.done)
    };
    let ids: Vec<&str> = photos.iter().map(|change| change.id.as_str()).collect();
    assert_eq!(ids, ["p10", "p12"]);
    assert_eq!(photo(&project, "p12").rating, 4);
    assert_eq!(photo(&project, "p12").keywords, ["Harbour"]);
}

#[test]
fn paste_photo_settings_is_read_as_a_client_writes_it_and_refuses_what_is_not_so() {
    let project = studio();
    let text = r#"{"edit": "paste_photo_settings", "photos": ["p10"],
        "settings": {"basic": {"exposure": 1}, "preset": null, "flag": "reject"}}"#;
    let edit: Edit = serde_json::from_str(text).unwrap();
    let Edit::PastePhotoSettings { photos, settings } = &edit else {
        panic!("{edit:?}")
    };
    assert_eq!(photos, &["p10"]);
    assert_eq!(settings.preset, Some(None));
    assert_eq!(settings.flag, Some(Flag::Reject));
    let mut done = project.clone();
    columbina_model::expand(&mut done, edit).unwrap();
    assert_eq!(basic_of(&version(&done, "p10").grade).exposure, 1.0);
    let range = |what| OpError::OutOfRange { what };
    let one = Settings {
        rating: Some(1),
        ..Settings::default()
    };
    assert_eq!(refused(&project, paste(&[], one.clone())), range("photos"));
    assert_eq!(
        refused(&project, paste(&["p10", "p10"], one.clone())),
        range("photos")
    );
    assert!(matches!(
        refused(&project, paste(&["p10", "p99"], one.clone())),
        OpError::Missing { what: "photo", .. }
    ));
    assert_eq!(
        refused(&project, paste(&["p10"], Settings::default())),
        range("settings")
    );
    let too_bright = Settings {
        basic: Some(BasicChange {
            exposure: Some(5.5),
            ..BasicChange::default()
        }),
        ..Settings::default()
    };
    assert_eq!(
        refused(&project, paste(&["p10"], too_bright)),
        range("exposure")
    );
    let tabbed = Settings {
        grade: Some(version(&project, "p11").grade.clone()),
        ..Settings::default()
    };
    assert_eq!(
        refused(&project, paste(&["p10"], tabbed)),
        range("photo_node")
    );
    let off = Settings {
        frame: Some(CopiedFrame {
            crop: Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            }),
            angle: 0.0,
            turns: 0,
            flip_horizontal: false,
            flip_vertical: false,
            canvas: None,
        }),
        ..Settings::default()
    };
    assert_eq!(
        refused(&project, paste(&["p10"], off)),
        range("photo_frame")
    );
    let broken = Settings {
        preset: Some(Some(AppliedPreset {
            amount: 120.0,
            ..version(&project, "p11").preset.clone().unwrap()
        })),
        ..Settings::default()
    };
    assert_eq!(refused(&project, paste(&["p10"], broken)), range("amount"));
    // The node of the Photo tab locked: its sliders are not set.
    let mut locked = project.clone();
    let mut grade = version(&locked, "p11").grade.clone();
    grade.nodes[0].locked = true;
    let tab = grade.nodes[0].id.clone();
    columbina_model::apply(
        &mut locked,
        Op::SetGrade {
            grade: photo_target("p11"),
            value: grade,
        },
    )
    .unwrap();
    let brighter = Settings {
        basic: Some(BasicChange {
            exposure: Some(1.0),
            ..BasicChange::default()
        }),
        ..Settings::default()
    };
    assert_eq!(
        refused(&locked, paste(&["p10", "p11"], brighter)),
        OpError::NodeLocked { node: tab }
    );
    // A size of a canvas is written as it is read.
    let size: Size = serde_json::from_str(r#"{"width": 6000, "height": 4000}"#).unwrap();
    assert_eq!(size.width, 6000.0);
}
