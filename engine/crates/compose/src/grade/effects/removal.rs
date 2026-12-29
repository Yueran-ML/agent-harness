//! The code of Object Removal (pp. 3567–3569; video spec §16.1): the fill that the job
//! `object_removal` made of the frames about the hole of the node's key, read of a plane of kind
//! [`super::PlaneKind::Fill`], laid where the hole is, and grey where nothing could be found.
//!
//! # The plane
//!
//! `Rgba16Float`, over the whole upright picture of the clip's source (the server's
//! `region::removal` makes it of the item of the series `fill` at the frame): within the hole,
//! alpha 1 and the fill, which is grey (0.5) where nothing was found, as Resolve shows that the
//! settings fail to find what lies behind (p. 3568); about the hole, as far as the patch of the
//! series reaches, alpha 0 and the colour of the picture that the fill was made of; beyond it,
//! alpha -1 and nothing.
//!
//! # What the code does
//!
//! - **Linear** (simple cloning): within the hole, the fill, mixed with what comes into the node
//!   by the hole's alpha read between texels, so that its edge is soft by a pixel.
//! - **Adaptive**: the fill shifted by the mean difference about the hole between what comes into
//!   the node now and the picture that the fill was made of, so that the patch is matched to the
//!   colour of what surrounds it though the node's input has changed since its Scene Analysis (a
//!   node graded before it, a change of the light): by two neighbourhoods, that difference
//!   weighed by what lies about the hole, and that weight, each the mean of a box wider than the
//!   picture ([`AROUND`]), whose quotient is the mean difference over what lies about the hole.
//! - **Show Mask** (Show Mask Overlay): the node shows what comes into it, the hole tinted half
//!   red, and none of its corrections (`effect_shown`).
//!
//! The code never sets `effect_key`: the node's own key (its windows, qualifier and Magic Mask),
//! of which the job drew the hole, keeps the fill to the hole and is soft where the key is, as the
//! manual has the window "hug" the object with some softness (p. 3568). The settings are its
//! parameters alone ([`params`]) but Linear and Adaptive, which are of two bodies: a slider moved
//! compiles nothing. [`laid`] is the same arithmetic on the processor, which the tests hold the
//! card to.

use clavilux_model::grade::ai::{ObjectRemoval, RemovalBlend};

use super::{EffectCode, PlaneKind};
use crate::color::Filter;

/// Its functions, named `removal_…`.
const LIBRARY: &str = include_str!("removal.wgsl");

/// What Linear adds to its node: the fill at the pixel laid by the hole's alpha, or the hole
/// tinted with Show Mask.
const LINEAR: &str = "let removal_got = textureSampleLevel($U0, $S, pos, 0.0);
let removal_in = removal_hole(removal_got.a);
if (param($P + 0u).y > 0.5) {
    rgb = removal_shown(rgb, removal_in);
    effect_shown = true;
} else {
    rgb = mix(rgb, removal_got.rgb, removal_in);
}";

/// What Adaptive adds to its node: as Linear, the fill shifted by the quotient of its two
/// neighbourhoods.
const ADAPTIVE: &str = "let removal_got = textureSampleLevel($U0, $S, pos, 0.0);
let removal_in = removal_hole(removal_got.a);
if (param($P + 0u).y > 0.5) {
    rgb = removal_shown(rgb, removal_in);
    effect_shown = true;
} else {
    rgb = mix(rgb, removal_got.rgb + removal_shift($N0, $N1), removal_in);
}";

/// The first neighbourhood of Adaptive: the difference between what comes into the node and the
/// picture that the fill was made of, weighed by how much of the pixel lies about the hole.
const DIFFERENCE: &str = "let removal_near = textureSampleLevel($U0, $S, pos, 0.0);
let removal_weight = removal_about(removal_near.a);
let removal_base = removal_near.rgb / max(1e-6, 1.0 + min(removal_near.a, 0.0));
rgb = (rgb - removal_base) * removal_weight;";

