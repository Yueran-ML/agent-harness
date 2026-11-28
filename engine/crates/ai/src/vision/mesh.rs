//! The regions of a face made of its 478 points, and the smoothing of their tracks, for Face
//! Refinement (§16.2 of the video AI spec).
//!
//! # The regions
//!
//! [`regions`] lays the regions of a face over a picture as two bitmaps of four channels of 8
//! bits, which the code of the effect reads (`FaceRegions` and `FaceDetail`, §11.3). Each region
//! of a feature is a polygon: an outline of the mesh (the eyes, the lips, the opening between
//! them, the brows), or points placed from the mesh in the face's own axes ([`Frame`]) where the
//! mesh has no outline (the forehead, the cheeks, the chin, the band under each eye, the nose,
//! the blush of the cheeks). Each is filled and feathered by [`FEATHER`] of the face's height.
//! The face's own region, which Skin Isolation limits the skin to, is the oval of the mesh made
//! larger or smaller about its middle by Region Size and softened by Region Softness.
//!
//! Two regions that never meet share a channel: [`NEITHER`] (128) where neither is, down to 0
//! where the first is whole and up to 255 where the second is ([`signed`]); so that a sample
//! between two pixels, of one region and of none, is the region's share of the two, as it is of a
//! channel of one region. The channels, each 0 to 255:
//!
//! | bitmap | R | G | B | A |
//! |---|---|---|---|---|
//! | `FaceRegions` | the face's region | the eyes | the lips (−), under the eyes (+) | the opening of the mouth, the teeth (−), the upper eyelids (+) |
//! | `FaceDetail` | the forehead (−), the nose (+) | the cheeks | the chin (−), the blush (+) | across the face (±) |
//!
//! "Across the face" is how far a pixel lies from the line down the face through the bridge of
//! the nose, in half widths of the face, 128 on the line, from 0 (two half widths to the
//! viewer's left) to 255 (two to the right), so that side lighting can be a gradient across the
//! face: the sides of a face are parted "right down the nose" (Reference Manual 20, p. 3538).
//!
//! # The smoothing of a track
//!
//! [`smooth`] smooths the meshes of the consecutive frames of a track, of zero phase (the One
//! Euro filter forward and backward, averaged: [`OneEuro::zero_phase`]), as the research §3.18
//! describes it: each mesh made the pose of the head (its middle, its turn in the picture and its
//! size, by the outer corners of its eyes) and the places of its points about the head, in sizes
//! of the head; the pose smoothed much, and the places about it little, their cutoff rising fast
//! with their speed, so that a blink or the shape of a word is kept while the head is steadied.
//! A gap of at most [`FILLED`] frames between two found is filled between them first.
//!
//! # Corrections by hand
//!
//! [`keyed`] gives the places that the corrections by hand put the landmarks at a frame, and
//! [`laid`] lays them over the mesh that the track found: each correction holds at its frame;
//! with Interpolate (Keyframed), a landmark goes between two of its corrections by frame.

use std::f64::consts::{PI, TAU};

use columbina_model::grade::ai::FaceKey;
use columbina_model::photo_analysis::mesh as landmark;

use crate::filter::OneEuro;

/// How many points the mesh of a face has: 468 of the face, then 10 of the irises.
pub const POINTS: usize = 478;

/// How many of them are of the face, before those of the irises: the middle of a head is theirs.
const FACE_POINTS: usize = 468;

/// The width of the edge of the region of a feature, a share of the face's height (§16.2).
pub const FEATHER: f64 = 0.02;

/// The code of a channel of two regions where neither is ([`signed`]).
pub const NEITHER: u8 = 128;

/// The most frames missing between two in which the face was found that [`smooth`] fills.
pub const FILLED: usize = 2;

/// The share of the distance between the outer corners of the eyes that the distance between the
/// middles of the irises is taken to be where a mesh's irises are not found apart: some 63 mm of
/// some 90 mm.
const IRISES_OF_CORNERS: f64 = 0.7;

/// A point of a mesh: x and y in units of length that are the same across and down (pixels of a
/// picture, or shares of its height), and z, its depth, in the same units.
pub type Point = [f64; 3];

// ---------------------------------------------------------------------------------------------
// The places of points of the mesh
// ---------------------------------------------------------------------------------------------

/// The outer corner of the right eye (on the viewer's left) and of the left eye.
const OUTER_CORNERS: [usize; 2] = [landmark::RIGHT_EYE[0], landmark::LEFT_EYE[0]];

/// The inner corner of the right eye and of the left eye.
const INNER_CORNERS: [usize; 2] = [landmark::RIGHT_EYE[8], landmark::LEFT_EYE[8]];

/// The right corner of the mouth (on the viewer's left) and the left.
const MOUTH_CORNERS: [usize; 2] = [landmark::OUTER_LIPS[0], landmark::OUTER_LIPS[10]];

/// The sides of the face, right and left.
const SIDES: [usize; 2] = [landmark::RIGHT_SIDE, landmark::LEFT_SIDE];

/// Of each eye's outline (the lists of `photo_analysis::mesh`: its lower lid from its outer
/// corner to its inner, then its upper lid from the outer side to the inner), the points of the
/// lower lid.
const LOWER_LID: usize = 9;

/// Of each brow's list (its lower edge from its outer end, then its upper edge), the points of
/// its lower edge.
const BROW_LOWER: usize = 5;

/// An eye's outline as a loop: its lower lid, then its upper lid back from the inner corner.
fn eye_loop(eye: &[usize; 16]) -> Vec<usize> {
    let mut round: Vec<usize> = eye[..LOWER_LID].to_vec();
    round.extend(eye[LOWER_LID..].iter().rev());
    round
}

/// An eye's upper lid from its outer corner to its inner.
fn upper_lid(eye: &[usize; 16]) -> Vec<usize> {
    let mut lid = vec![eye[0]];
    lid.extend(&eye[LOWER_LID..]);
    lid.push(eye[LOWER_LID - 1]);
    lid
}

// ---------------------------------------------------------------------------------------------
// The face's axes
// ---------------------------------------------------------------------------------------------

/// The axes of a face in a picture, which the regions that are no outline of the mesh are placed
/// in, and its sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Across the face as it is seen, from the outer corner of its right eye (on the viewer's
    /// left) to that of its left: a unit vector.
    pub across: [f64; 2],
    /// Down the face: `across` turned a quarter clockwise as the picture is seen (y down).
    pub down: [f64; 2],
    /// The distance between the middles of the irises: the unit of [`Frame::at`].
    pub eyes: f64,
    /// The height of the face, from the top of its forehead to the bottom of its chin.
    pub height: f64,
    /// Half the width of the face, between its sides.
    pub half_width: f64,
    /// The bridge of the nose, which the line down the face that parts its sides goes through.
    pub bridge: [f64; 2],
}

impl Frame {
    /// The axes of the face whose points are `points` (x and y in units that are the same across
    /// and down); none of fewer than [`POINTS`] points, or of a face of no size.
    #[must_use]
    pub fn of(points: &[[f64; 2]]) -> Option<Frame> {
        if points.len() < POINTS {
            return None;
        }
        let corners = minus(points[OUTER_CORNERS[1]], points[OUTER_CORNERS[0]]);
        let span = length(corners);
        if !(span.is_finite() && span > 0.0) {
            return None;
        }
        let across = scaled(corners, 1.0 / span);
        let down = [-across[1], across[0]];
        let irises = distance(
            points[landmark::RIGHT_IRIS[0]],
            points[landmark::LEFT_IRIS[0]],
        );
        let eyes = if irises.is_finite() && irises > 0.25 * span {
            irises
        } else {
            IRISES_OF_CORNERS * span
        };
        let height = distance(points[landmark::FOREHEAD], points[landmark::CHIN]);
        let half_width = 0.5 * distance(points[SIDES[0]], points[SIDES[1]]);
        let sized = |value: f64| value.is_finite() && value > 0.0;
        if !(sized(height) && sized(half_width)) {
            return None;
        }
        Some(Frame {
            across,
            down,
            eyes,
            height,
            half_width,
            bridge: points[landmark::NOSE_BRIDGE],
        })
    }

