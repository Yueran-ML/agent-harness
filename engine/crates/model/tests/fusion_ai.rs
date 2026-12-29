//! The nodes of a composition that models serve (`clavilux_model::fusion::ai`, the video spec
//! §3.11): Magic Mask, Depth Map, Relight and Object Removal. The inputs of each and the one that
//! it hands on, a new one as it is set and written, the operations that add, link and set them
//! and what they refuse, that none of their settings takes keys, and what a frame of the
//! timeline is given of them.
//!
//! Guessed bounds: none. Every bound below is one of the settings' own (the video spec §3.9 and
//! §3.11).

use clavilux_model::catalog;
use clavilux_model::fusion::{
    Composition, Fused, FusedKind, FusionMagicMask, Input, Kind, Link, MatteFilter, Node, NodeKind,
    MEDIA_IN, MEDIA_OUT,
};
use clavilux_model::grade::ai::{
    CleanPlate, DepthIsolate, DepthMap, LightKind, MagicMask, MaskClick, MaskObject, MaskQuality,
    NodeEffect, ObjectRemoval, Quality, Relight, SceneMode,
};
use clavilux_model::resolve::{video_at, Layer};
use clavilux_model::{apply, apply_done, Op, OpError, Param, Project};
use serde_json::{json, Value};

/// The kinds of node of models, in the order that the spec names them.
const OF_MODELS: [Kind; 4] = [
    Kind::MagicMask,
    Kind::DepthMap,
    Kind::Relight,
    Kind::ObjectRemoval,
];

/// Every other kind of node.
const OTHERS: [Kind; 14] = [
    Kind::MediaIn,
    Kind::MediaOut,
    Kind::Merge,
    Kind::Transform,
    Kind::Background,
    Kind::Rectangle,
    Kind::Ellipse,
    Kind::Polygon,
    Kind::Blur,
    Kind::Mosaic,
    Kind::DeltaKeyer,
    Kind::Tracker,
    Kind::PlanarTracker,
    Kind::TextPlus,
];

/// The composition of c1.
fn composition(project: &Project) -> &Composition {
    project.timelines[0].tracks[0].clips[0]
        .fusion
        .as_ref()
        .expect("c1 has a composition")
}

/// How node `id` of the composition of c1 is set.
fn kind_of<'p>(project: &'p Project, id: &str) -> &'p NodeKind {
    &composition(project)
        .node(id)
        .expect("the composition has the node")
        .kind
}

fn set(value: Option<Composition>) -> Op {
    Op::SetFusion {
        timeline: "t1".into(),
        clip: "c1".into(),
        value,
    }
}

fn add(node: Node, links: Vec<Link>) -> Op {
    Op::AddFusionNode {
        timeline: "t1".into(),
        clip: "c1".into(),
        node,
        index: None,
        links,
    }
}

fn connect(link: Link) -> Op {
    Op::ConnectFusion {
        timeline: "t1".into(),
        clip: "c1".into(),
        link,
    }
}

/// `set_fusion_node` of node `id` of c1, with nothing set.
fn set_node(id: &str) -> Op {
    Op::SetFusionNode {
        timeline: "t1".into(),
        clip: "c1".into(),
        id: id.into(),
        label: None,
        pass_through: None,
        pos: None,
        params: None,
    }
}

/// `set_fusion_node` of the `params` of node `id` of c1.
fn set_params(id: &str, patch: Value) -> Op {
    let mut op = set_node(id);
    if let Op::SetFusionNode { params, .. } = &mut op {
        *params = Some(patch);
    }
    op
}

/// `set_fusion_node` of node `id` of c1, passed through.
fn passed_through(id: &str) -> Op {
    let mut op = set_node(id);
    if let Op::SetFusionNode { pass_through, .. } = &mut op {
        *pass_through = Some(true);
    }
    op
}

fn set_keys(path: &str, param: Param) -> Op {
    Op::SetFusionKeys {
        timeline: "t1".into(),
        clip: "c1".into(),
        path: path.into(),
        param,
    }
}

