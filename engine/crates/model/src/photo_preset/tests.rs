use super::builtin::{self, Category, PREFIX};
use super::*;
use crate::grade::{fixed_points, Composite, LayerMixer, OUTPUT};

/// A corrector `id` whose saturation is `saturation` and whose Key Output Gain is `gain`.
fn corrector(id: &str, saturation: f64, gain: f64) -> Node {
    let mut node = Node::corrector(id);
    if let NodeKind::Corrector(c) = &mut node.kind {
        c.primaries.saturation = Param::Fixed(saturation);
        c.key.output.gain = Param::Fixed(gain);
    }
    node
}

/// A grade of `nodes` one after another, from the source to the output.
fn serial(nodes: Vec<Node>) -> Grade {
    let mut links = vec![];
    let mut from = SOURCE.to_owned();
    for node in &nodes {
        links.push(Link::rgb(from.clone(), node.id.clone()));
        from.clone_from(&node.id);
    }
    links.push(Link::rgb(from, OUTPUT));
    let mut grade = Grade { nodes, links };
    grade.sort_links();
    grade
}

/// A node of the Photo tab `id` whose Exposure is `exposure` and Contrast `contrast`.
fn photo_node(id: &str, exposure: f64, contrast: f64) -> Node {
    let mut node = Node::new(id, Kind::Photo);
    node.kind = NodeKind::Photo(Box::new(Basic {
        exposure,
        contrast,
        ..Basic::default()
    }));
    node
}

fn change(values: &[(&str, f64)]) -> BasicChange {
    let mut change = BasicChange::default();
    for (name, value) in values {
        *change.setting_mut(name).unwrap() = Some(*value);
    }
    change
}

/// A look that sets Exposure to 1 and Contrast to 40, and puts a corrector `a` of saturation
/// 70 after the grade.
fn look() -> PresetLook {
    PresetLook {
        basic: Some(change(&[("exposure", 1.0), ("contrast", 40.0)])),
        grade: Some(serial(vec![corrector("a", 70.0, 1.0)])),
    }
}

/// A grade of a photo that has been adjusted: Exposure 0.25 and a corrector `n4` of its own.
fn adjusted() -> Grade {
    serial(vec![
        photo_node("n3", 0.25, 0.0),
        corrector("n4", 60.0, 1.0),
    ])
}

fn basic_of(grade: &Grade) -> Basic {
    match &grade.photo_node().expect("a node of the Photo tab").kind {
        NodeKind::Photo(basic) => (**basic).clone(),
        _ => unreachable!(),
    }
}

#[test]
fn an_amount_mixes_from_where_a_slider_was_and_is_exact_at_its_ends() {
    let bounds = (-100.0, 100.0);
    let values = [
        -100.0,
        -37.3,
        -0.1,
        0.0,
        0.1,
        1.0 / 3.0,
        12.5,
        99.999,
        100.0,
    ];
    for base in values {
        for value in values {
            assert_eq!(mix(base, value, 0.0, bounds).to_bits(), base.to_bits());
            assert_eq!(mix(base, value, FULL, bounds).to_bits(), value.to_bits());
            for amount in [0.01, 1.0, 33.0, 50.0, 99.0, 99.99] {
                let mixed = mix(base, value, amount, bounds);
                assert!((-100.0..=100.0).contains(&mixed), "{base} {value} {amount}");
                let (low, high) = (base.min(value), base.max(value));
                assert!(mixed >= low - 1e-9 && mixed <= high + 1e-9);
            }
        }
    }
    assert_eq!(mix(-20.0, 40.0, 50.0, bounds), 10.0);
    assert_eq!(mix(0.0, 1.0, 25.0, (-5.0, 5.0)), 0.25);
    // Two values at the end of the bounds stay within them however the sum rounds.
    assert!(mix(100.0, 100.0, 30.0, bounds) <= 100.0);
}

