//! What a corrector holds of the Neural Engine (`columbina_model::grade::ai`): its Motion
//! Effects with `UltraNR`, its Magic Mask and its one effect; how each is written and read, the
//! bounds that each setting is checked against and the name that it is refused by, through the
//! operations on a node too (and undone where a patch sets a field that is written only where it
//! is set); where `UltraNR` is in force, which nodes read planes, and the grades that may hold
//! none of them.
//!
//! Guessed bounds: none. Every bound below is one of the settings' own (the video spec §3.9),
//! named by the constants of the module where it has one.

use columbina_model::grade::ai::{
    ai_nodes, check_none, source_node, source_nr, CleanPlate, DepthMap, FaceRefinement,
    FinesseShape, LightKind, MagicMask, MaskClick, MaskFinesse, MaskObject, MaskQuality,
    MotionEffects, NodeEffect, NrRadius, ObjectRemoval, PersonPart, Quality, Relight, RemovalBlend,
    SceneMode, SkinSource, SpatialMode, SpatialNr, SurfaceSource, LANDMARKS, LONGEST_OBJECT_ID,
    MOST_CLICKS, MOST_CLICK_FRAMES, MOST_OBJECTS, MOST_STROKE_POINTS,
};
use columbina_model::grade::{Kind, Link, Node, NodeKind, Port, Target, OUTPUT, SOURCE};
use columbina_model::{apply, apply_done, Clip, Corrector, Grade, Op, OpError, Project};
use serde_json::{json, Value};

/// A project as an engine without these settings wrote it (`schema6-before-markers.json`, by
/// `serde_json::to_string_pretty`, as the store writes `project.json`), with correctors in the
/// grades of a clip, of a timeline and of photos, and strips of tracks and buses.
const WRITTEN_BEFORE: &str = include_str!("data/schema6-before-markers.json");

/// A click that adds, at `frame`, in the middle of the picture.
fn click(frame: i64) -> MaskClick {
    MaskClick {
        frame,
        x: 0.5,
        y: 0.5,
        add: true,
    }
}

/// An object of one click, at frame 0.
fn object(id: &str) -> MaskObject {
    MaskObject {
        id: id.into(),
        clicks: vec![click(0)],
        strokes: vec![],
    }
}

/// A Magic Mask of one object, as a new one is otherwise.
fn mask() -> MagicMask {
    MagicMask {
        objects: vec![object("o1")],
        ..MagicMask::default()
    }
}

/// `UltraNR` at thresholds of 20, linked, with no blend and no patch.
fn ultra() -> SpatialNr {
    SpatialNr {
        mode: SpatialMode::Ultra,
        radius: NrRadius::Medium,
        luma: 20.0,
        chroma: 20.0,
        linked: true,
        blend: 0.0,
        patch: None,
    }
}

/// Motion Effects with `UltraNR`.
fn motion() -> Corrector {
    Corrector {
        motion: Some(MotionEffects {
            spatial: Some(ultra()),
        }),
        ..Corrector::default()
    }
}

/// A node `id` of `corrector`, enabled.
fn node(id: &str, corrector: Corrector) -> Node {
    Node {
        kind: NodeKind::Corrector(Box::new(corrector)),
        ..Node::corrector(id)
    }
}

/// A grade of `nodes` one after another, from the source to the output.
fn serial(nodes: Vec<Node>) -> Grade {
    let mut links = Vec::new();
    let mut from = SOURCE.to_owned();
    for node in &nodes {
        links.push(Link::rgb(from.as_str(), node.id.as_str()));
        from.clone_from(&node.id);
    }
    links.push(Link::rgb(from.as_str(), OUTPUT));
    let mut grade = Grade { nodes, links };
    grade.sort_links();
    grade
}

/// A clip of the sample with `grade`.
fn clip_with(grade: Grade) -> Clip {
    let project = Project::sample();
    let clip: &Clip = &project.timelines[0].tracks[0].clips[0];
    Clip {
        grade,
        ..clip.clone()
    }
}

/// The grade of c1.
fn clip_grade() -> Target {
    Target::Clip {
        timeline: "t1".into(),
        clip: "c1".into(),
    }
}

/// `set_node` of the settings of n1 of the grade of c1 by `patch`.
fn set_params(patch: Value) -> Op {
    Op::SetNode {
        grade: clip_grade(),
        id: "n1".into(),
        label: None,
        enabled: None,
        locked: None,
        pos: None,
        params: Some(patch),
    }
}

/// Apply an operation, check that its inverse takes it back, and that what was done does it
/// again and is the inverse of its inverse; and give back what was done and the inverse.
fn applied(project: &mut Project, op: Op) -> (Op, Op) {
    applied_so(project, op, Again::AsDone)
}

/// As [`applied`], of a patch that makes a setting where there was none and gives only part of
/// it: what was done names the fields that it gave, and the inverse of its inverse gives the
/// setting whole, as the node then holds it. Each of them does it again.
fn made_in_part(project: &mut Project, op: Op) -> (Op, Op) {
    applied_so(project, op, Again::Whole)
}

/// What the inverse of the inverse of an operation is, beside what was done.
#[derive(Clone, Copy, PartialEq)]
enum Again {
    /// The same.
    AsDone,
    /// The setting that a patch made in part, whole.
    Whole,
}

