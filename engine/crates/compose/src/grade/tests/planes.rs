//! The Magic Mask and the effect of a corrector (video spec §11.2): their codes first in the
//! node, their planes asked by the node's id and their kinds, the headers of their blocks that
//! say whether each is done, their neighbourhoods before the node's own, and the processor, which
//! has no planes. The codes are the tests' own, which read planes as those of the later waves
//! will.

use columbina_model::grade::ai::{DepthMap, MagicMask, MaskClick, MaskObject, NodeEffect};

use super::*;
use crate::color::Filter;
use crate::grade::effects::{Codes, EffectCode, PlaneKind};
use crate::plane::{Plane, PlaneFormat, NONE_ID};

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

/// An effect of two planes, a parameter and a neighbourhood, as Relight might be.
fn light_code(
    _: &NodeEffect,
    _: f64,
    _: Option<&columbina_model::grade::window::WindowTracking>,
) -> EffectCode {
    EffectCode {
        body: "effect_key = textureSampleLevel($U1, $S, pos, 0.0).r * param($P).x;\n\
               rgb = rgb + $N0 * textureSampleLevel($U0, $S, pos, 0.0).rgb;",
        library: "fn light_test_unused() {}",
        planes: vec![PlaneKind::Normals, PlaneKind::Depth],
        params: vec![[0.75, 0.0, 0.0, 0.0]],
        neighbourhoods: vec![("rgb = rgb * 0.5;", Filter::Gaussian { sigma: [2.0; 2] })],
    }
}

/// The codes of the tests.
fn codes() -> Codes {
    Codes {
        mask: mask_code,
        effect: light_code,
    }
}

/// A grade of one corrector `n1` that raises blue, with a Magic Mask and an effect, set further
/// by `set`.
fn with_both(set: impl FnOnce(&mut Corrector)) -> Grade {
    one(|c| {
        c.primaries.offset.b = fixed(40.0);
        c.magic_mask = Some(mask());
        c.effect = Some(NodeEffect::DepthMap(DepthMap::default()));
        set(c);
    })
}

/// A plane of one pixel, of `id`.
fn plane(id: u64) -> Arc<Plane> {
    Arc::new(Plane {
        id,
        width: 1,
        height: 1,
        format: PlaneFormat::R8,
        bytes: vec![255_u8].into(),
    })
}

/// The blocks that the codes of a grade's body are done by, in the order of the body: where each
/// header is in the parameters.
fn headers(body: &str) -> Vec<usize> {
    const START: &str = "if (param($P + ";
    body.match_indices(START)
        .map(|(at, _)| {
            let rest = &body[at + START.len()..];
            rest[..rest.find('u').expect("a block")]
                .parse()
                .expect("the number of a block")
        })
        .collect()
}

/// The operation of `grade` made by the tests' codes at frame 0, its planes given by `given`.
fn op_of(grade: &Grade, given: &dyn Fn(&str, PlaneKind) -> Option<Arc<Plane>>) -> ColorOp {
    let prepared = Prepared::with_codes(grade, &options(), &NoLuts, codes());
    prepared
        .ops_with(0.0, given)
        .pop()
        .expect("the operation of the grade")
}