#[test]
fn a_corrector_works_at_the_amount_by_its_key_output_gain_and_a_mixer_as_it_is() {
    let node = corrector("a", 70.0, 0.8);
    let gain = |node: &Node| match &node.kind {
        NodeKind::Corrector(c) => c.key.output.gain.clone(),
        _ => unreachable!(),
    };
    assert_eq!(at_amount(&node, FULL), node);
    assert_eq!(gain(&at_amount(&node, 50.0)), Param::Fixed(0.4));
    assert_eq!(gain(&at_amount(&node, 0.0)), Param::Fixed(0.0));
    // Nothing but the gain changes.
    let mut back = at_amount(&node, 25.0);
    if let NodeKind::Corrector(c) = &mut back.kind {
        c.key.output.gain = Param::Fixed(0.8);
    }
    assert_eq!(back, node);
    let mixer = Node {
        kind: NodeKind::LayerMixer(LayerMixer {
            inputs: 2,
            composite: Composite::Normal,
        }),
        ..Node::new("m", Kind::LayerMixer)
    };
    assert_eq!(at_amount(&mixer, 10.0), mixer);
}

#[test]
fn at_0_the_grade_is_the_one_the_photo_had() {
    for grade in [
        Grade::default(),
        adjusted(),
        serial(vec![corrector("n9", 40.0, 1.0)]),
    ] {
        let (made, kept) = applied(&grade, None, ("builtin:x", "X", &look()), 0.0, "new");
        assert_eq!(made, grade);
        assert_eq!(kept.amount, 0.0);
        assert!(is_live(&made, &kept));
    }
}

#[test]
fn at_100_the_sliders_and_the_nodes_are_the_preset_s_own() {
    let (made, kept) = applied(&adjusted(), None, ("pp1", "Mine", &look()), FULL, "new");
    let basic = basic_of(&made);
    assert_eq!(basic.exposure.to_bits(), 1.0_f64.to_bits());
    assert_eq!(basic.contrast.to_bits(), 40.0_f64.to_bits());
    assert_eq!(made.nodes.len(), 3);
    // The preset's node after the photo's own, as it is in the preset.
    assert_eq!(made.nodes[2], corrector("a", 70.0, 1.0));
    assert_eq!(made.link_into(OUTPUT, Port::Rgb, 0).unwrap().from, "a");
    assert_eq!(made.link_into("a", Port::Rgb, 0).unwrap().from, "n4");
    assert!(made.is_complete());
    assert_eq!(kept.base, change(&[("exposure", 0.25), ("contrast", 0.0)]));
    assert_eq!(kept.look, look());
    assert_eq!((kept.preset.as_str(), kept.name.as_str()), ("pp1", "Mine"));
    kept.check().unwrap();
    assert!(is_live(&made, &kept));
}

#[test]
fn a_photo_that_nobody_adjusted_is_given_a_node_of_the_photo_tab_only_where_it_needs_one() {
    let (made, _) = applied(&Grade::default(), None, ("p", "", &look()), 50.0, "new");
    assert_eq!(made.nodes[0].id, "new");
    assert_eq!(basic_of(&made).exposure, 0.5);
    assert_eq!(made.link_into("new", Port::Rgb, 0).unwrap().from, SOURCE);
    assert_eq!(made.link_into("a", Port::Rgb, 0).unwrap().from, "new");
    crate::photo::check_grade(&made).unwrap();
    // A look of nodes alone, or sliders set to 0, makes none.
    let nodes = PresetLook {
        basic: None,
        ..look()
    };
    let (made, _) = applied(&Grade::default(), None, ("p", "", &nodes), FULL, "new");
    assert!(made.photo_node().is_none());
    let zero = PresetLook {
        basic: Some(change(&[("tint", 0.0)])),
        grade: None,
    };
    let (made, _) = applied(&Grade::default(), None, ("p", "", &zero), FULL, "new");
    assert_eq!(made, Grade::default());
}

