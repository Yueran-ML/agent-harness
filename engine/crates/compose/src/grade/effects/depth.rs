//! The code of Depth Map (pp. 3531–3534; video spec §14.3): the map of a depth that a model made
//! of the clip's source, read of a plane of kind [`super::PlaneKind::Depth`] (`R16Float`, 1 near
//! and 0 far over the range of its frame, its blanking regions 0 and its Map Finesse done: the
//! server's `region::depth` makes it so), made the node's key and, with Depth Map Preview, shown
//! in place of the node's picture.
//!
//! The map of a depth `d` is, in this order:
//!
//! - **Adjust Map Levels**: `((d − far) / (near − far))` held to 0..1, raised to `1 / gamma`;
//! - **Isolate Specific Depth**, where it is set: 1 within `tolerance` of `target`, falling to 0
//!   over `softness` beyond it by a smooth step (none: a hard edge);
//! - **Invert**: `1 − map`.
//!
//! The map is the node's `effect_key`, so that the node's corrections are done through it, as
//! the alpha of Resolve's effect is used ("Use OFX Alpha", p. 3532); with Preview, the node shows
//! the map in grey (`effect_shown`) and does no correction of its own.
//!
//! The code reads one plane, and its text is the same for every setting and frame: the settings
//! are its parameters alone, so that a slider moved compiles nothing. [`map`] is the same
//! arithmetic on the processor, which the tests hold the card to and which a pass of a
//! composition may use (video spec §14.5).

use columbina_model::grade::ai::DepthMap;

use super::{EffectCode, PlaneKind};

/// Its functions, named `depth_…`.
const LIBRARY: &str = include_str!("depth.wgsl");

/// What it adds to its node: the depth at the pixel, its map by the parameters (`levels`, then
/// `isolate`), the map as the key, and in place of the picture where Preview is on.
const BODY: &str = "let depth_value = textureSampleLevel($U0, $S, pos, 0.0).r;
let depth_shown = depth_map(depth_value, param($P + 0u), param($P + 1u));
effect_key = depth_shown;
if (param($P + 2u).x > 0.5) {
    rgb = vec3<f32>(depth_shown);
    effect_shown = true;
}";

/// How many parameters it has: the levels and Invert, Isolate Specific Depth, Preview.
pub const PARAMS: usize = 3;

/// The least that Gamma may be, so that `1 / gamma` is finite (the model refuses below 0.1).
const LEAST_GAMMA: f64 = 1e-6;

/// What Depth Map with `settings` adds to its node at `frame` (its settings take no keys, so it
/// is the same at every frame).
#[must_use]
pub fn code(settings: &DepthMap, _frame: f64) -> EffectCode {
    EffectCode {
        body: BODY,
        library: LIBRARY,
        planes: vec![PlaneKind::Depth],
        params: params(settings).to_vec(),
        neighbourhoods: Vec::new(),
    }
}

/// The parameters of `settings`, as the code reads them: `[far, near, gamma, invert]`,
/// `[isolate, target, tolerance, softness]` and `[preview, 0, 0, 0]`, each flag 1 where it is
/// on.
#[allow(
    clippy::cast_possible_truncation,
    reason = "settings of 0..1 and 0.1..10 made the floats of the card"
)]
#[must_use]
pub fn params(settings: &DepthMap) -> [[f32; 4]; PARAMS] {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let isolate = settings.isolate.as_ref().map_or([0.0; 4], |isolate| {
        [
            1.0,
            isolate.target as f32,
            isolate.tolerance as f32,
            isolate.softness as f32,
        ]
    });
    [
        [
            settings.far as f32,
            settings.near as f32,
            settings.gamma.max(LEAST_GAMMA) as f32,
            flag(settings.invert),
        ],
        isolate,
        [flag(settings.preview), 0.0, 0.0, 0.0],
    ]
}

/// Adjust Map Levels of a depth, as `depth_levels` makes it on the card.
#[must_use]
pub fn levels(depth: f32, far: f32, near: f32, gamma: f32) -> f32 {
    let level = ((depth - far) / (near - far).max(1e-6)).clamp(0.0, 1.0);
    if level <= 0.0 {
        return 0.0;
    }
    level.powf(1.0 / gamma.max(1e-6))
}

