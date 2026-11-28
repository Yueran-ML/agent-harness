//! The planes of grades (video spec §11.4): the bitmaps per source frame that a node's Magic
//! Mask or effect reads ([`columbina_compose::plane`]), where they lie, and how they are asked of
//! the region files.
//!
//! # Where a plane lies
//!
//! A plane is made over the upright picture of the clip's source at a source frame, and a grade's
//! `pos` is over the picture that the grade is given: the same where the clip has no composition
//! of its own and no stabilizer that moves its picture (a held clip's composition moves nothing).
//! So the nodes of the grade of a clip with a composition of its own have no plane (`Off`: a Magic
//! Mask keys nothing and an effect is off; the nodes of its composition serve it, §14.5); and the
//! plane of a clip whose stabilizer moves the picture is moved by the layer's matrix as the
//! stabilizer moves the picture, here, on the processor, before the compositor puts it on the
//! card, so that the region files never see the matrix. The source frame of a layer whose frame
//! lies between two pictures is that of the nearer picture, which whoever draws it gives.
//!
//! # What is asked
//!
//! [`plane`] answers `Pending` at once while the hooks are off (no parts attached: the frame is
//! drawn with a stand-in, and that is never taken for "no plane"), and `Off` for a grade's node on
//! a clip with a composition of its own. Else it reads the settings of the node, of the clip's
//! grade or of its composition, and asks the region file of the kind: Magic Mask's matte
//! (`region::magic_mask`), the depth of Depth Map and of Relight and the normals of Relight
//! (`region::depth`), the fill of Object Removal (`region::removal`) and the regions of a face
//! (`region::face`). A node that is not there, or holds nothing of the kind asked, has none.
//!
//! # What is kept
//!
//! Finished planes are kept in memory by their ids, at most [`KEPT_BYTES`], the least recently
//! used let go first. The id of a plane that a region file makes is a digest of its series key,
//! its frame and the settings that make it of the series ([`plane_id`]), by which the region file
//! keeps it ([`keep`]) and looks for it before it makes it again ([`kept`]); the id of a plane
//! moved by a stabilizer is a digest of that id and the matrix, by which it is kept here. So a
//! frame drawn again (a pause, a redraw, Highlight) neither makes nor moves its planes twice.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use columbina_compose::grade::effects::PlaneKind;
use columbina_compose::plane::{Plane, PlaneFormat};
use columbina_model::fusion::NodeKind as FusionKind;
use columbina_model::grade::ai::{
    FaceRefinement, MagicMask, NodeEffect, ObjectRemoval, Quality, Relight,
};
use columbina_model::stabilize::Matrix;
use columbina_model::{Clip, Media, Project};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::video_ai::draw::{Found, Wanted};
use crate::video_ai::region;
use crate::video_ai::store::SeriesKey;
use crate::video_ai::Hooks;

/// What a plane is asked for: a node of a clip, the kind of plane, the source frame that the
/// layer shows and the matrix of its stabilizer.
#[allow(
    dead_code,
    reason = "the project, the timeline, the media, the frame and what is wanted are read by the \
              region files, which waves 3 and 4 write"
)]
pub struct PlaneAsk<'a> {
    pub project: &'a Project,
    /// The id of the timeline that the clip is on.
    pub timeline: &'a str,
    pub clip: &'a Clip,
    /// The id of the node: of the clip's grade, or (with `fusion`) of its composition.
    pub node: &'a str,
    /// Whether `node` is a node of the clip's composition (§14.5), else of its own grade.
    pub fusion: bool,
    /// The media of the clip's source.
    pub media: &'a Media,
    /// The source frame that the layer shows: of the picture nearer to it, where its frame lies
    /// between two.
    pub frame: i64,
    /// The layer's stabilize matrix (`resolve::Layer.stabilize`, in shares of the picture), where
    /// its stabilizer moves the picture.
    pub stabilize: Option<Matrix>,
    pub kind: PlaneKind,
    pub wanted: Wanted,
}