/// Apply an operation, check that its inverse takes it back and that what was done does it
/// again, and give back what was done and the inverse.
fn applied(project: &mut Project, op: Op) -> (Op, Op) {
    let before = project.clone();
    let op_text = format!("{op:?}");
    let (done, inverse) = apply_done(project, op).unwrap_or_else(|e| panic!("{op_text}: {e}"));
    let after = project.clone();
    let mut undone = after.clone();
    let again = apply(&mut undone, inverse.clone()).unwrap();
    let mut expected = before;
    expected.next_id = after.next_id;
    assert_eq!(undone, expected, "{op_text} undone by {inverse:?}");
    assert_eq!(again, done, "{op_text}");
    apply(&mut undone, done.clone()).unwrap();
    assert_eq!(undone, after, "{op_text} done again as {done:?}");
    (done, inverse)
}

/// A refused operation changes nothing, `next_id` neither.
fn refused(project: &Project, op: Op) -> OpError {
    let mut copy = project.clone();
    let error = apply(&mut copy, op).unwrap_err();
    assert_eq!(&copy, project);
    error
}

/// The sample with the composition that a clip has at first on c1.
fn fused() -> Project {
    let mut project = Project::sample();
    applied(&mut project, set(Some(Composition::default())));
    project
}

/// The sample with the picture of c1 through a Magic Mask, n3, a Depth Map, n4, a Relight, n5,
/// and an Object Removal, n6, one after another into its `MediaOut`, each as a new one is:
/// `next_id` is 7.
fn chained() -> Project {
    let mut project = fused();
    let mut from = MEDIA_IN.to_owned();
    for (kind, id) in OF_MODELS.into_iter().zip(["n3", "n4", "n5", "n6"]) {
        let (_, inverse) = applied(
            &mut project,
            add(
                Node::new("", kind),
                vec![
                    Link::new(from.as_str(), "", Input::Input),
                    Link::new("", MEDIA_OUT, Input::Input),
                ],
            ),
        );
        // Its inverse takes it away and links what it took the place of back.
        assert_eq!(
            inverse,
            Op::RemoveFusionNode {
                timeline: "t1".into(),
                clip: "c1".into(),
                id: id.into(),
                links: Some(vec![Link::new(from.as_str(), MEDIA_OUT, Input::Input)]),
            }
        );
        id.clone_into(&mut from);
    }
    assert_eq!(project.next_id, 7);
    project
}

/// The one layer that the timeline shows at a frame.
fn layer_at(project: &Project, frame: i64) -> Layer {
    let mut layers = video_at(&project.timelines[0], project, frame);
    assert_eq!(layers.len(), 1, "frame {frame}");
    layers.remove(0)
}

/// The ids of the nodes of a composition at a frame, in their order.
fn ids(fused: &Fused) -> Vec<&str> {
    fused.nodes.iter().map(|node| node.id.as_str()).collect()
}

/// Objects `o1` to `o<count>` of a Magic Mask as they are written, each of one click at frame 0.
fn objects(count: usize) -> Value {
    Value::Array(
        (1..=count)
            .map(|n| {
                let click = json!({"frame": 0, "x": 0.5, "y": 0.5, "add": true});
                json!({"id": format!("o{n}"), "clicks": [click]})
            })
            .collect(),
    )
}

// Their kinds and inputs.

#[test]
fn a_node_of_models_has_its_inputs_hands_on_its_picture_and_gives_one() {
    assert_eq!(
        Kind::MagicMask.inputs(),
        &[
            Input::Input,
            Input::GarbageMatte,
            Input::SolidMatte,
            Input::Mask
        ]
    );
    assert_eq!(Kind::DepthMap.inputs(), &[Input::Input, Input::Mask]);
    assert_eq!(
        Kind::Relight.inputs(),
        &[Input::Input, Input::Normals, Input::Mask]
    );
    assert_eq!(
        Kind::ObjectRemoval.inputs(),
        &[Input::Input, Input::CleanPlate, Input::Matte, Input::Mask]
    );
    // A Magic Mask takes its mattes as a Delta Keyer takes them.
    assert_eq!(Kind::MagicMask.inputs(), Kind::DeltaKeyer.inputs());
    let names: Vec<&str> = OF_MODELS.into_iter().map(Kind::name).collect();
    assert_eq!(
        names,
        ["magic_mask", "depth_map", "relight", "object_removal"]
    );
    for kind in OF_MODELS {
        assert_eq!(kind.through(), Some(Input::Input), "{kind:?}");
        assert!(kind.has_output(), "{kind:?}");
        assert!(!kind.is_mask(), "{kind:?}");
        assert!(kind.is_ai(), "{kind:?}");
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(kind.name()));
        assert_eq!(
            serde_json::from_value::<Kind>(json!(kind.name())).unwrap(),
            kind
        );
        // Its effect mask comes after its pictures.
        assert_eq!(kind.inputs().last(), Some(&Input::Mask), "{kind:?}");
    }
    // No other kind is of models, nor takes the inputs that the nodes of models brought.
    for kind in OTHERS {
        assert!(!kind.is_ai(), "{kind:?}");
        for input in [Input::Normals, Input::CleanPlate, Input::Matte] {
            assert!(!kind.inputs().contains(&input), "{kind:?} {input:?}");
        }
    }
    for (input, name) in [
        (Input::Normals, "normals"),
        (Input::CleanPlate, "clean_plate"),
        (Input::Matte, "matte"),
    ] {
        assert_eq!(input.name(), name);
        assert_eq!(serde_json::to_value(input).unwrap(), json!(name));
        assert_eq!(serde_json::from_value::<Input>(json!(name)).unwrap(), input);
    }
}