/// [`applied`] or [`made_in_part`], as `again_is` tells.
fn applied_so(project: &mut Project, op: Op, again_is: Again) -> (Op, Op) {
    let before = project.clone();
    let op_text = format!("{op:?}");
    let (done, inverse) = apply_done(project, op).unwrap_or_else(|e| panic!("{op_text}: {e}"));
    let after = project.clone();
    let mut undone = after.clone();
    let again = apply(&mut undone, inverse.clone()).unwrap();
    let mut expected = before;
    expected.next_id = after.next_id;
    assert_eq!(undone, expected, "{op_text} undone by {inverse:?}");
    if again_is == Again::AsDone {
        assert_eq!(again, done, "{op_text}");
    } else {
        let mut redone = undone.clone();
        let again_text = format!("{again:?}");
        apply(&mut redone, again).unwrap();
        assert_eq!(redone, after, "{op_text} done again as {again_text}");
    }
    apply(&mut undone, done.clone()).unwrap();
    assert_eq!(undone, after, "{op_text} done again as {done:?}");
    (done, inverse)
}

/// A refused operation changes nothing.
fn refused(project: &Project, op: Op) -> OpError {
    let mut copy = project.clone();
    let error = apply(&mut copy, op).unwrap_err();
    assert_eq!(&copy, project);
    error
}

/// The sample with the grade of c1 a corrector `n1` of `corrector`, from the source to the
/// output.
fn graded(corrector: Corrector) -> Project {
    let mut project = Project::sample();
    applied(
        &mut project,
        Op::SetGrade {
            grade: clip_grade(),
            value: serial(vec![node("n1", corrector)]),
        },
    );
    project
}

/// The corrector of n1 of the grade of c1.
fn corrector_of(project: &Project) -> Corrector {
    let clip: &Clip = &project.timelines[0].tracks[0].clips[0];
    let node = clip.grade.node("n1").expect("the grade has n1");
    node.as_corrector().expect("n1 is a corrector").clone()
}

/// `base` with `patch` put into it, as a patch of the settings of a node is: each object within
/// the patch into the object of that name, and anything else in place of what is there.
fn merged(base: &Value, patch: &Value) -> Value {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            let mut out = base.clone();
            for (name, value) in patch {
                let field = match out.get(name) {
                    Some(old) => merged(old, value),
                    None => value.clone(),
                };
                out.insert(name.clone(), field);
            }
            Value::Object(out)
        }
        (_, patch) => patch.clone(),
    }
}

/// Objects `o1` to `o<count>` of a Magic Mask as they are written, each of one click at frame 0.
fn objects(count: usize) -> Value {
    Value::Array(
        (1..=count)
            .map(|n| json!({"id": format!("o{n}"), "clicks": clicks(0..1)}))
            .collect(),
    )
}

/// Clicks that add, in the middle of the picture, one at each of `frames`, as they are written.
fn clicks(frames: std::ops::Range<i64>) -> Value {
    Value::Array(
        frames
            .map(|frame| json!({"frame": frame, "x": 0.5, "y": 0.5, "add": true}))
            .collect(),
    )
}

// How they are written.

#[test]
fn a_corrector_without_the_new_settings_is_written_to_the_byte_as_before() {
    let text = WRITTEN_BEFORE.replace("\r\n", "\n");
    let project = Project::from_value(serde_json::from_str(&text).unwrap()).unwrap();
    let mut again = serde_json::to_string_pretty(&project).unwrap();
    again.push('\n');
    assert_eq!(again, text);
    // It has correctors, none of which holds the new settings, and strips without sound by
    // models.
    let grades = project
        .timelines
        .iter()
        .flat_map(|timeline| {
            let clips = timeline
                .tracks
                .iter()
                .flat_map(|track| &track.clips)
                .map(|clip| &clip.grade);
            std::iter::once(&timeline.grade).chain(clips)
        })
        .collect::<Vec<&Grade>>();
    let correctors: Vec<&Corrector> = grades
        .iter()
        .flat_map(|grade| &grade.nodes)
        .filter_map(Node::as_corrector)
        .collect();
    assert_ne!(correctors.len(), 0);
    for corrector in correctors {
        assert_eq!(corrector.motion, None);
        assert_eq!(corrector.magic_mask, None);
        assert_eq!(corrector.effect, None);
    }
    for timeline in &project.timelines {
        for track in &timeline.tracks {
            assert_eq!(track.audio.strip.sound_ai, None);
        }
        for bus in &timeline.buses {
            assert_eq!(bus.strip.sound_ai, None);
        }
    }
    // A new corrector writes none of them.
    let params = Node::corrector("n1").kind.params();
    for key in ["motion", "magic_mask", "effect"] {
        assert_eq!(params.get(key), None, "{key}");
    }
}