#[test]
fn a_preset_is_live_while_its_own_parts_are_as_it_left_them() {
    let (made, kept) = applied(&adjusted(), None, ("p", "", &look()), 60.0, "new");
    assert!(is_live(&made, &kept));
    // Another slider, a node of the photo's own, where the preset's node lies or whether it is
    // enabled: still live.
    let mut other = made.clone();
    if let NodeKind::Photo(basic) = &mut other.nodes[0].kind {
        basic.saturation = 30.0;
    }
    other.nodes[1] = corrector("n4", 10.0, 1.0);
    other.nodes[2].enabled = false;
    other.nodes[2].pos = Some(crate::grade::Pos { x: 500.0, y: 20.0 });
    assert!(is_live(&other, &kept));
    // A slider of the preset's, or a setting of its node: no more.
    let mut slider = made.clone();
    if let NodeKind::Photo(basic) = &mut slider.nodes[0].kind {
        basic.contrast = 41.0;
    }
    assert!(!is_live(&slider, &kept));
    let mut node = made.clone();
    node.nodes[2] = at_amount(&corrector("a", 71.0, 1.0), 60.0);
    assert!(!is_live(&node, &kept));
    let gone = without_nodes(&made, &["a".to_owned()]);
    assert!(!is_live(&gone, &kept));
    // At 0, its nodes are not there; one of their ids there is not the preset's doing.
    let (absent, at_zero) = applied(&adjusted(), None, ("p", "", &look()), 0.0, "new");
    assert!(is_live(&absent, &at_zero));
    assert!(!is_live(&made, &at_zero));
}

#[test]
fn moving_the_amount_is_applying_the_preset_at_that_amount() {
    for grade in [Grade::default(), adjusted()] {
        for from in [0.0, 30.0, FULL] {
            let (made, kept) = applied(&grade, None, ("p", "", &look()), from, "new");
            for to in [0.0, 1.0, 30.0, 77.5, FULL] {
                let (expected, _) = applied(&grade, None, ("p", "", &look()), to, "new");
                let retuned = retuned(&made, &kept, to, "new");
                let kept = AppliedPreset {
                    amount: to,
                    ..kept.clone()
                };
                if from > 0.0 && to <= 0.0 {
                    assert_eq!(retuned.nodes.len(), made.nodes.len());
                    assert_eq!(retuned.links, made.links);
                    let restored = super::retuned(&retuned, &kept, from, "new");
                    assert_eq!(restored, made);
                    if grade.photo_node().is_none() {
                        assert_eq!(retuned.nodes[0].id, "new");
                        assert!(basic_of(&retuned).is_neutral());
                    } else {
                        assert_eq!(stripped(&retuned, &kept, "new"), grade);
                    }
                } else {
                    assert_eq!(retuned, expected, "{from} → {to}");
                }
                assert!(is_live(&retuned, &kept), "{from} → {to}");
            }
        }
    }
}

#[test]
fn a_live_preset_is_put_in_place_of_and_a_changed_one_under_the_next() {
    let other = PresetLook {
        basic: Some(change(&[("contrast", -20.0), ("tint", 10.0)])),
        grade: Some(serial(vec![corrector("b", 30.0, 1.0)])),
    };
    let (first, kept) = applied(&adjusted(), None, ("p1", "", &look()), FULL, "new");
    let (second, again) = applied(&first, Some(&kept), ("p2", "", &other), FULL, "new");
    // Exposure goes back to what it was before the first, and its node away.
    let basic = basic_of(&second);
    assert_eq!(
        (basic.exposure, basic.contrast, basic.tint),
        (0.25, -20.0, 10.0)
    );
    let ids: Vec<&str> = second.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["n3", "n4", "b"]);
    assert_eq!(again.base, change(&[("contrast", 0.0), ("tint", 0.0)]));
    // A manual slider change survives, but the unmodified preset node is replaced.
    let mut changed = first.clone();
    if let NodeKind::Photo(basic) = &mut changed.nodes[0].kind {
        basic.exposure = 2.0;
    }
    let (stacked, on_top) = applied(&changed, Some(&kept), ("p2", "", &other), FULL, "new");
    let ids: Vec<&str> = stacked.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["n3", "n4", "b"]);
    assert_eq!(basic_of(&stacked).exposure, 2.0);
    assert_eq!(on_top.base, change(&[("contrast", 40.0), ("tint", 0.0)]));
}