    /// The point `across` and `down` eye distances ([`Frame::eyes`]) from `from`, along the face's
    /// axes.
    #[must_use]
    pub fn at(&self, from: [f64; 2], across: f64, down: f64) -> [f64; 2] {
        [
            from[0] + (across * self.across[0] + down * self.down[0]) * self.eyes,
            from[1] + (across * self.across[1] + down * self.down[1]) * self.eyes,
        ]
    }

    /// How far `point` lies across and down from `from`, in eye distances.
    #[must_use]
    pub fn place(&self, from: [f64; 2], point: [f64; 2]) -> [f64; 2] {
        let apart = minus(point, from);
        [
            dot(apart, self.across) / self.eyes,
            dot(apart, self.down) / self.eyes,
        ]
    }

    /// How far across the face `point` lies from the line down it through the bridge of the
    /// nose, in half widths of the face: below 0 on the viewer's left.
    #[must_use]
    pub fn side(&self, point: [f64; 2]) -> f64 {
        dot(minus(point, self.bridge), self.across) / self.half_width
    }
}

// ---------------------------------------------------------------------------------------------
// The regions
// ---------------------------------------------------------------------------------------------

/// How the face's own region is drawn: Skin Isolation's Region Size and Region Softness, each 0
/// to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// Region Size: the oval of the mesh made 0.7 times as large at 0, as it is (a little larger)
    /// at 0.5, and 1.5 times at 1.
    pub size: f64,
    /// Region Softness: the width of its edge, from 2 % of the face's height at 0 to 32 % at 1.
    pub softness: f64,
}

impl Limit {
    /// Skin Isolation's own: 0.5 and 0.5.
    pub const DEFAULT: Limit = Limit {
        size: 0.5,
        softness: 0.5,
    };

    /// How many times as large as the oval of the mesh the region is.
    fn scale(self) -> f64 {
        0.7 + 0.8 * self.size.clamp(0.0, 1.0)
    }

    /// The width of its edge, a share of the face's height.
    fn edge(self) -> f64 {
        FEATHER + 0.3 * self.softness.clamp(0.0, 1.0)
    }
}

impl Default for Limit {
    fn default() -> Self {
        Limit::DEFAULT
    }
}

/// The two bitmaps of the regions of a face ([`regions`]), `width × height` pixels each, row
/// after row from the top, of R, G, B and A of 8 bits as the table of the module lays them.
#[derive(Clone, Debug, PartialEq)]
pub struct Bitmaps {
    pub width: u32,
    pub height: u32,
    /// `FaceRegions`: the face's region, the eyes, the lips and under the eyes, the teeth and the
    /// upper eyelids.
    pub regions: Vec<[u8; 4]>,
    /// `FaceDetail`: the forehead and the nose, the cheeks, the chin and the blush, across the
    /// face.
    pub detail: Vec<[u8; 4]>,
}

/// The code of a share of a region of 0 to 1, alone in its channel.
#[must_use]
pub fn unsigned(share: f64) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The code of a channel that holds two regions that never meet: [`NEITHER`] where neither is,
/// down to 0 as the share of the first (`negative`) rises to 1, up to 255 as that of the second
/// (`positive`) does.
#[must_use]
pub fn signed(negative: f64, positive: f64) -> u8 {
    let code =
        f64::from(NEITHER) + 127.0 * positive.clamp(0.0, 1.0) - 128.0 * negative.clamp(0.0, 1.0);
    code.round().clamp(0.0, 255.0) as u8
}

/// The share of the first region of a channel of two ([`signed`]) that `code` holds.
#[must_use]
pub fn negative_of(code: u8) -> f64 {
    ((f64::from(NEITHER) - f64::from(code)) / 128.0).clamp(0.0, 1.0)
}

/// The share of the second region of a channel of two ([`signed`]) that `code` holds.
#[must_use]
pub fn positive_of(code: u8) -> f64 {
    ((f64::from(code) - f64::from(NEITHER)) / 127.0).clamp(0.0, 1.0)
}

/// How far across the face, in half widths of it, the code of the channel "across" says: from −2
/// to 2.
#[must_use]
pub fn across_of(code: u8) -> f64 {
    2.0 * (positive_of(code) - negative_of(code))
}

/// The regions of the face whose points are `points` (in pixels of the bitmaps, x right and y
/// down: shares of the picture times `width` and `height`), laid over bitmaps of `width ×
/// height`, the face's own region as `limit` draws it; none of fewer than [`POINTS`] points, of
/// a face of no size, or of bitmaps of no pixels. What lies beyond the bitmaps is left out.
#[must_use]
pub fn regions(points: &[[f64; 2]], width: u32, height: u32, limit: Limit) -> Option<Bitmaps> {
    if width == 0 || height == 0 {
        return None;
    }
    let frame = Frame::of(points)?;
    let shapes = Shapes::of(points, &frame, limit);
    let feature = radius(FEATHER * frame.height);
    let edge = radius(limit.edge() * frame.height);
    // Each region over the pixels that it may reach alone: its polygons and its edge.
    let paint = |polygons: &[&[[f64; 2]]], radius: usize| {
        let mut patch = Patch::new(bounds_of(polygons, radius + 2, width, height));
        for polygon in polygons {
            patch.fill(polygon, 1.0);
        }
        patch.blurred(radius)
    };
    let oval = paint(&[shapes.oval.as_slice()], edge);
    let eyes = paint(
        &[shapes.eyes[0].as_slice(), shapes.eyes[1].as_slice()],
        feature,
    );
    let lips = {
        let reached = bounds_of(&[shapes.lips.as_slice()], feature + 2, width, height);
        let mut patch = Patch::new(reached);
        patch.fill(&shapes.lips, 1.0);
        patch.fill(&shapes.mouth, 0.0);
        patch.blurred(feature)
    };
    let mouth = paint(&[shapes.mouth.as_slice()], feature);
    let lids = paint(
        &[shapes.lids[0].as_slice(), shapes.lids[1].as_slice()],
        feature,
    );
    let under = paint(
        &[shapes.under[0].as_slice(), shapes.under[1].as_slice()],
        feature,
    );
    let forehead = paint(&[shapes.forehead.as_slice()], feature);
    let nose = paint(&[shapes.nose.as_slice()], feature);
    let cheeks = paint(
        &[shapes.cheeks[0].as_slice(), shapes.cheeks[1].as_slice()],
        feature,
    );
    let chin = paint(&[shapes.chin.as_slice()], feature);
    let blush = paint(
        &[shapes.blush[0].as_slice(), shapes.blush[1].as_slice()],
        feature,
    );
    // The pixels that some region reaches: beyond them, every region is nothing.
    let patches = [
        &oval, &eyes, &lips, &mouth, &lids, &under, &forehead, &nose, &cheeks, &chin, &blush,
    ];
    let [x0, y0, x1, y1] = patches
        .iter()
        .map(|patch| patch.bounds)
        .filter(|[x0, y0, x1, y1]| x0 < x1 && y0 < y1)
        .fold([usize::MAX, usize::MAX, 0, 0], |all, [x0, y0, x1, y1]| {
            [
                all[0].min(x0),
                all[1].min(y0),
                all[2].max(x1),
                all[3].max(y1),
            ]
        });
    let pixels = width as usize * height as usize;
    let mut made = Bitmaps {
        width,
        height,
        regions: vec![[0, 0, NEITHER, NEITHER]; pixels],
        detail: vec![[NEITHER, 0, NEITHER, NEITHER]; pixels],
    };
    for y in 0..height as usize {
        for x in 0..width as usize {
            let at = y * width as usize + x;
            let side = frame.side([x as f64 + 0.5, y as f64 + 0.5]);
            made.detail[at][3] = signed((-0.5 * side).max(0.0), (0.5 * side).max(0.0));
            if !((x0..x1).contains(&x) && (y0..y1).contains(&y)) {
                continue;
            }
            let of = |patch: &Patch| f64::from(patch.at(x, y));
            made.regions[at] = [
                unsigned(of(&oval)),
                unsigned(of(&eyes)),
                signed(of(&lips), of(&under)),
                signed(of(&mouth), of(&lids)),
            ];
            made.detail[at][0] = signed(of(&forehead), of(&nose));
            made.detail[at][1] = unsigned(of(&cheeks));
            made.detail[at][2] = signed(of(&chin), of(&blush));
        }
    }
    Some(made)
}