#[test]
fn the_new_settings_are_written_after_the_windows_and_read_back_the_same() {
    let corrector = Corrector {
        magic_mask: Some(mask()),
        effect: Some(NodeEffect::DepthMap(DepthMap::default())),
        ..motion()
    };
    let text = serde_json::to_string(&corrector).unwrap();
    let at = |key: &str| text.find(key).unwrap_or_else(|| panic!("{key} in {text}"));
    assert!(at("\"windows\"") < at("\"motion\""), "{text}");
    assert!(at("\"motion\"") < at("\"magic_mask\""), "{text}");
    assert!(at("\"magic_mask\"") < at("\"effect\""), "{text}");
    let read: Corrector = serde_json::from_str(&text).unwrap();
    assert_eq!(read, corrector);
    // As the settings of a node, written and read as its kind's.
    let node = node("n1", corrector);
    let written = serde_json::to_value(&node).unwrap();
    assert_eq!(written["params"]["effect"]["kind"], json!("depth_map"));
    assert_eq!(serde_json::from_value::<Node>(written).unwrap(), node);
}

#[test]
fn settings_at_their_defaults_are_written_as_nothing_and_read_so_where_they_are_null() {
    assert_eq!(
        serde_json::to_value(MotionEffects::default()).unwrap(),
        json!({})
    );
    assert_eq!(
        serde_json::to_value(mask()).unwrap(),
        json!({
            "objects": [{"id": "o1", "clicks": [{"frame": 0, "x": 0.5, "y": 0.5, "add": true}]}],
            "quality": "faster",
        })
    );
    assert_eq!(
        serde_json::to_value(ultra()).unwrap(),
        json!({
            "mode": "ultra", "radius": "medium", "luma": 20.0, "chroma": 20.0, "linked": true,
            "blend": 0.0,
        })
    );
    // What may be left out is read as it is at first: the radius, the link and the blend.
    let short: SpatialNr =
        serde_json::from_value(json!({"mode": "ultra", "luma": 20, "chroma": 20})).unwrap();
    assert_eq!(short, ultra());
    // A field written only where it is set is read as its default where it is null, as the
    // inverse of a patch that set it puts it.
    let nulls: MagicMask = serde_json::from_value(json!({
        "objects": [{"id": "o1", "clicks": clicks(0..1), "strokes": null}],
        "quality": "faster", "refine": null, "invert": null, "finesse": null, "parts": null,
        "generation": null,
    }))
    .unwrap();
    assert_eq!(nulls, mask());
    // A setting that is not one is refused.
    for wrong in [
        json!({"objects": [], "denoise": 1}),
        json!({"objects": [{"id": "o1", "clicks": [], "points": []}]}),
        json!({"objects": [], "quality": "best"}),
    ] {
        assert!(
            serde_json::from_value::<MagicMask>(wrong.clone()).is_err(),
            "{wrong}"
        );
    }
    assert!(serde_json::from_value::<MotionEffects>(json!({"temporal": {}})).is_err());
    assert!(
        serde_json::from_value::<SpatialNr>(json!({"mode": "faster", "luma": 1, "chroma": 1}))
            .is_err()
    );
}

#[test]
fn the_matte_finesse_of_a_new_mask_clips_no_white_and_is_written_as_nothing() {
    let finesse = MaskFinesse::default();
    assert_eq!(finesse.white_clip, 100.0);
    assert_eq!(finesse.shape, FinesseShape::None);
    assert_eq!(finesse.iterations, 0);
    assert_eq!(
        [
            finesse.radius,
            finesse.smoothing,
            finesse.blur,
            finesse.clean_black,
            finesse.clean_white,
            finesse.denoise,
            finesse.in_out_ratio,
            finesse.black_clip,
            finesse.post_filter,
            finesse.consistency,
        ],
        [0.0; 10]
    );
    assert!(finesse.is_default());
    assert_eq!(
        serde_json::from_value::<MaskFinesse>(json!({})).unwrap(),
        finesse
    );
    assert_eq!(
        serde_json::from_value::<MaskFinesse>(json!({"white_clip": 100.0})).unwrap(),
        finesse
    );
    // Given in part, the rest is as a new one has it: White Clip at 100.
    let blurred: MaskFinesse = serde_json::from_value(json!({"blur": 10.0})).unwrap();
    assert_eq!(
        blurred,
        MaskFinesse {
            blur: 10.0,
            ..MaskFinesse::default()
        }
    );
    assert_eq!(blurred.white_clip, 100.0);
    assert!(!blurred.is_default());
    // Within a mask, one as a new one is is not written; one that clips white is, whole.
    assert_eq!(serde_json::to_value(mask()).unwrap().get("finesse"), None);
    let clipped = MagicMask {
        finesse: MaskFinesse {
            white_clip: 90.0,
            ..MaskFinesse::default()
        },
        ..mask()
    };
    let written = serde_json::to_value(&clipped).unwrap();
    assert_eq!(written["finesse"]["white_clip"], json!(90.0));
    assert_eq!(written["finesse"]["shape"], json!("none"));
    assert_eq!(
        serde_json::from_value::<MagicMask>(written).unwrap(),
        clipped
    );
}

