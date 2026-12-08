use super::*;
use clavilux_model::grade::{Grade, Link, Node, Param};
use clavilux_model::{Look, Photo};

fn reason(fault: &Fault) -> Value {
    serde_json::to_value(fault).unwrap()["data"]["reason"].clone()
}

/// A look of Exposure 0.5 and a corrector of saturation 70.
fn look() -> PresetLook {
    let mut node = Node::corrector("n7");
    if let NodeKind::Corrector(c) = &mut node.kind {
        c.primaries.saturation = Param::Fixed(70.0);
    }
    let mut grade = Grade {
        nodes: vec![node],
        links: vec![Link::rgb("source", "n7"), Link::rgb("n7", "output")],
    };
    grade.sort_links();
    PresetLook {
        basic: Some(BasicChange {
            exposure: Some(0.5),
            ..BasicChange::default()
        }),
        grade: Some(grade),
    }
}

#[test]
fn presets_are_saved_in_order_renamed_and_deleted_and_the_studio_s_are_listed_first() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("photo_presets");
    let listed = list(&root).unwrap();
    assert_eq!(listed.len(), 24);
    assert!(listed.iter().all(|preset| preset.builtin));
    assert_eq!(listed[0].id, "builtin:portrait_soft");
    assert_eq!(listed[0].category, "portrait");
    let mine = save_new(&root, "  Mine  ", look()).unwrap();
    assert_eq!((mine.id.as_str(), mine.name.as_str()), ("pp1", "Mine"));
    assert_eq!(
        reason(&save_new(&root, "Mine", look()).unwrap_err()),
        "name_taken"
    );
    assert_eq!(
        reason(&save_new(&root, " ", look()).unwrap_err()),
        "out_of_range"
    );
    assert_eq!(
        reason(&save_new(&root, &"x".repeat(101), look()).unwrap_err()),
        "out_of_range"
    );
    assert_eq!(
        reason(&save_new(&root, "None", PresetLook::default()).unwrap_err()),
        "out_of_range"
    );
    let second = save_new(&root, "Second", look()).unwrap();
    assert_eq!(second.id, "pp2");
    let listed = list(&root).unwrap();
    assert_eq!(listed.len(), 26);
    assert_eq!(
        (
            listed[24].id.as_str(),
            listed[24].category.as_str(),
            listed[24].builtin
        ),
        ("pp1", "user", false)
    );
    assert_eq!(rename(&root, "pp1", "Renamed").unwrap().name, "Renamed");
    assert_eq!(
        reason(&rename(&root, "pp1", "Second").unwrap_err()),
        "name_taken"
    );
    // Its own name again is no clash.
    rename(&root, "pp1", "Renamed").unwrap();
    assert_eq!(
        reason(&rename(&root, "builtin:film_warm", "Mine").unwrap_err()),
        "builtin"
    );
    assert_eq!(
        reason(&delete(&root, "builtin:film_warm").unwrap_err()),
        "builtin"
    );
    delete(&root, "pp1").unwrap();
    assert_eq!(reason(&get(&root, "pp1").unwrap_err()), "missing");
    assert_eq!(reason(&delete(&root, "pp1").unwrap_err()), "missing");
    assert_eq!(
        reason(&get(&root, "builtin:nothing").unwrap_err()),
        "missing"
    );
    assert_eq!(
        get(&root, "builtin:bw_classic").unwrap().name,
        "Classic B&W"
    );
    // An id is never given twice.
    assert_eq!(save_new(&root, "Third", look()).unwrap().id, "pp3");
    let written: Value =
        serde_json::from_slice(&fs::read(root.join("presets.json")).unwrap()).unwrap();
    assert_eq!(written["format"], 1);
    assert_eq!(written["next"], 4);
    assert!(!root.join(".lock").exists());
    assert!(!root.join("presets.json.part").exists());
}

#[test]
fn a_library_of_another_format_or_with_a_look_that_is_not_one_is_refused_and_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    for text in [
        r#"{"format": 2, "next": 1, "presets": []}"#.to_owned(),
        "not json".to_owned(),
        json!({"format": 1, "next": 2, "presets": [
            {"id": "pp1", "name": "Bad", "look": {"basic": {"exposure": 9.0}}}
        ]})
        .to_string(),
        json!({"format": 1, "next": 2, "presets": [
            {"id": "pp1", "name": "Odd", "look": {"basic": {"exposure": 1.0}, "colour": 1}}
        ]})
        .to_string(),
    ] {
        fs::write(root.join("presets.json"), &text).unwrap();
        let fault = list(&root).unwrap_err();
        assert_eq!(reason(&fault), "photo_presets", "{text}");
        assert_eq!(fs::read_to_string(root.join("presets.json")).unwrap(), text);
        assert!(!root.join(".lock").exists());
    }
}