/// The pixels that the regions of `polygons` may reach, `reach` beyond them, within bitmaps of
/// `width × height`: x and y of the first, then those past the last; none of polygons of no
/// finite point.
fn bounds_of(polygons: &[&[[f64; 2]]], reach: usize, width: u32, height: u32) -> [usize; 4] {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for point in polygons.iter().copied().flatten() {
        if point[0].is_finite() && point[1].is_finite() {
            low = [low[0].min(point[0]), low[1].min(point[1])];
            high = [high[0].max(point[0]), high[1].max(point[1])];
        }
    }
    if !(low[0] <= high[0] && low[1] <= high[1]) {
        return [0; 4];
    }
    let reach = reach as f64;
    let clamp = |value: f64, most: u32| value.clamp(0.0, f64::from(most)) as usize;
    [
        clamp((low[0] - reach).floor(), width),
        clamp((low[1] - reach).floor(), height),
        clamp((high[0] + reach).ceil(), width),
        clamp((high[1] + reach).ceil(), height),
    ]
}

/// The radius of the box that feathers an edge `width` wide (in pixels): what it spreads a step
/// over is `2 × radius + 1` pixels.
fn radius(width: f64) -> usize {
    (0.5 * width).round().max(1.0) as usize
}

/// The polygons of the regions of a face, in the units of its points.
struct Shapes {
    /// The face's own region: the oval of the mesh made larger or smaller about its middle.
    oval: Vec<[f64; 2]>,
    /// The right eye's outline and the left's.
    eyes: [Vec<[f64; 2]>; 2],
    /// The outer outline of the lips; the inner one is `mouth`.
    lips: Vec<[f64; 2]>,
    /// The inner outline of the lips: the opening of the mouth, where the teeth show.
    mouth: Vec<[f64; 2]>,
    /// Each upper eyelid: from the upper lid to the lower edge of the brow.
    lids: [Vec<[f64; 2]>; 2],
    /// Each band under an eye.
    under: [Vec<[f64; 2]>; 2],
    forehead: Vec<[f64; 2]>,
    nose: Vec<[f64; 2]>,
    cheeks: [Vec<[f64; 2]>; 2],
    /// The chin, up the sides of the jaw to the height of the mouth (the beard area, p. 3542).
    chin: Vec<[f64; 2]>,
    /// The blush of each cheek: an oval on its cheekbone.
    blush: [Vec<[f64; 2]>; 2],
}

impl Shapes {
    /// The polygons of the face of `points`, whose axes are `frame`, its own region as `limit`
    /// draws it.
    fn of(points: &[[f64; 2]], frame: &Frame, limit: Limit) -> Shapes {
        let of = |list: &[usize]| -> Vec<[f64; 2]> { list.iter().map(|&at| points[at]).collect() };
        let brows = [&landmark::RIGHT_BROW, &landmark::LEFT_BROW];
        let eyes = [&landmark::RIGHT_EYE, &landmark::LEFT_EYE];
        let mouth_level = 0.5
            * (frame.place(frame.bridge, points[MOUTH_CORNERS[0]])[1]
                + frame.place(frame.bridge, points[MOUTH_CORNERS[1]])[1]);
        Shapes {
            oval: scaled_about(&of(&landmark::OVAL), limit.scale()),
            eyes: eyes.map(|eye| of(&eye_loop(eye))),
            lips: of(&landmark::OUTER_LIPS),
            mouth: of(&landmark::INNER_LIPS),
            lids: [0, 1].map(|side| {
                let mut lid = of(&upper_lid(eyes[side]));
                lid.extend(of(&brows[side][..BROW_LOWER]).into_iter().rev());
                lid
            }),
            under: [0, 1].map(|side| under_eye(&of(&eyes[side][..LOWER_LID]), frame)),
            forehead: forehead(points, frame),
            nose: nose(points, frame),
            cheeks: [0, 1].map(|side| cheek(points, frame, side, mouth_level)),
            chin: chin(points, frame, mouth_level),
            blush: [0, 1].map(|side| blush(points, frame, side)),
        }
    }
}

/// `polygon` made `scale` times as large about the mean of its points.
fn scaled_about(polygon: &[[f64; 2]], scale: f64) -> Vec<[f64; 2]> {
    if polygon.is_empty() {
        return Vec::new();
    }
    let count = polygon.len() as f64;
    let middle = polygon.iter().fold([0.0; 2], |sum, point| {
        [sum[0] + point[0] / count, sum[1] + point[1] / count]
    });
    polygon
        .iter()
        .map(|point| {
            [
                middle[0] + (point[0] - middle[0]) * scale,
                middle[1] + (point[1] - middle[1]) * scale,
            ]
        })
        .collect()
}

/// The band under an eye whose lower lid is `lid` (from the outer corner to the inner): from the
/// lid down, deepest under its middle, a quarter of an eye distance and some.
fn under_eye(lid: &[[f64; 2]], frame: &Frame) -> Vec<[f64; 2]> {
    let mut band = lid.to_vec();
    let last = lid.len().saturating_sub(1).max(1) as f64;
    for (at, point) in lid.iter().enumerate().rev() {
        let along = at as f64 / last;
        band.push(frame.at(*point, 0.0, 0.06 + 0.2 * (PI * along).sin()));
    }
    band
}

/// The forehead: the oval of the mesh above the brows, from the viewer's left to the right, then
/// the upper edges of the brows back, a little above them.
fn forehead(points: &[[f64; 2]], frame: &Frame) -> Vec<[f64; 2]> {
    let oval = &landmark::OVAL;
    let tops: Vec<[f64; 2]> = [&landmark::RIGHT_BROW, &landmark::LEFT_BROW]
        .into_iter()
        .flat_map(|brow| brow[BROW_LOWER..].iter().map(|&at| points[at]))
        .collect();
    let level = tops
        .iter()
        .map(|&point| frame.place(frame.bridge, point)[1])
        .sum::<f64>()
        / tops.len() as f64;
    let above = |at: usize| frame.place(frame.bridge, points[oval[at]])[1] < level;
    // The oval from its top (the forehead's point, first in its list), each way while it is
    // above the brows: the way of the falling numbers is towards the viewer's left.
    let half = oval.len() / 2;
    let mut left: Vec<usize> = Vec::new();
    let mut at = 0;
    for _ in 0..half {
        at = (at + oval.len() - 1) % oval.len();
        if !above(at) {
            break;
        }
        left.push(at);
    }
    let mut right: Vec<usize> = vec![0];
    let mut at = 0;
    for _ in 0..half {
        at = (at + 1) % oval.len();
        if !above(at) {
            break;
        }
        right.push(at);
    }
    let mut outline: Vec<[f64; 2]> = left.iter().rev().map(|&at| points[oval[at]]).collect();
    outline.extend(right.iter().map(|&at| points[oval[at]]));
    // The left brow's upper edge from its outer end to its inner, then the right's from its
    // inner end to its outer, each a twentieth of an eye distance above it.
    let raised = |at: usize| frame.at(points[at], 0.0, -0.05);
    outline.extend(
        landmark::LEFT_BROW[BROW_LOWER..]
            .iter()
            .map(|&at| raised(at)),
    );
    outline.extend(
        landmark::RIGHT_BROW[BROW_LOWER..]
            .iter()
            .rev()
            .map(|&at| raised(at)),
    );
    outline
}