#[test]
fn nodes_are_taken_away_with_what_came_into_them_linked_into_what_they_went_into() {
    let mut layered = serial(vec![corrector("n1", 50.0, 1.0)]);
    let look = PresetLook {
        basic: None,
        grade: Some({
            let mut grade = Grade {
                nodes: vec![
                    corrector("x", 30.0, 1.0),
                    corrector("y", 80.0, 1.0),
                    Node::new("m", Kind::LayerMixer),
                ],
                links: vec![
                    Link::rgb(SOURCE, "x"),
                    Link::rgb(SOURCE, "y"),
                    Link::rgb("x", "m"),
                    Link {
                        input: 1,
                        ..Link::rgb("y", "m")
                    },
                    Link::rgb("m", OUTPUT),
                ],
            };
            grade.sort_links();
            grade
        }),
    };
    look.check().unwrap();
    layered = with_nodes(layered, &look, FULL);
    assert!(layered.is_complete());
    let back = without_nodes(&layered, &look.node_ids());
    assert_eq!(back, serial(vec![corrector("n1", 50.0, 1.0)]));
}

#[test]
fn a_look_and_a_preset_kept_are_checked() {
    let range = |what| Err(OpError::OutOfRange { what });
    look().check().unwrap();
    assert_eq!(PresetLook::default().check(), range("look"));
    let empty = PresetLook {
        basic: Some(BasicChange::default()),
        grade: None,
    };
    assert_eq!(empty.check(), range("look"));
    let far = PresetLook {
        basic: Some(change(&[("exposure", 5.5)])),
        grade: None,
    };
    assert_eq!(far.check(), range("exposure"));
    let no_nodes = PresetLook {
        basic: None,
        grade: Some(Grade::default()),
    };
    assert_eq!(no_nodes.check(), range("look"));
    let photo = PresetLook {
        basic: None,
        grade: Some(serial(vec![photo_node("p", 1.0, 0.0)])),
    };
    assert_eq!(photo.check(), range("photo_node"));
    let mut keyed = serial(vec![corrector("a", 70.0, 1.0)]);
    if let NodeKind::Corrector(c) = &mut keyed.nodes[0].kind {
        c.primaries.saturation = Param::Keys(vec![crate::grade::Key {
            frame: 0,
            value: 60.0,
            interp: crate::grade::Interp::Linear,
        }]);
    }
    let keyed = PresetLook {
        basic: None,
        grade: Some(keyed),
    };
    assert_eq!(keyed.check(), range("photo_keys"));
    let mut open = serial(vec![corrector("a", 70.0, 1.0)]);
    open.links.retain(|link| link.to != OUTPUT);
    let open = PresetLook {
        basic: None,
        grade: Some(open),
    };
    assert_eq!(open.check(), range("look_incomplete"));
    let many = PresetLook {
        basic: None,
        grade: Some(serial(
            (0..=MOST_NODES)
                .map(|k| corrector(&format!("c{k}"), 50.0, 1.0))
                .collect(),
        )),
    };
    assert_eq!(many.check(), range("look_nodes"));
    // What a version keeps.
    let (_, kept) = applied(&adjusted(), None, ("p1", "Mine", &look()), 40.0, "new");
    kept.check().unwrap();
    let wrong = |edit: &dyn Fn(&mut AppliedPreset)| {
        let mut kept = kept.clone();
        edit(&mut kept);
        kept.check()
    };
    assert_eq!(wrong(&|k| k.preset = String::new()), range("preset"));
    assert_eq!(wrong(&|k| k.preset = "x".repeat(65)), range("preset"));
    assert_eq!(wrong(&|k| k.name = "y".repeat(101)), range("preset_name"));
    assert_eq!(wrong(&|k| k.name = "a\nb".into()), range("preset_name"));
    assert_eq!(wrong(&|k| k.amount = 100.5), range("amount"));
    assert_eq!(wrong(&|k| k.amount = f64::NAN), range("amount"));
    assert_eq!(
        wrong(&|k| k.base = change(&[("exposure", 0.0)])),
        range("preset_base")
    );
    assert_eq!(
        wrong(&|k| k.base = change(&[("exposure", 9.0), ("contrast", 0.0)])),
        range("preset_base")
    );
    // Written with the names that other languages read, and read back.
    let written = serde_json::to_value(&kept).unwrap();
    assert_eq!(written["preset"], "p1");
    assert_eq!(written["amount"], 40.0);
    assert_eq!(
        written["base"],
        serde_json::json!({"exposure": 0.25, "contrast": 0.0})
    );
    assert_eq!(
        serde_json::from_value::<AppliedPreset>(written).unwrap(),
        kept
    );
}

