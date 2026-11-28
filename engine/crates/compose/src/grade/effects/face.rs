//! The code of Face Refinement (pp. 3535–3542; video spec §16.2): what its node does to the face
//! that its job tracked, within the regions of the face that its two planes lay over the
//! picture ([`PlaneKind::FaceRegions`] and [`PlaneKind::FaceDetail`], made by the server of the
//! face's mesh, as `columbina_ai::vision::mesh` lays them).
//!
//! - **Skin**: the internal skin model keys the pixels whose luma, tint and warmth lie within
//!   Skin Isolation's Shadow, Tint and Temp Ranges (each 0 to 1 over the span of people's skins),
//!   of the picture made smoother by Denoise mask and its gaps closed by Refine mask; Input Alpha
//!   and None key everything, the node's own key (of its key input) then limiting it as it limits
//!   any correction of the node. Limit to Face Region keeps it within the face's region (the oval
//!   of the mesh as Region Size and Softness draw it, which the plane holds), Flat Skin Areas Only
//!   leaves out the nose and the sockets of the eyes, Exclude Mouth the lips and the teeth.
//! - **Skin Texture**: the skin mixed towards a wide blur of the node's input (a neighbourhood, of
//!   2 to 10 pixels at 1080 lines by Scale) by Amount and Smoothing, and the finest detail (the
//!   input less a fine blur, of 0.6 to 3 pixels by Detail Size) put back by Detail.
//! - **Color Grading** (lift, gamma, gain, saturation) of the skin; **Side Lighting**: the skin
//!   lit on the side of the angle's sign and darkened on the other, a step across the line down
//!   the nose softened by Softness, by Amount times the angle.
//! - **Eye Shadow** (upper, lower): the upper lids and the lids under the eyes darkened and made
//!   more vivid. **Eye**: the eyes and their lashes sharpened (by the fine blur), their whites
//!   (bright and grey pixels of the eyes) brightened, the sockets lit by gamma, the bags under
//!   them smoothed and lifted. **Lips**: their hue turned (a share of a whole turn), made more
//!   vivid, brightened by gamma. **Teeth**: whitened (less yellow) and brightened.
//! - **Blush, Forehead, Cheeks, Chin**: the hue (a share of a whole turn) and the colour (more
//!   vivid) of each region of the skin.
//! - **Effect Strength** mixes the picture made with the node's input; **Show mask** shows the
//!   skin keyed in grey, and **Show overlay** draws the outlines of the face's region, the eyes,
//!   the lips and the upper lids over the picture (green, blue while Interpolate is on, as
//!   Resolve marks its manual mode, p. 3536), each in place of the node's other corrections.
//!
//! Each group at 0 does nothing, to the bit: the code leaves its lines out at run time. A Face
//! Refinement that would change nothing (no face chosen, no strength, every group at 0, no map
//! shown) adds nothing to its node, so it reads no plane and costs nothing; one that does adds
//! the same body, library, planes and neighbourhoods whatever its amounts, so that moving a
//! slider changes only the parameters and the filters, and no shader is made again. It keys
//! nothing of its node (its `effect_key` stays 1): what it does is within the face, and the node's
//! corrections are done to its picture as the node's key says.

use columbina_model::grade::ai::{FaceRefinement, SkinSource};

use super::{EffectCode, PlaneKind};
use crate::color::Filter;

/// Its functions, named `face_…`.
const LIBRARY: &str = include_str!("face.wgsl");

/// What it does at a pixel: both planes sampled where the pixel lies, made into the effect's
/// picture by `face_refine` with its two neighbourhoods and its parameters, and its map shown in
/// place of the picture where it says so.
const BODY: &str = "let face_regions = textureSampleLevel($U0, $S, pos, 0.0);\n\
                    let face_detail = textureSampleLevel($U1, $S, pos, 0.0);\n\
                    let face_made = face_refine(rgb, face_regions, face_detail, $N0, $N1, $P);\n\
                    rgb = face_made.rgb;\n\
                    if (face_made.a > 0.5) {\n\
                    effect_shown = true;\n\
                    }";

