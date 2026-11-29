//! Planes in grades through the compositor (video spec §11): a node's Magic Mask and effect read
//! bitmaps of the clip's source, each put on the card once by its id; without them the node keys
//! nothing or does nothing, with the same shader; a grade without them draws as it always did.
//! The codes here are the tests' own, which read planes as those of the later waves will (the
//! codes of this wave are stubs that read none). Without an adapter the tests are skipped,
//! unless `COLUMBINA_REQUIRE_GPU` is 1.
//!
//! Bounds (guesses until run):
//!
//! | what | bound |
//! |---|---|
//! | a channel of the card against the processor, as half floats | 2e-3 |

use std::sync::Arc;

use columbina_compose::grade::effects::{Codes, EffectCode, PlaneKind};
use columbina_compose::grade::{evaluate, GradeOptions, NoLuts, Prepared};
use columbina_compose::plane::{Plane, PlaneFormat};
use columbina_compose::{
    card_for_tests, gpu_for_tests, Compositor, Gpu, LayerColor, Preference, Scene, SceneLayer,
    Source, Stage, Target, Transform,
};
use columbina_model::grade::ai::{DepthMap, MagicMask, MaskClick, MaskObject, NodeEffect};
use columbina_model::grade::{Corrector, Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};

/// How far a channel drawn may be from what is wanted (see the table at the top).
const CLOSE: f32 = 2e-3;

/// The side of the frames drawn, in pixels.
const SIDE: u32 = 8;

/// The colour of the layer.
const GREY: [f32; 3] = [0.4, 0.4, 0.4];

/// A Magic Mask of one object, clicked once.
fn mask() -> MagicMask {
    MagicMask {
        objects: vec![MaskObject {
            id: "o1".into(),
            clicks: vec![MaskClick {
                frame: 0,
                x: 0.5,
                y: 0.5,
                add: true,
            }],
            strokes: Vec::new(),
        }],
        ..MagicMask::default()
    }
}

/// A Magic Mask whose matte is its plane at the pixel.
fn mask_code(_: &MagicMask, _: f64) -> EffectCode {
    EffectCode {
        body: "magic_key = textureSampleLevel($U0, $S, pos, 0.0).r;",
        planes: vec![PlaneKind::Mask],
        ..EffectCode::default()
    }
}

/// The planes that [`mask_of_five_code`] reads.
const FIVE: [PlaneKind; 5] = [
    PlaneKind::Mask,
    PlaneKind::Depth,
    PlaneKind::Normals,
    PlaneKind::Fill,
    PlaneKind::FaceRegions,
];

/// A Magic Mask whose matte is the product of five planes at the pixel: it keys nothing where
/// one of them is not bound.
fn mask_of_five_code(_: &MagicMask, _: f64) -> EffectCode {
    EffectCode {
        body: "magic_key = textureSampleLevel($U0, $S, pos, 0.0).r;\n\
               magic_key *= textureSampleLevel($U1, $S, pos, 0.0).r;\n\
               magic_key *= textureSampleLevel($U2, $S, pos, 0.0).r;\n\
               magic_key *= textureSampleLevel($U3, $S, pos, 0.0).r;\n\
               magic_key *= textureSampleLevel($U4, $S, pos, 0.0).r;",
        planes: FIVE.to_vec(),
        ..EffectCode::default()
    }
}

/// An effect that shows its map, a depth, in place of the node's picture.
fn map_code(
    _: &NodeEffect,
    _: f64,
    _: Option<&columbina_model::grade::window::WindowTracking>,
) -> EffectCode {
    EffectCode {
        body: "let map_value = textureSampleLevel($U0, $S, pos, 0.0).r;\n\
               rgb = vec3<f32>(map_value);\n\
               effect_shown = true;",
        planes: vec![PlaneKind::Depth],
        ..EffectCode::default()
    }
}

/// The codes of the tests.
fn codes() -> Codes {
    Codes {
        mask: mask_code,
        effect: map_code,
    }
}