#[test]
fn an_effect_is_written_with_its_kind_first_and_read_as_a_new_one_where_its_settings_are_left_out()
{
    let depth = NodeEffect::DepthMap(DepthMap::default());
    let text = serde_json::to_string(&depth).unwrap();
    assert!(text.starts_with("{\"kind\":\"depth_map\""), "{text}");
    assert_eq!(
        serde_json::to_value(&depth).unwrap(),
        json!({
            "kind": "depth_map", "quality": "better", "preview": true, "invert": false,
            "far": 0.0, "near": 1.0, "gamma": 1.0, "isolate": null, "post_filter": 0.0,
            "contract": 0.0, "blur": 0.0, "blanking": "automatic", "crop": [0.0, 0.0, 0.0, 0.0],
        })
    );
    let effects = vec![
        ("depth_map", depth),
        ("relight", NodeEffect::Relight(Box::default())),
        (
            "object_removal",
            NodeEffect::ObjectRemoval(ObjectRemoval::default()),
        ),
        (
            "face_refinement",
            NodeEffect::FaceRefinement(Box::default()),
        ),
    ];
    for (kind, effect) in effects {
        let read: NodeEffect = serde_json::from_value(json!({ "kind": kind })).unwrap();
        assert_eq!(read, effect, "{kind}");
        assert_eq!(read.name(), kind);
        assert_eq!(read.check(), Ok(()), "{kind}");
        let written = serde_json::to_value(&effect).unwrap();
        assert_eq!(written["kind"], json!(kind));
        assert_eq!(
            serde_json::from_value::<NodeEffect>(written).unwrap(),
            effect
        );
    }
    // The settings of a new one, where the spec gives them.
    let relight = Relight::default();
    assert_eq!(
        (relight.quality, relight.surface, relight.light),
        (
            Quality::Better,
            SurfaceSource::Internal,
            LightKind::Directional
        )
    );
    assert!(relight.preview && !relight.output_surface_map && !relight.follows_tracker);
    let removal = ObjectRemoval::default();
    assert_eq!((removal.grow, removal.search), (4.0, 10));
    assert_eq!(
        (removal.scene, removal.blend, removal.clean_plate),
        (
            SceneMode::Background,
            RemovalBlend::Linear,
            CleanPlate::Internal
        )
    );
    assert_eq!(removal.plate_frame, None);
    let face = FaceRefinement::default();
    assert_eq!(
        (face.strength, face.skin.source),
        (1.0, SkinSource::Internal)
    );
    assert_eq!(face.face, None);
    // Of an unknown kind, with a setting of another kind, or with no kind: refused.
    for wrong in [
        json!({"kind": "sky_replacement"}),
        json!({"kind": "relight", "far": 0.5}),
        json!({"far": 0.5}),
        json!({"kind": "depth_map", "isolate": {"target": 0.5, "width": 1}}),
    ] {
        assert!(
            serde_json::from_value::<NodeEffect>(wrong.clone()).is_err(),
            "{wrong}"
        );
    }
}