/// What a node holds that a plane of a kind is made by: the settings that the region file of the
/// kind is asked with.
#[derive(Clone, Copy, Debug)]
enum Made<'a> {
    /// The matte of a Magic Mask: of a corrector's, or of the mask of Fusion's Magic Mask.
    Mask(&'a MagicMask),
    /// The depth of a Depth Map, or of a Relight for the distance of its lights, of this quality.
    Depth(Quality),
    /// The normals of the surfaces of a Relight.
    Normals(&'a Relight),
    /// The fill of an Object Removal.
    Fill(&'a ObjectRemoval),
    /// The regions or the details of a face, of a Face Refinement.
    Face(&'a FaceRefinement),
}

/// The plane that `ask` asks for at its frame: `Ready`; `Pending`, a model's result not made yet
/// (in a preview the frame is provisional and the job is asked as the engine's own; an export
/// makes it there and then), and at once while the hooks are off; or `Off`, nothing there (a
/// grade's node on a clip with a composition of its own, a node that holds nothing of the kind,
/// a frame that a track did not reach).
#[must_use]
pub fn plane(hooks: &Hooks, ask: &PlaneAsk<'_>) -> Found<Arc<Plane>> {
    if hooks.parts().is_none() {
        return Found::Pending;
    }
    planed(ask, &|made| asked(hooks, ask, made))
}

/// An absent manual matte, face or removal fill is off, but a later analysis job can fill it without changing the
/// project. Its preview stays out of the render cache and watches derived writes for a redraw.
/// No analysis job is requested by this observation.
#[must_use]
pub(crate) fn watch_off(ask: &PlaneAsk<'_>) -> bool {
    ask.wanted == Wanted::Preview
        && (ask.fusion || ask.clip.fusion.is_none())
        && match made_of(ask) {
            Some(Made::Mask(mask)) => !mask.objects.is_empty(),
            Some(Made::Face(face)) => face.face.is_some(),
            Some(Made::Fill(_)) => true,
            _ => false,
        }
}

/// What [`plane`] gives once the hooks are on, `region` asking the region file of the kind for
/// the plane that the node's settings make; a plane that it gives moved by the layer's
/// stabilizer.
fn planed<'a>(
    ask: &PlaneAsk<'a>,
    region: &dyn Fn(Made<'a>) -> Found<Arc<Plane>>,
) -> Found<Arc<Plane>> {
    if !ask.fusion && ask.clip.fusion.is_some() {
        return Found::Off;
    }
    let Some(made) = made_of(ask) else {
        return Found::Off;
    };
    match region(made) {
        Found::Ready(plane) => Found::Ready(placed(plane, ask.stabilize)),
        other => other,
    }
}

/// What the node that `ask` names holds that a plane of its kind is made by; none where the node
/// is not there, or holds nothing of that kind.
fn made_of<'a>(ask: &PlaneAsk<'a>) -> Option<Made<'a>> {
    let clip: &'a Clip = ask.clip;
    if ask.fusion {
        let node = clip
            .fusion
            .as_ref()?
            .nodes
            .iter()
            .find(|node| node.id == ask.node)?;
        return match (&node.kind, ask.kind) {
            (FusionKind::MagicMask(magic), PlaneKind::Mask) => Some(Made::Mask(&magic.mask)),
            (FusionKind::DepthMap(depth), PlaneKind::Depth) => Some(Made::Depth(depth.quality)),
            (FusionKind::Relight(relight), PlaneKind::Depth) => Some(Made::Depth(relight.quality)),
            (FusionKind::Relight(relight), PlaneKind::Normals) => Some(Made::Normals(relight)),
            (FusionKind::ObjectRemoval(removal), PlaneKind::Fill) => Some(Made::Fill(removal)),
            _ => None,
        };
    }
    let corrector = clip
        .grade
        .nodes
        .iter()
        .find(|node| node.id == ask.node)?
        .as_corrector()?;
    match (ask.kind, &corrector.effect) {
        (PlaneKind::Mask, _) => corrector.magic_mask.as_ref().map(Made::Mask),
        (PlaneKind::Depth, Some(NodeEffect::DepthMap(depth))) => Some(Made::Depth(depth.quality)),
        (PlaneKind::Depth, Some(NodeEffect::Relight(relight))) => {
            Some(Made::Depth(relight.quality))
        }
        (PlaneKind::Normals, Some(NodeEffect::Relight(relight))) => Some(Made::Normals(relight)),
        (PlaneKind::Fill, Some(NodeEffect::ObjectRemoval(removal))) => Some(Made::Fill(removal)),
        (
            PlaneKind::FaceRegions | PlaneKind::FaceDetail,
            Some(NodeEffect::FaceRefinement(face)),
        ) => Some(Made::Face(face)),
        _ => None,
    }
}

/// The plane of `made` asked of its region file.
fn asked(hooks: &Hooks, ask: &PlaneAsk<'_>, made: Made<'_>) -> Found<Arc<Plane>> {
    match made {
        Made::Mask(mask) => region::magic_mask::plane(hooks, ask, mask),
        Made::Depth(quality) => region::depth::depth_plane(hooks, ask, quality),
        Made::Normals(relight) => region::depth::normals_plane(hooks, ask, relight),
        Made::Fill(removal) => region::removal::plane(hooks, ask, removal),
        Made::Face(face) => region::face::plane(hooks, ask, face),
    }
}

// ---------------------------------------------------------------------------------------------
// Moved by the stabilizer
// ---------------------------------------------------------------------------------------------

/// `plane` where the layer's stabilizer puts it: moved by `stabilize` as the stabilizer moves
/// the picture, and kept in memory by its id and the matrix; as it is where the stabilizer moves
/// nothing, or where its matrix cannot be undone (the stabilizer then moves nothing either).
fn placed(plane: Arc<Plane>, stabilize: Option<Matrix>) -> Arc<Plane> {
    let Some(matrix) = stabilize.filter(columbina_model::stabilize::moves) else {
        return plane;
    };
    let id = moved_id(plane.id, &matrix);
    if let Some(moved) = kept(id) {
        return moved;
    }
    let Some(moved) = moved(&plane, &matrix, id) else {
        return plane;
    };
    let moved = Arc::new(moved);
    keep(&moved);
    moved
}

/// The id of the plane `id` moved by `matrix`: a digest of the two.
fn moved_id(id: u64, matrix: &Matrix) -> u64 {
    let mut hash = Sha256::new();
    hash.update(b"moved");
    hash.update(id.to_le_bytes());
    for cell in matrix.iter().flatten() {
        hash.update(cell.to_bits().to_le_bytes());
    }
    first_word(&hash.finalize())
}

/// `plane` moved as the stabilizer moves the picture by `matrix` (in shares of the picture): each
/// pixel of what it gives is the plane where the inverse of the matrix puts that pixel's centre,
/// between the plane's four nearest pixels, and nothing (every channel 0) where that is beyond the
/// plane, as a pixel that the stabilizer moves no picture over is transparent. Of the size and
/// format of `plane`, its id `id`. None where the matrix cannot be undone or `plane` is not whole.
#[allow(
    clippy::cast_precision_loss,
    reason = "places of pixels of a plane, far within 2^52"
)]
fn moved(plane: &Plane, matrix: &Matrix, id: u64) -> Option<Plane> {
    if !plane.is_whole() {
        return None;
    }
    let back = inverse(matrix)?;
    let (width, height) = (plane.width as usize, plane.height as usize);
    let channels = channels(plane.format);
    let read = |x: usize, y: usize, channel: usize| -> f32 {
        value(plane, (y * width + x) * channels + channel)
    };
    let mut values = vec![0.0_f32; width * height * channels];
    for y in 0..height {
        for x in 0..width {
            let centre = [
                (x as f64 + 0.5) / width as f64,
                (y as f64 + 0.5) / height as f64,
            ];
            let Some([u, v]) = applied(&back, centre) else {
                continue;
            };
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            let (left, right, across) = between(u * width as f64 - 0.5, width);
            let (top, bottom, down) = between(v * height as f64 - 0.5, height);
            for channel in 0..channels {
                let upper = mix(read(left, top, channel), read(right, top, channel), across);
                let lower = mix(
                    read(left, bottom, channel),
                    read(right, bottom, channel),
                    across,
                );
                values[(y * width + x) * channels + channel] = mix(upper, lower, down);
            }
        }
    }
    Some(Plane {
        id,
        width: plane.width,
        height: plane.height,
        format: plane.format,
        bytes: encoded(&values, plane.format).into(),
    })
}

