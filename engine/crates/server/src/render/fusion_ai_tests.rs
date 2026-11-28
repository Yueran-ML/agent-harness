//! The planes of the nodes of models of a composition, as every path that draws a clip asks them
//! (`render::composed`, video spec §14.5): a composition without such a node asks none and is
//! never pending; one of them is pending while the hooks of video AI are off, and is given no
//! plane, so that the compositor hands its input on and the frame is provisional; a clip cut from
//! no media asks none; and a Magic Mask's matte through the Erode/Dilate of its Matte tab is kept
//! by an id of its own.

use std::sync::Arc;

use columbina_compose::plane::{Plane, PlaneFormat};
use columbina_compose::Source;
use columbina_model::fusion::{Fused, FusedKind, FusedNode, FusionMagicMask};
use columbina_model::project::{Rgba, Source as ClipSource};
use columbina_model::Project;

use super::{composed, matted};
use crate::video_ai::draw::Wanted;
use crate::video_ai::Hooks;

/// The composition of a `MediaIn` and of `kinds` after it, the `MediaOut` reading the last.
fn composition(kinds: Vec<FusedKind>) -> Fused {
    let mut nodes = vec![FusedNode {
        id: "MediaIn1".into(),
        kind: FusedKind::MediaIn,
    }];
    for (at, kind) in kinds.into_iter().enumerate() {
        nodes.push(FusedNode {
            id: format!("n{}", at + 1),
            kind,
        });
    }
    let output = Some(nodes.len() - 1);
    Fused { nodes, output }
}

/// A Magic Mask of `settings` of the picture of the `MediaIn`.
fn magic(settings: FusionMagicMask) -> FusedKind {
    FusedKind::MagicMask {
        input: Some(0),
        garbage_matte: None,
        solid_matte: None,
        mask: None,
        settings: Box::new(settings),
    }
}

/// The four kinds of nodes of models, each as a new one is, of the picture of the `MediaIn`.
fn kinds() -> Vec<FusedKind> {
    vec![
        magic(FusionMagicMask::default()),
        FusedKind::DepthMap {
            input: Some(0),
            mask: None,
            settings: Box::default(),
        },
        FusedKind::Relight {
            input: Some(0),
            normals: None,
            mask: None,
            settings: Box::default(),
        },
        FusedKind::ObjectRemoval {
            input: Some(0),
            clean_plate: None,
            matte: None,
            mask: None,
            settings: Box::default(),
        },
    ]
}

/// What the layer of the clip `c1` of `project` shows with the composition `fused`, at its
/// source frame 12, drawn for a preview while the hooks of video AI are off.
fn drawn(project: &Project, fused: Fused) -> (Source, bool) {
    let timeline = &project.timelines[0];
    let source = Source::Color([1.0; 4]);
    let hooks = Hooks::default();
    composed(
        project,
        timeline,
        "c1",
        source,
        fused,
        12,
        &hooks,
        Wanted::Preview,
    )
}

/// How many planes the composition of `source` was given.
fn given_planes(source: &Source) -> usize {
    match source {
        Source::Fused(fusion) => fusion.planes.len(),
        _ => panic!("the layer of a clip with a composition shows what comes out of it"),
    }
}

/// A square of white in the middle of a black matte of 64 × 32, of the id `id`.
fn square(id: u64) -> Arc<Plane> {
    let bytes: Vec<u8> = (0..32_u32)
        .flat_map(|y| (0..64_u32).map(move |x| (x, y)))
        .map(|(x, y)| {
            if (24..40).contains(&x) && (8..24).contains(&y) {
                255
            } else {
                0
            }
        })
        .collect();
    Arc::new(Plane {
        id,
        width: 64,
        height: 32,
        format: PlaneFormat::R8,
        bytes: bytes.into(),
    })
}

#[test]
fn a_composition_without_nodes_of_models_asks_no_plane_and_is_never_pending() {
    let project = Project::sample();
    let (source, pending) = drawn(&project, composition(Vec::new()));
    assert!(!pending);
    assert_eq!(given_planes(&source), 0);
}

#[test]
fn a_node_of_models_is_pending_while_the_hooks_are_off_and_is_given_no_plane() {
    let project = Project::sample();
    for kind in kinds() {
        let what = format!("{kind:?}");
        let (source, pending) = drawn(&project, composition(vec![kind]));
        assert!(pending, "{what}");
        assert_eq!(given_planes(&source), 0, "{what}");
    }
}

#[test]
fn a_clip_cut_from_no_media_asks_no_plane_of_its_nodes_of_models() {
    let mut project = Project::sample();
    project.timelines[0].tracks[0].clips[0].source = ClipSource::Color {
        color: Rgba([40, 80, 120, 255]),
    };
    for kind in kinds() {
        let what = format!("{kind:?}");
        let (source, pending) = drawn(&project, composition(vec![kind]));
        assert!(!pending, "{what}");
        assert_eq!(given_planes(&source), 0, "{what}");
    }
}

#[test]
fn a_magic_masks_matte_through_its_matte_tab_is_kept_by_an_id_of_its_own() {
    let plane = square(0x5eed_0001);
    // Two pixels of the plane, in pixels of a picture 1080 high.
    let grown = FusionMagicMask {
        erode: 2.0 * 1080.0 / 32.0,
        ..FusionMagicMask::default()
    };
    let made = matted(Arc::clone(&plane), &magic(grown.clone()));
    assert_ne!(made.id, plane.id);
    assert_eq!(
        Some(made.id),
        columbina_compose::fusion::matte_id(plane.id, &grown)
    );
    // Asked again, it is the one kept, not made again.
    let again = matted(Arc::clone(&plane), &magic(grown));
    assert!(Arc::ptr_eq(&again, &made));
    // A Magic Mask whose Matte tab reads no pixel about another, and a node of another kind, read
    // the plane as it was given.
    let plain = matted(Arc::clone(&plane), &magic(FusionMagicMask::default()));
    assert!(Arc::ptr_eq(&plain, &plane));
    let deep = FusedKind::DepthMap {
        input: Some(0),
        mask: None,
        settings: Box::default(),
    };
    assert!(Arc::ptr_eq(&matted(Arc::clone(&plane), &deep), &plane));
}