// Their bounds.

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "a table of each setting beyond its bounds"
)]
fn each_setting_beyond_its_bounds_is_refused_by_the_name_of_its_setting() {
    let project = graded(Corrector {
        magic_mask: Some(mask()),
        ..Corrector::default()
    });
    let spatial = |patch: Value| {
        let base = json!({"mode": "ultra", "luma": 10.0, "chroma": 10.0});
        json!({"motion": {"spatial": merged(&base, &patch)}})
    };
    let effect =
        |kind: &str, patch: Value| json!({"effect": merged(&json!({ "kind": kind }), &patch)});
    let one = |object: Value| json!({"magic_mask": {"objects": [object]}});
    let long = "o".repeat(LONGEST_OBJECT_ID + 1);
    let cases: Vec<(Value, &str)> = vec![
        // Spatial NR.
        (spatial(json!({"luma": 100.5})), "motion"),
        (spatial(json!({"chroma": -0.5})), "motion"),
        (spatial(json!({"blend": 101.0})), "motion"),
        (spatial(json!({"patch": [0.5, 0.5, 0.0, 0.25]})), "motion"),
        (spatial(json!({"patch": [0.5, 0.5, 1.25, 0.25]})), "motion"),
        (spatial(json!({"patch": [-0.5, 0.5, 0.25, 0.25]})), "motion"),
        // Magic Mask: its objects, their ids, their clicks and their strokes.
        (json!({"magic_mask": {"objects": []}}), "magic_mask"),
        (
            json!({"magic_mask": {"objects": objects(MOST_OBJECTS + 1)}}),
            "magic_mask",
        ),
        (
            json!({"magic_mask": {"objects": [
                {"id": "o1", "clicks": clicks(0..1)}, {"id": "o1", "clicks": clicks(1..2)},
            ]}}),
            "magic_mask",
        ),
        (one(json!({"id": "", "clicks": clicks(0..1)})), "magic_mask"),
        (
            one(json!({"id": long, "clicks": clicks(0..1)})),
            "magic_mask",
        ),
        (one(json!({"id": "o1", "clicks": []})), "magic_mask"),
        (
            one(json!({"id": "o1", "clicks": clicks(0..i64::try_from(MOST_CLICKS + 1).unwrap())})),
            "magic_mask",
        ),
        (
            one(json!({"id": "o1", "clicks": [{"frame": 0, "x": 1.2, "y": 0.5, "add": true}]})),
            "magic_mask",
        ),
        (
            one(json!({"id": "o1", "clicks": [{"frame": 0, "x": 0.5, "y": -0.2, "add": false}]})),
            "magic_mask",
        ),
        (
            one(json!({"id": "o1", "clicks": [{"frame": -1, "x": 0.5, "y": 0.5, "add": true}]})),
            "magic_mask",
        ),
        (
            one(json!({"id": "o1", "clicks": clicks(0..1),
                       "strokes": [{"frame": 0, "add": true, "size": 0.1, "points": []}]})),
            "magic_mask",
        ),
        (
            one(json!({"id": "o1", "clicks": clicks(0..1), "strokes": [
                {"frame": 0, "add": true, "size": 1.5, "points": [[0.5, 0.5]]},
            ]})),
            "magic_mask",
        ),
        (
            one(json!({"id": "o1", "clicks": clicks(0..1), "strokes": [
                {"frame": 0, "add": true, "size": 0.1, "points": [[0.5, 1.2]]},
            ]})),
            "magic_mask",
        ),
        // More frames with clicks, of two objects, than its tracking is primed with.
        (
            json!({"magic_mask": {"objects": [
                {"id": "o1", "clicks": clicks(0..33)}, {"id": "o2", "clicks": clicks(33..65)},
            ]}}),
            "magic_mask",
        ),
        // Smart Refine: of Better alone, from -1 to 1.
        (json!({"magic_mask": {"refine": 0.5}}), "magic_mask"),
        (
            json!({"magic_mask": {"quality": "better", "refine": 1.5}}),
            "magic_mask",
        ),
        (
            json!({"magic_mask": {"parts": ["face", "face"]}}),
            "magic_mask",
        ),
        // Matte Finesse.
        (
            json!({"magic_mask": {"finesse": {"radius": 101.0}}}),
            "magic_mask",
        ),
        (
            json!({"magic_mask": {"finesse": {"iterations": 11}}}),
            "magic_mask",
        ),
        (
            json!({"magic_mask": {"finesse": {"in_out_ratio": -100.5}}}),
            "magic_mask",
        ),
        (
            json!({"magic_mask": {"finesse": {"white_clip": 100.5}}}),
            "magic_mask",
        ),
        (
            json!({"magic_mask": {"finesse": {"consistency": -1.0}}}),
            "magic_mask",
        ),
        // Depth Map.
        (
            effect("depth_map", json!({"far": 0.5, "near": 0.5})),
            "depth_map",
        ),
        (effect("depth_map", json!({"near": 1.5})), "depth_map"),
        (effect("depth_map", json!({"gamma": 0.05})), "depth_map"),
        (
            effect("depth_map", json!({"isolate": {"target": 1.5}})),
            "depth_map",
        ),
        (
            effect("depth_map", json!({"contract": -101.0})),
            "depth_map",
        ),
        (
            effect("depth_map", json!({"post_filter": 100.5})),
            "depth_map",
        ),
        (
            effect("depth_map", json!({"crop": [0.6, 0.0, 0.0, 0.0]})),
            "depth_map",
        ),
        // Relight.
        (effect("relight", json!({"beam_angle": 0.5})), "relight"),
        (effect("relight", json!({"beam_angle": 171.0})), "relight"),
        (effect("relight", json!({"azimuth": 180.5})), "relight"),
        (effect("relight", json!({"elevation": -91.0})), "relight"),
        (effect("relight", json!({"brightness": 4.5})), "relight"),
        (
            effect("relight", json!({"diffuse_brightness": 2.5})),
            "relight",
        ),
        (effect("relight", json!({"contrast": -0.5})), "relight"),
        (effect("relight", json!({"glossiness": 1.5})), "relight"),
        // Object Removal.
        (
            effect("object_removal", json!({"grow": 64.5})),
            "object_removal",
        ),
        (
            effect("object_removal", json!({"search": 0})),
            "object_removal",
        ),
        (
            effect("object_removal", json!({"search": 121})),
            "object_removal",
        ),
        (
            effect("object_removal", json!({"plate_frame": -1})),
            "object_removal",
        ),
        // Face Refinement.
        (
            effect("face_refinement", json!({"strength": 1.5})),
            "face_refinement",
        ),
        (
            effect("face_refinement", json!({"color": [-1.5, 0.0, 0.0, 0.0]})),
            "face_refinement",
        ),
        (
            effect(
                "face_refinement",
                json!({"side_lighting": [0.0, -1.5, 0.0]}),
            ),
            "face_refinement",
        ),
        (
            effect("face_refinement", json!({"eyes": [0.0, 0.0, 1.5, 0.0]})),
            "face_refinement",
        ),
        (
            effect("face_refinement", json!({"chin": [-0.5, 0.0]})),
            "face_refinement",
        ),
        (
            effect(
                "face_refinement",
                json!({"face": {"frame": 0, "point": [2.0, 0.5]}}),
            ),
            "face_refinement",
        ),
        (
            effect(
                "face_refinement",
                json!({"corrections": [{"frame": 0, "landmark": LANDMARKS, "at": [0.5, 0.5]}]}),
            ),
            "face_refinement",
        ),
        (
            effect(
                "face_refinement",
                json!({"corrections": [
                    {"frame": 4, "landmark": 33, "at": [0.5, 0.5]},
                    {"frame": 4, "landmark": 33, "at": [0.6, 0.5]},
                ]}),
            ),
            "face_refinement",
        ),
        (
            effect("face_refinement", json!({"skin": {"shadow": [0.8, 0.2]}})),
            "face_refinement",
        ),
        (
            effect("face_refinement", json!({"skin": {"region_size": 1.5}})),
            "face_refinement",
        ),
    ];
    for (patch, what) in cases {
        let error = refused(&project, set_params(patch.clone()));
        assert_eq!(error, OpError::OutOfRange { what }, "{patch}");
    }
}