#[test]
fn a_magic_mask_and_an_effect_ask_their_planes_by_the_id_of_their_node_and_their_kinds() {
    let grade = with_both(|_| {});
    let asked = std::cell::RefCell::new(Vec::new());
    let op = op_of(&grade, &|node, kind| {
        asked.borrow_mut().push((node.to_owned(), kind));
        Some(plane(match kind {
            PlaneKind::Normals => 1,
            PlaneKind::Depth => 2,
            _ => 3,
        }))
    });
    // The effect's first, as it is first in the node, then the Magic Mask's.
    assert_eq!(
        asked.into_inner(),
        [
            ("n1".to_owned(), PlaneKind::Normals),
            ("n1".to_owned(), PlaneKind::Depth),
            ("n1".to_owned(), PlaneKind::Mask),
        ]
    );
    let ids: Vec<u64> = op.planes.iter().map(|plane| plane.id).collect();
    assert_eq!(ids, [1, 2, 3]);
    // Each reads its own planes, numbered among the grade's, and each line is marked with them.
    assert!(op
        .body
        .contains("$I0 $I1 effect_key = textureSampleLevel($U1, $S, pos, 0.0).r"));
    assert!(op
        .body
        .contains("$I2 magic_key = textureSampleLevel($U2, $S, pos, 0.0).r;"));
    // The node's key is its matte times the effect's key; its corrections are done to the
    // picture that the effect makes, after it.
    assert!(op.body.contains("magic_key * effect_key"));
    let effect = op
        .body
        .find("effect_rgb = rgb;")
        .expect("the effect's picture");
    let input = op
        .body
        .find("let input = effect_rgb;")
        .expect("the corrections");
    assert!(effect < input);
    assert!(op.spatial);
}

#[test]
fn a_code_is_done_where_every_plane_it_reads_is_given() {
    let grade = with_both(|_| {});
    let op = op_of(&grade, &|_, _| Some(plane(7)));
    // The Magic Mask's block is written first in the node, the effect's after it.
    let blocks = headers(&op.body);
    let [mask_at, effect_at] = blocks[..] else {
        panic!("two blocks: {}", op.body);
    };
    assert_eq!((op.params[mask_at][0], op.params[effect_at][0]), (1.0, 1.0));
    // The effect's own parameters follow its header.
    assert_eq!(op.params[effect_at + 1], [0.75, 0.0, 0.0, 0.0]);
    // Its depth missing, the effect is not done; the Magic Mask is.
    let op = op_of(&grade, &|_, kind| {
        (kind != PlaneKind::Depth).then(|| plane(8))
    });
    assert_eq!((op.params[mask_at][0], op.params[effect_at][0]), (1.0, 0.0));
    // None given: neither, and each is bound as the plane of nothing.
    let op = op_of(&grade, &|_, _| None);
    assert_eq!((op.params[mask_at][0], op.params[effect_at][0]), (0.0, 0.0));
    let ids: Vec<u64> = op.planes.iter().map(|plane| plane.id).collect();
    assert_eq!(ids, [NONE_ID; 3]);
    // So too at a frame without planes: the shader is the same.
    let prepared = Prepared::with_codes(&grade, &options(), &NoLuts, codes());
    let at = prepared
        .ops_at(0.0)
        .last()
        .expect("the operation of the grade");
    assert_eq!(at.body, op.body);
    assert_eq!(at.params, op.params);
    assert_eq!(at.planes.len(), 3);
}

#[test]
fn an_effects_neighbourhoods_come_before_the_nodes_own_which_read_its_picture() {
    let grade = with_both(|c| c.primaries.midtone_detail = fixed(40.0));
    let op = op_of(&grade, &|_, _| None);
    assert_eq!(op.neighbourhoods.len(), 2);
    // The effect's own: what its body makes of the node's input, by its filter.
    assert!(op.neighbourhoods[0].body.contains("rgb = rgb * 0.5;"));
    assert_eq!(
        op.neighbourhoods[0].filter,
        Filter::Gaussian { sigma: [2.0; 2] }
    );
    // Midtone Detail, of the picture that the effect makes; the effect reads its neighbourhood
    // by its number among the grade's.
    let detail = &op.neighbourhoods[1].body;
    assert!(detail.contains("grade_detail_source(effect_rgb"));
    assert!(detail.contains("rgb = rgb + $N0 * textureSampleLevel($U0, $S, pos, 0.0).rgb;"));
    // The functions of the effect's code are put once, before the grade.
    let prepared = Prepared::with_codes(&grade, &options(), &NoLuts, codes());
    let libraries = prepared
        .ops_at(0.0)
        .filter(|op| &*op.library == "fn light_test_unused() {}")
        .count();
    assert_eq!(libraries, 1);
}