#[test]
fn the_presets_of_the_studio_are_24_looks_in_six_groups_of_four() {
    let all = builtin::all();
    assert_eq!(all.len(), 24);
    for category in Category::ALL {
        assert_eq!(
            all.iter().filter(|p| p.category == category).count(),
            4,
            "{category:?}"
        );
    }
    let mut keys: Vec<&str> = all.iter().map(|p| p.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 24);
    for preset in &all {
        preset
            .look
            .check()
            .unwrap_or_else(|e| panic!("{}: {e}", preset.key));
        assert!(preset.id().starts_with(PREFIX));
        check_id(&preset.id()).unwrap();
        assert!(!preset.name.is_empty() && preset.name.len() <= LONGEST_NAME);
        assert_eq!(builtin::find(&preset.id()).as_ref(), Some(preset));
        // Each is a look of its own.
        assert_eq!(all.iter().filter(|p| p.look == preset.look).count(), 1);
        // At 0 each changes nothing, and at 100 sets its own.
        let (made, kept) = applied(
            &adjusted(),
            None,
            (&preset.id(), preset.name, &preset.look),
            0.0,
            "new",
        );
        assert_eq!(made, adjusted());
        assert!(is_live(&made, &kept));
    }
    assert_eq!(builtin::find("builtin:nothing"), None);
    assert_eq!(builtin::find("portrait_soft"), None);
    // The groups are written as a client reads them.
    let names: Vec<String> = Category::ALL
        .iter()
        .map(|c| {
            serde_json::to_value(c)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        names,
        ["portrait", "landscape", "film", "japanese", "bw", "vintage"]
    );
}

#[test]
fn a_look_s_nodes_are_renamed_in_their_links_too() {
    let look = look();
    let renamed = look.with_node_ids(&["n40".to_owned()]);
    assert_eq!(renamed.node_ids(), ["n40"]);
    let grade = renamed.grade.unwrap();
    assert_eq!(grade.link_into("n40", Port::Rgb, 0).unwrap().from, SOURCE);
    assert_eq!(grade.link_into(OUTPUT, Port::Rgb, 0).unwrap().from, "n40");
    let sliders = PresetLook {
        basic: look.basic.clone(),
        grade: None,
    };
    assert_eq!(sliders.with_node_ids(&[]), sliders);
    // A curve of a look is kept whole.
    let mut curved = Node::corrector("c");
    if let NodeKind::Corrector(c) = &mut curved.kind {
        c.curves.y.points = fixed_points(&[[0.0, 0.1], [1.0, 0.9]]);
    }
    let with_curve = PresetLook {
        basic: None,
        grade: Some(serial(vec![curved.clone()])),
    };
    let renamed = with_curve.with_node_ids(&["n2".to_owned()]);
    assert_eq!(renamed.grade.unwrap().nodes[0].kind, curved.kind);
}