#[test]
fn the_edges_of_the_bounds_are_taken_and_a_patch_of_a_field_written_only_where_set_is_undone() {
    let mut project = graded(Corrector {
        magic_mask: Some(mask()),
        ..Corrector::default()
    });
    let long = "o".repeat(LONGEST_OBJECT_ID);
    let most = i64::try_from(MOST_CLICKS).unwrap();
    let stroke = json!({
        "frame": 3, "add": false, "size": 1.0,
        "points": vec![[1.1, -0.1]; MOST_STROKE_POINTS],
    });
    // Each patch, and whether it makes a setting where there was none in part.
    for (patch, again_is) in [
        (
            json!({"magic_mask": {"quality": "better", "refine": -1.0}}),
            Again::AsDone,
        ),
        (json!({"magic_mask": {"refine": 1.0}}), Again::AsDone),
        (
            json!({"magic_mask": {"objects": objects(MOST_OBJECTS)}}),
            Again::AsDone,
        ),
        (
            json!({"magic_mask": {"objects": [{"id": long, "clicks": clicks(0..most)}]}}),
            Again::AsDone,
        ),
        (
            json!({"magic_mask": {"objects": [
                {"id": "o1", "clicks": [{"frame": 0, "x": -0.1, "y": 1.1, "add": false}],
                 "strokes": [stroke]},
            ]}}),
            Again::AsDone,
        ),
        (
            json!({"magic_mask": {
                "invert": true, "parts": ["face", "hair", "clothing_top"], "generation": 3,
                "finesse": {"shape": "closing", "iterations": 10, "in_out_ratio": -100.0,
                            "white_clip": 0.0, "consistency": 100.0},
            }}),
            Again::Whole,
        ),
        (
            json!({"magic_mask": {"invert": false, "generation": 0,
                                  "finesse": {"white_clip": 100.0}}}),
            Again::AsDone,
        ),
        (
            json!({"motion": {"spatial": {"mode": "ultra", "luma": 100.0, "chroma": 0.0,
                                          "linked": false, "blend": 100.0, "radius": "large",
                                          "patch": [0.0, 0.0, 1.0, 1.0]}}}),
            Again::AsDone,
        ),
        (
            json!({"motion": {"spatial": {"patch": null}}}),
            Again::AsDone,
        ),
        (
            json!({"effect": {"kind": "depth_map", "far": 0.25, "near": 0.75, "gamma": 10.0,
                              "isolate": {"target": 1.0}, "crop": [0.5, 0.5, 0.0, 0.0]}}),
            Again::Whole,
        ),
        (json!({"effect": null}), Again::AsDone),
        (
            json!({"effect": {"kind": "relight", "light": "spot", "beam_angle": 170.0,
                              "elevation": -90.0, "azimuth": 180.0, "brightness": 4.0}}),
            Again::Whole,
        ),
        (
            json!({"effect": {"beam_angle": 1.0, "follows_tracker": true}}),
            Again::AsDone,
        ),
        (json!({"effect": null}), Again::AsDone),
        (
            json!({"effect": {"kind": "object_removal", "grow": 64.0, "search": 120,
                              "clean_plate": "external", "plate_frame": 12}}),
            Again::Whole,
        ),
        (json!({"effect": null}), Again::AsDone),
        (
            json!({"effect": {"kind": "face_refinement", "strength": 0.0,
                              "face": {"frame": 7, "point": [-0.1, 1.1]},
                              "corrections": [
                                  {"frame": 7, "landmark": LANDMARKS - 1, "at": [0.5, 0.5]},
                              ],
                              "color": [-1.0, 1.0, 0.0, 0.0],
                              "side_lighting": [1.0, -1.0, 1.0],
                              "skin": {"shadow": [0.5, 0.5], "source": "input_alpha"}}}),
            Again::Whole,
        ),
        (json!({"magic_mask": null}), Again::AsDone),
    ] {
        applied_so(&mut project, set_params(patch), again_is);
    }
    // What the last of them left.
    let corrector = corrector_of(&project);
    assert_eq!(corrector.magic_mask, None);
    assert_eq!(corrector.motion.unwrap().spatial.unwrap().patch, None);
    let Some(NodeEffect::FaceRefinement(face)) = corrector.effect else {
        panic!("n1 has its Face Refinement")
    };
    assert_eq!(face.skin.source, SkinSource::InputAlpha);
    assert_eq!(face.skin.tint, [0.0, 1.0]);
}