/// How many parameters its code reads, as `face_refine` reads them (`face.wgsl`): Effect Strength
/// and the maps shown; Skin Isolation's source and switches; its Shadow and Tint Ranges; its Temp
/// Range, Denoise and Refine; Skin Texture (two); Color Grading; Side Lighting; Eye Shadow and
/// Teeth; Eye; Lips; Blush and Forehead; Cheeks and Chin.
const PARAMS: usize = 13;

/// What Face Refinement with `settings` adds to its node at `frame` (the same at every frame:
/// none of its settings takes keys): nothing where it would change nothing, else the code that
/// reads both planes of the face, its two neighbourhoods and the parameters of its settings.
#[must_use]
pub fn code(settings: &FaceRefinement, _frame: f64) -> EffectCode {
    if !changes_anything(settings) {
        return EffectCode::default();
    }
    EffectCode {
        body: BODY,
        library: LIBRARY,
        planes: vec![PlaneKind::FaceRegions, PlaneKind::FaceDetail],
        params: params(settings).to_vec(),
        neighbourhoods: vec![("", smoothed(settings)), ("", fine(settings))],
    }
}

/// Whether Face Refinement with `settings` changes anything of the picture: a face is chosen,
/// and it shows its mask or its overlay, or it is of some strength and a group of it does
/// something.
fn changes_anything(settings: &FaceRefinement) -> bool {
    if settings.face.is_none() {
        return false;
    }
    if settings.show_overlay || settings.skin.show_mask {
        return true;
    }
    let some = |values: &[f64]| values.iter().any(|value| value.abs() > 0.0);
    let [amount, _scale, smoothing, _size, detail] = settings.texture;
    let [light, angle, _softness] = settings.side_lighting;
    let groups: [&[f64]; 9] = [
        &settings.color[..],
        &settings.eye_shadow[..],
        &settings.eyes[..],
        &settings.lips[..],
        &settings.teeth[..],
        &settings.blush[..],
        &settings.forehead[..],
        &settings.cheeks[..],
        &settings.chin[..],
    ];
    settings.strength > 0.0
        && (amount > 0.0
            || smoothing > 0.0
            || detail > 0.0
            || (light * angle).abs() > 0.0
            || groups.into_iter().any(some))
}

/// The wide blur that Skin Texture smooths the skin towards: a Gaussian of 2 to 10 pixels at 1080
/// lines, by Scale.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a share of 0 to 1 made the float of a filter"
)]
fn smoothed(settings: &FaceRefinement) -> Filter {
    let scale = settings.texture[1].clamp(0.0, 1.0) as f32;
    Filter::Gaussian {
        sigma: [2.0 + 8.0 * scale; 2],
    }
}

/// The fine blur whose difference from the picture is the detail that Skin Texture puts back and
/// that the eyes are sharpened by: a Gaussian of 0.6 to 3 pixels at 1080 lines, by Detail Size.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a share of 0 to 1 made the float of a filter"
)]
fn fine(settings: &FaceRefinement) -> Filter {
    let size = settings.texture[3].clamp(0.0, 1.0) as f32;
    Filter::Gaussian {
        sigma: [0.6 + 2.4 * size; 2],
    }
}

