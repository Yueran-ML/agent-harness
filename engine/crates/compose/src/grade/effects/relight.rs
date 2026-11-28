//! The code of Relight (pp. 3542–3549; video spec §14.4): a light put into the scene, lit on the
//! surfaces that a model found in the clip's source, made the node's key so that its corrections
//! are done through it (p. 3544: Brightness "does not add brightness changes on its own but
//! amplifies the changes you make in the grading tools").
//!
//! It reads a plane of kind [`super::PlaneKind::Normals`] (`Rgba8`: each normal `n × 0.5 + 0.5`
//! in the axes of a surface map, x to the right, y up and z towards the viewer; its alpha 1 where
//! the picture is and 0 in its blanking) and, for a point source or a spotlight, one of kind
//! [`super::PlaneKind::Depth`] (1 near, 0 far), for how far each surface is from the light. The
//! server's `region::depth` makes both.
//!
//! # The light
//!
//! Surfaces lie in a space of widths of the picture: x across, y up, z towards the viewer, the
//! nearest at z = 0 and the farthest [`DEPTH_EXTENT`] behind it. At each pixel:
//!
//! - the way to the light `l`: of a directional light, from its Azimuth (about the vertical, 0
//!   from the camera's side, 90 from the right) and its Elevation (above the horizontal, 90 from
//!   straight above); of a point source and a spotlight, from the pixel's place to Light Source
//!   XYZ (across and down in shares of the picture, how far before it in shares of its width);
//! - Lambert's `n · l`, wrapped by Shadow Softness `s` (`(n · l + s) / (1 + s)`, so that light
//!   reaches into the shadows) and raised to `2^(1 − 2 × Diffuse Softness)` (a softness of a half
//!   is Lambert's own, less is harsher, more gentler), times Diffuse Brightness;
//! - Blinn-Phong's highlight `(n · h)^p × Glossiness`, `h` halfway between `l` and the viewer
//!   and `p` from 4 to 128 by Specularity;
//! - of a point source and a spotlight, dimmed by distance: `1 / (1 + 4 × Falloff × (r / R)²)`,
//!   `R` the distance of Reach (from 0.25 to 2 widths); of a spotlight, held to its cone of Beam
//!   Angle about the line to Spot Target XY (at the depth there), softened over its Edge
//!   Softness;
//! - times the light's Brightness, its Contrast about a half (`(x − 0.5) × contrast + 0.5`),
//!   held to 0..1 and times the plane's alpha: the node's `effect_key`.
//!
//! Relighting Map Preview shows the light in grey, and Output Surface Map the map of normals
//! itself; each in place of the node's picture (`effect_shown`). It casts no shadows (p. 3542:
//! "Shapes cannot be made to cast shadows").
//!
//! # What makes the shader
//!
//! The planes it reads are of its kind of light: a directional light, and the map shown, read the
//! normals alone; a point source and a spotlight the depth too. Its other settings are its
//! parameters ([`PARAMS`] of them), so that a slider moved compiles nothing.
//!
//! # Following the tracker
//!
//! Source and Spot Follows FX Tracker (`follows_tracker`) move Light Source XYZ and Spot Target
//! XY by the tracking of the node's first window at the frame ([`followed`]), as the window is
//! moved: [`code_tracked`] is given that tracking; [`code`], which the grade's compiler calls with
//! the node's effect alone, makes the light where it was placed by hand.

use columbina_model::grade::ai::{LightKind, Relight};
use columbina_model::grade::window::WindowTracking;

use super::{EffectCode, PlaneKind};

/// Its functions, named `relight_…`.
const LIBRARY: &str = include_str!("relight.wgsl");

/// What it adds to its node where it reads the normals alone: a directional light, or the map of
/// normals shown.
const FLAT: &str = "let relight_texel = textureSampleLevel($U0, $S, pos, 0.0);
let relight_size = vec2<f32>(textureDimensions($U0));
let relight_amount = relight_light(relight_texel, 1.0, 1.0, pos, relight_size, param($P + 0u), param($P + 1u), param($P + 2u), param($P + 3u), param($P + 4u), param($P + 5u));
effect_key = relight_amount;
if (param($P + 0u).z > 0.5) {
    rgb = relight_texel.rgb;
    effect_shown = true;
} else if (param($P + 0u).y > 0.5) {
    rgb = vec3<f32>(relight_amount);
    effect_shown = true;
}";