/// The two pixels of a row (or a column) of `count` about `place` (in pixels from the centre of
/// the first), each held within the row, and how far from the first to the second it lies.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a place within a plane, of at most what the card takes"
)]
fn between(place: f64, count: usize) -> (usize, usize, f32) {
    let last = count.saturating_sub(1);
    let base = place.floor();
    let first = (base.max(0.0) as usize).min(last);
    let second = ((base + 1.0).max(0.0) as usize).min(last);
    (first, second, (place - base) as f32)
}

/// From `a` to `b` by `t`.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How many channels a pixel of `format` has.
fn channels(format: PlaneFormat) -> usize {
    match format {
        PlaneFormat::R8 | PlaneFormat::R16Float => 1,
        PlaneFormat::Rgba8 | PlaneFormat::Rgba16Float => 4,
    }
}

/// The value of channel `at` of `plane` (counting the channels of all its pixels, one after
/// another): of 8 bits from 0 to 1, or a half float.
fn value(plane: &Plane, at: usize) -> f32 {
    match plane.format {
        PlaneFormat::R8 | PlaneFormat::Rgba8 => f32::from(plane.bytes[at]) / 255.0,
        PlaneFormat::R16Float | PlaneFormat::Rgba16Float => {
            let bytes = [plane.bytes[at * 2], plane.bytes[at * 2 + 1]];
            columbina_media::photo::float_of_half(u16::from_le_bytes(bytes))
        }
    }
}