// A new one.

#[test]
fn a_new_node_of_models_is_set_as_a_new_one_is_written_whole_and_read_back_the_same() {
    // A new Magic Mask has no object until its first stroke, and its matte as the mask makes it.
    let magic = FusionMagicMask::default();
    assert_eq!(magic.mask, MagicMask::default());
    assert_eq!(magic.mask.objects, [] as [MaskObject; 0]);
    assert_eq!(magic.mask.quality, MaskQuality::Faster);
    assert!(magic.post_multiply && !magic.restore_fringe && !magic.invert_matte);
    assert_eq!(magic.reference, None);
    assert_eq!(magic.filter, MatteFilter::Gaussian);
    assert_eq!(
        [magic.matte_blur, magic.erode, magic.gamma],
        [0.0, 0.0, 1.0]
    );
    assert_eq!(magic.threshold, [0.0, 1.0]);
    assert_eq!(
        NodeKind::new(Kind::MagicMask),
        NodeKind::MagicMask(Box::default())
    );
    assert_eq!(
        serde_json::to_value(Node::new("n3", Kind::MagicMask)).unwrap(),
        json!({
            "id": "n3", "kind": "magic_mask", "label": "", "pass_through": false, "pos": null,
            "params": {
                "mask": {"objects": [], "quality": "faster"}, "post_multiply": true,
                "reference": null, "filter": "gaussian", "matte_blur": 0.0, "erode": 0.0,
                "gamma": 1.0, "threshold": [0.0, 1.0], "restore_fringe": false,
                "invert_matte": false,
            },
        })
    );
    // New nodes use the Color page lighting convention. The saved flag
    // distinguishes them from older nodes read with their original lighting.
    let relight = Relight {
        color_lighting: true,
        ..Relight::default()
    };
    assert_eq!(
        NodeKind::new(Kind::DepthMap),
        NodeKind::DepthMap(Box::default())
    );
    assert_eq!(
        NodeKind::new(Kind::Relight),
        NodeKind::Relight(Box::new(relight.clone()))
    );
    assert_eq!(
        NodeKind::new(Kind::ObjectRemoval),
        NodeKind::ObjectRemoval(Box::default())
    );
    for (kind, effect) in [
        (Kind::DepthMap, NodeEffect::DepthMap(DepthMap::default())),
        (Kind::Relight, NodeEffect::Relight(Box::new(relight))),
        (
            Kind::ObjectRemoval,
            NodeEffect::ObjectRemoval(ObjectRemoval::default()),
        ),
    ] {
        let mut settings = serde_json::to_value(effect).unwrap();
        settings.as_object_mut().unwrap().remove("kind");
        assert_eq!(NodeKind::new(kind).params(), settings, "{kind:?}");
    }
    for kind in OF_MODELS {
        let node = Node::new("n3", kind);
        assert_eq!(node.kind.kind(), kind);
        let written = serde_json::to_value(&node).unwrap();
        assert_eq!(written["kind"], json!(kind.name()));
        assert_eq!(serde_json::from_value::<Node>(written).unwrap(), node);
        let expected = if kind == Kind::Relight {
            NodeKind::Relight(Box::default())
        } else {
            node.kind.clone()
        };
        assert_eq!(
            NodeKind::from_params(kind, json!({})).unwrap(),
            expected,
            "{kind:?}"
        );
        assert!(
            NodeKind::from_params(kind, json!({"sky": 1})).is_err(),
            "{kind:?}"
        );
        // None of its settings takes keys.
        assert_eq!(node.kind.settings(), [] as [String; 0], "{kind:?}");
        assert!(!node.kind.is_animated(), "{kind:?}");
        assert_eq!(catalog::fusion(kind).len(), 0, "{kind:?}");
    }
    for (filter, name) in [
        (MatteFilter::Box, "box"),
        (MatteFilter::Linear, "linear"),
        (MatteFilter::Gaussian, "gaussian"),
        (MatteFilter::Mitchell, "mitchell"),
        (MatteFilter::Lanczos, "lanczos"),
    ] {
        assert_eq!(serde_json::to_value(filter).unwrap(), json!(name));
    }
}