/// What it adds to its node where it reads the depth too: a point source or a spotlight.
const PLACED: &str = "let relight_texel = textureSampleLevel($U0, $S, pos, 0.0);
let relight_size = vec2<f32>(textureDimensions($U0));
let relight_depth = textureSampleLevel($U1, $S, pos, 0.0).r;
let relight_aim = textureSampleLevel($U1, $S, param($P + 2u).xy, 0.0).r;
let relight_amount = relight_light(relight_texel, relight_depth, relight_aim, pos, relight_size, param($P + 0u), param($P + 1u), param($P + 2u), param($P + 3u), param($P + 4u), param($P + 5u));
effect_key = relight_amount;
if (param($P + 0u).z > 0.5) {
    rgb = relight_texel.rgb;
    effect_shown = true;
} else if (param($P + 0u).y > 0.5) {
    rgb = vec3<f32>(relight_amount);
    effect_shown = true;
}";

/// How many parameters it has: the kind and the shows, the light, the spot, the diffuse term,
/// the shading and the surface.
pub const PARAMS: usize = 6;

/// How far the farthest surface lies behind the nearest, in widths of the picture (ours: a
/// depth of a model is relative, of no scale).
pub const DEPTH_EXTENT: f32 = 1.0;

/// The distance of Reach at 0 and at 1, in widths of the picture (ours: the manual gives none).
pub const REACH: (f64, f64) = (0.25, 2.0);

/// How steeply Distance Falloff at 1 dims a light at the distance of Reach (ours).
pub const FALLOFF: f64 = 4.0;

/// The power of the highlight at a Specularity of 0 and of 1 (ours).
pub const SHININESS: (f64, f64) = (4.0, 128.0);

/// What Relight with `settings` adds to its node at `frame`, its light placed by hand (see the
/// module for what follows the tracker).
#[must_use]
pub fn code(settings: &Relight, frame: f64) -> EffectCode {
    code_tracked(settings, frame, None)
}

/// What Relight with `settings` adds to its node at `frame`, its light's place and target moved
/// by `tracking`, the tracking of the node's first window, where it follows the tracker.
#[must_use]
pub fn code_tracked(
    settings: &Relight,
    frame: f64,
    tracking: Option<&WindowTracking>,
) -> EffectCode {
    let (body, planes) = if needs_depth(settings) {
        (PLACED, vec![PlaneKind::Normals, PlaneKind::Depth])
    } else {
        (FLAT, vec![PlaneKind::Normals])
    };
    EffectCode {
        body,
        library: LIBRARY,
        planes,
        params: params(settings, frame, tracking).to_vec(),
        neighbourhoods: Vec::new(),
    }
}

/// Whether the light of `settings` reads the depth of the picture: a point source or a
/// spotlight, lighting (not showing the map of normals).
#[must_use]
pub fn needs_depth(settings: &Relight) -> bool {
    !settings.output_surface_map && settings.light != LightKind::Directional
}

/// The way to a directional light of `azimuth` and `elevation` (degrees): unit, in the axes of
/// the module (x right, y up, z towards the viewer).
#[must_use]
pub fn direction(azimuth: f64, elevation: f64) -> [f64; 3] {
    let (azimuth, elevation) = (azimuth.to_radians(), elevation.to_radians());
    [
        elevation.cos() * azimuth.sin(),
        elevation.sin(),
        elevation.cos() * azimuth.cos(),
    ]
}