#[test]
fn a_mask_given_in_part_keeps_its_other_settings_and_its_inverse_puts_their_defaults_back() {
    let mut project = graded(Corrector {
        magic_mask: Some(mask()),
        ..Corrector::default()
    });
    let (_, inverse) = applied(
        &mut project,
        set_params(json!({"magic_mask": {"quality": "better", "refine": 0.5, "invert": true}})),
    );
    let set = corrector_of(&project).magic_mask.unwrap();
    assert_eq!(set.quality, MaskQuality::Better);
    assert_eq!((set.refine, set.invert), (0.5, true));
    assert_eq!(set.objects, mask().objects);
    // What was not written comes back as null in the inverse, which reads as its default.
    assert_eq!(
        inverse,
        set_params(json!({"magic_mask": {"quality": "faster", "refine": null, "invert": null}}))
    );
    apply(&mut project, inverse).unwrap();
    assert_eq!(corrector_of(&project).magic_mask, Some(mask()));
}

#[test]
fn an_effect_of_another_kind_is_put_on_a_node_once_the_one_that_it_has_is_taken_away() {
    let mut project = graded(Corrector {
        effect: Some(NodeEffect::DepthMap(DepthMap::default())),
        ..Corrector::default()
    });
    // A patch merges into the effect that is there: the settings of a Depth Map are not those of
    // a Relight.
    let mixed = refused(&project, set_params(json!({"effect": {"kind": "relight"}})));
    assert!(matches!(mixed, OpError::Params { .. }), "{mixed:?}");
    applied(&mut project, set_params(json!({"effect": null})));
    let (done, inverse) = made_in_part(
        &mut project,
        set_params(json!({"effect": {"kind": "relight", "light": "point"}})),
    );
    assert_eq!(inverse, set_params(json!({"effect": null})));
    assert_eq!(
        done,
        set_params(json!({"effect": {"kind": "relight", "light": "point"}}))
    );
    let Some(NodeEffect::Relight(relight)) = corrector_of(&project).effect else {
        panic!("n1 has a Relight")
    };
    assert_eq!(
        *relight,
        Relight {
            light: LightKind::Point,
            ..Relight::default()
        }
    );
}

#[test]
fn numbers_that_are_no_numbers_are_refused_by_the_name_of_their_setting() {
    let unclicked = MagicMask {
        objects: vec![MaskObject {
            clicks: vec![MaskClick {
                x: f64::NAN,
                ..click(0)
            }],
            ..object("o1")
        }],
        ..mask()
    };
    assert_eq!(
        unclicked.check(),
        Err(OpError::OutOfRange { what: "magic_mask" })
    );
    let lost = Relight {
        position: [f64::NAN, 0.5, 0.5],
        ..Relight::default()
    };
    assert_eq!(
        NodeEffect::Relight(Box::new(lost)).check(),
        Err(OpError::OutOfRange { what: "relight" })
    );
    let endless = MotionEffects {
        spatial: Some(SpatialNr {
            luma: f64::INFINITY,
            ..ultra()
        }),
    };
    assert_eq!(endless.check(), Err(OpError::OutOfRange { what: "motion" }));
    let deep = DepthMap {
        gamma: f64::NAN,
        ..DepthMap::default()
    };
    assert_eq!(deep.check(), Err(OpError::OutOfRange { what: "depth_map" }));
    // As a corrector's mask has, at least an object.
    assert_eq!(
        MagicMask::default().check(),
        Err(OpError::OutOfRange { what: "magic_mask" })
    );
    // At the edges of the frames with clicks: 64 frames over two objects are taken.
    let edge = MagicMask {
        objects: vec![
            MaskObject {
                clicks: (0..32).map(click).collect(),
                ..object("o1")
            },
            MaskObject {
                clicks: (32..64).map(click).collect(),
                ..object("o2")
            },
        ],
        ..mask()
    };
    assert_eq!(
        edge.objects.iter().map(|o| o.clicks.len()).sum::<usize>(),
        MOST_CLICK_FRAMES
    );
    assert_eq!(edge.check(), Ok(()));
    let parts = MagicMask {
        parts: Some(vec![PersonPart::Arms, PersonPart::Hat]),
        ..mask()
    };
    assert_eq!(parts.check(), Ok(()));
}

// Where they are used.

#[test]
fn check_none_refuses_a_grade_that_holds_any_of_them_by_the_name_that_it_is_given() {
    let holding = vec![
        motion(),
        Corrector {
            motion: Some(MotionEffects::default()),
            ..Corrector::default()
        },
        Corrector {
            magic_mask: Some(mask()),
            ..Corrector::default()
        },
        Corrector {
            effect: Some(NodeEffect::ObjectRemoval(ObjectRemoval::default())),
            ..Corrector::default()
        },
    ];
    for corrector in holding {
        let grade = serial(vec![Node::corrector("n1"), node("n2", corrector)]);
        assert_eq!(
            check_none(&grade, "clip_only"),
            Err(OpError::OutOfRange { what: "clip_only" })
        );
        assert_eq!(
            check_none(&grade, "photo"),
            Err(OpError::OutOfRange { what: "photo" })
        );
    }
    assert_eq!(check_none(&Grade::default(), "clip_only"), Ok(()));
    assert_eq!(
        check_none(&serial(vec![Node::corrector("n1")]), "photo"),
        Ok(())
    );
    // A node that is no corrector holds none of them.
    let mixed = Grade {
        nodes: vec![Node::new("n1", Kind::ParallelMixer)],
        links: vec![],
    };
    assert_eq!(check_none(&mixed, "clip_only"), Ok(()));
}