// The operations.

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "each node of models set by a patch of its settings, read back, and written"
)]
fn nodes_of_models_are_added_and_set_by_the_operations_and_read_back() {
    let mut project = chained();
    assert_eq!(
        serde_json::to_value(composition(&project)).unwrap()["links"],
        json!([
            {"from": "n6", "to": "MediaOut1", "input": "input"},
            {"from": "MediaIn1", "to": "n3", "input": "input"},
            {"from": "n3", "to": "n4", "input": "input"},
            {"from": "n4", "to": "n5", "input": "input"},
            {"from": "n5", "to": "n6", "input": "input"},
        ])
    );
    // The Magic Mask's strokes, kept as the clicks of an object, and its Matte tab.
    let (_, inverse) = applied(
        &mut project,
        set_params(
            "n3",
            json!({
                "mask": {
                    "objects": [{"id": "o1", "clicks": [
                        {"frame": 12, "x": 0.25, "y": 0.5, "add": true},
                        {"frame": 12, "x": 0.27, "y": 0.5, "add": true},
                    ]}],
                    "quality": "better", "refine": 0.25,
                },
                "post_multiply": false, "reference": 12, "filter": "lanczos",
                "matte_blur": 10.0, "erode": -5.0, "gamma": 2.2, "threshold": [0.1, 0.9],
                "restore_fringe": true, "invert_matte": true,
            }),
        ),
    );
    assert_eq!(
        inverse,
        set_params(
            "n3",
            json!({
                "mask": {"objects": [], "quality": "faster", "refine": null},
                "post_multiply": true, "reference": null, "filter": "gaussian",
                "matte_blur": 0.0, "erode": 0.0, "gamma": 1.0, "threshold": [0.0, 1.0],
                "restore_fringe": false, "invert_matte": false,
            }),
        )
    );
    let NodeKind::MagicMask(magic) = kind_of(&project, "n3") else {
        panic!("n3 is a Magic Mask")
    };
    assert_eq!(magic.mask.quality, MaskQuality::Better);
    assert_eq!(magic.mask.refine, 0.25);
    assert_eq!(
        magic.mask.objects[0].clicks[1],
        MaskClick {
            frame: 12,
            x: 0.27,
            y: 0.5,
            add: true
        }
    );
    assert_eq!(magic.reference, Some(12));
    assert_eq!(magic.filter, MatteFilter::Lanczos);
    assert_eq!(
        [magic.matte_blur, magic.erode, magic.gamma],
        [10.0, -5.0, 2.2]
    );
    assert_eq!(magic.threshold, [0.1, 0.9]);
    assert!(!magic.post_multiply && magic.restore_fringe && magic.invert_matte);
    // A Matte Finesse given in part where there was none: the rest of it as a new one has it.
    applied(
        &mut project,
        set_params("n3", json!({"mask": {"finesse": {"blur": 20.0}}})),
    );
    let NodeKind::MagicMask(magic) = kind_of(&project, "n3") else {
        panic!("n3 is a Magic Mask")
    };
    assert_eq!(magic.mask.finesse.blur, 20.0);
    assert_eq!(magic.mask.finesse.white_clip, 100.0);
    // The Depth Map, an isolated depth given in part.
    applied(
        &mut project,
        set_params(
            "n4",
            json!({"quality": "faster", "preview": false, "far": 0.2, "near": 0.8, "gamma": 0.5,
                   "isolate": {"target": 0.4}}),
        ),
    );
    let NodeKind::DepthMap(depth) = kind_of(&project, "n4") else {
        panic!("n4 is a Depth Map")
    };
    assert_eq!(
        **depth,
        DepthMap {
            quality: Quality::Faster,
            preview: false,
            far: 0.2,
            near: 0.8,
            gamma: 0.5,
            isolate: Some(DepthIsolate {
                target: 0.4,
                ..DepthIsolate::default()
            }),
            ..DepthMap::default()
        }
    );
    // The Relight, a spotlight that shows the map of its surfaces.
    applied(
        &mut project,
        set_params(
            "n5",
            json!({"light": "spot", "position": [0.25, 0.25, 1.0], "target": [0.5, 0.75],
                   "beam_angle": 30.0, "output_surface_map": true}),
        ),
    );
    let NodeKind::Relight(relight) = kind_of(&project, "n5") else {
        panic!("n5 is a Relight")
    };
    assert_eq!(
        **relight,
        Relight {
            color_lighting: true,
            light: LightKind::Spot,
            position: [0.25, 0.25, 1.0],
            target: [0.5, 0.75],
            beam_angle: 30.0,
            output_surface_map: true,
            ..Relight::default()
        }
    );
    // The Object Removal, from a frame of the clip.
    applied(
        &mut project,
        set_params(
            "n6",
            json!({"scene": "object", "clean_plate": "external", "plate_frame": 30,
                   "search": 120, "grow": 0.0, "generation": 2}),
        ),
    );
    let NodeKind::ObjectRemoval(removal) = kind_of(&project, "n6") else {
        panic!("n6 is an Object Removal")
    };
    assert_eq!(
        **removal,
        ObjectRemoval {
            scene: SceneMode::Object,
            clean_plate: CleanPlate::External,
            plate_frame: Some(30),
            search: 120,
            grow: 0.0,
            generation: 2,
            ..ObjectRemoval::default()
        }
    );
    // A project with them is written and read back as it was.
    let text = serde_json::to_string(&project).unwrap();
    let read: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(read, project);
    assert_eq!(serde_json::to_string(&read).unwrap(), text);
    let value = serde_json::to_value(&project).unwrap();
    assert_eq!(Project::from_value(value).unwrap(), project);
    // A composition of them put on a clip whole is kept as it was given, in a project whose
    // engine has made the ids of its nodes.
    let whole = composition(&project).clone();
    let mut again = Project::sample();
    again.next_id = project.next_id;
    applied(&mut again, set(Some(whole.clone())));
    assert_eq!(composition(&again), &whole);
}

