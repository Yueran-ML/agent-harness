//! The passes of the nodes of models of a composition (video spec §14.5): a Magic Mask, a Depth
//! Map, a Relight and an Object Removal, each drawn from a plane of the clip's source
//! ([`crate::plane`]) by one pass of `fusion_ai.wgsl`, which the mathematics told here holds.
//!
//! # Where a plane lies
//!
//! A plane is made of the upright picture of the clip's source at the source frame that the layer
//! shows, and the engine gives it with the composition ([`crate::Fusion::planes`]) by the id of its
//! node: the planes that a node reads are those of [`planes_of`], the depth of a Relight by
//! [`depth_key`]. It lies over the whole picture of the composition, as the source's picture does:
//! the pixel (x, y) of a picture of w × h pixels reads it at ((x + ½) / w, (y + ½) / h) of its width
//! and its height, between its four texels about that place, those beyond its edges being those at
//! its edges, as [`crate::neighbourhood::sample`] reads a texture. So a node fed by the `MediaIn`,
//! directly or through nodes that do not move the picture, sees its plane over its picture, and one
//! after a Transform or a Merge that moves the picture sees it where the source's picture was.
//!
//! # Without a plane
//!
//! A node whose plane is not given (one not made yet, which makes the frame provisional, or none
//! there, as at a frame that a track did not reach) hands on the picture of its input, as one that
//! is passed through does, and is no pass: a composition whose nodes of models have no planes is
//! drawn by the passes that it would be drawn by without them, to the bit, and one whose only such
//! node feeds the `MediaOut` from the `MediaIn` is drawn as the clip without a composition is. A
//! Relight whose Normals input is linked lights the map that comes in, and needs no plane of its
//! own. A node of no picture is no picture.
//!
//! # The passes
//!
//! Each reads its picture premultiplied, as the pictures of a composition are, and is limited by its
//! effect mask as every node is: `input + (own − input) · mask`, the picture as it came in where the
//! mask is 0 and what the node makes where it is 1, both to the bit.
//!
//! - **Magic Mask** (pp. 2459–2463): its matte is its plane (`R8`) at the pixel, through the Matte
//!   tab: raised to 1 over its Gamma; through its Threshold, below the low transparent and above the
//!   high solid (as it is from 0 to 1; with the two alike, solid above them); with Restore Fringe the
//!   greater of that and the matte before the threshold, which gives back the soft edge that the
//!   threshold took; inverted by Invert Matte; and then made solid where its solid matte is and
//!   transparent where its garbage matte is, as a Delta Keyer takes them ([`crate::keyer::met`]).
//!   The alpha of the picture is multiplied by it, and its colour too with Post-Multiply Image
//!   (without, the colour is kept as it came, no longer premultiplied, as Fusion's is). Its
//!   Erode/Dilate and its Blur, which read the pixels about each one, are done to the matte before,
//!   on the processor, by the filters of the neighbourhoods ([`refined_matte`]): the engine gives
//!   the plane so, by an id of its own ([`matte_id`]).
//! - **Depth Map** (pp. 2449–2451): its depth is its plane (`R16Float`, 1 near and 0 far) at the
//!   pixel, through its levels, `(d − far) / (near − far)` within 0 and 1 raised to 1 over its Gamma;
//!   with Isolate Specific Depth 1 within the Tolerance of the Target Depth and down to 0 over the
//!   Softness beyond it, by a smooth step; inverted by Invert. With Depth Map Preview the node shows
//!   that, grey and opaque; without, its picture is multiplied by it, its alpha and its colour.
//! - **Relight** (pp. 2484–2488): the light on the surfaces of its plane (`Rgba8`: a normal `n` as
//!   `n × ½ + ½`, x to the right, y up and z towards the viewer, its alpha where there are
//!   surfaces), or of the map that comes into its Normals input (its colour not premultiplied, its
//!   alpha where there are surfaces). In widths of the picture, x right, y up and z towards the
//!   viewer, a surface lies on the picture where its depth is 1 and [`DEPTH_SPAN`] behind it where
//!   it is 0 (on the picture where the node has no depth). A directional light comes from its
//!   Azimuth (0 from the top of the picture, its right as it grows) and its Elevation (90 straight
//!   from the viewer); a point source and a spotlight are at their Light Source XYZ (x and y shares
//!   of the picture, y down, and z in widths before it), and fall off with the square of their
//!   distance by the Distance Falloff over the square of a range that the Reach gives; a spotlight
//!   lights its cone, half its Beam Angle about its axis towards the Spot Target on the picture,
//!   softened inwards over its Edge Softness by a smooth step. The light is Lambert's, wrapped round
//!   into shadow by the Shadow Softness and raised to a power that its Diffuse Softness lowers,
//!   times the Brightness of its diffuse reflection; and Blinn and Phong's of the viewer straight
//!   before the picture, of a power from 4 to 128 by its Specularity, times its Glossiness; both
//!   times its Brightness, within 0 and 1 and raised to its Contrast. With Relighting Map Preview
//!   the node shows the light, grey and opaque; with Output Surface Map, the map of its surfaces,
//!   opaque, and no light; and else its picture multiplied by the light, as Resolve puts its light in
//!   the alpha for the nodes after it. Source Follows FX Tracker has no tracker to follow in a
//!   composition, and does nothing there.
//! - **Object Removal** (pp. 2229–2232): its fill is its plane (`Rgba16Float`: the colour of the
//!   patch, not premultiplied, in the working space of the composition, and its alpha where the
//!   hole is, grey where nothing could be found), laid over its picture where its alpha is; with
//!   Show Mask Overlay the hole is tinted red instead, half way.

use std::collections::BTreeMap;
use std::sync::Arc;

use clavilux_model::fusion::{FusedKind, FusionMagicMask, MatteFilter};
use clavilux_model::grade::ai::{DepthMap, LightKind, ObjectRemoval, Relight};

use crate::color::Filter;
use crate::fusion::{Pass, Reads, PARAMS};
use crate::grade::effects::PlaneKind;
use crate::keyer;
use crate::neighbourhood::{self, Image};
use crate::plane::{Plane, PlaneFormat};

/// The shader of the passes of the nodes of models.
const SHADER: &str = include_str!("fusion_ai.wgsl");

/// What the uniform of `fusion_ai.wgsl` has as what the pass draws (`kind.x`): a Magic Mask.
const MAGIC_MASK: f32 = 0.0;

/// The same of a Depth Map.
const DEPTH_MAP: f32 = 1.0;

/// The same of a Relight.
const RELIGHT: f32 = 2.0;

/// The same of an Object Removal.
const OBJECT_REMOVAL: f32 = 3.0;

/// The place in the uniform of what the pass draws (`kind.x`).
const KIND_AT: usize = 0;

/// The place in the uniform of what the pass reads and shows (`kind.y`), a sum of the flags below.
const FLAGS_AT: usize = 1;

/// The pass reads a second picture: of a Magic Mask its garbage matte, of a Relight its Normals
/// input.
const READS_SECOND: u16 = 1;

/// It reads a third picture: of a Magic Mask its solid matte.
const READS_THIRD: u16 = 2;

/// It reads an effect mask.
const READS_MASK: u16 = 4;

/// It reads a second plane: of a Relight, the depth that its light falls off by.
const READS_DEPTH: u16 = 8;

/// Of a Magic Mask, Post-Multiply Image.
const POST_MULTIPLY: u16 = 16;

/// Of a Magic Mask Invert Matte, of a Depth Map Invert.
const INVERTED: u16 = 32;

/// Of a Depth Map Depth Map Preview, of a Relight Relighting Map Preview, of an Object Removal
/// Show Mask Overlay: the node shows its map.
const SHOWS_MAP: u16 = 64;

/// Of a Magic Mask Restore Fringe, of a Relight Output Surface Map.
const SECOND_VIEW: u16 = 128;

/// Of a Depth Map, Isolate Specific Depth.
const ISOLATED: u16 = 256;

/// What the key of a Relight's depth plane has after the id of its node.
const DEPTH_KEY: &str = ".depth";

/// How far behind the picture the farthest point of a depth map lies, in widths of the picture,
/// for the distance of a point source or a spotlight of a Relight (ours: the depth of a model is
/// relative, and the manual gives none).
pub(crate) const DEPTH_SPAN: f32 = 1.0;

/// The most a Magic Mask's Blur and Erode/Dilate are, either way (p. 2463), in pixels of a picture
/// 1080 high.
const MOST_MATTE_LENGTH: f64 = 100.0;

/// The key in [`crate::Fusion::planes`] of the depth plane of the Relight `node`: its id and
/// `.depth`, which no id of a node of a composition has (an id has no dot in it).
#[must_use]
pub fn depth_key(node: &str) -> String {
    format!("{node}{DEPTH_KEY}")
}

/// The planes that a node of models of `kind`, of the id `node`, reads at a frame, each with the
/// key that it is given by in [`crate::Fusion::planes`]: a Magic Mask its matte, a Depth Map its
/// depth, a Relight its normals (none where its Normals input is linked) and, of a point source or
/// a spotlight, the depth that its light falls off by, and an Object Removal its fill. None of
/// another kind.
#[must_use]
pub fn planes_of(kind: &FusedKind, node: &str) -> Vec<(PlaneKind, String)> {
    match kind {
        FusedKind::MagicMask { .. } => vec![(PlaneKind::Mask, node.to_owned())],
        FusedKind::DepthMap { .. } => vec![(PlaneKind::Depth, node.to_owned())],
        FusedKind::Relight {
            normals, settings, ..
        } => {
            let mut planes = Vec::new();
            if normals.is_none() {
                planes.push((PlaneKind::Normals, node.to_owned()));
            }
            if settings.light != LightKind::Directional {
                planes.push((PlaneKind::Depth, depth_key(node)));
            }
            planes
        }
        FusedKind::ObjectRemoval { .. } => vec![(PlaneKind::Fill, node.to_owned())],
        _ => Vec::new(),
    }
}