/// Isolate Specific Depth of a level, as `depth_isolated` makes it on the card.
#[must_use]
pub fn isolated(level: f32, target: f32, tolerance: f32, softness: f32) -> f32 {
    let away = (level - target).abs();
    if away <= tolerance {
        return 1.0;
    }
    if softness <= 0.0 {
        return 0.0;
    }
    let t = ((away - tolerance) / softness).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The map of a depth `depth` (1 near, 0 far) by the parameters of the code ([`params`]), as
/// `depth_map` makes it on the card: what the node keys by and Preview shows.
#[must_use]
pub fn map(params: &[[f32; 4]; PARAMS], depth: f32) -> f32 {
    let [far, near, gamma, invert] = params[0];
    let [isolate, target, tolerance, softness] = params[1];
    let mut shown = levels(depth, far, near, gamma);
    if isolate > 0.5 {
        shown = isolated(shown, target, tolerance, softness);
    }
    if invert > 0.5 {
        shown = 1.0 - shown;
    }
    shown
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    reason = "parameters of the card compared to the bit, and places of pixels made shares"
)]
mod tests {
    //! Bounds of these tests (guesses until they are run):
    //!
    //! | what | bound |
    //! |---|---|
    //! | a channel drawn on the card against [`map`], as half floats | 2e-3 |
    //! | the processor against what the formulas give by hand | 1e-6 |

    use std::sync::Arc;

    use columbina_model::grade::ai::{DepthIsolate, NodeEffect};
    use columbina_model::grade::{Corrector, Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};

    use super::*;
    use crate::color::{program, with_program};
    use crate::grade::{evaluate, GradeOptions, NoLuts, Prepared};
    use crate::plane::{Plane, PlaneFormat};
    use crate::{
        card_for_tests, Composite, Compositor, Crop, Gpu, LayerColor, Scene, SceneLayer, Source,
        Stage, Target, Transform,
    };

    /// How far a channel drawn may be from what the processor computes (see the table above).
    const DRAWN: f32 = 2e-3;

    /// How far the processor may be from the formulas worked by hand.
    const EXACT: f32 = 1e-6;

    /// The side of the frames drawn, in pixels.
    const SIDE: u32 = 8;

    /// The colour of the layer drawn.
    const GREY: [f32; 3] = [0.4, 0.4, 0.4];

    #[track_caller]
    fn assert_close(got: f32, wanted: f32, most: f32) {
        assert!((got - wanted).abs() <= most, "{got} is not {wanted}");
    }

    /// The grade of one corrector `n1`, set by `set`, from the source to the output.
    fn graded(set: impl FnOnce(&mut Corrector)) -> Grade {
        let mut node = Node::corrector("n1");
        if let NodeKind::Corrector(corrector) = &mut node.kind {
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
            links: vec![link(SOURCE, "n1"), link("n1", OUTPUT)],
        };
        grade.sort_links();
        assert!(grade.is_complete());
        grade
    }

    /// The grade of one corrector whose effect is Depth Map of `settings`, raising red by
    /// `raise` (an Offset of 25 raises nothing, each point above a hundredth).
    fn depth_grade(settings: &DepthMap, raise: f64) -> Grade {
        graded(|corrector| {
            corrector.primaries.offset.r = (25.0 + raise * 100.0).into();
            corrector.effect = Some(NodeEffect::DepthMap(settings.clone()));
        })
    }