/// The second: that weight alone.
const WEIGHT: &str = "let removal_near = textureSampleLevel($U0, $S, pos, 0.0);
rgb = vec3<f32>(removal_about(removal_near.a));";

/// The filter of the two neighbourhoods of Adaptive: a box wider than any picture (in pixels of a
/// frame 1080 high), so that each is the mean of what it filters over the picture as seen from any
/// pixel, and their quotient the mean difference over what lies about the holes of the frame.
pub const AROUND: Filter = Filter::Whole;

/// How many parameters it has: `[adaptive, show_mask, 0, 0]`.
pub const PARAMS: usize = 1;

/// The grey that the plane holds where nothing was found to fill the hole with.
pub const GREY: f32 = 0.5;

/// What Object Removal with `settings` adds to its node at `frame` (its settings take no keys, so
/// it is the same at every frame).
#[must_use]
pub fn code(settings: &ObjectRemoval, _frame: f64) -> EffectCode {
    let adaptive = settings.blend == RemovalBlend::Adaptive;
    EffectCode {
        body: if adaptive { ADAPTIVE } else { LINEAR },
        library: LIBRARY,
        planes: vec![PlaneKind::Fill],
        params: vec![params(settings)],
        neighbourhoods: if adaptive {
            vec![(DIFFERENCE, AROUND), (WEIGHT, AROUND)]
        } else {
            Vec::new()
        },
    }
}

/// The parameters of `settings`, as the code reads them: `[adaptive, show_mask, 0, 0]`, each
/// flag 1 where it is on.
#[must_use]
pub fn params(settings: &ObjectRemoval) -> [f32; 4] {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    [
        flag(settings.blend == RemovalBlend::Adaptive),
        flag(settings.show_mask),
        0.0,
        0.0,
    ]
}

/// How much of a pixel lies about the hole, of the alpha of the plane there, as `removal_about`
/// makes it on the card.
#[must_use]
pub fn about(alpha: f32) -> f32 {
    (1.0 - alpha.abs()).clamp(0.0, 1.0)
}

/// How much of a pixel is of the hole, of the alpha of the plane there, as `removal_hole` makes it.
#[must_use]
pub fn hole(alpha: f32) -> f32 {
    alpha.clamp(0.0, 1.0)
}

/// The shift of Adaptive of what its neighbourhoods give, the difference weighed and the weight,
/// as `removal_shift` makes it: none where too little lies about the hole.
#[must_use]
pub fn shift(difference: [f32; 3], weight: f32) -> [f32; 3] {
    if weight <= 1e-6 {
        return [0.0; 3];
    }
    difference.map(|channel| channel / weight)
}

/// What the code makes of a pixel, as the card makes it: `input` what comes into the node there,
/// `fill` the plane at the pixel (its colour and alpha), `shift` the shift of Adaptive (none of
/// Linear), and Show Mask where `show_mask`.
#[must_use]
pub fn laid(input: [f32; 3], fill: [f32; 4], shift: [f32; 3], show_mask: bool) -> [f32; 3] {
    let inside = hole(fill[3]);
    if show_mask {
        let red = [1.0, 0.0, 0.0];
        return std::array::from_fn(|c| input[c] + (red[c] - input[c]) * 0.5 * inside);
    }
    std::array::from_fn(|c| input[c] + (fill[c] + shift[c] - input[c]) * inside)
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    reason = "parameters of the card compared to the bit, and places of pixels made counts"
)]
mod tests {
    //! Bounds of these tests (guesses until they are run):
    //!
    //! | what | bound |
    //! |---|---|
    //! | a channel drawn on the card against [`laid`], as half floats | 2e-3 |
    //! | the shift of Adaptive drawn, of its two neighbourhoods of half floats | 2e-3 |

    use std::sync::Arc;

    use clavilux_media::{Alpha, NativePicture, PictureFormat};
    use clavilux_model::grade::ai::NodeEffect;
    use clavilux_model::grade::{Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};