/// `values`, channels one after another, as the bytes of a plane of `format`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share of 0 to 1 made 8 bits"
)]
fn encoded(values: &[f32], format: PlaneFormat) -> Vec<u8> {
    match format {
        PlaneFormat::R8 | PlaneFormat::Rgba8 => values
            .iter()
            .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
        PlaneFormat::R16Float | PlaneFormat::Rgba16Float => values
            .iter()
            .flat_map(|value| columbina_media::photo::half(*value).to_le_bytes())
            .collect(),
    }
}

/// The inverse of `m`; none where it flattens the plane, or is not of finite numbers.
fn inverse(m: &Matrix) -> Option<Matrix> {
    // Each cell of the adjugate is the cofactor of the cell across the diagonal from it: of the
    // rows and columns that follow that cell's round, which gives its sign too.
    let mut adjugate = [[0.0; 3]; 3];
    for (row, cells) in adjugate.iter_mut().enumerate() {
        for (column, cell) in cells.iter_mut().enumerate() {
            let (r0, r1) = ((column + 1) % 3, (column + 2) % 3);
            let (c0, c1) = ((row + 1) % 3, (row + 2) % 3);
            *cell = m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
        }
    }
    let determinant =
        m[0][0] * adjugate[0][0] + m[0][1] * adjugate[1][0] + m[0][2] * adjugate[2][0];
    if !determinant.is_finite() || determinant.abs() < 1e-12 {
        return None;
    }
    let inverse = adjugate.map(|row| row.map(|cell| cell / determinant));
    inverse
        .iter()
        .flatten()
        .all(|cell| cell.is_finite())
        .then_some(inverse)
}