    /// A plane of depth of `SIDE` × `SIDE`, each column `x` of depth `x / (SIDE − 1)`, as half
    /// floats; and the depth of each column as the halves keep it.
    fn ramp() -> (Arc<Plane>, Vec<f32>) {
        let depths: Vec<f32> = (0..SIDE)
            .map(|x| {
                let depth = x as f32 / (SIDE - 1) as f32;
                columbina_media::photo::float_of_half(columbina_media::photo::half(depth))
            })
            .collect();
        let bytes: Vec<u8> = (0..SIDE)
            .flat_map(|_| depths.iter())
            .flat_map(|depth| columbina_media::photo::half(*depth).to_le_bytes())
            .collect();
        let plane = Plane {
            id: 41,
            width: SIDE,
            height: SIDE,
            format: PlaneFormat::R16Float,
            bytes: bytes.into(),
        };
        (Arc::new(plane), depths)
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
                crop: Crop::NONE,
                composite: Composite::Normal,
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

    /// The stage of `grade` at frame 0, its node `n1` given `plane` as its depth.
    fn stage_of(grade: &Grade, plane: &Arc<Plane>) -> Stage {
        let prepared = Prepared::new(grade, &GradeOptions::default(), &NoLuts);
        Stage {
            ops: prepared.ops_with(0.0, &|node, kind| {
                (node == "n1" && kind == PlaneKind::Depth).then(|| Arc::clone(plane))
            }),
        }
    }

    /// `code` parsed and validated by naga, as wgpu would.
    fn validated(code: &str) -> Result<(), String> {
        let module =
            naga::front::wgsl::parse_str(code).map_err(|error| error.emit_to_string(code))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|error| format!("{:?}", error.into_inner()))?;
        Ok(())
    }

    /// Settings of a map from `far` to `near` at `gamma`, shown, of nothing else.
    fn levelled(far: f64, near: f64, gamma: f64) -> DepthMap {
        DepthMap {
            far,
            near,
            gamma,
            ..DepthMap::default()
        }
    }

    #[test]
    fn the_code_reads_one_plane_of_depth_and_is_the_same_text_whatever_its_settings() {
        let made = code(&DepthMap::default(), 0.0);
        assert_eq!(made.planes, [PlaneKind::Depth]);
        assert_eq!(made.params.len(), PARAMS);
        assert_eq!(made.neighbourhoods.len(), 0);
        assert!(made.body.contains("$U0") && made.body.contains("effect_key"));
        assert!(!made.library.contains('$'));
        let other = DepthMap {
            invert: true,
            preview: false,
            isolate: Some(DepthIsolate::default()),
            ..levelled(0.2, 0.7, 3.0)
        };
        let again = code(&other, 120.0);
        assert_eq!((again.body, again.library), (made.body, made.library));
        assert_eq!(again.planes, made.planes);
        assert_ne!(again.params, made.params);
    }

    #[test]
    fn the_parameters_are_the_levels_isolation_and_preview_of_the_settings() {
        let settings = DepthMap {
            invert: true,
            preview: false,
            isolate: Some(DepthIsolate {
                target: 0.75,
                tolerance: 0.125,
                softness: 0.25,
            }),
            ..levelled(0.25, 0.5, 2.0)
        };
        assert_eq!(
            params(&settings),
            [
                [0.25, 0.5, 2.0, 1.0],
                [1.0, 0.75, 0.125, 0.25],
                [0.0, 0.0, 0.0, 0.0]
            ]
        );
        // A new Depth Map: the whole range, no gamma, nothing isolated, shown.
        assert_eq!(
            params(&DepthMap::default()),
            [[0.0, 1.0, 1.0, 0.0], [0.0; 4], [1.0, 0.0, 0.0, 0.0]]
        );
    }

    #[test]
    fn the_levels_stretch_far_to_near_over_the_map_and_gamma_bends_between() {
        let made = params(&levelled(0.2, 0.6, 1.0));
        assert_close(map(&made, 0.1), 0.0, EXACT);
        assert_close(map(&made, 0.2), 0.0, EXACT);
        assert_close(map(&made, 0.4), 0.5, EXACT);
        assert_close(map(&made, 0.6), 1.0, EXACT);
        assert_close(map(&made, 0.9), 1.0, EXACT);
        // A gamma of 2 raises the middle to the power of a half.
        let bent = params(&levelled(0.2, 0.6, 2.0));
        assert_close(map(&bent, 0.4), 0.5_f32.sqrt(), EXACT);
        // Inverted: far is white.
        let inverted = params(&DepthMap {
            invert: true,
            ..levelled(0.2, 0.6, 1.0)
        });
        assert_close(map(&inverted, 0.4), 0.5, EXACT);
        assert_close(map(&inverted, 0.1), 1.0, EXACT);
    }