/// The nodes one after another, from the source to the output.
fn serial(nodes: Vec<Node>) -> Grade {
    let mut ids: Vec<String> = vec![SOURCE.into()];
    ids.extend(nodes.iter().map(|node| node.id.clone()));
    ids.push(OUTPUT.into());
    let links = ids
        .windows(2)
        .map(|pair| Link {
            from: pair[0].clone(),
            to: pair[1].clone(),
            kind: Port::Rgb,
            input: 0,
        })
        .collect();
    let mut grade = Grade { nodes, links };
    grade.sort_links();
    assert!(grade.is_complete());
    grade
}

/// A corrector `id` that raises red by `raise` (an Offset of 25 raises nothing, and each point
/// above raises red by a hundredth), set further by `set`.
fn node(id: &str, raise: f64, set: impl FnOnce(&mut Corrector)) -> Node {
    let mut node = Node::corrector(id);
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        corrector.primaries.offset.r = (25.0 + raise * 100.0).into();
        set(corrector);
    }
    node
}

/// A plane of `SIDE` × `SIDE` R8: 255 in the left half where `half`, else everywhere.
fn matte(id: u64, half: bool) -> Arc<Plane> {
    let side = SIDE as usize;
    let bytes: Vec<u8> = (0..side * side)
        .map(|at| {
            if !half || at % side < side / 2 {
                255
            } else {
                0
            }
        })
        .collect();
    Arc::new(Plane {
        id,
        width: SIDE,
        height: SIDE,
        format: PlaneFormat::R8,
        bytes: bytes.into(),
    })
}

/// A plane of `SIDE` × `SIDE` half floats, each `value`.
fn depth(id: u64, value: u16) -> Arc<Plane> {
    let bytes: Vec<u8> = (0..SIDE * SIDE).flat_map(|_| value.to_le_bytes()).collect();
    Arc::new(Plane {
        id,
        width: SIDE,
        height: SIDE,
        format: PlaneFormat::R16Float,
        bytes: bytes.into(),
    })
}

/// The frame of one layer of `GREY` graded by `stage`, as half floats made floats: R, G, B and A
/// of each pixel, a row after another.
fn drawn(gpu: &Arc<Gpu>, compositor: &mut Compositor, stage: Stage) -> Vec<f32> {
    let scene = Scene {
        width: SIDE,
        height: SIDE,
        layers: vec![SceneLayer {
            source: Source::Color([GREY[0], GREY[1], GREY[2], 1.0]),
            transform: Transform::NONE,
            opacity: 1.0,
            color: LayerColor {
                grade: stage,
                ..LayerColor::default()
            },
            crop: columbina_compose::Crop::NONE,
            composite: columbina_compose::Composite::Normal,
        }],
        ..Scene::default()
    };
    let target = Target::preview(gpu, SIDE, SIDE).unwrap();
    compositor.render(&scene, &target).unwrap();
    target.read_floats().unwrap()
}

/// The colour of pixel `x` of the first row of `pixels`.
fn at(pixels: &[f32], x: usize) -> [f32; 3] {
    [pixels[x * 4], pixels[x * 4 + 1], pixels[x * 4 + 2]]
}

#[track_caller]
fn assert_near(shown: [f32; 3], wanted: [f32; 3], what: &str) {
    assert!(
        shown
            .iter()
            .zip(wanted)
            .all(|(shown, wanted)| (shown - wanted).abs() <= CLOSE),
        "{what}: {shown:?}, not {wanted:?}"
    );
}

/// The stage of `grade` at frame 0 made by the tests' codes, each node's planes those that
/// `planes` gives.
fn stage_of(grade: &Grade, planes: &dyn Fn(&str, PlaneKind) -> Option<Arc<Plane>>) -> Stage {
    let prepared = Prepared::with_codes(grade, &GradeOptions::default(), &NoLuts, codes());
    Stage {
        ops: prepared.ops_with(0.0, planes),
    }
}