    use super::*;
    use crate::color::{
        filters, program_layout, with_program, ColorRange, Part, YuvCoding, YuvMatrix,
    };
    use crate::grade::{GradeOptions, NoLuts, Prepared};
    use crate::plane::{Plane, PlaneFormat};
    use crate::{
        card_for_tests, Composite, Compositor, Crop, Gpu, LayerColor, Scene, SceneLayer, Source,
        Stage, Target, Transform,
    };

    /// How far a channel drawn may be from what the processor computes (see the table above).
    const DRAWN: f32 = 2e-3;

    /// The side of the frames drawn, in pixels.
    const SIDE: u32 = 8;

    /// The colour of the layer drawn: what comes into the node.
    const INPUT: [f32; 3] = [0.4, 0.4, 0.4];

    /// The fill of the hole where it was found.
    const FILL: [f32; 3] = [0.1, 0.6, 0.3];

    /// The colour of the picture about the hole that the fill was made of.
    const ABOUT: [f32; 3] = [0.25, 0.3, 0.35];

    /// Settings of the blend `blend`, with Show Mask where `show_mask`.
    fn settings(blend: RemovalBlend, show_mask: bool) -> ObjectRemoval {
        ObjectRemoval {
            blend,
            show_mask,
            ..ObjectRemoval::default()
        }
    }

    /// The grade of one corrector `n1` whose effect is Object Removal of `settings`, from the
    /// source to the output.
    fn removal_grade(settings: &ObjectRemoval) -> Grade {
        let mut node = Node::corrector("n1");
        if let NodeKind::Corrector(corrector) = &mut node.kind {
            corrector.effect = Some(NodeEffect::ObjectRemoval(settings.clone()));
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

    /// What the plane holds at the pixel `(x, y)` of the frames drawn: the hole over the first
    /// three columns (filled in the first four rows, grey below), what lies about it over the next
    /// three, and nothing over the last two.
    fn plane_at(x: u32, y: u32) -> [f32; 4] {
        match x {
            0..=2 if y < 4 => [FILL[0], FILL[1], FILL[2], 1.0],
            0..=2 => [GREY, GREY, GREY, 1.0],
            3..=5 => [ABOUT[0], ABOUT[1], ABOUT[2], 0.0],
            _ => [0.0, 0.0, 0.0, -1.0],
        }
    }

    /// The plane of [`plane_at`], as half floats; and what the halves keep of each pixel.
    fn fill_plane() -> (Arc<Plane>, Vec<[f32; 4]>) {
        let halves = clavilux_media::photo::half;
        let kept = |value: f32| clavilux_media::photo::float_of_half(halves(value));
        let mut bytes = Vec::new();
        let mut values = Vec::new();
        for y in 0..SIDE {
            for x in 0..SIDE {
                let pixel = plane_at(x, y);
                values.push(pixel.map(kept));
                for channel in pixel {
                    bytes.extend_from_slice(&halves(channel).to_le_bytes());
                }
            }
        }
        let plane = Plane {
            id: 77,
            width: SIDE,
            height: SIDE,
            format: PlaneFormat::Rgba16Float,
            bytes: bytes.into(),
        };
        (Arc::new(plane), values)
    }

    /// The stage of `grade` at frame 0, its node `n1` given `plane` as its fill.
    fn stage_of(grade: &Grade, plane: &Arc<Plane>) -> Stage {
        let prepared = Prepared::new(grade, &GradeOptions::default(), &NoLuts);
        Stage {
            ops: prepared.ops_with(0.0, &|node, kind| {
                (node == "n1" && kind == PlaneKind::Fill).then(|| Arc::clone(plane))
            }),
        }
    }

    /// An opaque picture of R'G'B'A of 16 bits of `SIDE` × `SIDE`, every pixel [`INPUT`]: a
    /// picture, not a colour, whose neighbourhoods are of its pixels (those of a colour are of a
    /// pixel alone).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "words from 0 to 65535"
    )]
    fn input_picture() -> Arc<NativePicture> {
        let words = INPUT.map(|value| (value * 65535.0).round() as u16);
        let mut luma = Vec::with_capacity((SIDE * SIDE * 8) as usize);
        for _ in 0..SIDE * SIDE {
            for value in [words[0], words[1], words[2], u16::MAX] {
                luma.extend_from_slice(&value.to_le_bytes());
            }
        }
        Arc::new(NativePicture {
            frame: 0,
            width: SIDE,
            height: SIDE,
            format: PictureFormat::Rgba64,
            bits: 16,
            matrix: YuvMatrix::Bt709,
            range: ColorRange::Full,
            chroma_location: 0,
            alpha: Alpha::Opaque,
            luma,
            chroma: Vec::new(),
            luma_stride: SIDE as usize * PictureFormat::Rgba64.pixel_bytes(),
            chroma_stride: 0,
            ..NativePicture::default()
        })
    }