#[test]
fn settings_of_nodes_of_models_beyond_their_bounds_are_refused_by_the_name_of_their_kind() {
    let project = chained();
    for (id, patch, what) in [
        (
            "n3",
            json!({"mask": {"objects": [{"id": "o1", "clicks": []}]}}),
            "magic_mask",
        ),
        ("n3", json!({"mask": {"objects": objects(9)}}), "magic_mask"),
        ("n3", json!({"mask": {"refine": 0.5}}), "magic_mask"),
        (
            "n3",
            json!({"mask": {"finesse": {"white_clip": 101.0}}}),
            "magic_mask",
        ),
        ("n3", json!({"reference": -1}), "magic_mask"),
        ("n3", json!({"matte_blur": 100.5}), "magic_mask"),
        ("n3", json!({"erode": -100.5}), "magic_mask"),
        ("n3", json!({"gamma": 0.05}), "magic_mask"),
        ("n3", json!({"gamma": 10.5}), "magic_mask"),
        ("n3", json!({"threshold": [0.75, 0.25]}), "magic_mask"),
        ("n3", json!({"threshold": [-0.25, 1.0]}), "magic_mask"),
        ("n4", json!({"near": 0.0}), "depth_map"),
        ("n4", json!({"gamma": 10.5}), "depth_map"),
        ("n4", json!({"crop": [0.0, 0.0, 0.0, 0.75]}), "depth_map"),
        ("n5", json!({"beam_angle": 0.5}), "relight"),
        ("n5", json!({"specularity": 1.5}), "relight"),
        ("n6", json!({"search": 0}), "object_removal"),
        ("n6", json!({"grow": 65.0}), "object_removal"),
        ("n6", json!({"plate_frame": -2}), "object_removal"),
    ] {
        assert_eq!(
            refused(&project, set_params(id, patch.clone())),
            OpError::OutOfRange { what },
            "{id} {patch}"
        );
    }
    // The edges of the bounds are taken: as many objects as a mask may have, a Smart Refine of
    // Better, and the Matte tab at its ends.
    let mut edges = project.clone();
    for patch in [
        json!({"mask": {"objects": objects(8)}}),
        json!({"mask": {"quality": "better", "refine": -1.0}}),
        json!({"matte_blur": 100.0, "erode": -100.0, "gamma": 10.0, "threshold": [0.5, 0.5]}),
        json!({"erode": 100.0, "gamma": 0.1, "reference": 0}),
    ] {
        applied(&mut edges, set_params("n3", patch));
    }
    // A setting that the kind has not, or a value of no such kind, cannot be read.
    for (id, patch) in [
        ("n3", json!({"invert": true})),
        ("n3", json!({"filter": "cubic"})),
        ("n4", json!({"light": "spot"})),
        ("n5", json!({"far": 0.5})),
        ("n6", json!({"scene": "sky"})),
    ] {
        let error = refused(&project, set_params(id, patch.clone()));
        assert!(
            matches!(error, OpError::Params { .. }),
            "{id} {patch}: {error:?}"
        );
    }
    // A node that is added with a setting out of its bounds is refused too.
    let mut wrong = Node::new("", Kind::DepthMap);
    if let NodeKind::DepthMap(depth) = &mut wrong.kind {
        depth.gamma = 0.0;
    }
    assert_eq!(
        refused(&project, add(wrong, vec![])),
        OpError::OutOfRange { what: "depth_map" }
    );
}