/// A pass of a node of models: what one texture is drawn with by `fusion_ai.wgsl`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AiPass {
    /// The picture that the node is given: never nothing.
    pub input: Reads,
    /// Of a Magic Mask, the picture whose alpha is its garbage matte; of a Relight, the map of
    /// surfaces that comes into its Normals input. Nothing where there is none.
    pub second: Reads,
    /// Of a Magic Mask, the picture whose alpha is its solid matte; nothing of the others.
    pub third: Reads,
    /// The picture whose alpha is the effect mask of the node; nothing where it has none.
    pub mask: Reads,
    /// The keys in [`crate::Fusion::planes`] of the planes that it reads: the node's own (none of a
    /// Relight that reads its Normals input), and of a Relight the depth that its light falls off
    /// by, where it has one.
    pub planes: [Option<String>; 2],
    /// The uniform of `fusion_ai.wgsl`.
    pub uniform: [f32; PARAMS],
}

impl AiPass {
    /// The pictures that the pass reads, as [`Pass`] counts them.
    pub(crate) fn reads(&self) -> [Reads; 4] {
        [self.input, self.second, self.third, self.mask]
    }

    /// The pass, each picture that it reads made what `renumbered` makes of it.
    pub(crate) fn with_reads(self, renumbered: impl Fn(Reads) -> Reads) -> AiPass {
        AiPass {
            input: renumbered(self.input),
            second: renumbered(self.second),
            third: renumbered(self.third),
            mask: renumbered(self.mask),
            ..self
        }
    }
}

/// The picture of the node of models `node`, of the id `id`, `read` giving the picture that an
/// input of it reads, `planes` the planes of the composition at the frame and `nominal` the size
/// of its pictures: none where its picture gives none; its picture as it came where it has no
/// plane (see Without a plane of the [module](self)); and else a pass, among `passes`. Of a node of
/// another kind, the picture of its first input.
pub(crate) fn planned(
    id: &str,
    node: &FusedKind,
    read: impl Fn(Option<usize>) -> Reads,
    planes: &BTreeMap<String, Arc<Plane>>,
    nominal: (u32, u32),
    passes: &mut Vec<Pass>,
) -> Reads {
    let input = read(node.first_input());
    if input == Reads::Nothing {
        return Reads::Nothing;
    }
    let mask = read(node.mask());
    let limited = mask != Reads::Nothing;
    // A plane is taken where it is given whole.
    let given = |key: String| {
        planes
            .get(&key)
            .is_some_and(|plane| plane.is_whole())
            .then_some(key)
    };
    let pass = match node {
        FusedKind::MagicMask {
            garbage_matte,
            solid_matte,
            settings,
            ..
        } => given(id.to_owned()).map(|own| {
            let (second, third) = (read(*garbage_matte), read(*solid_matte));
            let reads = [second != Reads::Nothing, third != Reads::Nothing, limited];
            AiPass {
                input,
                second,
                third,
                mask,
                planes: [Some(own), None],
                uniform: magic_uniform(settings, reads),
            }
        }),
        FusedKind::DepthMap { settings, .. } => given(id.to_owned()).map(|own| AiPass {
            input,
            second: Reads::Nothing,
            third: Reads::Nothing,
            mask,
            planes: [Some(own), None],
            uniform: depth_uniform(settings, limited),
        }),
        FusedKind::Relight {
            normals, settings, ..
        } => {
            let map = read(*normals);
            let own = if map == Reads::Nothing {
                given(id.to_owned())
            } else {
                None
            };
            let lit = map != Reads::Nothing || own.is_some();
            let depth = if settings.light == LightKind::Directional {
                None
            } else {
                given(depth_key(id))
            };
            lit.then(|| {
                let reads = [map != Reads::Nothing, depth.is_some(), limited];
                AiPass {
                    input,
                    second: map,
                    third: Reads::Nothing,
                    mask,
                    uniform: relight_uniform(settings, nominal, reads),
                    planes: [own, depth],
                }
            })
        }
        FusedKind::ObjectRemoval { settings, .. } => given(id.to_owned()).map(|own| AiPass {
            input,
            second: Reads::Nothing,
            third: Reads::Nothing,
            mask,
            planes: [Some(own), None],
            uniform: removal_uniform(settings, limited),
        }),
        _ => None,
    };
    let Some(pass) = pass else {
        return input;
    };
    passes.push(Pass::Ai(Box::new(pass)));
    Reads::Pass(passes.len() - 1)
}

/// The sum of the flags of `set` that are on, as the uniform has it.
fn flags(set: &[(bool, u16)]) -> f32 {
    f32::from(
        set.iter()
            .filter(|(on, _)| *on)
            .map(|(_, flag)| *flag)
            .sum::<u16>(),
    )
}

/// A share as the card takes it: within 0 and 1, and 0 where it is no number.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a share from 0 to 1, as the card takes it"
)]
fn unit(value: f64) -> f32 {
    if value > 0.0 {
        value.min(1.0) as f32
    } else {
        0.0
    }
}

/// What a value is raised to by a Gamma of `gamma`: 1 over it; 1 where it is not above 0, or is no
/// number.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a power of a tenth to ten, as the card takes it"
)]
fn power_of(gamma: f64) -> f32 {
    if gamma > 0.0 && gamma.is_finite() {
        (1.0 / gamma) as f32
    } else {
        1.0
    }
}

/// The uniform of the pass of a Magic Mask of `settings`; `reads` says whether it has a garbage
/// matte, a solid matte and an effect mask.
fn magic_uniform(settings: &FusionMagicMask, reads: [bool; 3]) -> [f32; PARAMS] {
    let [garbage, solid, limited] = reads;
    let mut uniform = [0.0; PARAMS];
    uniform[KIND_AT] = MAGIC_MASK;
    uniform[FLAGS_AT] = flags(&[
        (garbage, READS_SECOND),
        (solid, READS_THIRD),
        (limited, READS_MASK),
        (settings.post_multiply, POST_MULTIPLY),
        (settings.invert_matte, INVERTED),
        (settings.restore_fringe, SECOND_VIEW),
    ]);
    uniform[2] = power_of(settings.gamma);
    let [low, high] = settings.threshold.map(unit);
    uniform[3] = low;
    uniform[4] = high;
    uniform
}

/// The uniform of the pass of a Depth Map of `settings`; `limited` says whether it has an effect
/// mask.
fn depth_uniform(settings: &DepthMap, limited: bool) -> [f32; PARAMS] {
    let mut uniform = [0.0; PARAMS];
    uniform[KIND_AT] = DEPTH_MAP;
    uniform[FLAGS_AT] = flags(&[
        (limited, READS_MASK),
        (settings.invert, INVERTED),
        (settings.preview, SHOWS_MAP),
        (settings.isolate.is_some(), ISOLATED),
    ]);
    uniform[2] = unit(settings.far);
    uniform[3] = unit(settings.near);
    uniform[4] = power_of(settings.gamma);
    if let Some(isolate) = &settings.isolate {
        uniform[5] = unit(isolate.target);
        uniform[6] = unit(isolate.tolerance);
        uniform[7] = unit(isolate.softness);
    }
    uniform
}

/// The uniform of the pass of a Relight of `settings`, its pictures of `nominal` pixels; `reads`
/// says whether it reads its Normals input, a depth, and an effect mask.
#[allow(
    clippy::cast_possible_truncation,
    reason = "settings and places of a light, as the card takes them"
)]
fn relight_uniform(settings: &Relight, nominal: (u32, u32), reads: [bool; 3]) -> [f32; PARAMS] {
    let [map, depth, limited] = reads;
    let aspect = f64::from(nominal.1) / f64::from(nominal.0.max(1));
    let mut uniform = [0.0; PARAMS];
    uniform[KIND_AT] = RELIGHT;
    uniform[FLAGS_AT] = flags(&[
        (map, READS_SECOND),
        (depth, READS_DEPTH),
        (limited, READS_MASK),
        (settings.preview, SHOWS_MAP),
        (settings.output_surface_map, SECOND_VIEW),
        (settings.color_lighting, 512),
    ]);
    uniform[2] = aspect as f32;
    uniform[3] = match settings.light {
        LightKind::Directional => 0.0,
        LightKind::Point => 1.0,
        LightKind::Spot => 2.0,
    };
    let light = match settings.light {
        LightKind::Directional => towards(settings.azimuth, settings.elevation),
        LightKind::Point | LightKind::Spot => placed(settings.position, aspect),
    };
    for (into, value) in uniform[4..7].iter_mut().zip(light) {
        *into = value as f32;
    }
    uniform[7] = (settings.brightness * settings.diffuse_brightness) as f32;
    let axis = spot_axis(settings.position, settings.target, aspect);
    for (into, value) in uniform[8..11].iter_mut().zip(axis) {
        *into = value as f32;
    }
    uniform[11] = (settings.brightness * settings.glossiness) as f32;
    let (outer, inner) = cone(settings.beam_angle, settings.edge_softness);
    uniform[12] = outer as f32;
    uniform[13] = inner as f32;
    uniform[14] = shininess(settings.specularity) as f32;
    uniform[15] = unit(settings.shadow_softness);
    uniform[16] = diffuse_power(settings.diffuse_softness) as f32;
    uniform[17] = attenuation(settings.falloff, settings.reach) as f32;
    uniform[18] = settings.contrast.clamp(0.0, 2.0) as f32;
    uniform[19] = DEPTH_SPAN;
    if settings.color_lighting {
        let p = crate::grade::effects::relight::params(settings, 0.0, None);
        if settings.light == LightKind::Directional {
            uniform[4..7].copy_from_slice(&p[1][..3]);
        }
        uniform[12] = p[2][2];
        uniform[13] = p[2][3];
        uniform[14] = p[4][3];
        uniform[16] = p[3][1];
        uniform[17] = p[3][2] / (p[4][0] * p[4][0]);
        uniform[18] = p[4][1];
        uniform[19] = p[5][1];
    }
    uniform
}