    /// The frame of one layer of the picture of [`INPUT`] graded by `stage`: R, G, B and A of
    /// each pixel.
    fn drawn(gpu: &Arc<Gpu>, compositor: &mut Compositor, stage: Stage) -> Vec<f32> {
        let scene = Scene {
            width: SIDE,
            height: SIDE,
            layers: vec![SceneLayer {
                source: Source::Picture(input_picture(), 0),
                transform: Transform::NONE,
                opacity: 1.0,
                color: LayerColor {
                    coding: YuvCoding {
                        matrix: YuvMatrix::Bt709,
                        range: ColorRange::Full,
                    },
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

    /// The colour of pixel `(x, y)` of `pixels`.
    fn at(pixels: &[f32], x: u32, y: u32) -> [f32; 3] {
        let at = ((y * SIDE + x) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }

    #[track_caller]
    fn assert_near(got: [f32; 3], wanted: [f32; 3], what: &str) {
        assert!(
            got.iter()
                .zip(wanted)
                .all(|(got, wanted)| (got - wanted).abs() <= DRAWN),
            "{what}: {got:?}, not {wanted:?}"
        );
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

    /// The mean shift of Adaptive over the frames drawn, as its neighbourhoods make it of
    /// [`plane_at`] and of [`INPUT`]: every pixel about the hole differs alike.
    fn the_shift() -> [f32; 3] {
        let mut difference = [0.0_f32; 3];
        let mut weight = 0.0;
        for y in 0..SIDE {
            for x in 0..SIDE {
                let pixel = plane_at(x, y);
                let near = about(pixel[3]);
                for (sum, (input, fill)) in difference.iter_mut().zip(INPUT.iter().zip(pixel)) {
                    *sum += (input - fill) * near;
                }
                weight += near;
            }
        }
        let count = (SIDE * SIDE) as f32;
        shift(difference.map(|sum| sum / count), weight / count)
    }

    #[test]
    fn the_code_reads_one_plane_of_fill_and_adaptive_adds_its_two_neighbourhoods() {
        let linear = code(&ObjectRemoval::default(), 0.0);
        assert_eq!(linear.planes, [PlaneKind::Fill]);
        assert_eq!(linear.params.len(), PARAMS);
        assert_eq!(linear.neighbourhoods.len(), 0);
        assert!(linear.body.contains("$U0") && !linear.body.contains("$N0"));
        assert!(!linear.body.contains("effect_key"));
        assert!(!linear.library.contains('$'));
        let adaptive = code(&settings(RemovalBlend::Adaptive, false), 12.0);
        assert_eq!(adaptive.planes, [PlaneKind::Fill]);
        assert_eq!(adaptive.neighbourhoods.len(), 2);
        assert!(adaptive.body.contains("$N0") && adaptive.body.contains("$N1"));
        for (body, filter) in &adaptive.neighbourhoods {
            assert!(body.contains("$U0") && !body.contains("$N"));
            assert_eq!(*filter, AROUND);
        }
        // Show Mask and the settings of the analysis change no text of the code.
        let other = ObjectRemoval {
            show_mask: true,
            search: 40,
            grow: 12.0,
            generation: 3,
            ..ObjectRemoval::default()
        };
        let again = code(&other, 99.0);
        assert_eq!((again.body, again.library), (linear.body, linear.library));
        assert_ne!(again.params, linear.params);
    }

    #[test]
    fn the_parameters_say_adaptive_and_show_mask() {
        assert_eq!(params(&ObjectRemoval::default()), [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            params(&settings(RemovalBlend::Adaptive, true)),
            [1.0, 1.0, 0.0, 0.0]
        );
        assert_eq!(
            params(&settings(RemovalBlend::Linear, true)),
            [0.0, 1.0, 0.0, 0.0]
        );
    }

    #[test]
    fn on_the_processor_the_fill_is_laid_by_the_hole_shifted_by_adaptive_and_tinted_by_show_mask() {
        let close = |got: [f32; 3], wanted: [f32; 3]| {
            assert!(
                got.iter()
                    .zip(wanted)
                    .all(|(got, wanted)| (got - wanted).abs() < 1e-6),
                "{got:?}, not {wanted:?}"
            );
        };
        let fill = [0.1, 0.6, 0.3, 1.0];
        close(laid(INPUT, fill, [0.0; 3], false), [0.1, 0.6, 0.3]);
        // About the hole and beyond it, what comes in.
        assert_eq!(laid(INPUT, [0.9, 0.9, 0.9, 0.0], [0.0; 3], false), INPUT);
        assert_eq!(laid(INPUT, [0.0, 0.0, 0.0, -1.0], [0.0; 3], false), INPUT);
        // Half of a pixel of the hole: half the fill.
        close(laid(INPUT, [0.0, 0.0, 0.0, 0.5], [0.0; 3], false), [0.2; 3]);
        close(laid(INPUT, fill, [0.1, 0.0, -0.1], false), [0.2, 0.6, 0.2]);
        close(laid(INPUT, fill, [0.0; 3], true), [0.7, 0.2, 0.2]);
        assert_eq!(laid(INPUT, [0.9, 0.9, 0.9, 0.0], [0.0; 3], true), INPUT);
        assert_eq!(about(0.0), 1.0);
        assert_eq!(about(1.0), 0.0);
        assert_eq!(about(-1.0), 0.0);
        assert_eq!(about(-0.5), 0.5);
        assert_eq!(shift([0.5, 0.0, 1.0], 0.5), [1.0, 0.0, 2.0]);
        assert_eq!(shift([0.5, 0.0, 1.0], 0.0), [0.0; 3]);
    }

    #[test]
    fn the_grade_of_an_object_removal_is_valid_in_every_shader_that_takes_a_program_of_colour() {
        let (plane, _) = fill_plane();
        for settings in [
            ObjectRemoval::default(),
            settings(RemovalBlend::Adaptive, false),
            settings(RemovalBlend::Adaptive, true),
        ] {
            let stage = stage_of(&removal_grade(&settings), &plane);
            let (made, inputs, reads) =
                program_layout(&[&stage], Part::Whole, usize::MAX).expect("a program");
            assert_eq!(reads, filters(&[&stage]).len());
            assert_eq!(
                made.textures.len(),
                inputs.textures.len() + inputs.planes.len() + reads
            );
            assert_eq!(inputs.planes.len(), 1);
            for host in [
                crate::yuv::SHADER,
                crate::compose::LAYER_SHADER,
                include_str!("../../stage.wgsl"),
            ] {
                validated(&with_program(host, &made)).unwrap_or_else(|why| panic!("{why}"));
            }
        }
    }

    #[test]
    fn the_bodies_of_the_code_and_of_its_neighbourhoods_are_wgsl_that_naga_takes_with_the_library()
    {
        let adaptive = code(&settings(RemovalBlend::Adaptive, false), 0.0);
        let linear = code(&ObjectRemoval::default(), 0.0);
        let bodies = [
            linear.body,
            adaptive.body,
            adaptive.neighbourhoods[0].0,
            adaptive.neighbourhoods[1].0,
        ];
        for body in bodies {
            let body = body
                .replace("$U0", "removal_plane")
                .replace("$S", "removal_sampler")
                .replace("$P", "0u")
                .replace("$N0", "near_0")
                .replace("$N1", "near_1");
            let shader = format!(
                "@group(0) @binding(0) var removal_plane: texture_2d<f32>;\n\
                 @group(0) @binding(1) var removal_sampler: sampler;\n\
                 var<private> PARAMS: array<vec4<f32>, 4>;\n\
                 fn param(at: u32) -> vec4<f32> {{ return PARAMS[at]; }}\n\
                 {LIBRARY}\n\
                 fn run(input: vec3<f32>, pos: vec2<f32>, near_0: vec3<f32>, near_1: vec3<f32>) \
                 -> vec3<f32> {{\n\
                 var rgb = input;\nvar effect_key = 1.0;\nvar effect_shown = false;\n\
                 {body}\n\
                 if (effect_shown) {{ rgb = rgb * effect_key; }}\n\
                 return rgb;\n}}\n"
            );
            validated(&shader).unwrap_or_else(|why| panic!("{why}\n{shader}"));
        }
    }

    #[test]
    fn drawn_on_the_card_the_code_lays_the_patch_where_the_hole_is_and_grey_where_nothing_was_found(
    ) {
        let Some(gpu) = card_for_tests() else { return };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let (plane, values) = fill_plane();
        let pixels = drawn(
            &gpu,
            &mut compositor,
            stage_of(&removal_grade(&ObjectRemoval::default()), &plane),
        );
        for y in 0..SIDE {
            for x in 0..SIDE {
                let wanted = laid(INPUT, values[(y * SIDE + x) as usize], [0.0; 3], false);
                assert_near(at(&pixels, x, y), wanted, &format!("({x}, {y})"));
            }
        }
        // Filled, grey where nothing was found, and what came in beside them.
        assert_near(at(&pixels, 1, 1), FILL, "filled");
        assert_near(at(&pixels, 1, 6), [GREY; 3], "nothing found");
        assert_near(at(&pixels, 4, 1), INPUT, "about");
        assert_near(at(&pixels, 7, 7), INPUT, "beyond");
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn drawn_on_the_card_adaptive_shifts_the_patch_by_the_mean_difference_about_the_hole() {
        let Some(gpu) = card_for_tests() else { return };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let (plane, values) = fill_plane();
        let settings = settings(RemovalBlend::Adaptive, false);
        let pixels = drawn(
            &gpu,
            &mut compositor,
            stage_of(&removal_grade(&settings), &plane),
        );
        let moved = the_shift();
        for (got, want) in moved.iter().zip(INPUT.iter().zip(ABOUT)) {
            assert!((got - (want.0 - want.1)).abs() < 1e-6, "{moved:?}");
        }
        for y in 0..SIDE {
            for x in 0..SIDE {
                let wanted = laid(INPUT, values[(y * SIDE + x) as usize], moved, false);
                assert_near(at(&pixels, x, y), wanted, &format!("({x}, {y})"));
            }
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn drawn_on_the_card_show_mask_tints_the_hole_red_and_shows_what_came_in_elsewhere() {
        let Some(gpu) = card_for_tests() else { return };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let (plane, values) = fill_plane();
        for blend in [RemovalBlend::Linear, RemovalBlend::Adaptive] {
            let pixels = drawn(
                &gpu,
                &mut compositor,
                stage_of(&removal_grade(&settings(blend, true)), &plane),
            );
            for y in 0..SIDE {
                for x in 0..SIDE {
                    let wanted = laid(INPUT, values[(y * SIDE + x) as usize], [0.0; 3], true);
                    assert_near(at(&pixels, x, y), wanted, &format!("{blend:?} ({x}, {y})"));
                }
            }
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