#[test]
fn the_source_node_is_the_first_corrector_in_the_list_that_the_source_goes_into() {
    let grade = serial(vec![Node::corrector("n1"), Node::corrector("n2")]);
    assert_eq!(source_node(&grade).map(|n| n.id.as_str()), Some("n1"));
    assert_eq!(source_node(&Grade::default()), None);
    // The source into a mixer and into a corrector: the corrector, though it is after the
    // mixer in the list.
    let mut parallel = Grade {
        nodes: vec![Node::new("n1", Kind::ParallelMixer), Node::corrector("n2")],
        links: vec![
            Link::rgb(SOURCE, "n1"),
            Link::rgb(SOURCE, "n2"),
            Link {
                from: "n2".into(),
                to: "n1".into(),
                kind: Port::Rgb,
                input: 1,
            },
            Link::rgb("n1", OUTPUT),
        ],
    };
    parallel.sort_links();
    assert_eq!(source_node(&parallel).map(|n| n.id.as_str()), Some("n2"));
    // Of two correctors that the source goes into, the first in the list.
    let mut both = Grade {
        nodes: vec![
            Node::new("n4", Kind::ParallelMixer),
            Node::corrector("n3"),
            Node::corrector("n2"),
        ],
        links: vec![
            Link::rgb(SOURCE, "n2"),
            Link::rgb(SOURCE, "n3"),
            Link::rgb("n3", "n4"),
            Link {
                from: "n2".into(),
                to: "n4".into(),
                kind: Port::Rgb,
                input: 1,
            },
            Link::rgb("n4", OUTPUT),
        ],
    };
    both.sort_links();
    assert_eq!(source_node(&both).map(|n| n.id.as_str()), Some("n3"));
    // A corrector that the source does not go into is none.
    let mut aside = serial(vec![Node::corrector("n1")]);
    aside.nodes.push(Node::corrector("n2"));
    assert_eq!(source_node(&aside).map(|n| n.id.as_str()), Some("n1"));
    let mut fed = Grade {
        nodes: vec![Node::corrector("n1"), Node::corrector("n2")],
        links: vec![
            Link::rgb(SOURCE, "n2"),
            Link::rgb("n2", "n1"),
            Link::rgb("n1", OUTPUT),
        ],
    };
    fed.sort_links();
    assert_eq!(source_node(&fed).map(|n| n.id.as_str()), Some("n2"));
}

#[test]
fn ultra_nr_is_in_force_on_the_source_node_alone_where_it_is_enabled_and_the_grade_colours() {
    let first = clip_with(serial(vec![node("n1", motion()), Node::corrector("n2")]));
    assert_eq!(source_nr(&first), Some(&ultra()));
    // On another node it is kept, and is not in force.
    let second = clip_with(serial(vec![Node::corrector("n1"), node("n2", motion())]));
    assert_eq!(source_nr(&second), None);
    // On a node that is disabled.
    let mut off = serial(vec![node("n1", motion())]);
    off.nodes[0].enabled = false;
    assert_eq!(source_nr(&clip_with(off)), None);
    // Motion Effects without Spatial NR.
    let without = Corrector {
        motion: Some(MotionEffects::default()),
        ..Corrector::default()
    };
    assert_eq!(
        source_nr(&clip_with(serial(vec![node("n1", without)]))),
        None
    );
    // In a grade that does not colour: nothing goes into the output.
    let mut open = serial(vec![node("n1", motion())]);
    open.links.retain(|link| link.to != OUTPUT);
    assert!(!open.is_complete());
    assert_eq!(source_nr(&clip_with(open)), None);
    assert_eq!(source_nr(&clip_with(Grade::default())), None);
}

#[test]
fn the_nodes_that_read_planes_are_those_that_hold_a_mask_or_an_effect_in_the_order_of_the_nodes() {
    let depth = || Some(NodeEffect::DepthMap(DepthMap::default()));
    let mut grade = serial(vec![
        node("n1", motion()),
        node(
            "n2",
            Corrector {
                magic_mask: Some(mask()),
                ..Corrector::default()
            },
        ),
        node(
            "n3",
            Corrector {
                effect: depth(),
                ..Corrector::default()
            },
        ),
        node(
            "n4",
            Corrector {
                magic_mask: Some(mask()),
                effect: depth(),
                ..Corrector::default()
            },
        ),
    ]);
    grade.nodes.push(Node::new("n5", Kind::LayerMixer));
    let found: Vec<(&str, bool, bool)> = ai_nodes(&grade)
        .into_iter()
        .map(|(id, mask, effect)| (id, mask.is_some(), effect.is_some()))
        .collect();
    assert_eq!(
        found,
        [("n2", true, false), ("n3", false, true), ("n4", true, true)]
    );
    assert_eq!(ai_nodes(&grade)[1].2, depth().as_ref());
    assert_eq!(ai_nodes(&Grade::default()).len(), 0);
}