/// The nose: from either side of its bridge down to its wings and round under its tip.
fn nose(points: &[[f64; 2]], frame: &Frame) -> Vec<[f64; 2]> {
    let tip = points[landmark::NOSE_TIP];
    vec![
        frame.at(frame.bridge, -0.1, 0.0),
        frame.at(frame.bridge, 0.1, 0.0),
        frame.at(tip, 0.3, -0.05),
        frame.at(tip, 0.18, 0.14),
        frame.at(tip, -0.18, 0.14),
        frame.at(tip, -0.3, -0.05),
    ]
}

/// The cheek of `side` (0 the right, on the viewer's left; 1 the left): from under the eye out to
/// the side of the face, down it to the height of the mouth (`mouth_level` eye distances below
/// the bridge of the nose), in to beside the corner of the mouth, and up beside the nose.
fn cheek(points: &[[f64; 2]], frame: &Frame, side: usize, mouth_level: f64) -> Vec<[f64; 2]> {
    // Away from the middle of the face: to the viewer's left of the right cheek.
    let out = if side == 0 { -1.0 } else { 1.0 };
    let edge = frame.place(frame.bridge, points[SIDES[side]])[0];
    vec![
        frame.at(points[INNER_CORNERS[side]], 0.0, 0.3),
        frame.at(points[OUTER_CORNERS[side]], 0.05 * out, 0.3),
        frame.at(points[SIDES[side]], -0.1 * out, 0.0),
        frame.at(frame.bridge, edge - 0.15 * out, mouth_level),
        frame.at(points[MOUTH_CORNERS[side]], 0.2 * out, -0.05),
        frame.at(points[landmark::NOSE_TIP], 0.42 * out, -0.05),
    ]
}

/// The chin: the jaw below the height of the mouth (`mouth_level`), from the viewer's left round
/// to the right, then back under the lower lip, beside the corners of the mouth.
fn chin(points: &[[f64; 2]], frame: &Frame, mouth_level: f64) -> Vec<[f64; 2]> {
    let jaw = &landmark::JAW;
    let bottom = jaw
        .iter()
        .position(|&at| at == landmark::CHIN)
        .unwrap_or(jaw.len() / 2);
    let below = |at: usize| frame.place(frame.bridge, points[jaw[at]])[1] > mouth_level + 0.05;
    let first = (0..bottom)
        .rev()
        .take_while(|&at| below(at))
        .last()
        .unwrap_or(bottom);
    let last = (bottom + 1..jaw.len())
        .take_while(|&at| below(at))
        .last()
        .unwrap_or(bottom);
    let level_of = |at: usize| {
        let across = frame.place(frame.bridge, points[jaw[at]])[0];
        frame.at(frame.bridge, across, mouth_level)
    };
    let mut outline = vec![level_of(first)];
    outline.extend((first..=last).map(|at| points[jaw[at]]));
    outline.push(level_of(last));
    outline.push(frame.at(points[MOUTH_CORNERS[1]], 0.18, 0.08));
    outline.push(frame.at(points[landmark::LOWER_LIP], 0.0, 0.1));
    outline.push(frame.at(points[MOUTH_CORNERS[0]], -0.18, 0.08));
    outline
}

/// The blush of the cheek of `side`: an oval on the cheekbone, below and a little in from the
/// outer corner of the eye.
fn blush(points: &[[f64; 2]], frame: &Frame, side: usize) -> Vec<[f64; 2]> {
    let inward = if side == 0 { 1.0 } else { -1.0 };
    let middle = frame.at(points[OUTER_CORNERS[side]], 0.1 * inward, 0.55);
    (0..24)
        .map(|step| {
            let turn = TAU * f64::from(step) / 24.0;
            frame.at(middle, 0.3 * turn.cos(), 0.22 * turn.sin())
        })
        .collect()
}

/// Samples of a part of a bitmap, 0 to 1 each, row after row: the pixels from `bounds[0]` to
/// `bounds[2]` across and from `bounds[1]` to `bounds[3]` down (the last of each left out).
#[derive(Clone, Debug)]
struct Patch {
    bounds: [usize; 4],
    data: Vec<f32>,
}

impl Patch {
    /// The patch of `bounds`, 0 everywhere.
    fn new(bounds: [usize; 4]) -> Patch {
        let width = bounds[2].saturating_sub(bounds[0]);
        let height = bounds[3].saturating_sub(bounds[1]);
        Patch {
            bounds,
            data: vec![0.0; width * height],
        }
    }

    /// How many pixels across it is.
    fn width(&self) -> usize {
        self.bounds[2].saturating_sub(self.bounds[0])
    }

    /// How many pixels down it is.
    fn height(&self) -> usize {
        self.bounds[3].saturating_sub(self.bounds[1])
    }

    /// Whether pixel (`x`, `y`) of the bitmap is within it.
    fn holds(&self, x: usize, y: usize) -> bool {
        (self.bounds[0]..self.bounds[2]).contains(&x)
            && (self.bounds[1]..self.bounds[3]).contains(&y)
    }

    /// Its sample at pixel (`x`, `y`) of the bitmap: 0 beyond it.
    fn at(&self, x: usize, y: usize) -> f32 {
        if !self.holds(x, y) {
            return 0.0;
        }
        self.data[(y - self.bounds[1]) * self.width() + (x - self.bounds[0])]
    }

    /// Each sample whose pixel's middle lies inside `polygon` (by the even and odd rule) made
    /// `value`.
    fn fill(&mut self, polygon: &[[f64; 2]], value: f32) {
        if polygon.len() < 3 {
            return;
        }
        let (width, height) = (self.width(), self.height());
        let mut crossings: Vec<f64> = Vec::with_capacity(polygon.len());
        for row in 0..height {
            let y = (self.bounds[1] + row) as f64 + 0.5;
            crossings.clear();
            for (at, from) in polygon.iter().enumerate() {
                let to = polygon[(at + 1) % polygon.len()];
                if (from[1] <= y) != (to[1] <= y) {
                    crossings.push(from[0] + (y - from[1]) * (to[0] - from[0]) / (to[1] - from[1]));
                }
            }
            crossings.sort_by(f64::total_cmp);
            for &[enter, leave] in crossings.as_chunks::<2>().0 {
                // The pixels whose middles, at x + 0.5, lie from `enter` to before `leave`.
                let first = (enter - 0.5).ceil() - self.bounds[0] as f64;
                let past = (leave - 0.5).ceil() - self.bounds[0] as f64;
                let first = first.clamp(0.0, width as f64) as usize;
                let past = past.clamp(0.0, width as f64) as usize;
                for sample in &mut self.data[row * width + first..row * width + past.max(first)] {
                    *sample = value;
                }
            }
        }
    }

    /// It blurred by a box `2 × radius + 1` pixels wide, across and then down, the pixels beyond
    /// its edges taken as those at its edges.
    fn blurred(mut self, radius: usize) -> Patch {
        let (width, height) = (self.width(), self.height());
        if radius == 0 || width == 0 || height == 0 {
            return self;
        }
        let mut line = Vec::with_capacity(width.max(height));
        let mut out = Vec::with_capacity(width.max(height));
        for row in 0..height {
            line.clear();
            line.extend_from_slice(&self.data[row * width..(row + 1) * width]);
            boxed(&line, &mut out, radius);
            self.data[row * width..(row + 1) * width].copy_from_slice(&out);
        }
        for column in 0..width {
            line.clear();
            line.extend((0..height).map(|row| self.data[row * width + column]));
            boxed(&line, &mut out, radius);
            for (row, value) in out.iter().enumerate() {
                self.data[row * width + column] = *value;
            }
        }
        self
    }
}