/// Where `m` puts the point `[x, y]` (taken as `[x, y, 1]`, divided by what the third row makes
/// of it); none where that is 0.
fn applied(m: &Matrix, [x, y]: [f64; 2]) -> Option<[f64; 2]> {
    let w = m[2][0] * x + m[2][1] * y + m[2][2];
    if !w.is_finite() || w.abs() < 1e-12 {
        return None;
    }
    Some([
        (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
        (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
    ])
}

// ---------------------------------------------------------------------------------------------
// Kept in memory
// ---------------------------------------------------------------------------------------------

/// The most bytes of planes kept in memory.
pub const KEPT_BYTES: usize = 128 << 20;

/// The id of the plane made of item `frame` of the series `series` by `settings`, the settings
/// that make a plane of the series' item (Smart Refine, Matte Finesse, the parts of people, the
/// levels of a depth): a digest of the three, which a region file gives its plane as its id
/// ([`Plane::id`]), keeps it by ([`keep`]) and looks for it by ([`kept`]).
#[allow(
    dead_code,
    reason = "the region files make the ids of their planes by it, from wave 3 on"
)]
#[must_use]
pub fn plane_id(series: SeriesKey, frame: i64, settings: &Value) -> u64 {
    let mut hash = Sha256::new();
    hash.update(b"plane");
    hash.update(series.0);
    hash.update(frame.to_le_bytes());
    hash.update(settings.to_string().as_bytes());
    first_word(&hash.finalize())
}

/// A plane kept in memory by its id ([`keep`]), now the most recently used.
#[must_use]
pub fn kept(id: u64) -> Option<Arc<Plane>> {
    memory()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(id)
}

/// Keep `plane` in memory by its id, as the most recently used: at most [`KEPT_BYTES`] of planes
/// are kept, the least recently used let go first.
pub fn keep(plane: &Arc<Plane>) {
    memory()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .put(plane, KEPT_BYTES);
}

/// The planes kept in memory, for every engine of the process: their ids are digests of what
/// they are, so that two engines that ask for one ask for the same.
fn memory() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
}

/// Planes kept by their ids, with when each was last used.
#[derive(Default)]
struct Kept {
    planes: HashMap<u64, (Arc<Plane>, u64)>,
    bytes: usize,
    /// The count of uses, which says when each was last used.
    clock: u64,
}

impl Kept {
    /// The plane of `id`, now the most recently used.
    fn get(&mut self, id: u64) -> Option<Arc<Plane>> {
        self.clock += 1;
        let (plane, used) = self.planes.get_mut(&id)?;
        *used = self.clock;
        Some(Arc::clone(plane))
    }

    /// Keep `plane` by its id, as the most recently used, and let go of the least recently used
    /// while they take more than `room` bytes. One larger than `room` is not kept.
    fn put(&mut self, plane: &Arc<Plane>, room: usize) {
        let size = plane.bytes.len();
        if size > room {
            return;
        }
        self.clock += 1;
        if let Some((old, _)) = self
            .planes
            .insert(plane.id, (Arc::clone(plane), self.clock))
        {
            self.bytes -= old.bytes.len();
        }
        self.bytes += size;
        while self.bytes > room {
            let Some(oldest) = self
                .planes
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(id, _)| *id)
            else {
                break;
            };
            if let Some((gone, _)) = self.planes.remove(&oldest) {
                self.bytes -= gone.bytes.len();
            }
        }
    }
}