#[test]
fn no_setting_of_a_node_of_models_takes_keys() {
    let project = chained();
    for path in [
        "n3.gamma",
        "n3.matte_blur",
        "n3.mask.refine",
        "n4.far",
        "n4.gamma",
        "n5.azimuth",
        "n5.brightness",
        "n6.grow",
    ] {
        assert_eq!(
            refused(&project, set_keys(path, Param::Fixed(0.5))),
            OpError::Missing {
                what: "setting",
                id: path.into()
            },
            "{path}"
        );
    }
    assert!(!composition(&project).is_animated());
}

#[test]
fn the_inputs_that_a_node_of_models_has_are_linked_and_those_it_has_not_are_refused() {
    let mut project = chained();
    // A Background, n7, is the clean plate of the Object Removal, and a Rectangle, n8, where the
    // object to take away is; a Relight, n9, of the picture of the clip gives the other the map
    // of its surfaces.
    applied(
        &mut project,
        add(
            Node::new("", Kind::Background),
            vec![Link::new("", "n6", Input::CleanPlate)],
        ),
    );
    applied(
        &mut project,
        add(
            Node::new("", Kind::Rectangle),
            vec![Link::new("", "n6", Input::Matte)],
        ),
    );
    applied(
        &mut project,
        add(
            Node::new("", Kind::Relight),
            vec![
                Link::new(MEDIA_IN, "", Input::Input),
                Link::new("", "n5", Input::Normals),
            ],
        ),
    );
    // The links into the Object Removal are kept by the names of its inputs.
    let into: Vec<&str> = composition(&project)
        .links
        .iter()
        .filter(|link| link.to == "n6")
        .map(|link| link.input.name())
        .collect();
    assert_eq!(into, ["clean_plate", "input", "matte"]);
    // An input that a kind has not is refused, of a node of models and of any other.
    for (to, input) in [
        ("n3", Input::Normals),
        ("n3", Input::Matte),
        ("n3", Input::Background),
        ("n4", Input::GarbageMatte),
        ("n4", Input::Normals),
        ("n4", Input::CleanPlate),
        ("n5", Input::SolidMatte),
        ("n5", Input::Matte),
        ("n6", Input::Normals),
        ("n6", Input::Foreground),
        ("n8", Input::Matte),
        ("n8", Input::CleanPlate),
        ("n9", Input::Matte),
        (MEDIA_OUT, Input::Normals),
    ] {
        assert_eq!(
            refused(&project, connect(Link::new("n7", to, input))),
            OpError::NoInput {
                node: to.into(),
                input
            },
            "{to} {input:?}"
        );
    }
}