/// `line` blurred by a box `2 × radius + 1` samples wide into `out`, the samples beyond its ends
/// taken as those at its ends.
fn boxed(line: &[f32], out: &mut Vec<f32>, radius: usize) {
    out.clear();
    let Some(last) = line.len().checked_sub(1) else {
        return;
    };
    let wide = (2 * radius + 1) as f32;
    let sample = |at: isize| line[at.clamp(0, last as isize) as usize];
    let reach = radius as isize;
    let mut sum: f32 = (-reach..=reach).map(sample).sum();
    for at in 0..line.len() as isize {
        out.push(sum / wide);
        sum += sample(at + reach + 1) - sample(at - reach);
    }
}

// ---------------------------------------------------------------------------------------------
// The smoothing of a track
// ---------------------------------------------------------------------------------------------

/// How a track is smoothed ([`smooth`]): the pose of the head, and the places about it, apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Smoothing {
    /// Of the head's middle (in sizes of the head), its turn (in radians) and its size (as its
    /// logarithm).
    pub head: OneEuro,
    /// Of each point's place about the head, in sizes of the head.
    pub landmarks: OneEuro,
}

/// The smoothing of Face Refinement's tracks: the head at 1 Hz where it rests, the places about
/// it at 3 Hz rising by 8 Hz for each size of the head a second that they move (that speed itself
/// smoothed at 4 Hz, so that it rises within a frame or two), so that a blink passes nearly as it
/// was.
pub const SMOOTHING: Smoothing = Smoothing {
    head: OneEuro {
        min_cutoff: 1.0,
        beta: 1.0,
        derivative_cutoff: 1.0,
    },
    landmarks: OneEuro {
        min_cutoff: 3.0,
        beta: 8.0,
        derivative_cutoff: 4.0,
    },
};

/// The pose of a head in a mesh: its middle (of the points of the face), its turn in the picture
/// (of the line between the outer corners of its eyes, in radians, y down) and its size (the
/// length of that line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub middle: [f64; 2],
    pub turn: f64,
    pub size: f64,
}

impl Pose {
    /// The pose of the head of `points`; none of fewer than [`POINTS`] points or of a head of
    /// no size.
    #[must_use]
    pub fn of(points: &[Point]) -> Option<Pose> {
        if points.len() < POINTS {
            return None;
        }
        let count = FACE_POINTS as f64;
        let middle = points[..FACE_POINTS].iter().fold([0.0; 2], |sum, point| {
            [sum[0] + point[0] / count, sum[1] + point[1] / count]
        });
        let [right, left] = OUTER_CORNERS.map(|at| [points[at][0], points[at][1]]);
        let line = minus(left, right);
        let size = length(line);
        (size.is_finite() && size > 0.0).then(|| Pose {
            middle,
            turn: line[1].atan2(line[0]),
            size,
        })
    }

    /// The place of `point` about the head, in sizes of it: the head's turn taken away.
    fn about(&self, point: Point) -> Point {
        let (sin, cos) = self.turn.sin_cos();
        let [x, y] = [point[0] - self.middle[0], point[1] - self.middle[1]];
        [
            (x * cos + y * sin) / self.size,
            (y * cos - x * sin) / self.size,
            point[2] / self.size,
        ]
    }

    /// The point whose place about the head is `place`.
    fn placed(&self, place: Point) -> Point {
        let (sin, cos) = self.turn.sin_cos();
        let [x, y] = [place[0] * self.size, place[1] * self.size];
        [
            self.middle[0] + x * cos - y * sin,
            self.middle[1] + x * sin + y * cos,
            place[2] * self.size,
        ]
    }
}

/// The meshes of a track over consecutive frames, `rate` a second (none where the face was not
/// found), smoothed of zero phase as the module says: first each gap of at most [`FILLED`] frames
/// between two meshes filled between them, then each run of meshes smoothed by `smoothing`. A
/// gap that is longer stays, and parts the runs. The points are in units that are the same
/// across and down.
#[must_use]
pub fn smooth(
    track: &[Option<Vec<Point>>],
    rate: f64,
    smoothing: &Smoothing,
) -> Vec<Option<Vec<Point>>> {
    let mut out = filled(track);
    let rate = if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        25.0
    };
    let mut start = 0;
    while start < out.len() {
        if out[start].is_none() {
            start += 1;
            continue;
        }
        let end = (start..out.len())
            .find(|&at| out[at].is_none())
            .unwrap_or(out.len());
        let smoothed = {
            let run: Vec<&Vec<Point>> = out[start..end].iter().flatten().collect();
            smoothed_run(&run, rate, smoothing)
        };
        if let Some(smoothed) = smoothed {
            for (at, mesh) in smoothed.into_iter().enumerate() {
                out[start + at] = Some(mesh);
            }
        }
        start = end;
    }
    out
}

/// `track` with each gap of at most [`FILLED`] frames between two meshes of as many points
/// filled by meshes between them, by frame.
fn filled(track: &[Option<Vec<Point>>]) -> Vec<Option<Vec<Point>>> {
    let mut out = track.to_vec();
    let mut before: Option<(usize, &Vec<Point>)> = None;
    for (at, found) in track.iter().enumerate() {
        let Some(mesh) = found else {
            continue;
        };
        if let Some((from, start)) = before {
            let gap = at - from - 1;
            if (1..=FILLED).contains(&gap) && start.len() == mesh.len() {
                let missing = out.iter_mut().enumerate().take(at).skip(from + 1);
                for (frame, slot) in missing {
                    let share = (frame - from) as f64 / (at - from) as f64;
                    *slot = Some(between(start, mesh, share));
                }
            }
        }
        before = Some((at, mesh));
    }
    out
}

/// The points `share` of the way from those of `from` to those of `to`, one by one.
fn between(from: &[Point], to: &[Point], share: f64) -> Vec<Point> {
    from.iter()
        .zip(to)
        .map(|(a, b)| [0, 1, 2].map(|axis| a[axis] + (b[axis] - a[axis]) * share))
        .collect()
}

/// A run of meshes of consecutive frames smoothed; none where one of them has no pose (it is
/// then left as it was).
fn smoothed_run(run: &[&Vec<Point>], rate: f64, smoothing: &Smoothing) -> Option<Vec<Vec<Point>>> {
    let poses: Vec<Pose> = run
        .iter()
        .map(|mesh| Pose::of(mesh))
        .collect::<Option<_>>()?;
    let size = poses.iter().map(|pose| pose.size).sum::<f64>() / poses.len() as f64;
    let head = |values: Vec<f64>| smoothing.head.zero_phase(rate, &values);
    let xs = head(poses.iter().map(|pose| pose.middle[0] / size).collect());
    let ys = head(poses.iter().map(|pose| pose.middle[1] / size).collect());
    let turns = head(unwrapped(poses.iter().map(|pose| pose.turn)));
    let sizes = head(poses.iter().map(|pose| pose.size.ln()).collect());
    let steady: Vec<Pose> = (0..poses.len())
        .map(|at| Pose {
            middle: [xs[at] * size, ys[at] * size],
            turn: turns[at],
            size: sizes[at].exp(),
        })
        .collect();
    let places: Vec<Vec<Point>> = run
        .iter()
        .zip(&poses)
        .map(|(mesh, pose)| mesh.iter().map(|&point| pose.about(point)).collect())
        .collect();
    let points = places.first().map_or(0, Vec::len);
    let mut out: Vec<Vec<Point>> = vec![vec![[0.0; 3]; points]; run.len()];
    for point in 0..points {
        for axis in 0..3 {
            let values: Vec<f64> = places.iter().map(|place| place[point][axis]).collect();
            let smoothed = smoothing.landmarks.zero_phase(rate, &values);
            for (frame, value) in smoothed.into_iter().enumerate() {
                out[frame][point][axis] = value;
            }
        }
    }
    for (mesh, pose) in out.iter_mut().zip(&steady) {
        for point in mesh {
            *point = pose.placed(*point);
        }
    }
    Some(out)
}

