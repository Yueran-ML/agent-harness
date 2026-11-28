//! The code of a corrector's Magic Mask (pp. 3201–3228; video spec §14.1): its matte, a plane of
//! kind [`super::PlaneKind::Mask`] that the server makes of what the tracking of its objects
//! found at the frame (`server/src/video_ai/region/magic_mask.rs`), sampled at the pixel as the
//! node's `magic_key`, inverted where its Invert is on.
//!
//! The body and the library are the same for every Magic Mask, so that the shader is the same
//! whatever its settings and whatever the frame; its one parameter says whether it is inverted.
//! Where its plane is not there at a frame the grade does not do the code (the header of its
//! block says so) and `magic_key` stays 0: the node then corrects nowhere, inverted or not.

use columbina_model::grade::ai::MagicMask;

use super::{EffectCode, PlaneKind};

/// Its functions, named `mask_…`.
const LIBRARY: &str = include_str!("mask.wgsl");

/// What it adds to its node: the matte at the pixel (its plane `$U0` read by the linear sampler
/// `$S` at its first level, as the code runs in a branch), made the node's key by `mask_key` of
/// [`LIBRARY`] with its parameter of Invert.
const BODY: &str = "magic_key = mask_key(textureSampleLevel($U0, $S, pos, 0.0).r, param($P).x);";

/// What the Magic Mask `settings` of a node adds to it at `frame`: its matte as the node's key,
/// and one parameter, 1 where it is inverted and else 0. Nothing else of it changes from frame to
/// frame: the matte of each frame is its plane.
#[must_use]
pub fn code(settings: &MagicMask, _frame: f64) -> EffectCode {
    let invert = if settings.invert { 1.0 } else { 0.0 };
    EffectCode {
        body: BODY,
        library: LIBRARY,
        planes: vec![PlaneKind::Mask],
        params: vec![[invert, 0.0, 0.0, 0.0]],
        neighbourhoods: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    //! Bounds (guesses until run):
    //!
    //! | what | bound |
    //! |---|---|
    //! | a channel of the card against the processor, as half floats | 2e-3 |

    use std::sync::Arc;

    use columbina_model::grade::ai::{MaskClick, MaskObject};
    use columbina_model::grade::{Corrector, Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};

    use super::*;
    use crate::color::Filter;
    use crate::grade::{evaluate, GradeOptions, NoLuts, Prepared};
    use crate::plane::{Plane, PlaneFormat};
    use crate::{Compositor, Gpu, LayerColor, Scene, SceneLayer, Source, Stage, Target, Transform};

    /// How far a channel drawn may be from what is wanted (see the table above).
    const CLOSE: f32 = 2e-3;

    /// The side of the frames drawn, in pixels.
    const SIDE: u32 = 8;

    /// The colour of the layer.
    const GREY: [f32; 3] = [0.4, 0.4, 0.4];

    /// A Magic Mask of one object clicked once, inverted where `invert` is.
    fn mask(invert: bool) -> MagicMask {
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
            invert,
            ..MagicMask::default()
        }
    }

    /// The grade of one corrector `m` that raises red by a tenth, set further by `set`.
    fn graded(set: impl FnOnce(&mut Corrector)) -> Grade {
        let mut node = Node::corrector("m");
        if let NodeKind::Corrector(corrector) = &mut node.kind {
            corrector.primaries.offset.r = 35.0.into();
            set(corrector);
        }
        let link = |from: &str, to: &str| Link {
            from: from.into(),
            to: to.into(),
            kind: Port::Rgb,
            input: 0,
        };
        let mut grade = Grade {
            nodes: vec![node],
            links: vec![link(SOURCE, "m"), link("m", OUTPUT)],
        };
        grade.sort_links();
        assert!(grade.is_complete());
        grade
    }

    /// A matte of `SIDE` × `SIDE`: 255 in the left half.
    fn left_half(id: u64) -> Arc<Plane> {
        let side = SIDE as usize;
        let bytes: Vec<u8> = (0..side * side)
            .map(|at| if at % side < side / 2 { 255 } else { 0 })
            .collect();
        Arc::new(Plane {
            id,
            width: SIDE,
            height: SIDE,
            format: PlaneFormat::R8,
            bytes: bytes.into(),
        })
    }

    /// The frame of one layer of `GREY` graded by `stage`: R, G, B and A of each pixel.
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
                crop: crate::Crop::NONE,
                composite: crate::Composite::Normal,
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

    /// The stage of `grade` at frame 0 by the codes of the engine, its node's matte `plane`.
    fn stage_of(grade: &Grade, plane: Option<Arc<Plane>>) -> Stage {
        let prepared = Prepared::new(grade, &GradeOptions::default(), &NoLuts);
        Stage {
            ops: prepared.ops_with(0.0, &|node, kind| {
                plane
                    .as_ref()
                    .filter(|_| node == "m" && kind == PlaneKind::Mask)
                    .map(Arc::clone)
            }),
        }
    }

    #[test]
    fn the_code_reads_its_one_plane_as_the_key_and_says_whether_it_is_inverted() {
        let plain = code(&mask(false), 0.0);
        assert_eq!(plain.planes, [PlaneKind::Mask]);
        assert_eq!(plain.params, [[0.0, 0.0, 0.0, 0.0]]);
        assert!(plain
            .body
            .contains("magic_key = mask_key(textureSampleLevel($U0, $S, pos, 0.0).r"));
        assert!(plain.library.contains("fn mask_key("));
        assert_eq!(plain.neighbourhoods, [] as [(&str, Filter); 0]);
        let inverted = code(&mask(true), 12.0);
        assert_eq!(inverted.params, [[1.0, 0.0, 0.0, 0.0]]);
        // The shader is the same whatever the settings and the frame.
        assert_eq!(
            (inverted.body, inverted.library, inverted.planes),
            (plain.body, plain.library, plain.planes)
        );
    }

    #[test]
    fn the_matte_keys_the_correction_of_its_node_on_the_card_and_invert_keys_the_rest() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let corrected = evaluate(&graded(|_| {}), 0.0, &GradeOptions::default(), GREY);
        let half = SIDE as usize / 2;
        // Corrected where the matte is, the left half, and as it came in the right.
        let masked = graded(|c| c.magic_mask = Some(mask(false)));
        let pixels = drawn(
            &gpu,
            &mut compositor,
            stage_of(&masked, Some(left_half(71))),
        );
        for x in 0..half {
            assert_near(at(&pixels, x), corrected, "within the matte");
        }
        for x in half..SIDE as usize {
            assert_near(at(&pixels, x), GREY, "outside the matte");
        }
        // Inverted, the other way round, with the same shader.
        let inverted = graded(|c| c.magic_mask = Some(mask(true)));
        let pixels = drawn(
            &gpu,
            &mut compositor,
            stage_of(&inverted, Some(left_half(71))),
        );
        for x in 0..half {
            assert_near(at(&pixels, x), GREY, "within the inverted matte");
        }
        for x in half..SIDE as usize {
            assert_near(at(&pixels, x), corrected, "outside the inverted matte");
        }
        // Without its plane the node corrects nowhere, inverted or not.
        for grade in [&masked, &inverted] {
            let pixels = drawn(&gpu, &mut compositor, stage_of(grade, None));
            for x in 0..SIDE as usize {
                assert_near(at(&pixels, x), GREY, "without the plane");
            }
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