// What a frame is given of them.

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "each node of models at a frame, as the timeline gives it, and passed through"
)]
fn a_frame_has_the_nodes_of_models_as_they_are_set_after_what_they_read() {
    let mut project = chained();
    applied(
        &mut project,
        add(
            Node::new("", Kind::Background),
            vec![Link::new("", "n6", Input::CleanPlate)],
        ),
    );
    applied(
        &mut project,
        add(
            Node::new("", Kind::Rectangle),
            vec![
                Link::new("", "n6", Input::Matte),
                Link::new("", "n4", Input::Mask),
            ],
        ),
    );
    applied(
        &mut project,
        add(
            Node::new("", Kind::Relight),
            vec![
                Link::new(MEDIA_IN, "", Input::Input),
                Link::new("", "n5", Input::Normals),
            ],
        ),
    );
    applied(
        &mut project,
        set_params("n9", json!({"output_surface_map": true})),
    );
    let fused = composition(&project).at(20.0);
    assert_eq!(
        ids(&fused),
        ["MediaIn1", "n3", "n8", "n4", "n9", "n5", "n7", "n6"]
    );
    assert_eq!(fused.output, Some(7));
    let NodeKind::MagicMask(magic) = kind_of(&project, "n3") else {
        panic!("n3 is a Magic Mask")
    };
    assert_eq!(
        fused.nodes[1].kind,
        FusedKind::MagicMask {
            input: Some(0),
            garbage_matte: None,
            solid_matte: None,
            mask: None,
            settings: magic.clone(),
        }
    );
    let NodeKind::DepthMap(depth) = kind_of(&project, "n4") else {
        panic!("n4 is a Depth Map")
    };
    assert_eq!(
        fused.nodes[3].kind,
        FusedKind::DepthMap {
            input: Some(1),
            mask: Some(2),
            settings: depth.clone(),
        }
    );
    let NodeKind::Relight(surface) = kind_of(&project, "n9") else {
        panic!("n9 is a Relight")
    };
    assert!(surface.output_surface_map);
    assert_eq!(
        fused.nodes[4].kind,
        FusedKind::Relight {
            input: Some(0),
            normals: None,
            mask: None,
            settings: surface.clone(),
        }
    );
    assert_eq!(
        fused.nodes[5].kind,
        FusedKind::Relight {
            input: Some(3),
            normals: Some(4),
            mask: None,
            settings: Box::new(Relight {
                color_lighting: true,
                ..Relight::default()
            }),
        }
    );
    assert_eq!(
        fused.nodes[7].kind,
        FusedKind::ObjectRemoval {
            input: Some(5),
            clean_plate: Some(6),
            matte: Some(2),
            mask: None,
            settings: Box::default(),
        }
    );
    // What each reads, its first input and its mask.
    assert_eq!(fused.nodes[1].kind.reads(), [0]);
    assert_eq!(fused.nodes[3].kind.reads(), [1, 2]);
    assert_eq!(fused.nodes[4].kind.reads(), [0]);
    assert_eq!(fused.nodes[5].kind.reads(), [3, 4]);
    assert_eq!(fused.nodes[7].kind.reads(), [5, 6, 2]);
    let first: Vec<Option<usize>> = [1, 3, 4, 5, 7]
        .into_iter()
        .map(|at| fused.nodes[at].kind.first_input())
        .collect();
    assert_eq!(first, [Some(0), Some(1), Some(0), Some(3), Some(5)]);
    let masks: Vec<Option<usize>> = [1, 3, 4, 5, 7]
        .into_iter()
        .map(|at| fused.nodes[at].kind.mask())
        .collect();
    assert_eq!(masks, [None, Some(2), None, None, None]);
    // The timeline gives the layer of c1 the same, at the frame of its source.
    let layer = layer_at(&project, 20)
        .fusion
        .expect("c1 has its composition");
    assert_eq!(ids(&layer), ids(&fused));
    for at in [1, 3, 4, 5, 7] {
        assert_eq!(layer.nodes[at].kind, fused.nodes[at].kind, "{at}");
    }
    // The picture of one node alone: the nodes that it reads, and itself.
    let alone = composition(&project)
        .at_node("n4", 20.0)
        .expect("the composition has n4");
    assert_eq!(ids(&alone), ["MediaIn1", "n3", "n8", "n4"]);
    assert_eq!(alone.output, Some(3));
    // A Relight that is passed through hands on its picture and not the map of its surfaces:
    // the Object Removal takes the Depth Map's picture, and the other Relight is not drawn.
    applied(&mut project, passed_through("n5"));
    let through = composition(&project).at(20.0);
    assert_eq!(ids(&through), ["MediaIn1", "n3", "n8", "n4", "n7", "n6"]);
    assert_eq!(
        through.nodes[5].kind,
        FusedKind::ObjectRemoval {
            input: Some(3),
            clean_plate: Some(4),
            matte: Some(2),
            mask: None,
            settings: Box::default(),
        }
    );
}
