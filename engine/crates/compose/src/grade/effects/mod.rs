//! The code of a corrector's Magic Mask (pp. 3201–3228) and of its one effect (p. 3421): what
//! each adds to the operation of its grade (video spec §11.2, §11.3). The grade compiler puts it
//! first in the node, before Shadows and Highlights; the planes it reads (a matte, a depth map,
//! normals, a fill, the regions of a face) are bitmaps of the clip's source at the frame
//! ([`crate::plane`]), which the grade is given by node and kind ([`super::Prepared::ops_with`]).
//!
//! # What a code reads and sets
//!
//! An [`EffectCode`]'s `body` is WGSL statements, put in a block of their own in the code of the
//! node. They read:
//! - `rgb` (`vec3<f32>`): the picture that comes into the node, at the pixel;
//! - `pos` (`vec2<f32>`): where the pixel lies, in shares of the upright picture of the clip's
//!   source (0 to 1 across and down), as the planes are laid;
//! - `param($P + k)`: the `k`th of its `params` (a `vec4<f32>`);
//! - `$U0`, `$U1`, …: its planes, in the order of its `planes`, each a `texture_2d<f32>`, read
//!   with `textureSampleLevel($U0, $S, pos, 0.0)` or `textureLoad` (the code runs in a branch,
//!   where derivatives are not had);
//! - `$S`: a linear sampler that clamps to the edges;
//! - `$N0`, `$N1`, …: an effect's `neighbourhoods`, each a `vec3<f32>`: the colour that its body
//!   makes of the node's input (`rgb`, as above), filtered, at the pixel; a neighbourhood's body
//!   may read those before it.
//!
//! An effect's body may set `rgb` (what the node's corrections are then done to), `effect_key`
//! (a `var` of `f32`, 1 at first, which multiplies the node's key as the alpha of an effect of
//! Resolve's does, p. 3421) and `effect_shown` (a `var` of `bool`, false at first: the node's
//! output is then the effect's `rgb`, its other corrections not done, for a map shown in place of
//! the picture: Depth Map Preview, Relighting Map Preview, Output Surface Map, Show Mask Overlay).
//! A Magic Mask's body sets `magic_key` (a `var` of `f32`, 0 at first: where its matte is, the
//! node corrects, its own Invert applied); it reads `rgb` and never sets it, and has no
//! neighbourhoods.
//!
//! The node's key is its own (qualifier and windows) times `magic_key` times `effect_key`; a node
//! with neither qualifier nor windows has `magic_key × effect_key` for its key.
//!
//! A code is done only where every plane it names is there at the frame: otherwise the node is
//! as one without it, `magic_key` 0 (the correction is nowhere), the effect off (`effect_key` 1,
//! `rgb` as it came). The shader is the same either way: a header in the code's parameters says
//! whether its planes are there, and a plane that is not is bound as [`crate::plane::none`]. So
//! the body, the library, the kinds of the planes and the bodies of the neighbourhoods make the
//! shader, and are to be the same at every frame for the same settings; only the parameters, the
//! planes and the filters change. Every line of a code is marked with its planes, so that a code
//! whose plane the card cannot bind is left out whole ([`crate::ColorOp`]).
//!
//! `library` is WGSL put once before the operations, its names `<kind>_…` (`depth_levels`); it
//! does not read the planes itself (a function of it may take one as an argument).
//!
//! # Stubs
//!
//! Each kind's code is a file of its own: [`mask`](mod@mask) (V3-07), [`depth`] and
//! [`relight`] (V3-09), [`removal`] (V4-01), [`face`] (V4-03). Until each is written it changes
//! nothing and reads no plane.

pub mod depth;
pub mod face;
pub mod mask;
pub mod relight;
pub mod removal;

use columbina_model::grade::ai::{MagicMask, NodeEffect};
use columbina_model::grade::window::WindowTracking;

use crate::color::Filter;

/// What a plane of a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaneKind {
    /// Magic Mask's matte (`R8`).
    Mask,
    /// A depth map, 1 near and 0 far (`R16Float`): Depth Map's, and Relight's distance.
    Depth,
    /// The normals of the surface (`Rgba8`: n × 0.5 + 0.5, alpha the mask): Relight's.
    Normals,
    /// The fill of an object removed (`Rgba16Float` of a patch): Object Removal's.
    Fill,
    /// The regions of a face (`Rgba8`: its oval, eyes, lips, teeth): Face Refinement's.
    FaceRegions,
    /// The details of a face (`Rgba8`: forehead, cheeks, chin, under the eyes): Face
    /// Refinement's.
    FaceDetail,
}

impl PlaneKind {
    /// Its name, as the logs and the keys of the planes of the server say it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            PlaneKind::Mask => "mask",
            PlaneKind::Depth => "depth",
            PlaneKind::Normals => "normals",
            PlaneKind::Fill => "fill",
            PlaneKind::FaceRegions => "face_regions",
            PlaneKind::FaceDetail => "face_detail",
        }
    }
}