/// The direction towards a directional light of `azimuth` and `elevation` degrees, a vector of a
/// length of 1, x right, y up and z towards the viewer: from the top of the picture at an Azimuth
/// of 0, from its right at 90, and from before the picture as the Elevation grows, straight from the
/// viewer at 90.
pub(crate) fn towards(azimuth: f64, elevation: f64) -> [f64; 3] {
    let (across, up) = azimuth.to_radians().sin_cos();
    let (out, flat) = elevation.to_radians().sin_cos();
    [across * flat, up * flat, out]
}

/// Where a point source or a spotlight at `position` is (x and y shares of the picture, y down, and
/// z in widths before it), of a picture `aspect` of its width high: in widths of the picture, x
/// right, y up and z towards the viewer.
pub(crate) fn placed(position: [f64; 3], aspect: f64) -> [f64; 3] {
    [position[0], (1.0 - position[1]) * aspect, position[2]]
}

/// The axis of a spotlight at `position` towards `target` on the picture (x and y shares of it, y
/// down), of a length of 1, as [`placed`] counts: straight into the picture where the two meet.
pub(crate) fn spot_axis(position: [f64; 3], target: [f64; 2], aspect: f64) -> [f64; 3] {
    let from = placed(position, aspect);
    let to = [target[0], (1.0 - target[1]) * aspect, 0.0];
    let along = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let length = along.iter().map(|value| value * value).sum::<f64>().sqrt();
    if length > 1e-9 && length.is_finite() {
        along.map(|value| value / length)
    } else {
        [0.0, 0.0, -1.0]
    }
}

/// The cosines of half the Beam Angle of a spotlight, `beam` degrees, and of where its edge begins
/// to soften, `softness` of the way in from its edge.
pub(crate) fn cone(beam: f64, softness: f64) -> (f64, f64) {
    let half = (beam.clamp(1.0, 170.0) / 2.0).to_radians();
    let inner = half * (1.0 - softness.clamp(0.0, 1.0));
    (half.cos(), inner.cos())
}

/// The power of the specular reflection of a Relight of a Specularity of `specularity`: 4 at 0, a
/// broad sheen, to 128 at 1, a tight one (ours).
pub(crate) fn shininess(specularity: f64) -> f64 {
    4.0 + 124.0 * specularity.clamp(0.0, 1.0)
}

/// What Lambert's light of a Relight is raised to by its Softness of Diffuse Reflection: 1 at 0,
/// down to a quarter at 1, which spreads the light over more of the surfaces (ours).
pub(crate) fn diffuse_power(softness: f64) -> f64 {
    1.0 / (1.0 + 3.0 * softness.clamp(0.0, 1.0))
}

/// How the light of a point source or a spotlight falls off, `1 / (1 + k d²)` of its distance `d`
/// in widths of the picture: `k` four times the Distance Falloff over the square of the range of
/// its Reach, a quarter of a width at 0 to two and a quarter at 1 (ours).
pub(crate) fn attenuation(falloff: f64, reach: f64) -> f64 {
    let range = 0.25 + 2.0 * reach.clamp(0.0, 1.0);
    4.0 * falloff.clamp(0.0, 1.0) / (range * range)
}

/// The uniform of the pass of an Object Removal of `settings`; `limited` says whether it has an
/// effect mask.
fn removal_uniform(settings: &ObjectRemoval, limited: bool) -> [f32; PARAMS] {
    let mut uniform = [0.0; PARAMS];
    uniform[KIND_AT] = OBJECT_REMOVAL;
    uniform[FLAGS_AT] = flags(&[(limited, READS_MASK), (settings.show_mask, SHOWS_MAP)]);
    uniform
}

/// The shader of the passes of the nodes of models: `fusion_ai.wgsl`, as it is. It binds what the
/// passes of a Delta Keyer bind, a uniform and six pictures: the picture, the node's plane, its
/// second and third pictures, its effect mask and its second plane.
pub(crate) fn shader() -> String {
    SHADER.to_owned()
}

/// The Erode/Dilate and the Blur of the Matte tab of a Magic Mask of `settings` that are done, in
/// pixels of a picture 1080 high: each within its bounds, and 0 where it is none or no number.
#[allow(
    clippy::cast_possible_truncation,
    reason = "lengths of at most 100 pixels, as the filters take them"
)]
fn lengths(settings: &FusionMagicMask) -> (f32, f32) {
    let erode = if settings.erode.is_finite() {
        settings.erode.clamp(-MOST_MATTE_LENGTH, MOST_MATTE_LENGTH) as f32
    } else {
        0.0
    };
    let blur = if settings.matte_blur > 0.0 {
        settings.matte_blur.min(MOST_MATTE_LENGTH) as f32
    } else {
        0.0
    };
    (erode, blur)
}

/// The number by which a Filter of the Matte tab is told apart in [`matte_id`].
fn filter_number(filter: MatteFilter) -> u8 {
    match filter {
        MatteFilter::Box => 0,
        MatteFilter::Linear => 1,
        MatteFilter::Gaussian => 2,
        MatteFilter::Mitchell => 3,
        MatteFilter::Lanczos => 4,
    }
}

/// The 64 bits of FNV-1a of `parts`, one after another: what an id of a plane made here is.
fn digest(parts: &[&[u8]]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in parts.iter().flat_map(|part| part.iter()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The id of the matte of a Magic Mask of `settings` made of the plane of the id `plane` by its
/// Erode/Dilate and its Blur ([`refined_matte`]): a digest of the three; none where both are 0, and
/// the matte is the plane as it is.
#[must_use]
pub fn matte_id(plane: u64, settings: &FusionMagicMask) -> Option<u64> {
    let (erode, blur) = lengths(settings);
    if erode == 0.0 && blur == 0.0 {
        return None;
    }
    let filter = if blur > 0.0 {
        filter_number(settings.filter)
    } else {
        0
    };
    Some(digest(&[
        b"matte",
        &plane.to_le_bytes(),
        &erode.to_bits().to_le_bytes(),
        &blur.to_bits().to_le_bytes(),
        &[filter],
    ]))
}

/// The matte of a Magic Mask of `settings` that the plane `plane` holds (`R8`), through the
/// Erode/Dilate and then the Blur of its Matte tab (p. 2463), on the processor, by the filters of
/// the neighbourhoods as a Delta Keyer's matte goes through them on the card
/// ([`crate::neighbourhood::filtered`]): its lengths are in pixels of a picture 1080 high, so many
/// of the plane as it is higher or lower. Erode/Dilate grows the matte where it is above 0 and
/// shrinks it where it is below, by the mean of the matte in the box of its length about each pixel
/// ([`crate::keyer::eroded`]); the Blur is a box of its length with Box, a tent of it (a box of half
/// of it, twice) with Linear, a Gaussian of it with Gaussian, and, sharper, of a half and of a third
/// of it with Mitchell and with Lanczos (ours). Of the size of the plane, and of the id
/// [`matte_id`] gives. None where neither is done, or the plane is not a whole one of `R8`.
#[must_use]
pub fn refined_matte(plane: &Plane, settings: &FusionMagicMask) -> Option<Plane> {
    let id = matte_id(plane.id, settings)?;
    if plane.format != PlaneFormat::R8 || !plane.is_whole() {
        return None;
    }
    let (erode, blur) = lengths(settings);
    let height = f64::from(plane.height);
    let units = neighbourhood::units(height, height, height);
    let mut matte: Vec<f32> = plane
        .bytes
        .iter()
        .map(|byte| f32::from(*byte) / 255.0)
        .collect();
    if erode != 0.0 {
        let box_of = Filter::Box {
            radius: [erode.abs(); 2],
        };
        let means = around(&matte, plane, box_of, units);
        for (level, mean) in matte.iter_mut().zip(means) {
            *level = keyer::eroded(*level, mean, erode);
        }
    }
    if blur > 0.0 {
        let soft = blurred(&matte, plane, settings.filter, blur, units);
        for (level, softened) in matte.iter_mut().zip(soft) {
            *level = keyer::softened(softened);
        }
    }
    let bytes: Vec<u8> = matte.iter().map(|level| byte_of(*level)).collect();
    Some(Plane {
        id,
        width: plane.width,
        height: plane.height,
        format: PlaneFormat::R8,
        bytes: bytes.into(),
    })
}

/// `matte`, of the size of `plane`, through the Blur of `filter` of `blur` pixels of a picture 1080
/// high (see [`refined_matte`]), read at the middle of each of its pixels.
fn blurred(matte: &[f32], plane: &Plane, filter: MatteFilter, blur: f32, units: f32) -> Vec<f32> {
    let gaussian = |sigma: f32| Filter::Gaussian { sigma: [sigma; 2] };
    match filter {
        MatteFilter::Box => around(matte, plane, Filter::Box { radius: [blur; 2] }, units),
        MatteFilter::Linear => {
            let half = Filter::Box {
                radius: [blur / 2.0; 2],
            };
            let once = around(matte, plane, half, units);
            around(&once, plane, half, units)
        }
        MatteFilter::Gaussian => around(matte, plane, gaussian(blur), units),
        MatteFilter::Mitchell => around(matte, plane, gaussian(blur / 2.0), units),
        MatteFilter::Lanczos => around(matte, plane, gaussian(blur / 3.0), units),
    }
}

/// `matte`, of the size of `plane`, through `filter`, `units` of its pixels to a pixel of a picture
/// 1080 high, read at the middle of each of its pixels between the texels of what the filter made
/// ([`crate::neighbourhood::sample`]), as the passes of a keyer read a matte filtered: white
/// premultiplied by it, its alpha.
#[allow(
    clippy::cast_precision_loss,
    reason = "places in a plane, of at most what the card takes"
)]
fn around(matte: &[f32], plane: &Plane, filter: Filter, units: f32) -> Vec<f32> {
    let image = Image {
        width: plane.width,
        height: plane.height,
        pixels: matte.iter().map(|level| [*level; 4]).collect(),
    };
    let filtered = neighbourhood::filtered(&image, filter, units);
    let (width, height) = (plane.width as f32, plane.height as f32);
    let mut levels = Vec::with_capacity(matte.len());
    for y in 0..plane.height {
        for x in 0..plane.width {
            let at = [(x as f32 + 0.5) / width, (y as f32 + 0.5) / height];
            levels.push(neighbourhood::sample(&filtered, at)[3]);
        }
    }
    levels
}