/// The parameters of Face Refinement with `settings`, [`PARAMS`] of them, as `face_refine` reads
/// them: each value as it is set, the switches 1 where on, the source of the skin 0 (the internal
/// model), 1 (the input's alpha) or 2 (none).
#[allow(
    clippy::cast_possible_truncation,
    reason = "settings of a few digits made the floats that the card reads"
)]
fn params(settings: &FaceRefinement) -> [[f32; 4]; PARAMS] {
    let skin = &settings.skin;
    let flag = |on: bool| f32::from(u8::from(on));
    let of = |values: &[f64]| -> [f32; 4] {
        let mut four = [0.0; 4];
        for (slot, value) in four.iter_mut().zip(values) {
            *slot = *value as f32;
        }
        four
    };
    let source = match skin.source {
        SkinSource::Internal => 0.0,
        SkinSource::InputAlpha => 1.0,
        SkinSource::None => 2.0,
    };
    [
        [
            settings.strength as f32,
            flag(settings.show_overlay),
            flag(skin.show_mask),
            flag(settings.interpolate),
        ],
        [
            source,
            flag(skin.limit_to_face),
            flag(skin.flat_only),
            flag(skin.exclude_mouth),
        ],
        of(&[skin.shadow[0], skin.shadow[1], skin.tint[0], skin.tint[1]]),
        of(&[
            skin.temperature[0],
            skin.temperature[1],
            skin.denoise,
            skin.refine,
        ]),
        of(&settings.texture[..4]),
        of(&settings.texture[4..]),
        of(&settings.color),
        of(&settings.side_lighting),
        of(&[
            settings.eye_shadow[0],
            settings.eye_shadow[1],
            settings.teeth[0],
            settings.teeth[1],
        ]),
        of(&settings.eyes),
        of(&settings.lips),
        of(&[
            settings.blush[0],
            settings.blush[1],
            settings.forehead[0],
            settings.forehead[1],
        ]),
        of(&[
            settings.cheeks[0],
            settings.cheeks[1],
            settings.chin[0],
            settings.chin[1],
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use columbina_model::grade::ai::{FacePick, NodeEffect, SkinIsolation};
    use columbina_model::grade::{Grade, Link, Node, NodeKind, OUTPUT, SOURCE};

    use super::*;
    use crate::grade::{GradeOptions, NoLuts, Prepared};
    use crate::plane::{Plane, PlaneFormat};
    use crate::{Compositor, Gpu, LayerColor, Scene, SceneLayer, Source, Stage, Target, Transform};

    // -----------------------------------------------------------------------------------------
    // The bounds of this file, all GUESSES: none of these tests has run yet.
    // -----------------------------------------------------------------------------------------

    /// How far a channel drawn (a half float) may be from what is wanted where nothing is to
    /// change, or where a map is shown.
    const CLOSE: f32 = 2e-3;

    /// The least that some channel of a pixel of the face changes, of the settings of the test.
    const CHANGED: f32 = 0.05;

    /// The side of the frames drawn, in pixels.
    const SIDE: u32 = 16;

    /// A colour of skin, which the internal skin model takes whole.
    const SKIN: [f32; 3] = [0.8, 0.6, 0.5];

    /// Face Refinement with a face chosen, every group at 0.
    fn chosen() -> FaceRefinement {
        FaceRefinement {
            face: Some(FacePick {
                frame: 0,
                point: [0.5, 0.5],
            }),
            ..FaceRefinement::default()
        }
    }

    #[test]
    fn a_face_refinement_that_changes_nothing_adds_nothing_to_its_node() {
        assert_eq!(code(&FaceRefinement::default(), 3.0), EffectCode::default());
        assert_eq!(code(&chosen(), 3.0), EffectCode::default());
        // Of no strength, its groups do nothing; without a face chosen, nothing is tracked.
        let weak = FaceRefinement {
            strength: 0.0,
            cheeks: [0.2, 0.5],
            ..chosen()
        };
        assert_eq!(code(&weak, 0.0), EffectCode::default());
        let faceless = FaceRefinement {
            face: None,
            cheeks: [0.2, 0.5],
            ..chosen()
        };
        assert_eq!(code(&faceless, 0.0), EffectCode::default());
        // Side lighting at no angle, and a Scale or Detail Size alone, light and smooth nothing.
        let level = FaceRefinement {
            side_lighting: [1.0, 0.0, 0.5],
            texture: [0.0, 1.0, 0.0, 1.0, 0.0],
            ..chosen()
        };
        assert_eq!(code(&level, 0.0), EffectCode::default());
        // Its overlay and its mask are shown whatever its strength.
        let overlay = FaceRefinement {
            strength: 0.0,
            show_overlay: true,
            ..chosen()
        };
        assert_ne!(code(&overlay, 0.0), EffectCode::default());
        let mask = FaceRefinement {
            skin: SkinIsolation {
                show_mask: true,
                ..SkinIsolation::default()
            },
            ..chosen()
        };
        assert_ne!(code(&mask, 0.0), EffectCode::default());
    }

    #[test]
    fn its_shader_is_the_same_whatever_its_amounts_and_its_parameters_and_filters_follow_them() {
        let one = code(
            &FaceRefinement {
                cheeks: [0.1, 0.2],
                ..chosen()
            },
            0.0,
        );
        let other = code(
            &FaceRefinement {
                texture: [0.5, 1.0, 0.2, 1.0, 0.3],
                eyes: [0.4, 0.0, 0.0, 0.0],
                ..chosen()
            },
            12.0,
        );
        assert_eq!(one.body, other.body);
        assert_eq!(one.library, other.library);
        assert_eq!(one.planes, [PlaneKind::FaceRegions, PlaneKind::FaceDetail]);
        assert_eq!(one.planes, other.planes);
        assert_eq!(one.params.len(), PARAMS);
        assert_eq!(other.params.len(), PARAMS);
        assert_ne!(one.params, other.params);
        assert_eq!(one.params[12], [0.1, 0.2, 0.0, 0.0]);
        assert_eq!(one.params[0], [1.0, 0.0, 0.0, 0.0]);
        // The internal skin model, limited to the face's region, over the whole of each range.
        assert_eq!(one.params[1], [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(one.params[2], [0.0, 1.0, 0.0, 1.0]);
        let bodies = |made: &EffectCode| -> Vec<&'static str> {
            made.neighbourhoods.iter().map(|(body, _)| *body).collect()
        };
        assert_eq!(bodies(&one), bodies(&other));
        assert_eq!(bodies(&one).len(), 2);
        assert_eq!(
            one.neighbourhoods[0].1,
            Filter::Gaussian { sigma: [2.0; 2] }
        );
        assert_eq!(
            one.neighbourhoods[1].1,
            Filter::Gaussian { sigma: [0.6; 2] }
        );
        assert_eq!(
            other.neighbourhoods[0].1,
            Filter::Gaussian { sigma: [10.0; 2] }
        );
        let Filter::Gaussian { sigma } = other.neighbourhoods[1].1 else {
            panic!("a Gaussian");
        };
        assert!((sigma[0] - 3.0).abs() < 1e-5, "{sigma:?}");
    }

    /// The body of the code in a function of its own, after the library and what the program of
    /// a grade gives it (its parameters, its sampler, its planes, its neighbourhoods, where the
    /// pixel lies), as one module of WGSL.
    fn harnessed() -> String {
        let body = BODY
            .replace("$U0", "face_test_regions")
            .replace("$U1", "face_test_detail")
            .replace("$S", "face_test_sampler")
            .replace("$N0", "face_test_smoothed")
            .replace("$N1", "face_test_fine")
            .replace("$P", "1u");
        format!(
            "@group(0) @binding(0) var<storage, read> face_test_params: array<vec4<f32>>;\n\
             @group(0) @binding(1) var face_test_sampler: sampler;\n\
             @group(0) @binding(2) var face_test_regions: texture_2d<f32>;\n\
             @group(0) @binding(3) var face_test_detail: texture_2d<f32>;\n\
             fn param(index: u32) -> vec4<f32> {{\n    return face_test_params[index];\n}}\n\
             {LIBRARY}\n\
             fn face_test(rgb_in: vec3<f32>, pos: vec2<f32>, face_test_smoothed: vec3<f32>, \
             face_test_fine: vec3<f32>) -> vec4<f32> {{\n\
             var rgb = rgb_in;\nvar effect_key = 1.0;\nvar effect_shown = false;\n{{\n{body}\n}}\n\
             return vec4<f32>(rgb * effect_key, select(0.0, 1.0, effect_shown));\n}}\n\
             @fragment\n\
             fn face_test_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {{\n\
             return face_test(vec3<f32>(0.5), at.xy / 16.0, vec3<f32>(0.4), vec3<f32>(0.45));\n}}\n"
        )
    }

    #[test]
    fn its_library_and_its_body_are_wgsl_that_a_card_takes() {
        let code = harnessed();
        let module = naga::front::wgsl::parse_str(&code)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&code)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{:?}", error.into_inner()));
    }

    /// Whether pixel (`x`, `y`) of the frames drawn is of the face: the middle eight of each row
    /// and column.
    fn inside(x: usize, y: usize) -> bool {
        (4..12).contains(&x) && (4..12).contains(&y)
    }

    /// The planes of the tests, of `SIDE × SIDE`: the face's region and the cheeks over the
    /// middle, nothing else.
    fn planes() -> (Arc<Plane>, Arc<Plane>) {
        let mut regions: Vec<u8> = Vec::new();
        let mut detail: Vec<u8> = Vec::new();
        for y in 0..SIDE as usize {
            for x in 0..SIDE as usize {
                let face = if inside(x, y) { 255 } else { 0 };
                regions.extend([face, 0, 128, 128]);
                detail.extend([128, face, 128, 128]);
            }
        }
        let plane = |id: u64, bytes: Vec<u8>| {
            Arc::new(Plane {
                id,
                width: SIDE,
                height: SIDE,
                format: PlaneFormat::Rgba8,
                bytes: bytes.into(),
            })
        };
        (plane(41, regions), plane(42, detail))
    }

    /// A grade of one corrector `f` with Face Refinement of `settings`, from the source to the
    /// output.
    fn graded(settings: FaceRefinement) -> Grade {
        let mut node = Node::corrector("f");
        if let NodeKind::Corrector(corrector) = &mut node.kind {
            corrector.effect = Some(NodeEffect::FaceRefinement(Box::new(settings)));
        }
        let mut grade = Grade {
            nodes: vec![node],
            links: vec![Link::rgb(SOURCE, "f"), Link::rgb("f", OUTPUT)],
        };
        grade.sort_links();
        assert!(grade.is_complete());
        grade
    }

    /// The frame of one layer of `SKIN` graded by `grade`, its node given `planes`: R, G, B and A
    /// of each pixel, a row after another.
    fn drawn(gpu: &Arc<Gpu>, grade: &Grade, planes: &(Arc<Plane>, Arc<Plane>)) -> Vec<f32> {
        let prepared = Prepared::new(grade, &GradeOptions::default(), &NoLuts);
        assert!(prepared.reads_planes());
        let given = |_: &str, kind: PlaneKind| match kind {
            PlaneKind::FaceRegions => Some(Arc::clone(&planes.0)),
            PlaneKind::FaceDetail => Some(Arc::clone(&planes.1)),
            _ => None,
        };
        let scene = Scene {
            width: SIDE,
            height: SIDE,
            layers: vec![SceneLayer {
                source: Source::Color([SKIN[0], SKIN[1], SKIN[2], 1.0]),
                transform: Transform::NONE,
                opacity: 1.0,
                color: LayerColor {
                    grade: Stage {
                        ops: prepared.ops_with(0.0, &given),
                    },
                    ..LayerColor::default()
                },
                crop: crate::Crop::NONE,
                composite: crate::Composite::Normal,
            }],
            ..Scene::default()
        };
        let mut compositor = Compositor::new(Arc::clone(gpu));
        let target = Target::preview(gpu, SIDE, SIDE).unwrap();
        compositor.render(&scene, &target).unwrap();
        target.read_floats().unwrap()
    }

    /// The colour of pixel (`x`, `y`) of `pixels`.
    fn colour_at(pixels: &[f32], x: usize, y: usize) -> [f32; 3] {
        let at = (y * SIDE as usize + x) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }

    /// The most that a channel of `shown` is from `wanted`.
    fn farthest(shown: [f32; 3], wanted: [f32; 3]) -> f32 {
        shown
            .iter()
            .zip(wanted)
            .map(|(shown, wanted)| (shown - wanted).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn the_code_changes_only_the_face_region() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let settings = FaceRefinement {
            color: [0.0, 0.0, 1.0, 0.5],
            cheeks: [0.0, 1.0],
            ..chosen()
        };
        let pixels = drawn(&gpu, &graded(settings), &planes());
        for y in 0..SIDE as usize {
            for x in 0..SIDE as usize {
                let shown = colour_at(&pixels, x, y);
                let change = farthest(shown, SKIN);
                if inside(x, y) {
                    assert!(change >= CHANGED, "({x}, {y}) of the face: {shown:?}");
                } else {
                    assert!(change <= CLOSE, "({x}, {y}) beyond the face: {shown:?}");
                }
            }
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn show_mask_shows_the_skin_that_it_works_on_in_place_of_the_picture() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let settings = FaceRefinement {
            skin: SkinIsolation {
                show_mask: true,
                ..SkinIsolation::default()
            },
            ..chosen()
        };
        let pixels = drawn(&gpu, &graded(settings), &planes());
        for y in 0..SIDE as usize {
            for x in 0..SIDE as usize {
                let shown = colour_at(&pixels, x, y);
                let wanted = if inside(x, y) { [1.0; 3] } else { [0.0; 3] };
                assert!(farthest(shown, wanted) <= CLOSE, "({x}, {y}): {shown:?}");
            }
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