#[test]
fn presets_are_exported_to_a_file_and_imported_back_under_new_ids_and_free_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    save_new(&root, "Mine", look()).unwrap();
    let file = dir.path().join("presets.json");
    let ids = ["pp1".to_owned(), "builtin:film_cinema".to_owned()];
    assert_eq!(export(&root, &ids, &file, false).unwrap(), 2);
    let written: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written["format"], FILE_FORMAT);
    assert_eq!(written["version"], 1);
    assert_eq!(written["presets"][1]["name"], "Cinematic");
    // A file there is not written over unless it is to be.
    assert_eq!(
        reason(&export(&root, &ids, &file, false).unwrap_err()),
        "exists"
    );
    export(&root, &ids[..1], &file, true).unwrap();
    export(&root, &ids, &file, true).unwrap();
    assert_eq!(
        reason(&export(&root, &[], &file, true).unwrap_err()),
        "presets"
    );
    let twice = ["pp1".to_owned(), "pp1".to_owned()];
    assert_eq!(
        reason(&export(&root, &twice, &file, true).unwrap_err()),
        "presets"
    );
    assert_eq!(
        reason(&export(&root, &ids, Path::new("presets.json"), true).unwrap_err()),
        "relative"
    );
    let nowhere = dir.path().join("no folder").join("p.json");
    assert_eq!(
        reason(&export(&root, &ids, &nowhere, true).unwrap_err()),
        "not_a_folder"
    );
    // Imported, each is a new preset of the user's; a name taken is numbered.
    let kept = import(&root, &file).unwrap();
    let names: Vec<_> = kept
        .iter()
        .map(|p| (p.id.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(names, [("pp2", "Mine (2)"), ("pp3", "Cinematic")]);
    assert_eq!(
        kept[1].look,
        builtin::find("builtin:film_cinema").unwrap().look
    );
    let again = import(&root, &file).unwrap();
    assert_eq!(again[0].name, "Mine (3)");
    assert_eq!(again[1].name, "Cinematic (2)");
}

#[test]
fn a_file_that_is_not_one_of_presets_imports_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let file = dir.path().join("in.json");
    let good = json!({"name": "Good", "look": {"basic": {"exposure": 1.0}}});
    for wrong in [
        json!({"format": "something else", "version": 1, "presets": [good]}),
        json!({"format": FILE_FORMAT, "version": 2, "presets": [good]}),
        json!({"format": FILE_FORMAT, "version": 1, "presets": []}),
        json!({"format": FILE_FORMAT, "version": 1, "presets": [good, {"name": "Bad", "look": {"basic": {"exposure": 7.0}}}]}),
        json!({"format": FILE_FORMAT, "version": 1, "presets": [good, {"name": "", "look": {"basic": {"exposure": 1.0}}}]}),
        json!({"format": FILE_FORMAT, "version": 1, "presets": [{"name": "Photo", "look": {"grade": {
            "nodes": [{"id": "a", "kind": "photo", "label": "", "enabled": true, "params": {
                "temperature": 0.0, "tint": 0.0, "exposure": 1.0, "contrast": 0.0, "highlights": 0.0,
                "shadows": 0.0, "whites": 0.0, "blacks": 0.0, "texture": 0.0, "clarity": 0.0,
                "dehaze": 0.0, "vibrance": 0.0, "saturation": 0.0}}],
            "links": [{"from": "source", "to": "a", "kind": "rgb", "input": 0},
                      {"from": "a", "to": "output", "kind": "rgb", "input": 0}]}}}]}),
        json!({"format": FILE_FORMAT, "version": 1, "presets": [good], "extra": true}),
    ] {
        fs::write(&file, wrong.to_string()).unwrap();
        let fault = import(&root, &file).unwrap_err();
        assert_eq!(reason(&fault), "photo_presets", "{wrong}");
        assert!(list(&root).unwrap().iter().all(|p| p.builtin), "{wrong}");
    }
    let many: Vec<Value> = (0..=200).map(|_| good.clone()).collect();
    fs::write(
        &file,
        json!({"format": FILE_FORMAT, "version": 1, "presets": many}).to_string(),
    )
    .unwrap();
    assert_eq!(reason(&import(&root, &file).unwrap_err()), "photo_presets");
    // A file too long is not read.
    let long = vec![b' '; usize::try_from(MOST_FILE_BYTES).unwrap() + 1];
    fs::write(&file, long).unwrap();
    assert_eq!(reason(&import(&root, &file).unwrap_err()), "photo_presets");
    // A folder is not a file.
    assert_eq!(
        reason(&import(&root, dir.path()).unwrap_err()),
        "photo_presets"
    );
}