/// `point` (shares of the picture) where `tracking` puts it at `frame`: moved as a window placed
/// there by hand is moved by its track; as it is where there is no tracking or it moves nothing.
#[must_use]
pub fn followed(point: [f64; 2], tracking: Option<&WindowTracking>, frame: f64) -> [f64; 2] {
    let Some(m) = tracking.and_then(|tracking| tracking.picture_matrix(frame)) else {
        return point;
    };
    let [x, y] = point;
    let w = m[2][0] * x + m[2][1] * y + m[2][2];
    if !w.is_finite() || w.abs() < 1e-12 {
        return point;
    }
    let moved = [
        (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
        (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
    ];
    if moved.iter().all(|value| value.is_finite()) {
        moved
    } else {
        point
    }
}

/// The parameters of `settings` at `frame` (its place and target followed by `tracking` where
/// it follows the tracker), as the code reads them:
///
/// - `[kind, preview, output surface map, 0]`: the kind 0 directional, 1 point, 2 spot, each
///   flag 1 where it is on;
/// - the light: the way to a directional one `[x, y, z, 0]`, or the place of a point or a spot
///   `[across, down, before, 0]`;
/// - the spot: `[target across, target down, cosine of half the beam, cosine where its edge
///   begins to soften]`;
/// - the diffuse term: `[diffuse brightness, power of diffuse softness, 4 × falloff,
///   brightness]`;
/// - the shading: `[distance of reach, contrast, glossiness, power of specularity]`;
/// - the surface: `[shadow softness, depth's extent, 0, 0]`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "settings within their ranges made the floats of the card"
)]
#[must_use]
pub fn params(
    settings: &Relight,
    frame: f64,
    tracking: Option<&WindowTracking>,
) -> [[f32; 4]; PARAMS] {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let tracked = |point: [f64; 2]| {
        if settings.follows_tracker {
            followed(point, tracking, frame)
        } else {
            point
        }
    };
    let kind = match settings.light {
        LightKind::Directional => 0.0,
        LightKind::Point => 1.0,
        LightKind::Spot => 2.0,
    };
    let light = if settings.light == LightKind::Directional {
        let [x, y, z] = direction(settings.azimuth, settings.elevation);
        [x as f32, y as f32, z as f32, 0.0]
    } else {
        let [x, y] = tracked([settings.position[0], settings.position[1]]);
        [x as f32, y as f32, settings.position[2] as f32, 0.0]
    };
    let [target_x, target_y] = tracked(settings.target);
    let half_beam = (settings.beam_angle / 2.0).to_radians();
    let edge = half_beam * (1.0 - settings.edge_softness.clamp(0.0, 1.0));
    let reach = REACH.0 + (REACH.1 - REACH.0) * settings.reach;
    let shininess = SHININESS.0 + (SHININESS.1 - SHININESS.0) * settings.specularity;
    [
        [
            kind,
            flag(settings.preview),
            flag(settings.output_surface_map),
            0.0,
        ],
        light,
        [
            target_x as f32,
            target_y as f32,
            half_beam.cos() as f32,
            edge.cos() as f32,
        ],
        [
            settings.diffuse_brightness as f32,
            2.0_f64.powf(1.0 - 2.0 * settings.diffuse_softness) as f32,
            (FALLOFF * settings.falloff) as f32,
            settings.brightness as f32,
        ],
        [
            reach as f32,
            settings.contrast as f32,
            settings.glossiness as f32,
            shininess as f32,
        ],
        [settings.shadow_softness as f32, DEPTH_EXTENT, 0.0, 0.0],
    ]
}