/// The first 8 bytes of a digest, as a number.
fn first_word(digest: &[u8]) -> u64 {
    let mut word = [0_u8; 8];
    word.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(word)
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_model::grade::ai::{DepthMap, MaskClick, MaskObject};
    use columbina_model::grade::{Grade, Link, Node, NodeKind, Port, OUTPUT, SOURCE};
    use columbina_model::Composition;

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

    /// The sample's project, its clip `c1` graded by one corrector `n1` set by `set`.
    fn project(set: impl FnOnce(&mut columbina_model::grade::Corrector)) -> Project {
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
        let mut project = Project::sample();
        project.timelines[0].tracks[0].clips[0].grade = Grade {
            nodes: vec![node],
            links: vec![link(SOURCE, "n1"), link("n1", OUTPUT)],
        };
        project
    }

    /// What is asked of node `node` of clip `c1` of `project`, of `kind` at frame 12.
    fn ask<'a>(project: &'a Project, node: &'a str, kind: PlaneKind) -> PlaneAsk<'a> {
        PlaneAsk {
            project,
            timeline: "t1",
            clip: &project.timelines[0].tracks[0].clips[0],
            node,
            fusion: false,
            media: &project.media[0],
            frame: 12,
            stabilize: None,
            kind,
            wanted: Wanted::Preview,
        }
    }

    /// A plane of `width` × `height` R8 of `bytes`.
    fn plane_of(id: u64, width: u32, height: u32, bytes: Vec<u8>) -> Arc<Plane> {
        Arc::new(Plane {
            id,
            width,
            height,
            format: PlaneFormat::R8,
            bytes: bytes.into(),
        })
    }

    #[test]
    fn while_the_hooks_are_off_a_plane_is_pending_at_once() {
        let project = project(|c| c.magic_mask = Some(mask()));
        let asked = ask(&project, "n1", PlaneKind::Mask);
        assert!(matches!(plane(&Hooks::default(), &asked), Found::Pending));
        // Whatever the node holds.
        let asked = ask(&project, "n1", PlaneKind::Depth);
        assert!(matches!(plane(&Hooks::default(), &asked), Found::Pending));
    }

    #[test]
    fn a_node_of_the_grade_of_a_clip_with_a_composition_of_its_own_has_no_plane() {
        let mut project = project(|c| c.magic_mask = Some(mask()));
        project.timelines[0].tracks[0].clips[0].fusion = Some(Composition::default());
        let asked = ask(&project, "n1", PlaneKind::Mask);
        let found = planed(&asked, &|_| panic!("no region file is asked"));
        assert!(matches!(found, Found::Off));
    }

    #[test]
    fn a_node_of_a_composition_is_given_the_plane_of_its_settings() {
        let mut project = project(|_| {});
        let mut composition = Composition::default();
        composition.nodes.push(columbina_model::fusion::Node::new(
            "mm",
            columbina_model::fusion::Kind::MagicMask,
        ));
        project.timelines[0].tracks[0].clips[0].fusion = Some(composition);
        let mut asked = ask(&project, "mm", PlaneKind::Mask);
        asked.fusion = true;
        let made = plane_of(1, 1, 1, vec![255]);
        let found = planed(&asked, &|settings| match settings {
            Made::Mask(_) => Found::Ready(Arc::clone(&made)),
            other => panic!("the mask is asked, not {other:?}"),
        });
        assert!(matches!(found, Found::Ready(given) if Arc::ptr_eq(&given, &made)));
        // A kind that the node does not make.
        asked.kind = PlaneKind::Depth;
        let found = planed(&asked, &|_| panic!("no region file is asked"));
        assert!(matches!(found, Found::Off));
    }

    #[test]
    fn the_settings_that_make_a_plane_are_read_from_the_node_by_the_kind_asked() {
        let masked = project(|c| c.magic_mask = Some(mask()));
        assert!(matches!(
            made_of(&ask(&masked, "n1", PlaneKind::Mask)),
            Some(Made::Mask(_))
        ));
        assert!(made_of(&ask(&masked, "n1", PlaneKind::Depth)).is_none());
        assert!(made_of(&ask(&masked, "n9", PlaneKind::Mask)).is_none());
        let lit = project(|c| {
            c.effect = Some(NodeEffect::Relight(Box::default()));
        });
        assert!(matches!(
            made_of(&ask(&lit, "n1", PlaneKind::Normals)),
            Some(Made::Normals(_))
        ));
        assert!(matches!(
            made_of(&ask(&lit, "n1", PlaneKind::Depth)),
            Some(Made::Depth(Quality::Better))
        ));
        assert!(made_of(&ask(&lit, "n1", PlaneKind::Mask)).is_none());
        let deep = project(|c| {
            c.effect = Some(NodeEffect::DepthMap(DepthMap {
                quality: Quality::Faster,
                ..DepthMap::default()
            }));
        });
        assert!(matches!(
            made_of(&ask(&deep, "n1", PlaneKind::Depth)),
            Some(Made::Depth(Quality::Faster))
        ));
        assert!(made_of(&ask(&deep, "n1", PlaneKind::Fill)).is_none());
        let face = project(|c| {
            c.effect = Some(NodeEffect::FaceRefinement(Box::default()));
        });
        for kind in [PlaneKind::FaceRegions, PlaneKind::FaceDetail] {
            assert!(matches!(
                made_of(&ask(&face, "n1", kind)),
                Some(Made::Face(_))
            ));
        }
    }

    #[test]
    fn the_plane_of_a_stabilized_clip_is_moved_by_its_matrix() {
        let project = project(|c| c.magic_mask = Some(mask()));
        let mut asked = ask(&project, "n1", PlaneKind::Mask);
        // One bright pixel of four across, the second.
        let made = plane_of(7, 4, 1, vec![0, 255, 0, 0]);
        // The stabilizer puts each point a quarter of the width to the right.
        asked.stabilize = Some([[1.0, 0.0, 0.25], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        let Found::Ready(shifted) = planed(&asked, &|_| Found::Ready(Arc::clone(&made))) else {
            panic!("a plane");
        };
        assert_eq!(&*shifted.bytes, &[0, 0, 255, 0]);
        assert_ne!(shifted.id, made.id);
        // Kept by its id and its matrix: asked again, it is not moved again.
        let Found::Ready(again) = planed(&asked, &|_| Found::Ready(Arc::clone(&made))) else {
            panic!("a plane");
        };
        assert!(Arc::ptr_eq(&again, &shifted));
        // A stabilizer that moves nothing, or whose matrix cannot be undone, leaves it.
        for matrix in [
            columbina_model::stabilize::IDENTITY,
            [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        ] {
            asked.stabilize = Some(matrix);
            let Found::Ready(left) = planed(&asked, &|_| Found::Ready(Arc::clone(&made))) else {
                panic!("a plane");
            };
            assert!(Arc::ptr_eq(&left, &made));
        }
    }

    #[test]
    fn a_plane_moved_beyond_the_picture_is_nothing_there_and_halves_are_moved_as_halves() {
        // Moved half the width to the left: the right half comes of nothing.
        let shift = [[1.0, 0.0, -0.5], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let made = plane_of(8, 4, 1, vec![10, 20, 30, 40]);
        let shifted = moved(&made, &shift, 9).expect("a matrix that can be undone");
        assert_eq!(&*shifted.bytes, &[30, 40, 0, 0]);
        assert_eq!(shifted.id, 9);
        // A half float of 0.5 at each pixel stays 0.5 where it is moved within the plane.
        let half = columbina_media::photo::half(0.5).to_le_bytes();
        let halves = Plane {
            id: 10,
            width: 2,
            height: 2,
            format: PlaneFormat::R16Float,
            bytes: half.repeat(4).into(),
        };
        let down = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.5], [0.0, 0.0, 1.0]];
        let lowered = moved(&halves, &down, 11).expect("a matrix that can be undone");
        let zero = columbina_media::photo::half(0.0).to_le_bytes();
        assert_eq!(
            &*lowered.bytes,
            [zero, zero, half, half].concat().as_slice()
        );
    }

    #[test]
    fn planes_are_kept_by_id_and_the_least_recently_used_let_go_past_the_room() {
        let mut kept = Kept::default();
        let a = plane_of(1, 4, 1, vec![1; 4]);
        let b = plane_of(2, 4, 1, vec![2; 4]);
        let c = plane_of(3, 4, 1, vec![3; 4]);
        kept.put(&a, 10);
        kept.put(&b, 10);
        // `a` used last, `b` is the least recently used when `c` comes.
        assert!(kept.get(1).is_some());
        kept.put(&c, 10);
        assert!(kept.get(2).is_none());
        assert!(kept.get(1).is_some());
        assert!(kept.get(3).is_some());
        assert_eq!(kept.bytes, 8);
        // One larger than the room is not kept.
        kept.put(&plane_of(4, 4, 3, vec![4; 12]), 10);
        assert!(kept.get(4).is_none());
        // The ids of planes are digests of their series, frames and settings.
        let series = SeriesKey([5; 16]);
        let settings = serde_json::json!({"refine": 0.5});
        assert_eq!(
            plane_id(series, 3, &settings),
            plane_id(series, 3, &settings)
        );
        assert_ne!(
            plane_id(series, 3, &settings),
            plane_id(series, 4, &settings)
        );
        assert_ne!(
            plane_id(series, 3, &settings),
            plane_id(series, 3, &serde_json::json!({"refine": 0.25}))
        );
    }
}