#[test]
fn a_mask_plane_keys_the_correction_of_its_node() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let masked = serial(vec![node("m", 0.1, |c| c.magic_mask = Some(mask()))]);
    let plain = serial(vec![node("m", 0.1, |_| {})]);
    let corrected = evaluate(&plain, 0.0, &GradeOptions::default(), GREY);
    let plane = matte(1, true);
    let pixels = drawn(
        &gpu,
        &mut compositor,
        stage_of(&masked, &|node, kind| {
            (node == "m" && kind == PlaneKind::Mask).then(|| Arc::clone(&plane))
        }),
    );
    // Corrected where the matte is, in the left half, and as it came in the right.
    for x in 0..SIDE as usize / 2 {
        assert_near(at(&pixels, x), corrected, "within the matte");
    }
    for x in SIDE as usize / 2..SIDE as usize {
        assert_near(at(&pixels, x), GREY, "outside the matte");
    }
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn without_their_planes_a_magic_mask_keys_nothing_and_an_effect_is_off() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let nothing = |_: &str, _: PlaneKind| -> Option<Arc<Plane>> { None };
    // The Magic Mask's key is 0: the correction is nowhere.
    let masked = serial(vec![node("m", 0.1, |c| c.magic_mask = Some(mask()))]);
    let pixels = drawn(&gpu, &mut compositor, stage_of(&masked, &nothing));
    for x in 0..SIDE as usize {
        assert_near(at(&pixels, x), GREY, "a Magic Mask without its plane");
    }
    // The effect is off: its key 1 and the picture as it came, so the node corrects everywhere.
    let effected = serial(vec![node("e", 0.1, |c| {
        c.effect = Some(NodeEffect::DepthMap(DepthMap::default()));
    })]);
    let plain = serial(vec![node("e", 0.1, |_| {})]);
    let corrected = evaluate(&plain, 0.0, &GradeOptions::default(), GREY);
    let pixels = drawn(&gpu, &mut compositor, stage_of(&effected, &nothing));
    for x in 0..SIDE as usize {
        assert_near(at(&pixels, x), corrected, "an effect without its plane");
    }
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn an_effect_that_shows_its_map_gives_the_map_and_not_the_corrections() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let effected = serial(vec![node("e", 0.1, |c| {
        c.effect = Some(NodeEffect::DepthMap(DepthMap::default()));
    })]);
    // A quarter, as a half float.
    let plane = depth(2, 0x3400);
    let pixels = drawn(
        &gpu,
        &mut compositor,
        stage_of(&effected, &|node, kind| {
            (node == "e" && kind == PlaneKind::Depth).then(|| Arc::clone(&plane))
        }),
    );
    for x in 0..SIDE as usize {
        assert_near(at(&pixels, x), [0.25; 3], "the map shown");
    }
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn a_plane_given_again_by_its_id_is_put_on_the_card_once() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let masked = serial(vec![node("m", 0.1, |c| c.magic_mask = Some(mask()))]);
    let first = matte(10, true);
    let second = matte(11, false);
    let with = |plane: &Arc<Plane>| {
        let plane = Arc::clone(plane);
        stage_of(&masked, &move |_, _| Some(Arc::clone(&plane)))
    };
    let _ = drawn(&gpu, &mut compositor, with(&first));
    assert_eq!(compositor.planes_uploaded(), 1);
    // The same plane at the next frame, as a copy of its own: by its id, it is on the card.
    let again = Arc::new(Plane::clone(&first));
    let _ = drawn(&gpu, &mut compositor, with(&again));
    assert_eq!(compositor.planes_uploaded(), 1);
    let _ = drawn(&gpu, &mut compositor, with(&second));
    assert_eq!(compositor.planes_uploaded(), 2);
    let _ = drawn(&gpu, &mut compositor, with(&first));
    assert_eq!(compositor.planes_uploaded(), 2);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn grades_without_magic_masks_or_effects_draw_as_they_did_to_the_bit() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let grade = serial(vec![
        node("a", 0.1, |c| c.primaries.saturation = 70.0.into()),
        node("b", 0.0, |c| c.primaries.contrast = 1.2.into()),
    ]);
    let options = GradeOptions::default();
    let prepared = Prepared::new(&grade, &options, &NoLuts);
    assert!(!prepared.reads_planes());
    let at_frame: Vec<_> = prepared.ops_at(5.0).collect();
    let with = prepared.ops_with(5.0, &|_, _| {
        unreachable!("a grade without them asks for none")
    });
    assert_eq!(at_frame.len(), with.len());
    for (one, other) in at_frame.iter().zip(&with) {
        assert_eq!(one.body, other.body);
        assert_eq!(one.library, other.library);
        assert_eq!(one.params, other.params);
        assert_eq!(one.spatial, other.spatial);
        assert_eq!(one.planes.len(), 0);
        assert_eq!(other.planes.len(), 0);
        assert!(!one.body.contains("magic_key") && !one.body.contains("effect_key"));
    }
    let mut halves = |stage: Stage| {
        let scene = Scene {
            width: SIDE,
            height: SIDE,
            layers: vec![SceneLayer {
                source: Source::Color([0.6, 0.3, 0.2, 1.0]),
                transform: Transform::NONE,
                opacity: 1.0,
                color: LayerColor {
                    grade: stage,
                    ..LayerColor::default()
                },
                crop: columbina_compose::Crop::NONE,
                composite: columbina_compose::Composite::Normal,
            }],
            ..Scene::default()
        };
        let target = Target::preview(&gpu, SIDE, SIDE).unwrap();
        compositor.render(&scene, &target).unwrap();
        target.read_halves().unwrap()
    };
    let before = halves(Stage { ops: at_frame });
    let after = halves(Stage { ops: with });
    assert_eq!(before, after);
    assert_eq!(compositor.planes_uploaded(), 0);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