    #[test]
    fn isolate_keeps_a_band_about_its_target_softened_beyond_its_tolerance() {
        let band = |softness: f64| {
            params(&DepthMap {
                isolate: Some(DepthIsolate {
                    target: 0.5,
                    tolerance: 0.1,
                    softness,
                }),
                ..DepthMap::default()
            })
        };
        let soft = band(0.2);
        assert_close(map(&soft, 0.5), 1.0, EXACT);
        assert_close(map(&soft, 0.6), 1.0, EXACT);
        // Half way through the softness, half way down the smooth step.
        assert_close(map(&soft, 0.7), 0.5, EXACT);
        assert_close(map(&soft, 0.3), 0.5, EXACT);
        assert_close(map(&soft, 0.9), 0.0, EXACT);
        // No softness: a hard edge.
        let hard = band(0.0);
        assert_close(map(&hard, 0.59), 1.0, EXACT);
        assert_close(map(&hard, 0.62), 0.0, EXACT);
        // Inverted after it is isolated: the band is what is left out.
        let mut inverted = band(0.0);
        inverted[0][3] = 1.0;
        assert_close(map(&inverted, 0.5), 0.0, EXACT);
        assert_close(map(&inverted, 0.9), 1.0, EXACT);
    }

    #[test]
    fn the_grade_of_a_depth_map_is_valid_in_every_shader_that_takes_a_program_of_colour() {
        let (plane, _) = ramp();
        for settings in [
            DepthMap::default(),
            DepthMap {
                preview: false,
                invert: true,
                isolate: Some(DepthIsolate::default()),
                ..levelled(0.1, 0.9, 0.5)
            },
        ] {
            let stage = stage_of(&depth_grade(&settings, 0.1), &plane);
            let (made, inputs) = program(&[&stage]).expect("a program");
            assert_eq!(inputs.planes.len(), 1);
            for host in [
                crate::yuv::SHADER,
                include_str!("../../layer.wgsl"),
                include_str!("../../stage.wgsl"),
            ] {
                validated(&with_program(host, &made)).unwrap_or_else(|why| panic!("{why}"));
            }
        }
    }

    #[test]
    fn drawn_on_the_card_the_map_of_a_ramp_of_depths_is_the_processor_s() {
        let Some(gpu) = card_for_tests() else { return };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let (plane, depths) = ramp();
        for settings in [
            levelled(0.0, 1.0, 1.0),
            levelled(0.25, 0.75, 2.0),
            DepthMap {
                isolate: Some(DepthIsolate {
                    target: 0.5,
                    tolerance: 0.1,
                    softness: 0.2,
                }),
                ..DepthMap::default()
            },
            DepthMap {
                invert: true,
                ..levelled(0.1, 0.8, 0.5)
            },
        ] {
            let made = params(&settings);
            let pixels = drawn(
                &gpu,
                &mut compositor,
                stage_of(&depth_grade(&settings, 0.0), &plane),
            );
            for (x, depth) in depths.iter().enumerate() {
                let wanted = map(&made, *depth);
                for channel in at(&pixels, x) {
                    assert_close(channel, wanted, DRAWN);
                }
            }
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn drawn_on_the_card_without_preview_the_map_keys_the_node_s_correction() {
        let Some(gpu) = card_for_tests() else { return };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let (plane, depths) = ramp();
        let settings = DepthMap {
            preview: false,
            ..levelled(0.0, 1.0, 1.0)
        };
        let corrected = evaluate(
            &graded(|corrector| {
                corrector.primaries.offset.r = 35.0_f64.into();
            }),
            0.0,
            &GradeOptions::default(),
            GREY,
        );
        let pixels = drawn(
            &gpu,
            &mut compositor,
            stage_of(&depth_grade(&settings, 0.1), &plane),
        );
        let made = params(&settings);
        for (x, depth) in depths.iter().enumerate() {
            let key = map(&made, *depth);
            for ((shown, grey), full) in at(&pixels, x).into_iter().zip(GREY).zip(corrected) {
                assert_close(shown, grey + key * (full - grey), DRAWN);
            }
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