/// What a pixel of Relight is lit from: its texel of the plane of normals (0..1, its alpha
/// where the picture is), its depth and the depth at the spot's target (1 near, 0 far; any of a
/// directional light), where it lies (shares of the picture) and the size of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lit {
    pub texel: [f32; 4],
    pub depth: f32,
    pub aim: f32,
    pub at: [f32; 2],
    pub size: [f32; 2],
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scaled(a: [f32; 3], by: f32) -> [f32; 3] {
    [a[0] * by, a[1] * by, a[2] * by]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// `relight_normal` of the card.
fn normal_of(texel: [f32; 4]) -> [f32; 3] {
    let n = [
        texel[0] * 2.0 - 1.0,
        texel[1] * 2.0 - 1.0,
        texel[2] * 2.0 - 1.0,
    ];
    let size = length(n);
    if size < 1e-4 {
        return [0.0, 0.0, 1.0];
    }
    scaled(n, 1.0 / size)
}

/// `relight_place` of the card.
fn place_of(at: [f32; 2], depth: f32, aspect: f32, extent: f32) -> [f32; 3] {
    [at[0], -at[1] * aspect, (depth - 1.0) * extent]
}

/// `relight_power` of the card.
fn power(x: f32, e: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    x.powf(e)
}

/// The light at a pixel by the parameters of the code ([`params`]), as `relight_light` makes it
/// on the card (see the module): what the node keys by and Relighting Map Preview shows.
#[must_use]
pub fn light(params: &[[f32; 4]; PARAMS], pixel: &Lit) -> f32 {
    let [kind, light, spot, diffuse, shading, surface] = *params;
    let n = normal_of(pixel.texel);
    let aspect = pixel.size[1] / pixel.size[0].max(1.0);
    let mut towards = [light[0], light[1], light[2]];
    let mut reached = 1.0;
    if kind[0] > 0.5 {
        let place = place_of(pixel.at, pixel.depth, aspect, surface[1]);
        let source = [light[0], -light[1] * aspect, light[2]];
        let path = minus(source, place);
        let apart = length(path).max(1e-4);
        towards = scaled(path, 1.0 / apart);
        let far = apart / shading[0].max(1e-4);
        reached = 1.0 / (1.0 + diffuse[2] * far * far);
        if kind[0] > 1.5 {
            let aimed = place_of([spot[0], spot[1]], pixel.aim, aspect, surface[1]);
            let beam = minus(aimed, source);
            let axis = scaled(beam, 1.0 / length(beam).max(1e-4));
            let along = dot(scaled(towards, -1.0), axis);
            let edge = ((along - spot[2]) / (spot[3] - spot[2]).max(1e-4)).clamp(0.0, 1.0);
            reached *= edge * edge * (3.0 - 2.0 * edge);
        }
    }
    let facing = dot(n, towards);
    let wrapped = ((facing + surface[0]) / (1.0 + surface[0])).clamp(0.0, 1.0);
    let lambert = power(wrapped, diffuse[1]) * diffuse[0];
    let halfway = add(towards, [0.0, 0.0, 1.0]);
    let halfway_size = length(halfway);
    let glint = if facing > 0.0 && halfway_size > 1e-4 {
        power(dot(n, scaled(halfway, 1.0 / halfway_size)), shading[3]) * shading[2]
    } else {
        0.0
    };
    let lit = (lambert + glint) * reached * diffuse[3];
    let shaped = (lit - 0.5) * shading[1] + 0.5;
    shaped.clamp(0.0, 1.0) * pixel.texel[3]
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "parameters of the card compared to the bit, and places of pixels made shares"
)]
mod tests {
    //! Bounds of these tests (guesses until they are run):
    //!
    //! | what | bound |
    //! |---|---|
    //! | a channel drawn on the card against [`light`], as half floats | 2e-3 |
    //! | the processor against what the formulas give by hand | 1e-5 |

    use std::sync::Arc;

    use columbina_model::grade::ai::NodeEffect;
    use columbina_model::grade::window::tracking::{Motion, TrackData};
    use columbina_model::grade::{Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};

    use super::*;
    use crate::color::{program, with_program};
    use crate::grade::{GradeOptions, NoLuts, Prepared};
    use crate::plane::{Plane, PlaneFormat};
    use crate::{
        card_for_tests, Composite, Compositor, Crop, Gpu, LayerColor, Scene, SceneLayer, Source,
        Stage, Target, Transform,
    };

    /// How far a channel drawn may be from what the processor computes (see the table above).
    const DRAWN: f32 = 2e-3;

    /// How far the processor may be from the formulas worked by hand.
    const EXACT: f32 = 1e-5;

    /// The side of the frames drawn, in pixels.
    const SIDE: u32 = 8;

    /// A texel of a surface that faces the viewer, where the picture is.
    const FACING: [f32; 4] = [0.5, 0.5, 1.0, 1.0];

    #[track_caller]
    fn assert_close(got: f32, wanted: f32, most: f32) {
        assert!((got - wanted).abs() <= most, "{got} is not {wanted}");
    }

    /// A directional light of `azimuth` and `elevation`, shown, of the other settings at first.
    fn directional(azimuth: f64, elevation: f64) -> Relight {
        Relight {
            azimuth,
            elevation,
            ..Relight::default()
        }
    }

    /// The pixel at `at` of a picture of 16 × 9 whose normal and depth are as given.
    fn pixel(texel: [f32; 4], depth: f32, at: [f32; 2]) -> Lit {
        Lit {
            texel,
            depth,
            aim: depth,
            at,
            size: [16.0, 9.0],
        }
    }