/// A matte from 0 to 1 as a byte of a plane of `R8`, to the nearest.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share from 0 to 1, made a byte"
)]
fn byte_of(level: f32) -> u8 {
    if level > 0.0 {
        (level.min(1.0) * 255.0).round() as u8
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    //! The bounds of these tests, each a guess until they are run:
    //!
    //! | bound | what |
    //! |---|---|
    //! | [`TOLERANCE`], 2e-3 | how far the card is from the processor in R, G, B and A: the half floats of the preview, and the card's own powers and divisions |

    #![allow(
        clippy::float_cmp,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pixels of small pictures and settings of 0 to 1, which floats keep as they are"
    )]

    use clavilux_model::fusion::{Fused, FusedNode, Transformed};
    use clavilux_model::grade::ai::DepthIsolate;

    use super::*;
    use crate::fusion::{plan, plan_with, Plan};
    use crate::grade::REC709_LUMA;
    use crate::{
        ColorRange, Composite, Compositor, Crop, Fusion, Gpu, LayerColor, Scene, SceneLayer,
        Source, Target, Transform, YuvCoding, YuvMatrix,
    };

    /// The pictures of the tests, and their compositions.
    const WIDTH: u32 = 16;
    const HEIGHT: u32 = 8;

    /// How far the card may be from the processor in each of R, G, B and A (a guess: see the
    /// table above).
    const TOLERANCE: f32 = 2e-3;

    /// The colour of the source of the clip of the tests, opaque.
    const SOURCE: [f32; 4] = [0.8, 0.5, 0.25, 1.0];

    /// The size of the planes of the tests: a texel of each is two pixels of the picture across and
    /// down, so that the picture reads each between its texels.
    const PLANE: (u32, u32) = (8, 4);

    fn node(id: &str, kind: FusedKind) -> FusedNode {
        FusedNode {
            id: id.into(),
            kind,
        }
    }

    fn media_in() -> FusedNode {
        node("MediaIn1", FusedKind::MediaIn)
    }

    fn magic(settings: FusionMagicMask) -> FusedKind {
        FusedKind::MagicMask {
            input: Some(0),
            garbage_matte: None,
            solid_matte: None,
            mask: None,
            settings: Box::new(settings),
        }
    }

    fn depth(settings: DepthMap) -> FusedKind {
        FusedKind::DepthMap {
            input: Some(0),
            mask: None,
            settings: Box::new(settings),
        }
    }

    fn relight(settings: Relight) -> FusedKind {
        FusedKind::Relight {
            input: Some(0),
            normals: None,
            mask: None,
            settings: Box::new(settings),
        }
    }

    fn removal(settings: ObjectRemoval) -> FusedKind {
        FusedKind::ObjectRemoval {
            input: Some(0),
            clean_plate: None,
            matte: None,
            mask: None,
            settings: Box::new(settings),
        }
    }

    /// A Background of `rgba`: a picture whose alpha is `rgba[3]` all over.
    fn background(rgba: [f64; 4]) -> FusedKind {
        FusedKind::Background { rgba, mask: None }
    }

    /// A Transform of the node at `input` that flips its picture left for right.
    fn flip(input: usize) -> FusedKind {
        FusedKind::Transform {
            input: Some(input),
            mask: None,
            settings: Transformed {
                center: [0.5, 0.5],
                size: 1.0,
                angle: 0.0,
                flip_horizontal: true,
                flip_vertical: false,
            },
        }
    }

    /// The four kinds, each as a new one is, of the node `n1` after the `MediaIn`.
    fn kinds() -> Vec<(&'static str, FusedKind)> {
        vec![
            ("a Magic Mask", magic(FusionMagicMask::default())),
            ("a Depth Map", depth(DepthMap::default())),
            ("a Relight", relight(Relight::default())),
            ("an Object Removal", removal(ObjectRemoval::default())),
        ]
    }

    /// A plane of `format` of the size of [`PLANE`] and of the id `id`, of the values `values` of
    /// each of its channels, pixel after pixel.
    fn plane_of(id: u64, format: PlaneFormat, values: &[f32]) -> Arc<Plane> {
        let bytes: Vec<u8> = match format {
            PlaneFormat::R8 | PlaneFormat::Rgba8 => values
                .iter()
                .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
                .collect(),
            PlaneFormat::R16Float | PlaneFormat::Rgba16Float => values
                .iter()
                .flat_map(|value| clavilux_media::photo::half(*value).to_le_bytes())
                .collect(),
        };
        Arc::new(Plane {
            id,
            width: PLANE.0,
            height: PLANE.1,
            format,
            bytes: bytes.into(),
        })
    }

    /// Each texel of a plane of [`PLANE`], row after row, with its column and its row.
    fn texels() -> Vec<(u32, u32)> {
        (0..PLANE.1)
            .flat_map(|y| (0..PLANE.0).map(move |x| (x, y)))
            .collect()
    }

    /// A matte that grows across and down, no two texels alike.
    fn matte() -> Arc<Plane> {
        let values: Vec<f32> = texels()
            .iter()
            .map(|(x, y)| (x * 8 + y * 64) as f32 / 255.0)
            .collect();
        plane_of(11, PlaneFormat::R8, &values)
    }

    /// A depth that grows across and down, from far at the top left to near at the bottom right.
    fn depths() -> Arc<Plane> {
        let values: Vec<f32> = texels()
            .iter()
            .map(|(x, y)| (x + y * PLANE.0) as f32 / 31.0)
            .collect();
        plane_of(12, PlaneFormat::R16Float, &values)
    }

    /// Surfaces that face the left at the left of the picture, the viewer in its middle and the
    /// right at its right, and the top below its middle, all of them there but in the last column.
    fn normals() -> Arc<Plane> {
        let mut values = Vec::new();
        for (x, y) in texels() {
            let across = (x as f32 - 3.5) / 3.5;
            let up = if y >= 2 { 0.5 } else { 0.0 };
            let length = (across * across + up * up + 1.0).sqrt();
            let n = [across / length, up / length, 1.0 / length];
            values.extend(n.map(|value| value * 0.5 + 0.5));
            values.push(if x == PLANE.0 - 1 { 0.0 } else { 1.0 });
        }
        plane_of(13, PlaneFormat::Rgba8, &values)
    }

    /// A fill of green over the left half of the picture, and none over its right.
    fn fill() -> Arc<Plane> {
        let mut values = Vec::new();
        for (x, _) in texels() {
            if x < PLANE.0 / 2 {
                values.extend([0.1, 0.9, 0.2, 1.0]);
            } else {
                values.extend([0.5, 0.5, 0.5, 0.0]);
            }
        }
        plane_of(14, PlaneFormat::Rgba16Float, &values)
    }

    /// The planes of the composition: `plane` as that of the node `n1`, and of a Relight the depth
    /// beside it where `depth` is.
    fn planes(plane: &Arc<Plane>, depth: Option<&Arc<Plane>>) -> BTreeMap<String, Arc<Plane>> {
        let mut planes = BTreeMap::new();
        planes.insert("n1".to_owned(), Arc::clone(plane));
        if let Some(depth) = depth {
            planes.insert(depth_key("n1"), Arc::clone(depth));
        }
        planes
    }

    /// `plane` as the card reads it: the R, G, B and A of each texel, one channel read as its red,
    /// with green and blue 0 and alpha 1.
    fn image_of(plane: &Plane) -> Image {
        let values: Vec<f32> = match plane.format {
            PlaneFormat::R8 | PlaneFormat::Rgba8 => plane
                .bytes
                .iter()
                .map(|byte| f32::from(*byte) / 255.0)
                .collect(),
            PlaneFormat::R16Float | PlaneFormat::Rgba16Float => plane
                .bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| clavilux_media::photo::float_of_half(u16::from_le_bytes(*pair)))
                .collect(),
        };
        let pixels = match plane.format {
            PlaneFormat::R8 | PlaneFormat::R16Float => {
                values.iter().map(|value| [*value, 0.0, 0.0, 1.0]).collect()
            }
            PlaneFormat::Rgba8 | PlaneFormat::Rgba16Float => values.as_chunks::<4>().0.to_vec(),
        };
        Image {
            width: plane.width,
            height: plane.height,
            pixels,
        }
    }

    /// Where the middle of each pixel of the pictures of the tests lies, in shares, row after row.
    fn places() -> Vec<[f32; 2]> {
        (0..HEIGHT)
            .flat_map(|y| {
                (0..WIDTH).map(move |x| {
                    [
                        (x as f32 + 0.5) / WIDTH as f32,
                        (y as f32 + 0.5) / HEIGHT as f32,
                    ]
                })
            })
            .collect()
    }

    /// `plane` at the middle of each pixel of the pictures of the tests, as the card reads it.
    fn sampled(plane: &Plane) -> Vec<[f32; 4]> {
        let image = image_of(plane);
        places()
            .iter()
            .map(|at| neighbourhood::sample(&image, *at))
            .collect()
    }

    /// A matte through a threshold, as the shader takes it.
    fn thresholded(level: f32, low: f32, high: f32) -> f32 {
        if low <= 0.0 && high >= 1.0 {
            return level;
        }
        if high <= low {
            return if level > low { 1.0 } else { 0.0 };
        }
        ((level - low) / (high - low)).clamp(0.0, 1.0)
    }

    /// What a Magic Mask of `settings` makes of the pixel `first` of its matte `raw`, the mattes
    /// that come in being `incoming`.
    fn magic_pixel(
        first: [f32; 4],
        raw: f32,
        settings: &FusionMagicMask,
        incoming: &keyer::Incoming,
    ) -> [f32; 4] {
        let mut raw = raw.clamp(0.0, 1.0);
        let power = 1.0 / settings.gamma as f32;
        if power != 1.0 && raw > 0.0 {
            raw = raw.powf(power);
        }
        let [low, high] = settings.threshold.map(|value| value as f32);
        let mut matte = thresholded(raw, low, high);
        if settings.restore_fringe {
            matte = matte.max(raw);
        }
        if settings.invert_matte {
            matte = 1.0 - matte;
        }
        let matte = keyer::met(matte, incoming, false);
        let by = if settings.post_multiply { matte } else { 1.0 };
        [
            first[0] * by,
            first[1] * by,
            first[2] * by,
            first[3] * matte,
        ]
    }

    /// What a Depth Map of `settings` makes of its depth `d`: its level.
    fn depth_level(d: f32, settings: &DepthMap) -> f32 {
        let (far, near) = (settings.far as f32, settings.near as f32);
        let mut level = ((d - far) / (near - far).max(1e-6)).clamp(0.0, 1.0);
        let power = 1.0 / settings.gamma as f32;
        if power != 1.0 && level > 0.0 {
            level = level.powf(power);
        }
        if let Some(isolate) = &settings.isolate {
            let off = (level - isolate.target as f32).abs();
            let (tolerance, softness) = (isolate.tolerance as f32, isolate.softness as f32);
            level = if off <= tolerance {
                1.0
            } else if softness <= 0.0 {
                0.0
            } else {
                let t = ((off - tolerance) / softness).clamp(0.0, 1.0);
                1.0 - t * t * (3.0 - 2.0 * t)
            };
        }
        if settings.invert {
            level = 1.0 - level;
        }
        level
    }

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn length(a: [f32; 3]) -> f32 {
        dot(a, a).sqrt()
    }

    /// The light of a Relight of `settings` on a surface of the map colour `colour` at `at`, its
    /// depth `d` where it has one, the picture `aspect` of its width high: as the shader makes it.
    fn light_of(
        colour: [f32; 3],
        at: [f32; 2],
        d: Option<f32>,
        settings: &Relight,
        aspect: f32,
    ) -> f32 {
        let normal = colour.map(|value| value * 2.0 - 1.0);
        let size = length(normal);
        if size <= 1e-6 {
            return 0.0;
        }
        let normal = normal.map(|value| value / size);
        let as_f32 = |v: [f64; 3]| v.map(|value| value as f32);
        let mut towards_light = if settings.color_lighting {
            as_f32(crate::grade::effects::relight::direction(
                settings.azimuth,
                settings.elevation,
            ))
        } else {
            as_f32(towards(settings.azimuth, settings.elevation))
        };
        let p = crate::grade::effects::relight::params(settings, 0.0, None);
        let mut reached = 1.0;
        if settings.light != LightKind::Directional {
            let source = as_f32(placed(settings.position, f64::from(aspect)));
            let depth = d.unwrap_or(1.0);
            let point = [at[0], (1.0 - at[1]) * aspect, -(1.0 - depth) * DEPTH_SPAN];
            let between = [
                source[0] - point[0],
                source[1] - point[1],
                source[2] - point[2],
            ];
            let apart = length(between);
            towards_light = if apart > 1e-6 {
                between.map(|value| value / apart)
            } else {
                [0.0, 0.0, 1.0]
            };
            let k = if settings.color_lighting {
                p[3][2] / p[4][0].powi(2)
            } else {
                attenuation(settings.falloff, settings.reach) as f32
            };
            reached = 1.0 / (1.0 + k * apart * apart);
            if settings.light == LightKind::Spot {
                let axis = as_f32(spot_axis(
                    settings.position,
                    settings.target,
                    f64::from(aspect),
                ));
                let along = -dot(towards_light, axis);
                let (outer, inner) = cone(settings.beam_angle, settings.edge_softness);
                let (outer, inner) = (outer as f32, inner as f32);
                let spot = if inner - outer <= 1e-6 {
                    if along >= outer {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    let t = ((along - outer) / (inner - outer)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                reached *= spot;
            }
        }
        let wrap = settings.shadow_softness as f32;
        let mut diffuse = ((dot(normal, towards_light) + wrap) / (1.0 + wrap)).max(0.0);
        let power = if settings.color_lighting {
            p[3][1]
        } else {
            diffuse_power(settings.diffuse_softness) as f32
        };
        if power != 1.0 && diffuse > 0.0 {
            diffuse = diffuse.powf(power);
        }
        let halfway = [towards_light[0], towards_light[1], towards_light[2] + 1.0];
        let across = length(halfway);
        let gloss = (settings.brightness * settings.glossiness) as f32;
        let mut specular = 0.0;
        if gloss > 0.0
            && across > 1e-6
            && (!settings.color_lighting || (dot(normal, towards_light) > 0.0 && across > 1e-4))
        {
            let facing = dot(normal, halfway.map(|value| value / across)).max(0.0);
            if facing > 0.0 {
                specular = facing.powf(shininess(settings.specularity) as f32);
            }
        }
        let scale = (settings.brightness * settings.diffuse_brightness) as f32;
        let raw = (scale * diffuse + gloss * specular) * reached;
        if settings.color_lighting {
            return ((raw - 0.5) * p[4][1] + 0.5).clamp(0.0, 1.0);
        }
        let mut lit = raw.clamp(0.0, 1.0);
        let contrast = settings.contrast as f32;
        if contrast != 1.0 && lit > 0.0 {
            lit = lit.powf(contrast);
        }
        lit
    }

    /// What a Relight of `settings` makes of the pixel `first` at `at` of the map `map` (a texel of
    /// a plane of normals, or a pixel of the Normals input not premultiplied), its depth `d`.
    fn relight_pixel(
        first: [f32; 4],
        map: [f32; 4],
        at: [f32; 2],
        d: Option<f32>,
        settings: &Relight,
    ) -> [f32; 4] {
        let colour = [map[0], map[1], map[2]];
        if settings.output_surface_map {
            return [colour[0], colour[1], colour[2], 1.0];
        }
        let aspect = HEIGHT as f32 / WIDTH as f32;
        let lit = light_of(colour, at, d, settings, aspect) * map[3].clamp(0.0, 1.0);
        if settings.preview {
            return [lit, lit, lit, 1.0];
        }
        first.map(|value| value * lit)
    }

    /// What an Object Removal of `settings` makes of the pixel `first` of its fill `fill`.
    fn removal_pixel(first: [f32; 4], fill: [f32; 4], settings: &ObjectRemoval) -> [f32; 4] {
        let hole = fill[3].clamp(0.0, 1.0);
        if settings.show_mask {
            let red = [first[3], 0.0, 0.0];
            let tinted: [f32; 3] =
                std::array::from_fn(|i| first[i] + (red[i] - first[i]) * (0.5 * hole));
            return [tinted[0], tinted[1], tinted[2], first[3]];
        }
        let laid: [f32; 3] =
            std::array::from_fn(|i| first[i] * (1.0 - hole) + fill[i] * (hole * first[3]));
        [laid[0], laid[1], laid[2], first[3]]
    }

    /// `own`, what a node makes of `first`, limited by an effect mask of `share`.
    fn limited(first: [f32; 4], own: [f32; 4], share: f32) -> [f32; 4] {
        std::array::from_fn(|i| first[i] + (own[i] - first[i]) * share)
    }

    /// A layer of `source`, as it is fitted, opaque, whole, laid as it is.
    fn layer(source: Source) -> SceneLayer {
        SceneLayer {
            source,
            transform: Transform::NONE,
            opacity: 1.0,
            color: LayerColor {
                coding: YuvCoding {
                    matrix: YuvMatrix::Bt709,
                    range: ColorRange::Full,
                },
                ..LayerColor::default()
            },
            crop: Crop::NONE,
            composite: Composite::Normal,
        }
    }

    /// The source of a clip of the colour [`SOURCE`] whose composition is of `nodes`, the
    /// `MediaOut` reading the one at `output`, given `planes`.
    fn fused(
        nodes: Vec<FusedNode>,
        output: Option<usize>,
        planes: BTreeMap<String, Arc<Plane>>,
    ) -> Source {
        Source::Fused(Box::new(Fusion {
            source: Source::Color(SOURCE),
            composition: Fused { nodes, output },
            size: (WIDTH, HEIGHT),
            planes,
        }))
    }

    /// The values of a preview of `layers`, R, G, B and A of each pixel.
    fn floats(gpu: &Arc<Gpu>, compositor: &mut Compositor, layers: Vec<SceneLayer>) -> Vec<f32> {
        let scene = Scene {
            width: WIDTH,
            height: HEIGHT,
            layers,
            ..Scene::default()
        };
        let target = Target::preview(gpu, WIDTH, HEIGHT).unwrap();
        compositor.render(&scene, &target).unwrap();
        target.read_floats().unwrap()
    }

    /// The frames of `source` laid over black (the canvas) and over white.
    fn over(gpu: &Arc<Gpu>, compositor: &mut Compositor, source: &Source) -> (Vec<f32>, Vec<f32>) {
        let black = floats(gpu, compositor, vec![layer(source.clone())]);
        let white = floats(
            gpu,
            compositor,
            vec![layer(Source::Color([1.0; 4])), layer(source.clone())],
        );
        (black, white)
    }

    /// Check that the frames `black` and `white` of a picture, over black and over white, are
    /// those of the premultiplied pixels `wanted`: over black their colour, and over white that
    /// and what their alpha leaves of the white.
    #[track_caller]
    fn assert_over(black: &[f32], white: &[f32], wanted: &[[f32; 4]], what: &str) {
        assert_eq!(black.len(), wanted.len() * 4, "{what}");
        assert_eq!(white.len(), wanted.len() * 4, "{what}");
        let frames = black
            .as_chunks::<4>()
            .0
            .iter()
            .zip(white.as_chunks::<4>().0);
        for (at, ((dark, light), wanted)) in frames.zip(wanted).enumerate() {
            for channel in 0..3 {
                let under = wanted[channel] + (1.0 - wanted[3]);
                assert!(
                    (dark[channel] - wanted[channel]).abs() <= TOLERANCE
                        && (light[channel] - under).abs() <= TOLERANCE,
                    "{what}: pixel {at} is {dark:?} over black and {light:?} over white, not \
                     {wanted:?}"
                );
            }
        }
    }

    /// The plan of a composition of `nodes`, the `MediaOut` reading the one at `output`, drawn
    /// at the size of the tests with `planes`.
    fn planned_with(
        nodes: Vec<FusedNode>,
        output: Option<usize>,
        planes: &BTreeMap<String, Arc<Plane>>,
    ) -> Plan {
        let composition = Fused { nodes, output };
        let size = (WIDTH, HEIGHT);
        plan_with(&composition, size, size, REC709_LUMA, true, planes)
    }

    /// The pass of a node of models of `plan`, its first.
    fn first_ai(plan: &Plan) -> &AiPass {
        plan.passes
            .iter()
            .find_map(|pass| match pass {
                Pass::Ai(ai) => Some(&**ai),
                _ => None,
            })
            .expect("a pass of a node of models")
    }

    /// The plane that `kind` reads as its own, of the right format, for the tests of the plan.
    fn own_plane(kind: &FusedKind) -> Arc<Plane> {
        match kind {
            FusedKind::MagicMask { .. } => matte(),
            FusedKind::DepthMap { .. } => depths(),
            FusedKind::Relight { .. } => normals(),
            _ => fill(),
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

    #[test]
    fn the_shader_of_the_passes_is_wgsl_that_the_card_takes() {
        validated(&shader()).unwrap();
        for entry in [
            "fn vs(",
            "fn fs(",
            "fn ai_magic_mask(",
            "fn ai_depth_map(",
            "fn ai_relight(",
        ] {
            assert!(shader().contains(entry), "{entry}");
        }
        assert!(shader().contains("fn ai_removal("));
    }

    #[test]
    fn a_node_of_models_without_its_plane_hands_its_input_on_and_is_no_pass() {
        // A plane given for another node is not its own.
        let mut other = BTreeMap::new();
        other.insert("n2".to_owned(), matte());
        for (what, kind) in kinds() {
            // Fed by the `MediaIn`, it hands on the source: the layer is drawn as one of no
            // composition.
            let alone = vec![media_in(), node("n1", kind.clone())];
            let plan = planned_with(alone, Some(1), &BTreeMap::new());
            let handed = Plan {
                passes: Vec::new(),
                output: Reads::Source,
            };
            assert_eq!(plan, handed, "{what}");
            let plan = planned_with(vec![media_in(), node("n1", kind)], Some(1), &other);
            assert_eq!(plan, handed, "{what}");
        }
    }

    #[test]
    fn a_node_of_models_of_no_picture_is_no_picture_whatever_its_plane() {
        for (what, kind) in kinds() {
            let given = planes(&own_plane(&kind), Some(&depths()));
            // The `MediaIn` of a source that gives no picture.
            let composition = Fused {
                nodes: vec![media_in(), node("n1", kind)],
                output: Some(1),
            };
            let size = (WIDTH, HEIGHT);
            let plan = plan_with(&composition, size, size, REC709_LUMA, false, &given);
            assert_eq!(plan.output, Reads::Nothing, "{what}");
            assert_eq!(plan.passes, [] as [Pass; 0], "{what}");
        }
    }

    #[test]
    fn a_node_of_models_with_its_plane_is_one_pass_of_its_pictures_and_its_planes() {
        for (what, kind) in kinds() {
            let given = planes(&own_plane(&kind), None);
            let plan = planned_with(vec![media_in(), node("n1", kind)], Some(1), &given);
            assert_eq!(plan.passes.len(), 1, "{what}");
            assert_eq!(plan.output, Reads::Pass(0), "{what}");
            let ai = first_ai(&plan);
            assert_eq!(
                (ai.input, ai.second, ai.third, ai.mask),
                (
                    Reads::Source,
                    Reads::Nothing,
                    Reads::Nothing,
                    Reads::Nothing
                ),
                "{what}"
            );
            assert_eq!(ai.planes, [Some("n1".to_owned()), None], "{what}");
            assert!(plan.ai() && plan.reads_source(), "{what}");
        }
        // A Magic Mask with its mattes and its mask reads each, in the places that the shader
        // binds them.
        let nodes = vec![
            media_in(),
            node("g", background([0.0, 0.0, 0.0, 0.5])),
            node("s", background([0.0, 0.0, 0.0, 0.25])),
            node("m", background([0.0, 0.0, 0.0, 0.75])),
            node(
                "n1",
                FusedKind::MagicMask {
                    input: Some(0),
                    garbage_matte: Some(1),
                    solid_matte: Some(2),
                    mask: Some(3),
                    settings: Box::default(),
                },
            ),
        ];
        let plan = planned_with(nodes, Some(4), &planes(&matte(), None));
        let ai = first_ai(&plan);
        assert_eq!(
            (ai.input, ai.second, ai.third, ai.mask),
            (
                Reads::Source,
                Reads::Pass(0),
                Reads::Pass(1),
                Reads::Pass(2)
            )
        );
        assert_eq!(
            ai.uniform[FLAGS_AT],
            f32::from(READS_SECOND | READS_THIRD | READS_MASK | POST_MULTIPLY)
        );
    }

    #[test]
    fn a_plane_that_is_not_whole_is_taken_for_none() {
        let broken = Arc::new(Plane {
            id: 21,
            width: PLANE.0,
            height: PLANE.1,
            format: PlaneFormat::R8,
            bytes: vec![0_u8; 3].into(),
        });
        let plan = planned_with(
            vec![media_in(), node("n1", magic(FusionMagicMask::default()))],
            Some(1),
            &planes(&broken, None),
        );
        assert_eq!(plan.output, Reads::Source);
    }

    #[test]
    fn a_relight_lights_its_normals_input_without_a_plane_and_a_point_or_spot_reads_its_depth() {
        // Its Normals input linked, it needs no plane of its own.
        let nodes = vec![
            media_in(),
            node("map", background([0.5, 0.5, 1.0, 1.0])),
            node(
                "n1",
                FusedKind::Relight {
                    input: Some(0),
                    normals: Some(1),
                    mask: None,
                    settings: Box::default(),
                },
            ),
        ];
        let plan = planned_with(nodes, Some(2), &BTreeMap::new());
        let ai = first_ai(&plan);
        assert_eq!(
            (ai.second, ai.planes.clone()),
            (Reads::Pass(0), [None, None])
        );
        assert_eq!(ai.uniform[FLAGS_AT], f32::from(READS_SECOND | SHOWS_MAP));
        // A point source reads the depth beside its plane, where it is given; a directional light
        // never does.
        let point = Relight {
            light: LightKind::Point,
            ..Relight::default()
        };
        let given = planes(&normals(), Some(&depths()));
        let plan = planned_with(
            vec![media_in(), node("n1", relight(point.clone()))],
            Some(1),
            &given,
        );
        let ai = first_ai(&plan);
        assert_eq!(
            ai.planes,
            [Some("n1".to_owned()), Some("n1.depth".to_owned())]
        );
        assert_eq!(ai.uniform[FLAGS_AT], f32::from(READS_DEPTH | SHOWS_MAP));
        let plan = planned_with(
            vec![media_in(), node("n1", relight(Relight::default()))],
            Some(1),
            &given,
        );
        assert_eq!(first_ai(&plan).planes, [Some("n1".to_owned()), None]);
        // Without its depth, a point source is lit as though every surface lay on the picture.
        let plan = planned_with(
            vec![media_in(), node("n1", relight(point))],
            Some(1),
            &planes(&normals(), None),
        );
        assert_eq!(first_ai(&plan).planes, [Some("n1".to_owned()), None]);
    }

    #[test]
    fn the_planes_of_a_node_are_asked_by_its_id_and_the_depth_of_a_relight_by_a_key_of_no_node() {
        assert_eq!(
            planes_of(&magic(FusionMagicMask::default()), "n1"),
            [(PlaneKind::Mask, "n1".to_owned())]
        );
        assert_eq!(
            planes_of(&depth(DepthMap::default()), "n1"),
            [(PlaneKind::Depth, "n1".to_owned())]
        );
        assert_eq!(
            planes_of(&relight(Relight::default()), "n1"),
            [(PlaneKind::Normals, "n1".to_owned())]
        );
        let spot = Relight {
            light: LightKind::Spot,
            ..Relight::default()
        };
        assert_eq!(
            planes_of(&relight(spot.clone()), "n1"),
            [
                (PlaneKind::Normals, "n1".to_owned()),
                (PlaneKind::Depth, "n1.depth".to_owned())
            ]
        );
        let fed = FusedKind::Relight {
            input: Some(0),
            normals: Some(1),
            mask: None,
            settings: Box::new(spot),
        };
        assert_eq!(
            planes_of(&fed, "n1"),
            [(PlaneKind::Depth, "n1.depth".to_owned())]
        );
        assert_eq!(
            planes_of(&removal(ObjectRemoval::default()), "n1"),
            [(PlaneKind::Fill, "n1".to_owned())]
        );
        assert_eq!(
            planes_of(&FusedKind::MediaIn, "n1"),
            [] as [(PlaneKind, String); 0]
        );
        // An id has no dot in it: the key of a depth is never that of a node.
        assert!(depth_key("n1").contains('.'));
    }

    #[test]
    fn a_composition_without_nodes_of_models_is_planned_as_it_was_whatever_the_planes() {
        let graphs = vec![
            (vec![media_in()], Some(0)),
            (
                vec![media_in(), node("n1", flip(0)), node("n2", flip(1))],
                Some(2),
            ),
            (
                vec![media_in(), node("n1", background([0.2, 0.4, 0.6, 1.0]))],
                Some(1),
            ),
        ];
        let given = planes(&matte(), Some(&depths()));
        for (nodes, output) in graphs {
            let composition = Fused { nodes, output };
            let size = (WIDTH, HEIGHT);
            assert_eq!(
                plan_with(&composition, size, size, REC709_LUMA, true, &given),
                plan(&composition, size, size, REC709_LUMA, true)
            );
        }
    }

    #[test]
    fn the_uniforms_hold_the_settings_where_the_shader_reads_them() {
        let settings = FusionMagicMask {
            gamma: 2.0,
            threshold: [0.25, 0.75],
            restore_fringe: true,
            invert_matte: true,
            post_multiply: false,
            ..FusionMagicMask::default()
        };
        let uniform = magic_uniform(&settings, [false, false, false]);
        assert_eq!(
            uniform[..5],
            [
                MAGIC_MASK,
                f32::from(INVERTED | SECOND_VIEW),
                0.5,
                0.25,
                0.75
            ]
        );
        let settings = DepthMap {
            far: 0.25,
            near: 0.75,
            gamma: 0.5,
            isolate: Some(DepthIsolate {
                target: 0.5,
                tolerance: 0.125,
                softness: 0.25,
            }),
            invert: true,
            preview: false,
            ..DepthMap::default()
        };
        let uniform = depth_uniform(&settings, true);
        assert_eq!(
            uniform[..8],
            [
                DEPTH_MAP,
                f32::from(READS_MASK | INVERTED | ISOLATED),
                0.25,
                0.75,
                2.0,
                0.5,
                0.125,
                0.25
            ]
        );
        let uniform = relight_uniform(&Relight::default(), (WIDTH, HEIGHT), [false, false, false]);
        assert_eq!(uniform[..4], [RELIGHT, f32::from(SHOWS_MAP), 0.5, 0.0]);
        // From the top and before the picture, half way.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!(uniform[4].abs() < 1e-6 && (uniform[5] - half).abs() < 1e-6);
        assert!((uniform[6] - half).abs() < 1e-6);
        assert_eq!([uniform[7], uniform[11]], [1.0, 0.0]);
        let removal = ObjectRemoval {
            show_mask: true,
            ..ObjectRemoval::default()
        };
        assert_eq!(
            removal_uniform(&removal, false)[..2],
            [OBJECT_REMOVAL, f32::from(SHOWS_MAP)]
        );
    }

    #[test]
    fn the_light_of_a_relight_comes_from_its_angles_its_place_and_its_cone() {
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(near(towards(0.0, 90.0), [0.0, 0.0, 1.0]));
        assert!(near(towards(0.0, 0.0), [0.0, 1.0, 0.0]));
        assert!(near(towards(90.0, 0.0), [1.0, 0.0, 0.0]));
        assert!(near(towards(-90.0, 0.0), [-1.0, 0.0, 0.0]));
        // The place of a light: y counted up from the bottom, in widths of the picture.
        assert!(near(placed([0.25, 0.0, 0.5], 0.5), [0.25, 0.5, 0.5]));
        // A spot straight above the place that it points at points into the picture.
        assert!(near(
            spot_axis([0.5, 0.5, 0.5], [0.5, 0.5], 0.5),
            [0.0, 0.0, -1.0]
        ));
        assert!(near(
            spot_axis([0.5, 0.5, 0.0], [0.5, 0.5], 0.5),
            [0.0, 0.0, -1.0]
        ));
        let (outer, inner) = cone(90.0, 0.0);
        assert!((outer - inner).abs() < 1e-12 && (outer - 45_f64.to_radians().cos()).abs() < 1e-12);
        let (outer, inner) = cone(90.0, 1.0);
        assert!(inner > outer && (inner - 1.0).abs() < 1e-12);
        assert_eq!([shininess(0.0), shininess(1.0)], [4.0, 128.0]);
        assert_eq!([diffuse_power(0.0), diffuse_power(1.0)], [1.0, 0.25]);
        assert_eq!(attenuation(0.0, 0.5), 0.0);
        assert!(attenuation(1.0, 0.0) > attenuation(1.0, 1.0));
    }

    #[test]
    fn a_matte_eroded_dilated_or_blurred_is_made_on_the_processor_under_an_id_of_its_own() {
        // A square of white in the middle of a black matte of 64 × 32, whose pixel is 33.75 of a
        // picture 1080 high.
        let (width, height) = (64_u32, 32_u32);
        let bytes: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                if (24..40).contains(&x) && (8..24).contains(&y) {
                    255
                } else {
                    0
                }
            })
            .collect();
        let square = Plane {
            id: 31,
            width,
            height,
            format: PlaneFormat::R8,
            bytes: bytes.into(),
        };
        let at = |plane: &Plane, x: u32, y: u32| plane.bytes[(y * width + x) as usize];
        // Neither: the matte is the plane as it is.
        let as_it_is = FusionMagicMask::default();
        assert_eq!(matte_id(31, &as_it_is), None);
        assert!(refined_matte(&square, &as_it_is).is_none());
        // Two pixels of the plane, in pixels of a picture 1080 high.
        let two = 2.0 * 1080.0 / f64::from(height);
        // Dilated, the matte grows past the edge of the square; eroded, it shrinks from it.
        let grown = FusionMagicMask {
            erode: two,
            ..FusionMagicMask::default()
        };
        let made = refined_matte(&square, &grown).unwrap();
        assert_eq!(
            (made.width, made.height, made.format),
            (width, height, PlaneFormat::R8)
        );
        assert_eq!(Some(made.id), matte_id(31, &grown));
        assert_ne!(made.id, 31);
        assert!(at(&made, 23, 16) > 0 && at(&made, 31, 16) == 255);
        assert_eq!(at(&made, 5, 16), 0);
        let shrunk = FusionMagicMask {
            erode: -two,
            ..FusionMagicMask::default()
        };
        let made = refined_matte(&square, &shrunk).unwrap();
        assert!(at(&made, 24, 16) < 255 && at(&made, 31, 16) == 255);
        // Blurred, the edge is soft on both sides of it; and each filter is a matte of its own.
        let mut ids = Vec::new();
        for filter in [
            MatteFilter::Box,
            MatteFilter::Linear,
            MatteFilter::Gaussian,
            MatteFilter::Mitchell,
            MatteFilter::Lanczos,
        ] {
            let soft = FusionMagicMask {
                matte_blur: two,
                filter,
                ..FusionMagicMask::default()
            };
            let made = refined_matte(&square, &soft).unwrap();
            assert!(
                at(&made, 23, 16) > 0 && at(&made, 24, 16) < 255,
                "{filter:?}"
            );
            assert_eq!(at(&made, 0, 0), 0, "{filter:?}");
            ids.push(made.id);
        }
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5);
        // The filter of no Blur changes nothing of the id; another plane is another matte.
        let boxed = FusionMagicMask {
            filter: MatteFilter::Box,
            ..grown.clone()
        };
        assert_eq!(matte_id(31, &boxed), matte_id(31, &grown));
        assert_ne!(matte_id(32, &grown), matte_id(31, &grown));
        // A plane that is not of one channel of 8 bits is not refined.
        let wide = Plane {
            format: PlaneFormat::Rgba8,
            ..square
        };
        assert!(refined_matte(&wide, &grown).is_none());
    }

    #[test]
    fn the_pass_of_a_magic_mask_is_its_matte_through_the_matte_tab_as_the_processor_makes_it() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let raw = sampled(&matte());
        let cases = [
            ("as it is at first", FusionMagicMask::default()),
            (
                "its gamma and its threshold",
                FusionMagicMask {
                    gamma: 2.0,
                    threshold: [0.2, 0.8],
                    ..FusionMagicMask::default()
                },
            ),
            (
                "its fringe restored and inverted",
                FusionMagicMask {
                    threshold: [0.4, 0.6],
                    restore_fringe: true,
                    invert_matte: true,
                    ..FusionMagicMask::default()
                },
            ),
            (
                "not post-multiplied",
                FusionMagicMask {
                    post_multiply: false,
                    ..FusionMagicMask::default()
                },
            ),
        ];
        for (what, settings) in cases {
            let source = fused(
                vec![media_in(), node("n1", magic(settings.clone()))],
                Some(1),
                planes(&matte(), None),
            );
            let (black, white) = over(&gpu, &mut compositor, &source);
            let wanted: Vec<[f32; 4]> = raw
                .iter()
                .map(|texel| magic_pixel(SOURCE, texel[0], &settings, &keyer::Incoming::default()))
                .collect();
            assert_over(&black, &white, &wanted, what);
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn the_mattes_and_the_effect_mask_of_a_magic_mask_are_taken_as_a_delta_keyer_takes_them() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let raw = sampled(&matte());
        let nodes = vec![
            media_in(),
            node("g", background([0.0, 0.0, 0.0, 0.5])),
            node("s", background([0.0, 0.0, 0.0, 0.25])),
            node("m", background([0.0, 0.0, 0.0, 0.5])),
            node(
                "n1",
                FusedKind::MagicMask {
                    input: Some(0),
                    garbage_matte: Some(1),
                    solid_matte: Some(2),
                    mask: Some(3),
                    settings: Box::default(),
                },
            ),
        ];
        let source = fused(nodes, Some(4), planes(&matte(), None));
        let (black, white) = over(&gpu, &mut compositor, &source);
        let incoming = keyer::Incoming {
            garbage: Some(0.5),
            solid: Some(0.25),
            mask: None,
        };
        let wanted: Vec<[f32; 4]> = raw
            .iter()
            .map(|texel| {
                let own = magic_pixel(SOURCE, texel[0], &FusionMagicMask::default(), &incoming);
                limited(SOURCE, own, 0.5)
            })
            .collect();
        assert_over(&black, &white, &wanted, "with its mattes and its mask");
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn the_pass_of_a_depth_map_is_its_levels_isolated_inverted_and_shown_or_made_its_alpha() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let d = sampled(&depths());
        let cases = [
            ("shown as it is at first", DepthMap::default()),
            (
                "its levels and its gamma",
                DepthMap {
                    far: 0.2,
                    near: 0.8,
                    gamma: 0.5,
                    ..DepthMap::default()
                },
            ),
            (
                "a depth isolated",
                DepthMap {
                    isolate: Some(DepthIsolate {
                        target: 0.5,
                        tolerance: 0.1,
                        softness: 0.2,
                    }),
                    ..DepthMap::default()
                },
            ),
            (
                "inverted and made the alpha of the picture",
                DepthMap {
                    invert: true,
                    preview: false,
                    ..DepthMap::default()
                },
            ),
        ];
        for (what, settings) in cases {
            let source = fused(
                vec![media_in(), node("n1", depth(settings.clone()))],
                Some(1),
                planes(&depths(), None),
            );
            let (black, white) = over(&gpu, &mut compositor, &source);
            let wanted: Vec<[f32; 4]> = d
                .iter()
                .map(|texel| {
                    let level = depth_level(texel[0], &settings);
                    if settings.preview {
                        [level, level, level, 1.0]
                    } else {
                        SOURCE.map(|value| value * level)
                    }
                })
                .collect();
            assert_over(&black, &white, &wanted, what);
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn the_pass_of_a_relight_lights_its_surfaces_by_its_light_as_the_processor_does() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let maps = sampled(&normals());
        let d = sampled(&depths());
        let glossy = Relight {
            glossiness: 0.5,
            specularity: 0.25,
            shadow_softness: 0.5,
            azimuth: 60.0,
            elevation: 30.0,
            ..Relight::default()
        };
        let cases = [
            ("a directional light, shown", Relight::default(), false),
            ("a glossy light from the right", glossy, false),
            (
                "a point source falling off by its depth",
                Relight {
                    light: LightKind::Point,
                    position: [0.25, 0.25, 0.25],
                    falloff: 1.0,
                    reach: 0.25,
                    ..Relight::default()
                },
                true,
            ),
            (
                "a spotlight",
                Relight {
                    light: LightKind::Spot,
                    position: [0.5, 0.5, 0.5],
                    target: [0.75, 0.5],
                    beam_angle: 60.0,
                    edge_softness: 0.5,
                    ..Relight::default()
                },
                true,
            ),
            (
                "its light made the alpha of the picture",
                Relight {
                    preview: false,
                    contrast: 1.5,
                    ..Relight::default()
                },
                false,
            ),
            (
                "its surface map",
                Relight {
                    output_surface_map: true,
                    ..Relight::default()
                },
                false,
            ),
        ];
        for (what, settings, with_depth) in cases {
            let depth_plane = depths();
            let source = fused(
                vec![media_in(), node("n1", relight(settings.clone()))],
                Some(1),
                planes(&normals(), with_depth.then_some(&depth_plane)),
            );
            let (black, white) = over(&gpu, &mut compositor, &source);
            let reads_depth = with_depth && settings.light != LightKind::Directional;
            let wanted: Vec<[f32; 4]> = maps
                .iter()
                .zip(&d)
                .zip(places())
                .map(|((map, depth), at)| {
                    let depth = reads_depth.then_some(depth[0]);
                    relight_pixel(SOURCE, *map, at, depth, &settings)
                })
                .collect();
            assert_over(&black, &white, &wanted, what);
        }
        // With its Normals input linked, the map that comes in is lit, and no plane is read.
        let nodes = vec![
            media_in(),
            node("map", background([0.5, 0.5, 1.0, 1.0])),
            node(
                "n1",
                FusedKind::Relight {
                    input: Some(0),
                    normals: Some(1),
                    mask: None,
                    settings: Box::default(),
                },
            ),
        ];
        let source = fused(nodes, Some(2), BTreeMap::new());
        let (black, white) = over(&gpu, &mut compositor, &source);
        let wanted: Vec<[f32; 4]> = places()
            .into_iter()
            .map(|at| relight_pixel(SOURCE, [0.5, 0.5, 1.0, 1.0], at, None, &Relight::default()))
            .collect();
        assert_over(&black, &white, &wanted, "its Normals input");
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn the_pass_of_an_object_removal_lays_its_fill_where_its_alpha_is_and_shows_the_hole_red() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let fills = sampled(&fill());
        let shown = ObjectRemoval {
            show_mask: true,
            ..ObjectRemoval::default()
        };
        for (what, settings) in [("laid", ObjectRemoval::default()), ("shown", shown)] {
            let source = fused(
                vec![media_in(), node("n1", removal(settings.clone()))],
                Some(1),
                planes(&fill(), None),
            );
            let (black, white) = over(&gpu, &mut compositor, &source);
            let wanted: Vec<[f32; 4]> = fills
                .iter()
                .map(|texel| removal_pixel(SOURCE, *texel, &settings))
                .collect();
            assert_over(&black, &white, &wanted, what);
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn a_node_of_models_without_its_plane_draws_its_picture_as_it_came_to_the_bit() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let alone = floats(&gpu, &mut compositor, vec![layer(Source::Color(SOURCE))]);
        for (what, kind) in kinds() {
            let source = fused(vec![media_in(), node("n1", kind)], Some(1), BTreeMap::new());
            let drawn = floats(&gpu, &mut compositor, vec![layer(source)]);
            assert_eq!(drawn, alone, "{what}");
        }
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }

    #[test]
    fn a_composition_without_nodes_of_models_draws_as_it_did_to_the_bit_whatever_its_planes() {
        let Some(gpu) = crate::gpu_for_tests() else {
            return;
        };
        let mut compositor = Compositor::new(Arc::clone(&gpu));
        let nodes = || vec![media_in(), node("n1", flip(0)), node("n2", flip(1))];
        let without = floats(
            &gpu,
            &mut compositor,
            vec![layer(fused(nodes(), Some(2), BTreeMap::new()))],
        );
        let with = floats(
            &gpu,
            &mut compositor,
            vec![layer(fused(
                nodes(),
                Some(2),
                planes(&matte(), Some(&depths())),
            ))],
        );
        assert_eq!(with, without);
        assert_eq!(gpu.uncaught_errors(), (0, None));
    }
}