#[test]
fn the_grade_passes_its_first_windows_tracking_to_relight_at_each_frame() {
    use crate::grade::effects::relight;
    use columbina_model::grade::ai::{LightKind, Relight};
    use columbina_model::grade::window::tracking::{Motion, TrackData};
    use columbina_model::grade::window::{Window, WindowShape, WindowTracking};

    let mut data = TrackData::new([50.0, 50.0], [100, 100]);
    data.set_sample(0, Motion::IDENTITY, 1.0);
    data.set_sample(
        10,
        Motion {
            pan: 10.0,
            ..Motion::IDENTITY
        },
        1.0,
    );
    let tracking = WindowTracking {
        data,
        ..WindowTracking::default()
    };
    let settings = Relight {
        light: LightKind::Point,
        follows_tracker: true,
        ..Relight::default()
    };
    let grade = one(|corrector| {
        corrector.effect = Some(NodeEffect::Relight(Box::new(settings.clone())));
        let mut window = Window::new("tracked", WindowShape::circular());
        window.tracking = Some(tracking.clone());
        corrector.windows.push(window);
    });
    let prepared = Prepared::new(&grade, &options(), &NoLuts);
    for frame in [0.0, 5.0, 10.0] {
        let ops = prepared.ops_with(frame, &|_, _| Some(plane(7)));
        let op = ops.last().unwrap();
        let blocks = headers(&op.body);
        assert_eq!(blocks.len(), 1);
        let at = blocks[0] + 1;
        let expected = relight::code_tracked(&settings, frame, Some(&tracking));
        assert_eq!(
            &op.params[at..at + relight::PARAMS],
            expected.params.as_slice()
        );
        if frame > 0.0 {
            assert_ne!(expected.params, relight::code(&settings, frame).params);
        }
    }
}

#[test]
fn implemented_codes_without_planes_are_off_and_the_magic_mask_keys_nothing() {
    let grade = with_both(|_| {});
    let prepared = Prepared::new(&grade, &options(), &NoLuts);
    assert!(prepared.reads_planes());
    let op = prepared
        .ops_at(0.0)
        .last()
        .expect("the operation of the grade");
    assert_eq!(op.planes.len(), 2);
    assert!(op.planes.iter().all(|plane| plane.id == NONE_ID));
    assert!(op.body.contains("var magic_key = 0.0;"));
    // Both codes are off without their planes, and the Magic Mask keys nothing.
    for at in headers(&op.body) {
        assert_eq!(op.params[at][0], 0.0);
    }
}

#[test]
fn on_the_processor_a_magic_mask_keys_nothing_and_an_effect_does_nothing() {
    let masked = one(|c| {
        c.primaries.offset.b = fixed(40.0);
        c.magic_mask = Some(mask());
    });
    let effected = one(|c| {
        c.primaries.offset.b = fixed(40.0);
        c.effect = Some(NodeEffect::DepthMap(DepthMap::default()));
    });
    let plain = one(|c| c.primaries.offset.b = fixed(40.0));
    for colour in colours().into_iter().take(40) {
        assert_eq!(eval(&masked, colour), colour);
        assert_eq!(eval(&effected, colour), eval(&plain, colour));
    }
    // Both: the Magic Mask's key, 0, is the node's.
    let both = with_both(|_| {});
    assert_eq!(eval(&both, [0.3, 0.4, 0.5]), [0.3, 0.4, 0.5]);
    // Highlight BW of such a node shows its key, nothing.
    let look = Look {
        node: "n1".into(),
        show: Show::Matte,
    };
    let shown = evaluate_showing(
        &masked,
        0.0,
        &options(),
        &NoLuts,
        &|_, rgb| rgb,
        [0.3, 0.4, 0.5],
        &look,
    );
    assert_eq!(shown, [0.0; 3]);
}