#[test]
fn a_file_of_presets_that_an_older_version_exported_under_its_former_name_is_imported() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let file = dir.path().join("in.json");
    let good = json!({"name": "Good", "look": {"basic": {"exposure": 1.0}}});
    fs::write(
        &file,
        json!({"format": legacy::PHOTO_PRESETS_FORMAT, "version": 1, "presets": [good]})
            .to_string(),
    )
    .unwrap();
    let kept = import(&root, &file).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name, "Good");
}

/// A project with photo p1 whose grade has the node of the Photo tab and a corrector of its own.
fn project_with_photo() -> Project {
    let mut project = Project::new();
    let mut photo = Photo::new("p1", "m1");
    let mut tab = Node::new("n2", clavilux_model::Kind::Photo);
    tab.kind = NodeKind::Photo(Box::new(Basic {
        exposure: 1.5,
        tint: -10.0,
        ..Basic::default()
    }));
    let mut own = Node::corrector("n3");
    if let NodeKind::Corrector(c) = &mut own.kind {
        c.primaries.saturation = Param::Fixed(30.0);
    }
    let mut grade = Grade {
        nodes: vec![tab, own],
        links: vec![
            Link::rgb("source", "n2"),
            Link::rgb("n2", "n3"),
            Link::rgb("n3", "output"),
        ],
    };
    grade.sort_links();
    photo.versions[0] = Look {
        grade,
        ..Look::new("Version 1")
    };
    project.photos.push(photo.into());
    project
}

#[test]
fn the_look_saved_from_a_photo_is_every_slider_and_the_nodes_after_the_photo_tab() {
    let project = project_with_photo();
    let both = look_of(
        &project,
        "p1",
        Parts {
            sliders: true,
            grade: true,
        },
    )
    .unwrap();
    let basic = both.basic.clone().unwrap();
    assert_eq!(basic.given().iter().filter(|v| v.is_some()).count(), 13);
    assert_eq!(
        (basic.exposure, basic.tint, basic.contrast),
        (Some(1.5), Some(-10.0), Some(0.0))
    );
    let grade = both.grade.clone().unwrap();
    assert_eq!(grade.nodes.len(), 1);
    assert_eq!(grade.nodes[0].id, "n3");
    assert_eq!(
        grade
            .link_into("n3", clavilux_model::Port::Rgb, 0)
            .unwrap()
            .from,
        "source"
    );
    let sliders = look_of(
        &project,
        "p1",
        Parts {
            sliders: true,
            grade: false,
        },
    )
    .unwrap();
    assert_eq!((sliders.basic, sliders.grade), (Some(basic), None));
    let nodes = look_of(
        &project,
        "p1",
        Parts {
            sliders: false,
            grade: true,
        },
    )
    .unwrap();
    assert_eq!((nodes.basic, nodes.grade), (None, Some(grade)));
    let neither = Parts {
        sliders: false,
        grade: false,
    };
    assert_eq!(
        reason(&look_of(&project, "p1", neither).unwrap_err()),
        "out_of_range"
    );
    assert_eq!(
        reason(&look_of(&project, "p9", neither).unwrap_err()),
        "missing"
    );
    // A photo that nobody adjusted: its sliders at 0, and no node to keep.
    let mut plain = Project::new();
    plain.photos.push(Photo::new("p1", "m1").into());
    let zero = look_of(
        &plain,
        "p1",
        Parts {
            sliders: true,
            grade: true,
        },
    )
    .unwrap();
    assert_eq!(zero.grade, None);
    assert_eq!(zero.basic.unwrap().exposure, Some(0.0));
}

#[test]
fn the_edit_of_applying_a_preset_is_written_as_the_wire_reads_it() {
    let preset = Saved {
        id: "pp4".into(),
        name: "Mine".into(),
        look: look(),
    };
    let written = apply_edit(&preset, &["p1".into(), "p2".into()], 60.0);
    let edit: clavilux_model::Change = serde_json::from_value(written).unwrap();
    let clavilux_model::Change::Edit(clavilux_model::Edit::ApplyPhotoPreset {
        photos,
        preset: given,
        amount,
    }) = edit
    else {
        panic!("{edit:?}")
    };
    assert_eq!(photos, ["p1", "p2"]);
    assert_eq!(
        (given.id, given.name, given.look),
        (preset.id, preset.name, preset.look)
    );
    assert_eq!(amount, 60.0);
}