    /// The grade of one corrector `n1` whose effect is Relight of `settings`.
    fn relit(settings: &Relight) -> Grade {
        let mut node = Node::corrector("n1");
        if let NodeKind::Corrector(corrector) = &mut node.kind {
            corrector.effect = Some(NodeEffect::Relight(Box::new(settings.clone())));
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

    /// A plane of `SIDE` × `SIDE` of one texel of 8 bits, of kind `format`.
    fn plane_of(id: u64, format: PlaneFormat, texel: &[u8]) -> Arc<Plane> {
        let bytes: Vec<u8> = (0..SIDE * SIDE)
            .flat_map(|_| texel.iter().copied())
            .collect();
        Arc::new(Plane {
            id,
            width: SIDE,
            height: SIDE,
            format,
            bytes: bytes.into(),
        })
    }

    /// The texel of 8 bits of a surface that faces the viewer, and what the card reads of it.
    fn facing_texel() -> ([u8; 4], [f32; 4]) {
        let bytes = [128, 128, 255, 255];
        (bytes, bytes.map(|byte| f32::from(byte) / 255.0))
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

    /// The stage of `grade` at frame 0, its node `n1` given `normals` and `depth` by their kinds.
    fn stage_of(grade: &Grade, normals: &Arc<Plane>, depth: &Arc<Plane>) -> Stage {
        let prepared = Prepared::new(grade, &GradeOptions::default(), &NoLuts);
        Stage {
            ops: prepared.ops_with(0.0, &|node, kind| {
                if node != "n1" {
                    return None;
                }
                match kind {
                    PlaneKind::Normals => Some(Arc::clone(normals)),
                    PlaneKind::Depth => Some(Arc::clone(depth)),
                    _ => None,
                }
            }),
        }
    }

    /// The frame of one grey layer graded by `stage`: R, G, B and A of each pixel.
    fn drawn(gpu: &Arc<Gpu>, compositor: &mut Compositor, stage: Stage) -> Vec<f32> {
        let scene = Scene {
            width: SIDE,
            height: SIDE,
            layers: vec![SceneLayer {
                source: Source::Color([0.4, 0.4, 0.4, 1.0]),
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

    #[test]
    fn a_directional_light_reads_the_normals_alone_and_a_point_or_a_spot_the_depth_too() {
        let flat = code(&Relight::default(), 0.0);
        assert_eq!(flat.planes, [PlaneKind::Normals]);
        assert!(!flat.body.contains("$U1"));
        for light in [LightKind::Point, LightKind::Spot] {
            let placed = code(
                &Relight {
                    light,
                    ..Relight::default()
                },
                0.0,
            );
            assert_eq!(placed.planes, [PlaneKind::Normals, PlaneKind::Depth]);
            assert!(placed.body.contains("$U1"));
            assert_eq!(placed.params.len(), PARAMS);
            // The map of normals shown reads them alone, whatever the light.
            let shown = code(
                &Relight {
                    light,
                    output_surface_map: true,
                    ..Relight::default()
                },
                0.0,
            );
            assert_eq!(shown.planes, [PlaneKind::Normals]);
        }
        assert!(!LIBRARY.contains('$'));
        assert_eq!(flat.neighbourhoods.len(), 0);
    }

    #[test]
    fn the_way_to_a_directional_light_is_of_its_azimuth_about_the_vertical_and_its_elevation() {
        let near = |got: [f64; 3], wanted: [f64; 3]| {
            got.iter()
                .zip(wanted)
                .all(|(got, wanted)| (got - wanted).abs() < 1e-12)
        };
        assert!(near(direction(0.0, 0.0), [0.0, 0.0, 1.0]));
        assert!(near(direction(90.0, 0.0), [1.0, 0.0, 0.0]));
        assert!(near(direction(-90.0, 0.0), [-1.0, 0.0, 0.0]));
        assert!(near(direction(0.0, 90.0), [0.0, 1.0, 0.0]));
        assert!(near(direction(180.0, 0.0), [0.0, 0.0, -1.0]));
        let made = params(&directional(0.0, 90.0), 0.0, None);
        assert_eq!(made[0], [0.0, 1.0, 0.0, 0.0]);
        assert_close(made[1][1], 1.0, EXACT);
    }

    #[test]
    fn a_flat_surface_lit_by_a_directional_light_is_as_bright_as_the_cosine_of_its_angle() {
        for (azimuth, elevation) in [
            (0.0_f64, 0.0_f64),
            (0.0, 30.0),
            (40.0, 20.0),
            (-75.0, -10.0),
        ] {
            let made = params(&directional(azimuth, elevation), 0.0, None);
            let wanted = (elevation.to_radians().cos() * azimuth.to_radians().cos()) as f32;
            for at in [[0.1, 0.2], [0.5, 0.5], [0.9, 0.8]] {
                assert_close(
                    light(&made, &pixel(FACING, 0.5, at)),
                    wanted.max(0.0),
                    EXACT,
                );
            }
        }
        // From behind, nothing; Shadow Softness lets a light from the side reach half way.
        let behind = params(&directional(180.0, 0.0), 0.0, None);
        assert_close(light(&behind, &pixel(FACING, 0.5, [0.5, 0.5])), 0.0, EXACT);
        let side = params(
            &Relight {
                shadow_softness: 1.0,
                ..directional(90.0, 0.0)
            },
            0.0,
            None,
        );
        assert_close(light(&side, &pixel(FACING, 0.5, [0.5, 0.5])), 0.5, EXACT);
        // In the blanking, where the plane's alpha is 0, no light.
        let front = params(&directional(0.0, 0.0), 0.0, None);
        assert_close(
            light(&front, &pixel([0.5, 0.5, 1.0, 0.0], 0.5, [0.5, 0.5])),
            0.0,
            EXACT,
        );
    }

    #[test]
    fn brightness_contrast_and_diffuse_softness_shape_the_light() {
        let lit = |settings: Relight| {
            light(
                &params(&settings, 0.0, None),
                &pixel(FACING, 0.5, [0.5, 0.5]),
            )
        };
        let base = directional(0.0, 60.0);
        assert_close(lit(base.clone()), 0.5, EXACT);
        // Brightness amplifies, and the light is held to 1.
        assert_close(
            lit(Relight {
                brightness: 1.5,
                ..base.clone()
            }),
            0.75,
            EXACT,
        );
        assert_close(
            lit(Relight {
                brightness: 4.0,
                ..base.clone()
            }),
            1.0,
            EXACT,
        );
        // No softness squares the cosine, the most takes its root.
        assert_close(
            lit(Relight {
                diffuse_softness: 0.0,
                ..base.clone()
            }),
            0.25,
            EXACT,
        );
        assert_close(
            lit(Relight {
                diffuse_softness: 1.0,
                ..base.clone()
            }),
            0.5_f32.sqrt(),
            EXACT,
        );
        // Contrast about a half: none makes every light a half.
        assert_close(
            lit(Relight {
                contrast: 0.0,
                brightness: 2.0,
                ..base
            }),
            0.5,
            EXACT,
        );
        // Glossiness adds a highlight where the light is mirrored to the viewer.
        let glossy = Relight {
            glossiness: 0.5,
            brightness: 0.5,
            ..directional(0.0, 0.0)
        };
        assert_close(lit(glossy), 0.75, EXACT);
    }

    #[test]
    fn a_point_source_dims_with_distance_and_a_spotlight_lights_within_its_cone() {
        let point = Relight {
            light: LightKind::Point,
            position: [0.5, 0.5, 0.25],
            ..Relight::default()
        };
        let made = params(&point, 0.0, None);
        let under = light(&made, &pixel(FACING, 1.0, [0.5, 0.5]));
        let aside = light(&made, &pixel(FACING, 1.0, [0.95, 0.5]));
        let behind = light(&made, &pixel(FACING, 0.0, [0.5, 0.5]));
        assert!(under > aside, "{under} is not above {aside}");
        assert!(under > behind, "{under} is not above {behind}");
        // Straight under the light, it faces it: only the distance dims it.
        let reach = (REACH.0 + (REACH.1 - REACH.0) * point.reach) as f32;
        let far = 0.25 / reach;
        let wanted = 1.0 / (1.0 + (FALLOFF * point.falloff) as f32 * far * far);
        assert_close(under, wanted, EXACT);
        // A spot aimed at the middle lights the middle, and not a corner beyond its cone.
        let spot = Relight {
            light: LightKind::Spot,
            position: [0.5, 0.5, 0.5],
            target: [0.5, 0.5],
            beam_angle: 30.0,
            edge_softness: 0.0,
            ..Relight::default()
        };
        let made = params(&spot, 0.0, None);
        assert!(light(&made, &pixel(FACING, 1.0, [0.5, 0.5])) > 0.5);
        assert_close(light(&made, &pixel(FACING, 1.0, [0.05, 0.05])), 0.0, EXACT);
    }

    #[test]
    fn a_light_that_follows_the_tracker_moves_with_the_node_s_first_window() {
        // A window tracked on frames of 100 × 100: still at frame 0, 10 pixels to the right at 10.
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
        let moved = followed([0.5, 0.25], Some(&tracking), 10.0);
        assert!((moved[0] - 0.6).abs() < 1e-9 && (moved[1] - 0.25).abs() < 1e-9);
        let half = followed([0.5, 0.25], Some(&tracking), 5.0);
        assert!((half[0] - 0.55).abs() < 1e-9);
        assert_eq!(followed([0.5, 0.25], None, 10.0), [0.5, 0.25]);
        let spot = Relight {
            light: LightKind::Spot,
            position: [0.5, 0.25, 0.5],
            target: [0.25, 0.75],
            follows_tracker: true,
            ..Relight::default()
        };
        let made = params(&spot, 10.0, Some(&tracking));
        assert_close(made[1][0], 0.6, EXACT);
        assert_close(made[2][0], 0.35, EXACT);
        // Not following, it stays where it was placed.
        let still = params(
            &Relight {
                follows_tracker: false,
                ..spot.clone()
            },
            10.0,
            Some(&tracking),
        );
        assert_close(still[1][0], 0.5, EXACT);
        // `code` is given no tracking: the light is where it was placed.
        assert_eq!(code(&spot, 10.0).params, params(&spot, 10.0, None).to_vec());
    }

    #[test]
    fn the_grade_of_each_light_is_valid_in_every_shader_that_takes_a_program_of_colour() {
        let (texel, _) = facing_texel();
        let normals = plane_of(51, PlaneFormat::Rgba8, &texel);
        let depth = plane_of(52, PlaneFormat::R8, &[200]);
        for settings in [
            Relight::default(),
            Relight {
                light: LightKind::Point,
                ..Relight::default()
            },
            Relight {
                light: LightKind::Spot,
                preview: false,
                ..Relight::default()
            },
            Relight {
                output_surface_map: true,
                ..Relight::default()
            },
        ] {
            let stage = stage_of(&relit(&settings), &normals, &depth);
            let (made, _) = program(&[&stage]).expect("a program");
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
    fn drawn_on_the_card_a_flat_surface_lit_from_a_direction_is_the_processor_s_light() {
        let Some(gpu) = card_for_tests() else { return };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let (bytes, texel) = facing_texel();
        let normals = plane_of(53, PlaneFormat::Rgba8, &bytes);
        let depth = plane_of(54, PlaneFormat::R8, &[255]);
        for (azimuth, elevation) in [(0.0, 30.0), (60.0, 10.0)] {
            let settings = directional(azimuth, elevation);
            let made = params(&settings, 0.0, None);
            let pixels = drawn(
                &gpu,
                &mut compositor,
                stage_of(&relit(&settings), &normals, &depth),
            );
            for x in 0..SIDE as usize {
                let at = [(x as f32 + 0.5) / SIDE as f32, 0.5 / SIDE as f32];
                let wanted = light(&made, &pixel(texel, 1.0, at));
                for channel in &pixels[x * 4..x * 4 + 3] {
                    assert_close(*channel, wanted, DRAWN);
                }
            }
        }
        // Output Surface Map: the map of normals itself.
        let shown = Relight {
            output_surface_map: true,
            ..Relight::default()
        };
        let pixels = drawn(
            &gpu,
            &mut compositor,
            stage_of(&relit(&shown), &normals, &depth),
        );
        for (channel, wanted) in pixels[..3].iter().zip(texel) {
            assert_close(*channel, wanted, DRAWN);
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