/// What an effect adds to its node's operation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectCode {
    /// WGSL statements: they read `rgb` (a `var` of `vec3<f32>`), `pos` (`vec2<f32>`, shares of
    /// the upright picture), `param($P + k)`, `$U0…` (its planes in the order of `planes`), `$S`,
    /// `$N0…` (its neighbourhoods); they may set `rgb`, `effect_key` (a `var` of `f32`, 1) and
    /// `effect_shown` (a `var` of `bool`). See the module.
    pub body: &'static str,
    /// WGSL functions, named `<kind>_…`.
    pub library: &'static str,
    pub planes: Vec<PlaneKind>,
    pub params: Vec<[f32; 4]>,
    /// The bodies and filters of its neighbourhoods (`crate::color::Neighbourhood`), e.g. the
    /// blurred picture that Face Refinement smooths skin with.
    pub neighbourhoods: Vec<(&'static str, Filter)>,
}

/// The code of the effect `effect` of a node at `frame` (of the clip's source, as the grade's
/// keys count it), by its kind.
#[must_use]
pub fn code(effect: &NodeEffect, frame: f64) -> EffectCode {
    code_tracked(effect, frame, None)
}

/// The effect at `frame`, following the corrector's first tracked window where requested.
#[must_use]
pub fn code_tracked(
    effect: &NodeEffect,
    frame: f64,
    tracking: Option<&WindowTracking>,
) -> EffectCode {
    match effect {
        NodeEffect::DepthMap(settings) => depth::code(settings, frame),
        NodeEffect::Relight(settings) => relight::code_tracked(settings, frame, tracking),
        NodeEffect::ObjectRemoval(settings) => removal::code(settings, frame),
        NodeEffect::FaceRefinement(settings) => face::code(settings, frame),
    }
}

/// The code of the Magic Mask `settings` of a node at `frame`.
#[must_use]
pub fn mask(settings: &MagicMask, frame: f64) -> EffectCode {
    mask::code(settings, frame)
}

/// What makes the code of a node's Magic Mask and of its effect: [`mask`](fn@mask) and
/// [`code`] (the default), or codes of a test's own, which read planes as the codes of the later
/// waves will.
#[derive(Clone, Copy)]
pub struct Codes {
    pub mask: fn(&MagicMask, f64) -> EffectCode,
    pub effect: fn(&NodeEffect, f64, Option<&WindowTracking>) -> EffectCode,
}

impl Default for Codes {
    fn default() -> Self {
        Codes {
            mask,
            effect: code_tracked,
        }
    }
}

impl std::fmt::Debug for Codes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Codes").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_model::grade::ai::{DepthMap, MaskFinesse, MaskQuality, ObjectRemoval};

    /// A Magic Mask of one object, clicked once.
    fn one_object() -> MagicMask {
        MagicMask {
            objects: vec![columbina_model::grade::ai::MaskObject {
                id: "o1".into(),
                clicks: vec![columbina_model::grade::ai::MaskClick {
                    frame: 0,
                    x: 0.5,
                    y: 0.5,
                    add: true,
                }],
                strokes: Vec::new(),
            }],
            quality: MaskQuality::Faster,
            refine: 0.0,
            invert: false,
            finesse: MaskFinesse::default(),
            parts: None,
            generation: 0,
        }
    }

    #[test]
    fn face_refinement_without_a_picked_face_changes_nothing_and_reads_no_plane() {
        let codes = [code(&NodeEffect::FaceRefinement(Box::default()), 3.0)];
        for made in codes {
            assert_eq!(made.body, "");
            assert_eq!(made.planes, [] as [PlaneKind; 0]);
            assert_eq!(made.params, [] as [[f32; 4]; 0]);
            assert_eq!(made.neighbourhoods, [] as [(&str, Filter); 0]);
        }
    }

    #[test]
    fn implemented_codes_read_their_planes_and_supply_their_parameters() {
        for (made, planes, params) in [
            (mask(&one_object(), 3.0), vec![PlaneKind::Mask], 1),
            (
                code(&NodeEffect::ObjectRemoval(ObjectRemoval::default()), 3.0),
                vec![PlaneKind::Fill],
                removal::PARAMS,
            ),
            (
                code(&NodeEffect::DepthMap(DepthMap::default()), 3.0),
                vec![PlaneKind::Depth],
                depth::PARAMS,
            ),
            (
                code(&NodeEffect::Relight(Box::default()), 3.0),
                vec![PlaneKind::Normals],
                relight::PARAMS,
            ),
        ] {
            assert_ne!(made.body, "");
            assert_eq!(made.planes, planes);
            assert_eq!(made.params.len(), params);
            assert_eq!(made.neighbourhoods, [] as [(&str, Filter); 0]);
        }
    }

    #[test]
    fn the_codes_by_default_are_those_of_the_kinds() {
        let codes = Codes::default();
        let settings = one_object();
        assert_eq!((codes.mask)(&settings, 0.0), mask(&settings, 0.0));
        let effect = NodeEffect::DepthMap(DepthMap::default());
        assert_eq!((codes.effect)(&effect, 0.0, None), code(&effect, 0.0));
    }

    #[test]
    fn each_kind_of_plane_has_a_name_of_its_own() {
        let kinds = [
            PlaneKind::Mask,
            PlaneKind::Depth,
            PlaneKind::Normals,
            PlaneKind::Fill,
            PlaneKind::FaceRegions,
            PlaneKind::FaceDetail,
        ];
        let mut names: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), kinds.len());
    }
}