/// Draw on `gpu` a grade of `count` nodes, each with a Magic Mask that the code `mask` makes of
/// a plane of its own of each of `kinds`, and hold it to the processor's without the Magic
/// Masks: every plane, a whole matte, is bound and read, and so every node corrects.
fn assert_each_node_corrects(
    gpu: &Arc<Gpu>,
    count: usize,
    mask_code: fn(&MagicMask, f64) -> EffectCode,
    kinds: &[PlaneKind],
) {
    let mut compositor = Compositor::new(Arc::clone(gpu));
    let ids: Vec<String> = (0..count).map(|n| format!("n{n}")).collect();
    let masked = serial(
        ids.iter()
            .map(|id| node(id, 0.01, |c| c.magic_mask = Some(mask())))
            .collect(),
    );
    let plain = serial(ids.iter().map(|id| node(id, 0.01, |_| {})).collect());
    let planes: Vec<Arc<Plane>> = (100..)
        .take(count * kinds.len())
        .map(|id| matte(id, false))
        .collect();
    let codes = Codes {
        mask: mask_code,
        ..codes()
    };
    let prepared = Prepared::with_codes(&masked, &GradeOptions::default(), &NoLuts, codes);
    let stage = Stage {
        ops: prepared.ops_with(0.0, &|node, kind| {
            let node = ids.iter().position(|id| id == node)?;
            let kind = kinds.iter().position(|each| *each == kind)?;
            Some(Arc::clone(&planes[node * kinds.len() + kind]))
        }),
    };
    let pixels = drawn(gpu, &mut compositor, stage);
    let corrected = evaluate(&plain, 0.0, &GradeOptions::default(), GREY);
    for x in 0..SIDE as usize {
        assert_near(
            at(&pixels, x),
            corrected,
            &format!("{count} Magic Masks of {} planes", kinds.len()),
        );
    }
    assert_eq!(compositor.planes_uploaded(), planes.len() as u64);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn a_grade_of_twenty_magic_mask_nodes_draws_on_a_card() {
    let Some(gpu) = card_for_tests() else { return };
    assert_each_node_corrects(&gpu, 20, mask_code, &[PlaneKind::Mask]);
}

#[test]
fn a_grade_binds_and_reads_twenty_planes_on_the_software_adapter() {
    // The planes of twenty Magic Masks, more than the 16 textures that a stage may sample by
    // default, are read by four nodes here. The compiler of WARP itself fails at a shader of
    // some eight correctors, with Magic Masks or without: it writes beyond its memory, and the
    // picture is wrong or the process ends (seen of d3d10warp.dll 10.0.26100.9818, of what FXC
    // and DXC made, optimized or not). The test above draws the twenty nodes, on a card.
    let gpu = match Gpu::new(Preference::Software) {
        Ok(gpu) => gpu,
        Err(error) if cfg!(windows) => panic!("no WARP: {error}"),
        Err(error) => {
            eprintln!("skipped: no software adapter: {error}");
            return;
        }
    };
    assert_each_node_corrects(&gpu, 4, mask_of_five_code, &FIVE);
}