/// Turns in radians, each moved by whole turns to within half a turn of the one before it.
fn unwrapped(turns: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for turn in turns {
        let next = match out.last() {
            Some(&before) => turn - TAU * ((turn - before) / TAU).round(),
            None => turn,
        };
        out.push(next);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Corrections by hand
// ---------------------------------------------------------------------------------------------

/// The places, in shares of the upright picture, that the corrections by hand give the landmarks
/// at source frame `frame`, one for each of the [`POINTS`]: of a landmark that has a correction
/// at the frame, that correction's; with `interpolate` (Interpolate, Keyframed), of one that has
/// corrections before and after the frame, the place between the nearest two, by frame; none of
/// the others, whose places the track gives.
#[must_use]
pub fn keyed(corrections: &[FaceKey], interpolate: bool, frame: i64) -> Vec<Option<[f64; 2]>> {
    let mut before: Vec<Option<&FaceKey>> = vec![None; POINTS];
    let mut after: Vec<Option<&FaceKey>> = vec![None; POINTS];
    for key in corrections {
        let at = usize::from(key.landmark);
        if at >= POINTS {
            continue;
        }
        if key.frame <= frame && before[at].is_none_or(|kept| kept.frame < key.frame) {
            before[at] = Some(key);
        }
        if key.frame >= frame && after[at].is_none_or(|kept| kept.frame > key.frame) {
            after[at] = Some(key);
        }
    }
    before
        .into_iter()
        .zip(after)
        .map(|keys| match keys {
            (Some(key), _) if key.frame == frame => Some(key.at),
            (Some(first), Some(second)) if interpolate => {
                let share = (frame - first.frame) as f64 / (second.frame - first.frame) as f64;
                Some([0, 1].map(|axis| first.at[axis] + (second.at[axis] - first.at[axis]) * share))
            }
            _ => None,
        })
        .collect()
}

/// The points of a face at a frame: each landmark where the corrections by hand put it
/// (`keyed`, of [`keyed`]), else where the track found it (`tracked`, in the same units); none
/// where a landmark is placed by neither.
#[must_use]
pub fn laid(tracked: Option<&[[f64; 2]]>, keyed: &[Option<[f64; 2]>]) -> Option<Vec<[f64; 2]>> {
    (0..POINTS)
        .map(|at| {
            keyed
                .get(at)
                .copied()
                .flatten()
                .or_else(|| tracked.and_then(|points| points.get(at).copied()))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Vectors of the plane
// ---------------------------------------------------------------------------------------------

fn minus(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn scaled(a: [f64; 2], by: f64) -> [f64; 2] {
    [a[0] * by, a[1] * by]
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn length(a: [f64; 2]) -> f64 {
    a[0].hypot(a[1])
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    length(minus(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------------------------
    // The bounds of this file, all GUESSES: none of these tests has run yet.
    // -----------------------------------------------------------------------------------------

    /// The least share of a region at a point well inside it.
    const INSIDE: f64 = 0.9;

    /// The most share of a region at a point well outside it.
    const OUTSIDE: f64 = 0.05;

    /// How many pixels the width of a feathered edge (from a tenth to nine tenths) may be from
    /// what [`FEATHER`] of the face's height makes it.
    const EDGE_PIXELS: f64 = 3.0;

    /// The least share of a blink's closing that the smoothing keeps, at its middle.
    const BLINK_KEPT: f64 = 0.7;

    /// The most share of the head's jitter that is left after the smoothing.
    const JITTER_LEFT: f64 = 0.5;

    /// The most share of a blink's closing that a smoothing of the whole head as heavy as the
    /// pose's would keep: what [`BLINK_KEPT`] is to be above.
    const BLINK_WIPED: f64 = 0.6;

    /// The pixels of an eye distance in the synthetic faces.
    const EYES: f64 = 60.0;

    /// The middle between the eyes of the synthetic face, in pixels of bitmaps of 400 × 300.
    const MIDDLE: [f64; 2] = [200.0, 120.0];

    /// The point `across` and `down` eye distances from the middle between the eyes of the
    /// synthetic face, which looks straight at the camera.
    fn at(across: f64, down: f64) -> [f64; 2] {
        [MIDDLE[0] + across * EYES, MIDDLE[1] + down * EYES]
    }

    /// Put the points of `list`, in order, round an oval about (`across`, `down`) of half axes
    /// `half` (in eye distances), from the angle `from` (radians, y down) by whole turns over the
    /// list.
    fn round(points: &mut [[f64; 2]], list: &[usize], middle: [f64; 2], half: [f64; 2], from: f64) {
        for (step, &point) in list.iter().enumerate() {
            let angle = from + TAU * step as f64 / list.len() as f64;
            points[point] = at(
                middle[0] + half[0] * angle.cos(),
                middle[1] + half[1] * angle.sin(),
            );
        }
    }

    /// Put an eye's outline: its lower lid from its outer corner (`outer`, across) to its inner
    /// (`inner`), then its upper lid from the outer side to the inner, its gap `open` eye
    /// distances.
    fn eye(points: &mut [[f64; 2]], list: &[usize; 16], outer: f64, inner: f64, open: f64) {
        for (step, &point) in list[..LOWER_LID].iter().enumerate() {
            let along = step as f64 / 8.0;
            points[point] = at(
                outer + (inner - outer) * along,
                0.5 * open * (PI * along).sin(),
            );
        }
        for (step, &point) in list[LOWER_LID..].iter().enumerate() {
            let along = (step + 1) as f64 / 8.0;
            points[point] = at(
                outer + (inner - outer) * along,
                -0.5 * open * (PI * along).sin(),
            );
        }
    }

    /// The points of a synthetic face that looks straight at the camera, its eyes open by `open`
    /// eye distances, in pixels of bitmaps of 400 × 300: the outlines that the regions are made
    /// of placed as a face's are, every other point at the middle of the face.
    fn face(open: f64) -> Vec<[f64; 2]> {
        let mut points = vec![at(0.0, 0.45); POINTS];
        // The oval from the top of the forehead round by the viewer's right: its sides at the
        // height of the eyes and a little below, its chin 1.95 below them.
        round(
            &mut points,
            &landmark::OVAL,
            [0.0, 0.45],
            [1.1, 1.5],
            -PI / 2.0,
        );
        eye(&mut points, &landmark::RIGHT_EYE, -0.72, -0.26, open);
        eye(&mut points, &landmark::LEFT_EYE, 0.72, 0.26, open);
        for (iris, middle) in [(&landmark::RIGHT_IRIS, -0.5), (&landmark::LEFT_IRIS, 0.5)] {
            points[iris[0]] = at(middle, 0.0);
            round(&mut points, &iris[1..], [middle, 0.0], [0.1, 0.1], 0.0);
        }
        for (brow, outer, inner) in [
            (&landmark::RIGHT_BROW, -0.85, -0.2),
            (&landmark::LEFT_BROW, 0.85, 0.2),
        ] {
            for (step, &point) in brow[..BROW_LOWER].iter().enumerate() {
                points[point] = at(outer + (inner - outer) * step as f64 / 4.0, -0.3);
            }
            for (step, &point) in brow[BROW_LOWER..].iter().enumerate() {
                points[point] = at(outer + (inner - outer) * step as f64 / 4.0, -0.42);
            }
        }
        // The lips from the right corner along the lower lip to the left corner and back along
        // the upper lip, the mouth a little open.
        round(
            &mut points,
            &landmark::OUTER_LIPS,
            [0.0, 1.3],
            [0.4, -0.18],
            PI,
        );
        round(
            &mut points,
            &landmark::INNER_LIPS,
            [0.0, 1.3],
            [0.32, -0.1],
            PI,
        );
        points[landmark::NOSE_BRIDGE] = at(0.0, -0.05);
        points[landmark::NOSE_TIP] = at(0.0, 0.85);
        points
    }

    /// The regions of the synthetic face, its eyes open, its own region as at first.
    fn made() -> Bitmaps {
        regions(&face(0.16), 400, 300, Limit::DEFAULT).expect("the regions of a whole face")
    }

    /// The pixel of `regions` at the point `across` and `down` eye distances from the middle
    /// between the eyes: its `FaceRegions` and its `FaceDetail`.
    fn pixel(bitmaps: &Bitmaps, across: f64, down: f64) -> ([u8; 4], [u8; 4]) {
        let [x, y] = at(across, down);
        let index = y as usize * bitmaps.width as usize + x as usize;
        (bitmaps.regions[index], bitmaps.detail[index])
    }

    #[test]
    fn the_loops_of_the_eyes_go_round_each_eye_once() {
        assert_eq!(
            eye_loop(&landmark::RIGHT_EYE),
            [33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246]
        );
        assert_eq!(
            upper_lid(&landmark::LEFT_EYE),
            [263, 466, 388, 387, 386, 385, 384, 398, 362]
        );
    }

    #[test]
    fn regions_on_a_synthetic_mesh_lie_where_its_features_are() {
        let made = made();
        assert_eq!(made.regions.len(), 400 * 300);
        assert_eq!(made.detail.len(), 400 * 300);
        // The middle of the right eye: the eye, and nothing of the regions about it.
        let (regions, _) = pixel(&made, -0.5, 0.0);
        assert!(f64::from(regions[1]) / 255.0 >= INSIDE, "{regions:?}");
        assert!(negative_of(regions[2]) <= OUTSIDE && positive_of(regions[2]) <= OUTSIDE);
        // Under the right eye, and the upper lid of the left.
        let (regions, _) = pixel(&made, -0.5, 0.18);
        assert!(
            positive_of(regions[2]) >= INSIDE,
            "under the eye: {regions:?}"
        );
        let (regions, _) = pixel(&made, 0.5, -0.2);
        assert!(
            positive_of(regions[3]) >= INSIDE,
            "the upper lid: {regions:?}"
        );
        // The lower lip, and the opening of the mouth.
        let (regions, _) = pixel(&made, 0.0, 1.44);
        assert!(negative_of(regions[2]) >= INSIDE, "the lips: {regions:?}");
        assert!(
            negative_of(regions[3]) <= OUTSIDE,
            "no teeth on the lip: {regions:?}"
        );
        let (regions, _) = pixel(&made, 0.0, 1.3);
        assert!(negative_of(regions[3]) >= INSIDE, "the mouth: {regions:?}");
        assert!(
            negative_of(regions[2]) <= OUTSIDE,
            "no lip in the mouth: {regions:?}"
        );
        // The forehead, the nose, a cheek, the chin, the blush.
        let (_, detail) = pixel(&made, 0.0, -0.75);
        assert!(negative_of(detail[0]) >= INSIDE, "the forehead: {detail:?}");
        let (_, detail) = pixel(&made, 0.0, 0.6);
        assert!(positive_of(detail[0]) >= INSIDE, "the nose: {detail:?}");
        let (_, detail) = pixel(&made, -0.75, 0.9);
        assert!(
            f64::from(detail[1]) / 255.0 >= INSIDE,
            "the cheek: {detail:?}"
        );
        let (_, detail) = pixel(&made, 0.0, 1.75);
        assert!(negative_of(detail[2]) >= INSIDE, "the chin: {detail:?}");
        let (_, detail) = pixel(&made, -0.62, 0.55);
        assert!(positive_of(detail[2]) >= INSIDE, "the blush: {detail:?}");
        // The face's own region holds its middle and not the corner of the picture.
        let (regions, _) = pixel(&made, 0.0, 0.45);
        assert!(f64::from(regions[0]) / 255.0 >= INSIDE, "{regions:?}");
        assert_eq!(made.regions[0], [0, 0, NEITHER, NEITHER]);
        assert_eq!(&made.detail[0][..3], &[NEITHER, 0, NEITHER]);
    }

    #[test]
    fn across_the_face_is_measured_from_the_line_down_its_nose() {
        let made = made();
        let (_, on_line) = pixel(&made, 0.0, 0.6);
        assert!((across_of(on_line[3])).abs() < 0.05, "{on_line:?}");
        // The side of the face is a half width from the line: 1.1 eye distances here.
        let (_, right) = pixel(&made, 1.1, 0.45);
        assert!((across_of(right[3]) - 1.0).abs() < 0.05, "{right:?}");
        let (_, left) = pixel(&made, -0.55, 0.45);
        assert!((across_of(left[3]) + 0.5).abs() < 0.05, "{left:?}");
    }

    #[test]
    fn the_edge_of_a_feature_is_feathered_by_two_hundredths_of_the_face_height() {
        let made = made();
        // Down the column through the bridge of the nose, out of the forehead's lower edge
        // between the brows: its share falls from whole to nothing over some 2 % of the face's
        // height (three eye distances here).
        let column = MIDDLE[0] as usize;
        let shares: Vec<f64> = (0..300)
            .map(|y| negative_of(made.detail[y * 400 + column][0]))
            .collect();
        let edge = at(0.0, -0.47)[1] as usize;
        let whole = (edge - 20..edge + 10)
            .filter(|&y| shares[y] > 0.9)
            .last()
            .unwrap();
        let nothing = (whole..edge + 20).find(|&y| shares[y] < 0.1).unwrap();
        let wanted = FEATHER * 3.0 * EYES;
        let width = (nothing - whole) as f64;
        assert!(
            (width - wanted).abs() <= EDGE_PIXELS,
            "{width} for {wanted}"
        );
    }

    #[test]
    fn region_size_and_softness_grow_and_soften_the_face_region() {
        let points = face(0.16);
        let small = regions(
            &points,
            400,
            300,
            Limit {
                size: 0.0,
                softness: 0.0,
            },
        )
        .unwrap();
        let large = regions(
            &points,
            400,
            300,
            Limit {
                size: 1.0,
                softness: 0.0,
            },
        )
        .unwrap();
        let soft = regions(
            &points,
            400,
            300,
            Limit {
                size: 0.5,
                softness: 1.0,
            },
        )
        .unwrap();
        let hard = regions(
            &points,
            400,
            300,
            Limit {
                size: 0.5,
                softness: 0.0,
            },
        )
        .unwrap();
        // Just outside the oval's side, 1.25 eye distances across.
        let (outside_small, _) = pixel(&small, 1.25, 0.45);
        let (outside_large, _) = pixel(&large, 1.25, 0.45);
        assert!(
            outside_small[0] < 13 && outside_large[0] > 242,
            "{outside_small:?} {outside_large:?}"
        );
        // The softer, the more of the region beyond its edge, and the less within it.
        let (beyond_soft, _) = pixel(&soft, 1.45, 0.45);
        let (beyond_hard, _) = pixel(&hard, 1.45, 0.45);
        assert!(
            beyond_soft[0] > beyond_hard[0],
            "{beyond_soft:?} {beyond_hard:?}"
        );
    }

    #[test]
    fn a_mesh_that_is_not_whole_or_of_no_size_makes_no_regions() {
        let points = face(0.16);
        assert_eq!(
            regions(&points[..POINTS - 1], 400, 300, Limit::DEFAULT),
            None
        );
        assert_eq!(regions(&points, 0, 300, Limit::DEFAULT), None);
        let flat = vec![[10.0, 10.0]; POINTS];
        assert_eq!(regions(&flat, 400, 300, Limit::DEFAULT), None);
    }

    #[test]
    fn the_codes_of_two_regions_of_one_channel_are_told_apart() {
        assert_eq!(signed(0.0, 0.0), NEITHER);
        assert_eq!(signed(1.0, 0.0), 0);
        assert_eq!(signed(0.0, 1.0), 255);
        assert_eq!(negative_of(NEITHER), 0.0);
        assert_eq!(positive_of(NEITHER), 0.0);
        assert_eq!(negative_of(0), 1.0);
        assert_eq!(positive_of(255), 1.0);
        assert!((negative_of(signed(0.5, 0.0)) - 0.5).abs() < 0.01);
        assert!((positive_of(signed(0.0, 0.25)) - 0.25).abs() < 0.01);
        assert_eq!(across_of(signed(0.0, 0.0)), 0.0);
        assert!((across_of(signed(0.0, 0.5)) - 1.0).abs() < 0.01);
        assert_eq!(unsigned(2.0), 255);
        assert_eq!(unsigned(-1.0), 0);
    }

    /// The synthetic face moved by `shift` pixels, as points of three axes in pixels.
    fn moved(points: &[[f64; 2]], shift: [f64; 2]) -> Vec<Point> {
        points
            .iter()
            .map(|point| [point[0] + shift[0], point[1] + shift[1], 0.0])
            .collect()
    }

    /// The gap of the right eye's lids at its middle (points 159 and 145), in pixels.
    fn lid_gap(mesh: &[Point]) -> f64 {
        let [upper, lower] = [landmark::RIGHT_EYE[12], landmark::RIGHT_EYE[4]];
        mesh[lower][1] - mesh[upper][1]
    }

    /// A number from −1 to 1 that seems to come at random, the same for the same `seed`.
    fn jitter(seed: u64) -> f64 {
        let mixed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((mixed >> 33) as f64 / f64::from(1_u32 << 31)) * 2.0 - 1.0
    }

    /// 60 frames at 30 a second of the synthetic face jittering by up to a pixel and a half, its
    /// eyes shut at frames 29 and 30 and half shut at 28 and 31.
    fn blinking() -> Vec<Option<Vec<Point>>> {
        let open = face(0.16);
        let half = face(0.08);
        let shut = face(0.0);
        (0..60_u64)
            .map(|frame| {
                let points = match frame {
                    29 | 30 => &shut,
                    28 | 31 => &half,
                    _ => &open,
                };
                let shift = [1.5 * jitter(2 * frame), 1.5 * jitter(2 * frame + 1)];
                Some(moved(points, shift))
            })
            .collect()
    }

    /// The mean distance of the middles of the heads of `track` from that of their mean.
    fn spread(track: &[Option<Vec<Point>>]) -> f64 {
        let middles: Vec<[f64; 2]> = track
            .iter()
            .flatten()
            .map(|mesh| Pose::of(mesh).unwrap().middle)
            .collect();
        let count = middles.len() as f64;
        let mean = middles.iter().fold([0.0; 2], |sum, m| {
            [sum[0] + m[0] / count, sum[1] + m[1] / count]
        });
        middles.iter().map(|m| distance(*m, mean)).sum::<f64>() / count
    }

    #[test]
    fn smoothing_keeps_blinks_and_steadies_the_head() {
        let track = blinking();
        let smoothed = smooth(&track, 30.0, &SMOOTHING);
        assert_eq!(smoothed.len(), track.len());
        let open = lid_gap(track[10].as_ref().unwrap());
        let closing = |mesh: &[Point]| 1.0 - lid_gap(mesh) / open;
        let kept =
            closing(smoothed[29].as_ref().unwrap()).min(closing(smoothed[30].as_ref().unwrap()));
        assert!(kept >= BLINK_KEPT, "{kept}");
        // Away from the blink the eye is open as it was.
        assert!(closing(smoothed[10].as_ref().unwrap()).abs() < 0.05);
        assert!(closing(smoothed[50].as_ref().unwrap()).abs() < 0.05);
        // The head is steadier than it was.
        let (before, after) = (spread(&track), spread(&smoothed));
        assert!(after <= JITTER_LEFT * before, "{after} of {before}");
        // Smoothing the places about the head as heavily as the head would close the eye less.
        let heavy = Smoothing {
            landmarks: SMOOTHING.head,
            ..SMOOTHING
        };
        let wiped = smooth(&track, 30.0, &heavy);
        let left = closing(wiped[29].as_ref().unwrap()).min(closing(wiped[30].as_ref().unwrap()));
        assert!(left <= BLINK_WIPED && left < kept, "{left} {kept}");
    }

    #[test]
    fn a_gap_of_two_frames_is_filled_and_a_longer_one_parts_the_runs() {
        let mesh = |shift: f64| Some(moved(&face(0.16), [shift, 0.0]));
        let track = vec![
            mesh(0.0),
            None,
            None,
            mesh(3.0),
            None,
            None,
            None,
            mesh(3.0),
        ];
        let made = smooth(&track, 30.0, &SMOOTHING);
        assert!(made[1].is_some() && made[2].is_some());
        assert!(made[4].is_none() && made[5].is_none() && made[6].is_none());
        assert!(made[7].is_some());
        // Filled between its two ends, then smoothed with them.
        let middle = |at: usize| Pose::of(made[at].as_ref().unwrap()).unwrap().middle[0];
        assert!(middle(0) < middle(1) && middle(1) < middle(2) && middle(2) < middle(3));
        // A run of one frame is as it was.
        let lone = Pose::of(made[7].as_ref().unwrap()).unwrap().middle[0];
        let given = Pose::of(track[7].as_ref().unwrap()).unwrap().middle[0];
        assert!((lone - given).abs() < 1e-9);
    }

    #[test]
    fn a_turn_across_half_a_turn_is_smoothed_without_a_jump() {
        assert_eq!(unwrapped([3.0, -3.0].into_iter()), [3.0, -3.0 + TAU]);
        assert_eq!(unwrapped([0.5, 0.25].into_iter()), [0.5, 0.25]);
    }

    /// A correction of `landmark` at `frame`, to `at`.
    fn key(frame: i64, landmark: u16, at: [f64; 2]) -> FaceKey {
        FaceKey {
            frame,
            landmark,
            at,
        }
    }

    #[test]
    fn a_correction_holds_at_its_frame_and_between_two_only_where_interpolated() {
        let corrections = [
            key(10, 5, [0.2, 0.2]),
            key(20, 5, [0.4, 0.6]),
            key(15, 7, [0.9, 0.9]),
        ];
        // At its frame, each correction holds, interpolated or not.
        assert_eq!(keyed(&corrections, false, 10)[5], Some([0.2, 0.2]));
        assert_eq!(keyed(&corrections, false, 15)[7], Some([0.9, 0.9]));
        // Between two of one landmark, only where interpolated.
        assert_eq!(keyed(&corrections, false, 15)[5], None);
        let between = keyed(&corrections, true, 15)[5].unwrap();
        assert!((between[0] - 0.3).abs() < 1e-12 && (between[1] - 0.4).abs() < 1e-12);
        // Beyond the last, and of a landmark with one correction elsewhere, the track's.
        assert_eq!(keyed(&corrections, true, 21)[5], None);
        assert_eq!(keyed(&corrections, true, 16)[7], None);
        assert_eq!(keyed(&corrections, true, 15)[6], None);
        assert_eq!(keyed(&corrections, true, 15).len(), POINTS);
    }

    #[test]
    fn corrections_are_laid_over_the_track_and_make_a_mesh_where_it_has_none() {
        let tracked = vec![[0.5, 0.5]; POINTS];
        let mut placed = vec![None; POINTS];
        placed[3] = Some([0.1, 0.2]);
        let laid_over = laid(Some(tracked.as_slice()), &placed).unwrap();
        assert_eq!(laid_over[3], [0.1, 0.2]);
        assert_eq!(laid_over[4], [0.5, 0.5]);
        // Without a track, a mesh only where every landmark is placed by hand.
        assert_eq!(laid(None, &placed), None);
        let all = vec![Some([0.3, 0.3]); POINTS];
        assert_eq!(laid(None, &all), Some(vec![[0.3, 0.3]; POINTS]));
    }
}
