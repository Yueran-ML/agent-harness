//! The mattes of Magic Mask (§14.1 and §14.2 of the video AI spec): what the tracking of its
//! objects found at a frame made into the matte that its node keys a correction by, as pure
//! functions of numbers. The server hands each step what the derived cache holds of a frame and
//! of the frames about it (`server/src/video_ai/region/magic_mask.rs`), and puts the matte on the
//! card as a plane.
//!
//! A [`Matte`] is how much of each pixel is of the objects, from 0 to 1, row after row from the
//! top, laid over the whole upright picture of the clip's source whatever its size: its pixel
//! `(x, y)` lies at the shares `((x + ½) / width, (y + ½) / height)` of the picture.
//!
//! - [`union`]: the objects' mattes put together, the most of each pixel.
//! - [`refine`]: Smart Refine (p. 3206), the edge moved to where the matte was at the threshold
//!   [`threshold`], `0.5 − 0.25 × refine`, by the logit of each value shifted by the threshold's,
//!   so that the matte is made larger or smaller and none of it softer (the manual's "does not
//!   introduce softness").
//! - [`resized`]: bilinear, the centres of the pixels of both sizes laid over each other.
//! - [`temporal`]: Smoothing and Consistency, each an exponential mix with the mattes of the
//!   frames about it, at most [`REACH`] each way: Smoothing of every pixel, Consistency of the
//!   pixels of low confidence, the more the nearer they are to a half (p. 3207).
//! - [`parts_matte`]: the parts of the people of a frame that the Person mode of the first
//!   version keeps (pp. 3215–3217), of the six classes of Selfie Multiclass, the points of the
//!   pose of each person and the mesh of its face.
//! - [`paint`]: a stroke of the paint of a frame (p. 3205), discs along its points, adding to
//!   the matte or taking from it.
//! - [`finesse`]: Matte Finesse (pp. 3206–3208), each control done as the qualifier's Matte
//!   Finesse does it where the qualifier has the control (the cleans, the clips, Blur with In/Out
//!   Ratio, the shape), in its order, Denoise after the cleans and Post Filter last.
//!
//! The radii of Matte Finesse are in pixels of a picture of [`LINES`] lines, and made the
//! matte's by its height.
//!
//! # Constants that are guesses
//!
//! The manual names the controls, not their scales: these are guesses, to be tuned against
//! `DaVinci Resolve` at verification.
//!
//! | constant | value | what |
//! |---|---|---|
//! | `BLUR_SCALE` | 0.25 | σ of Blur, pixels at 1080 lines a point of it (100 → 25 pixels) |
//! | `DENOISE_REACH` | 4 | the radius of the median of Denoise at 100, pixels at 1080 lines |
//! | `POST_REACH` | 6 | the radius of the filter of Post Filter at 100, pixels at 1080 lines |
//! | `POST_EPSILON` | 0.01 | how much of the matte's variance Post Filter keeps as an edge |
//! | `TORSO_GROWTH`, `ARM_RADIUS`, `LEG_RADIUS` | 0.15, 0.2, 0.25 | of the width of the shoulders |
//! | `REACH_GROWTH` | 0.25 | how far beyond the box of its points a person reaches, of its longer side |
//! | `ANKLE_MARGIN`, `LINE_SOFTNESS` | 0.03, 0.01 | of the height of the picture |
//! | `HEAD_GROWTH` | 0.3 | how far beyond the oval of its face a hat lies, each side, of its width |
//! | `SHOULDERS_OF_REACH` | 0.35 | the width of shoulders that are not seen, of what the person reaches |

use std::borrow::Cow;

use columbina_model::grade::ai::{FinesseShape, MaskFinesse, MaskStroke, PersonPart};
use columbina_model::photo_analysis::{mesh, pose};

/// The lines of the picture that the radii of Matte Finesse are counted in.
pub const LINES: f64 = 1080.0;

/// How many frames each way the mattes of Smoothing and Consistency are mixed with.
pub const REACH: i64 = 2;

/// The classes of Selfie Multiclass, in the model's order: what the series of parts keeps of a
/// frame, one plane each.
pub const CLASSES: usize = 6;
/// The background.
pub const BACKGROUND: usize = 0;
/// Hair.
pub const HAIR: usize = 1;
/// The skin of the body.
pub const BODY_SKIN: usize = 2;
/// The skin of the face.
pub const FACE_SKIN: usize = 3;
/// Clothes.
pub const CLOTHES: usize = 4;
/// The rest: what a person wears or holds that is not clothes (shoes, hats, glasses, …).
pub const OTHERS: usize = 5;

/// The points of a body of the pose (`BlazePose`'s 33).
pub const BODY_POINTS: usize = 33;

/// The points of the mesh of a face (468, and 10 of the irises).
pub const MESH_POINTS: usize = 478;

/// The least visibility of a point of a body that is taken where it lies.
pub const LEAST_VISIBLE: f32 = 0.5;

/// The elbows and the wrists of a body, left and right (the shoulders, hips, knees and ankles
/// are the photo analysis's, [`pose`]).
const ELBOWS: [usize; 2] = [13, 14];
const WRISTS: [usize; 2] = [15, 16];
/// The eyes and the ears of a body, left and right.
const EYES: [usize; 2] = [2, 5];
const EARS: [usize; 2] = [7, 8];

/// The σ of the mean that Clean Black and Clean White look at, pixels at 1080 lines (the
/// qualifier's `CLEAN_RADIUS`).
const CLEAN_SIGMA: f64 = 3.0;
/// The σ of Blur, pixels at 1080 lines a point of it (a guess, see the module).
const BLUR_SCALE: f64 = 0.25;
/// The least σ where In/Out Ratio is set, so that it fills holes and takes specks without a
/// blur (the qualifier's `IN_OUT_RADIUS`).
const IN_OUT_SIGMA: f64 = 2.0;
/// Of the mean of the box of the shape, what is grown to all of it, or what is shrunk to none
/// (the qualifier's `MORPH_EDGE`).
const MORPH_EDGE: f32 = 0.05;
/// The radius of the median of Denoise at 100 (a guess).
const DENOISE_REACH: f64 = 4.0;
/// The radius of the filter of Post Filter at 100 (a guess).
const POST_REACH: f64 = 6.0;
/// How much of the matte's variance Post Filter keeps as an edge (a guess).
const POST_EPSILON: f32 = 1e-2;
/// The largest σ that a Gaussian is made of its own weights for; above, of three box means.
const EXACT_SIGMA: f64 = 2.0;
/// How many box means make a Gaussian above [`EXACT_SIGMA`].
const BOXES: usize = 3;
/// The σ below which a Gaussian blurs nothing.
const SHARP: f64 = 1e-3;
/// What a share is held within before its logit is taken: half a step of 8 bits.
const LEAST_SHARE: f32 = 0.5 / 255.0;

/// How far beyond the polygon of its shoulders and hips the torso lies, of the width of the
/// shoulders (a guess).
const TORSO_GROWTH: f32 = 0.15;
/// The radius of an arm and of a leg about the line of its bones, of the width of the shoulders
/// (guesses).
const ARM_RADIUS: f32 = 0.2;
const LEG_RADIUS: f32 = 0.25;
/// How far beyond the box of its points a person reaches, of the box's longer side (a guess).
const REACH_GROWTH: f32 = 0.25;
/// Of the height of the picture: how far above its ankles a shoe begins, and how soft a line
/// that parts a person is (guesses).
const ANKLE_MARGIN: f32 = 0.03;
const LINE_SOFTNESS: f32 = 0.01;
/// How far beyond the oval of its face (or its ears) a hat lies, each side, of the face's width
/// (a guess).
const HEAD_GROWTH: f32 = 0.3;
/// The narrowest that the shoulders of a person are taken to be, in pixels.
const LEAST_SHOULDERS: f32 = 4.0;
/// Of the width of what a person reaches, the width of its shoulders where they are not seen.
const SHOULDERS_OF_REACH: f32 = 0.35;
/// Of the distance between its eyes, how far above them the brows of a face without a mesh lie.
const BROWS_ABOVE_EYES: f32 = 0.5;

// ---------------------------------------------------------------------------------------------
// Mattes
// ---------------------------------------------------------------------------------------------

/// How much of each pixel of the upright picture is of the objects, from 0 to 1: `width ×
/// height` values, row after row from the top, laid over the whole picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Matte {
    pub width: u32,
    pub height: u32,
    pub data: Vec<f32>,
}

impl Matte {
    /// The matte of `width × height` pixels, each `fill`.
    #[must_use]
    pub fn new(width: u32, height: u32, fill: f32) -> Matte {
        Matte {
            width,
            height,
            data: vec![fill; width as usize * height as usize],
        }
    }

    /// The matte of `width × height` pixels of `bytes`, each a share times 255, as the derived
    /// cache and the planes keep it; none where they are not as many as its pixels.
    #[must_use]
    pub fn of_bytes(width: u32, height: u32, bytes: &[u8]) -> Option<Matte> {
        (bytes.len() == width as usize * height as usize).then(|| Matte {
            width,
            height,
            data: bytes.iter().map(|&byte| f32::from(byte) / 255.0).collect(),
        })
    }

    /// Its values as bytes, each a share held to 0..1 times 255, rounded.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.data
            .iter()
            .map(|&share| (share.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect()
    }

    /// Whether it has as many values as pixels, and some.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.data.len() == self.width as usize * self.height as usize
    }

    /// A matte of its size, of `data`.
    fn like(&self, data: Vec<f32>) -> Matte {
        Matte {
            width: self.width,
            height: self.height,
            data,
        }
    }
}

/// The union of `mattes`, the most of each pixel, of the size of the first (the others resized
/// to it where they are of another); none of no matte.
#[must_use]
pub fn union(mattes: &[Matte]) -> Option<Matte> {
    let (first, rest) = mattes.split_first()?;
    let mut united = first.clone();
    for matte in rest {
        let other = sized_like(matte, united.width, united.height);
        for (one, two) in united.data.iter_mut().zip(&other.data) {
            *one = one.max(*two);
        }
    }
    Some(united)
}

/// `a` times `b`, pixel by pixel, of the size of `a` (`b` resized to it where it is of another).
#[must_use]
pub fn times(a: &Matte, b: &Matte) -> Matte {
    let other = sized_like(b, a.width, a.height);
    a.like(a.data.iter().zip(&other.data).map(|(x, y)| x * y).collect())
}

/// `matte` as it is where it is of `width × height`, else resized to it.
fn sized_like(matte: &Matte, width: u32, height: u32) -> Cow<'_, Matte> {
    if (matte.width, matte.height) == (width, height) {
        Cow::Borrowed(matte)
    } else {
        Cow::Owned(resized(matte, width, height))
    }
}

/// The threshold of Smart Refine `refine` (−1 to 1): where the edge of the matte is moved to,
/// `0.5 − 0.25 × refine`, so that 1 expands the matte to where it was a quarter and −1 contracts
/// it to where it was three quarters.
#[must_use]
pub fn threshold(refine: f64) -> f64 {
    0.5 - 0.25 * refine.clamp(-1.0, 1.0)
}

/// Smart Refine of `matte` by `refine` (−1 to 1; 0 changes nothing): each value made the logistic
/// of its logit less the logit of [`threshold`], so that where the matte was at the threshold it
/// is a half; 0 and 1 stay as they are.
pub fn refine(matte: &mut Matte, refine: f64) {
    if refine == 0.0 || !refine.is_finite() {
        return;
    }
    let at = threshold(refine) as f32;
    let shift = (at / (1.0 - at)).ln();
    for value in &mut matte.data {
        if *value <= 0.0 || *value >= 1.0 {
            continue;
        }
        let held = value.clamp(LEAST_SHARE, 1.0 - LEAST_SHARE);
        *value = sigmoid((held / (1.0 - held)).ln() - shift);
    }
}

/// The logistic function.
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// `matte` resized to `width × height`, bilinearly, the centres of the pixels of both sizes laid
/// over each other and the edges held; a matte of nothing where either size has no pixel.
#[must_use]
pub fn resized(matte: &Matte, width: u32, height: u32) -> Matte {
    if (matte.width, matte.height) == (width, height) {
        return matte.clone();
    }
    if !matte.is_whole() || width == 0 || height == 0 {
        return Matte::new(width, height, 0.0);
    }
    let across = taps(matte.width, width);
    let down = taps(matte.height, height);
    let stride = matte.width as usize;
    let mut data = Vec::with_capacity(width as usize * height as usize);
    for &(top, bottom, t) in &down {
        for &(left, right, s) in &across {
            let upper = mix(
                matte.data[top * stride + left],
                matte.data[top * stride + right],
                s,
            );
            let lower = mix(
                matte.data[bottom * stride + left],
                matte.data[bottom * stride + right],
                s,
            );
            data.push(mix(upper, lower, t));
        }
    }
    Matte {
        width,
        height,
        data,
    }
}

/// For each of `to` places along a side, the two of `from` places about its centre and how far
/// from the first to the second it lies; `from` is at least 1.
fn taps(from: u32, to: u32) -> Vec<(usize, usize, f32)> {
    let last = from.saturating_sub(1) as usize;
    (0..to)
        .map(|at| {
            let place = (f64::from(at) + 0.5) * f64::from(from) / f64::from(to) - 0.5;
            let base = place.floor();
            let first = (base.max(0.0) as usize).min(last);
            let second = ((base + 1.0).max(0.0) as usize).min(last);
            (first, second, (place - base) as f32)
        })
        .collect()
}

/// From `a` to `b` by `t`.
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Hermite's smooth step of `x` from `low` (0) to `high` (1).
fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    if high <= low {
        return if x < low { 0.0 } else { 1.0 };
    }
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------------------------------------
// Along the frames
// ---------------------------------------------------------------------------------------------

/// Smoothing and Consistency (pp. 3207): `current`, the matte of a frame, mixed with `around`,
/// the mattes of the frames about it by their distance in frames (those beyond [`REACH`], and
/// the frame itself, are left out; those of another size resized to it).
///
/// - Smoothing (0 to 100) mixes every pixel with the same pixel of the frames about it, each
///   weighed `s^|distance|` against the frame's own 1, `s` the share of Smoothing.
/// - Consistency (0 to 100) does so of what Smoothing made, weighed `c^|distance|` of its share
///   `c`, and keeps of that mix as much as the pixel is unsure, `1 − |2v − 1|` of its value `v`:
///   the edges and the translucent parts, where a matte jitters, follow the frames about them,
///   while what is surely in or out stays as the frame has it.
#[must_use]
pub fn temporal(
    current: &Matte,
    around: &[(i64, &Matte)],
    smoothing: f64,
    consistency: f64,
) -> Matte {
    let smoothing = (smoothing / 100.0).clamp(0.0, 1.0) as f32;
    let consistency = (consistency / 100.0).clamp(0.0, 1.0) as f32;
    let near: Vec<(i32, Cow<'_, Matte>)> = around
        .iter()
        .filter(|(distance, _)| *distance != 0 && distance.abs() <= REACH)
        .map(|&(distance, matte)| {
            (
                distance.unsigned_abs() as i32,
                sized_like(matte, current.width, current.height),
            )
        })
        .collect();
    let mut out = current.clone();
    if near.is_empty() {
        return out;
    }
    if smoothing > 0.0 {
        let weights: Vec<f32> = near.iter().map(|(d, _)| smoothing.powi(*d)).collect();
        for (at, value) in out.data.iter_mut().enumerate() {
            *value = mixed_at(current.data[at], &near, &weights, at);
        }
    }
    if consistency > 0.0 {
        let weights: Vec<f32> = near.iter().map(|(d, _)| consistency.powi(*d)).collect();
        for (at, value) in out.data.iter_mut().enumerate() {
            let own = *value;
            let unsure = 1.0 - (2.0 * own - 1.0).abs().min(1.0);
            *value = own + unsure * (mixed_at(own, &near, &weights, at) - own);
        }
    }
    out
}

/// The mean of `own` (weighed 1) and pixel `at` of each matte of `near` (weighed as `weights`
/// says).
fn mixed_at(own: f32, near: &[(i32, Cow<'_, Matte>)], weights: &[f32], at: usize) -> f32 {
    let (mut sum, mut weight) = (own, 1.0_f32);
    for ((_, matte), w) in near.iter().zip(weights) {
        sum += w * matte.data[at];
        weight += w;
    }
    sum / weight
}

// ---------------------------------------------------------------------------------------------
// Paint
// ---------------------------------------------------------------------------------------------

/// A stroke of the paint of a frame put on `matte` (p. 3205): discs of the brush's width (`size`,
/// a share of the picture's height) along its points (shares of the picture), their edge
/// smoothed over a pixel; where it adds, the matte is at least what it covers, where it takes
/// away, at most what it leaves.
pub fn paint(matte: &mut Matte, stroke: &MaskStroke) {
    if !matte.is_whole() || stroke.points.is_empty() {
        return;
    }
    let (width, height) = (matte.width as f32, matte.height as f32);
    let radius = (stroke.size as f32 * height / 2.0).max(0.5);
    let points: Vec<[f32; 2]> = stroke
        .points
        .iter()
        .map(|&[x, y]| [x as f32 * width, y as f32 * height])
        .collect();
    let mut cover = Cover::new(matte.width, matte.height);
    if let [only] = points.as_slice() {
        cover.capsule(*only, *only, radius);
    }
    for pair in points.windows(2) {
        cover.capsule(pair[0], pair[1], radius);
    }
    for (value, &covered) in matte.data.iter_mut().zip(&cover.matte.data) {
        *value = if stroke.add {
            value.max(covered)
        } else {
            value.min(1.0 - covered)
        };
    }
}

/// How much shapes drawn cover each pixel of a matte, from 0 to 1: the most of any of them.
struct Cover {
    matte: Matte,
}

impl Cover {
    /// Nothing covered, of `width × height` pixels.
    fn new(width: u32, height: u32) -> Cover {
        Cover {
            matte: Matte::new(width, height, 0.0),
        }
    }

    /// The pixels whose centres lie within `rect` (left, top, right, bottom, in pixels), cut to
    /// the matte: the first and the last but one of each side.
    fn window(&self, rect: [f32; 4]) -> [usize; 4] {
        let (width, height) = (self.matte.width as f32, self.matte.height as f32);
        let side = |value: f32, most: f32| value.clamp(0.0, most) as usize;
        [
            side(rect[0].floor(), width),
            side(rect[1].floor(), height),
            side(rect[2].ceil(), width),
            side(rect[3].ceil(), height),
        ]
    }

    /// Cover pixel (`x`, `y`) by at least `covered`.
    fn cover(&mut self, x: usize, y: usize, covered: f32) {
        let at = y * self.matte.width as usize + x;
        if let Some(value) = self.matte.data.get_mut(at) {
            *value = value.max(covered);
        }
    }

    /// The pixels within `radius` of the segment from `a` to `b` (in pixels), the edge smoothed
    /// over a pixel.
    fn capsule(&mut self, a: [f32; 2], b: [f32; 2], radius: f32) {
        let reach = radius + 1.0;
        let [x0, y0, x1, y1] = self.window([
            a[0].min(b[0]) - reach,
            a[1].min(b[1]) - reach,
            a[0].max(b[0]) + reach,
            a[1].max(b[1]) + reach,
        ]);
        for y in y0..y1 {
            for x in x0..x1 {
                let centre = [x as f32 + 0.5, y as f32 + 0.5];
                let covered = (radius - segment_distance(centre, a, b) + 0.5).clamp(0.0, 1.0);
                self.cover(x, y, covered);
            }
        }
    }

    /// The pixels within the polygon of `points` (in pixels), and within `grow` pixels beyond its
    /// edges, the edge smoothed over a pixel.
    fn polygon(&mut self, points: &[[f32; 2]], grow: f32) {
        if points.len() < 3 {
            return;
        }
        let Some([left, top, right, bottom]) = bounds(points) else {
            return;
        };
        let reach = grow.max(0.0) + 1.0;
        let [x0, y0, x1, y1] =
            self.window([left - reach, top - reach, right + reach, bottom + reach]);
        for y in y0..y1 {
            for x in x0..x1 {
                let centre = [x as f32 + 0.5, y as f32 + 0.5];
                let distance = edge_distance(centre, points);
                let signed = if inside(centre, points) {
                    distance
                } else {
                    -distance
                };
                self.cover(x, y, (signed + grow.max(0.0) + 0.5).clamp(0.0, 1.0));
            }
        }
    }

    /// The pixels of `rect` (left, top, right, bottom, in pixels) on the side of the row `line`
    /// that `above` says, the line smoothed over `soft` pixels.
    fn rows(&mut self, rect: [f32; 4], line: f32, above: bool, soft: f32) {
        let [x0, y0, x1, y1] = self.window(rect);
        let soft = soft.max(1.0);
        for y in y0..y1 {
            let centre = y as f32 + 0.5;
            let beyond = if above { line - centre } else { centre - line };
            let covered = (beyond / soft + 0.5).clamp(0.0, 1.0);
            for x in x0..x1 {
                self.cover(x, y, covered);
            }
        }
    }
}

/// The distance from `p` to the segment from `a` to `b`.
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - (a[0] + t * dx)).hypot(p[1] - (a[1] + t * dy))
}

/// The distance from `p` to the nearest edge of the polygon of `points`.
fn edge_distance(p: [f32; 2], points: &[[f32; 2]]) -> f32 {
    let count = points.len();
    (0..count)
        .map(|at| segment_distance(p, points[at], points[(at + 1) % count]))
        .fold(f32::INFINITY, f32::min)
}

/// Whether `p` lies inside the polygon of `points` (by the crossings of a ray to the right).
fn inside(p: [f32; 2], points: &[[f32; 2]]) -> bool {
    let count = points.len();
    let mut within = false;
    for at in 0..count {
        let (a, b) = (points[at], points[(at + 1) % count]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                within = !within;
            }
        }
    }
    within
}

// ---------------------------------------------------------------------------------------------
// Matte Finesse
// ---------------------------------------------------------------------------------------------

/// Matte Finesse of `matte` (pp. 3206–3208), its radii in pixels of [`LINES`] lines made the
/// matte's by its height; a finesse as a new one is (White Clip 100, the rest 0) changes nothing.
/// In this order:
///
/// 1. Clean Black and Clean White, as the qualifier's (its `grade_clean`): the mean `m` of the
///    matte about each pixel (a Gaussian of σ 3 pixels), the value times
///    `smoothstep(0, black, m)` and its want of white times `smoothstep(0, white, 1 − m)`; once,
///    and once more for each of the Iterations.
/// 2. Denoise: the median of the box of a radius that grows with it (to 4 pixels), across and
///    then down.
/// 3. Black Clip and White Clip: the levels from Black Clip to White Clip made those from 0 to 1.
/// 4. Blur and In/Out Ratio, as the qualifier's: the matte blurred (σ 0.25 pixels a point, at
///    least 2 where In/Out Ratio is set) and stretched from `max(−t, 0) / 2` to
///    `1 − max(t, 0) / 2`, `t` the ratio's share, so that a ratio above 0 spreads the blur outside
///    the edge and one below inside it.
/// 5. The shape (Shrink, Grow, Opening, Closing) of Radius, as the qualifier's Morph Operation: a
///    pixel grown is at least the mean of the box of the radius about it over 0.05, shrunk at most
///    what the mean leaves over 0.05; Opening shrinks and then grows, Closing grows and then
///    shrinks.
/// 6. Post Filter: the matte filtered by itself (a guided filter of the matte by the matte, of a
///    radius that grows with it, to 6 pixels), which keeps its edges and smooths what is noisy
///    between them. There is no picture at the draw: the edges of Better are made of the frame's
///    luma when it is tracked.
///
/// Smoothing and Consistency are done along the frames ([`temporal`]).
#[must_use]
pub fn finesse(matte: &Matte, finesse: &MaskFinesse) -> Matte {
    let scale = f64::from(matte.height) / LINES;
    let mut out = matte.clone();
    let (black, white) = (share(finesse.clean_black), share(finesse.clean_white));
    if black > 0.0 || white > 0.0 {
        for _ in 0..=finesse.iterations.min(10) {
            out = cleaned(&out, black, white, CLEAN_SIGMA * scale);
        }
    }
    if finesse.denoise > 0.0 {
        let radius = pixels(f64::from(share(finesse.denoise)) * DENOISE_REACH * scale).max(1);
        out = median(&out, radius);
    }
    clip(
        &mut out,
        share(finesse.black_clip),
        share(finesse.white_clip),
    );
    let ratio = (finesse.in_out_ratio / 100.0).clamp(-1.0, 1.0) as f32;
    if finesse.blur > 0.0 || ratio != 0.0 {
        let mut sigma = finesse.blur.max(0.0) * BLUR_SCALE * scale;
        if ratio != 0.0 {
            sigma = sigma.max(IN_OUT_SIGMA * scale);
        }
        out = spread(&out, sigma, ratio);
    }
    let radius = pixels(finesse.radius * scale);
    if radius > 0 {
        out = shaped(&out, finesse.shape, radius);
    }
    if finesse.post_filter > 0.0 {
        let radius = pixels(f64::from(share(finesse.post_filter)) * POST_REACH * scale).max(1);
        out = self_guided(&out, radius, POST_EPSILON);
    }
    out
}

/// A control of 0 to 100 as a share of 0 to 1.
fn share(control: f64) -> f32 {
    (control / 100.0).clamp(0.0, 1.0) as f32
}

/// A length in pixels, rounded; 0 of none or of what is no number.
fn pixels(length: f64) -> usize {
    if length.is_finite() && length > 0.0 {
        length.round() as usize
    } else {
        0
    }
}

/// Clean Black and Clean White of `matte` (shares `black` and `white`), its mean taken by a
/// Gaussian of `sigma` pixels.
fn cleaned(matte: &Matte, black: f32, white: f32, sigma: f64) -> Matte {
    let mean = gaussian(matte, sigma);
    matte.like(
        matte
            .data
            .iter()
            .zip(&mean.data)
            .map(|(&value, &around)| {
                let mut kept = value;
                if black > 0.0 {
                    kept *= smoothstep(0.0, black, around);
                }
                if white > 0.0 {
                    kept = 1.0 - (1.0 - kept) * smoothstep(0.0, white, 1.0 - around);
                }
                kept
            })
            .collect(),
    )
}

/// Black Clip and White Clip of `matte` (shares): its levels from `black` to `white` made those
/// from 0 to 1; where `white` is at most `black`, what is above `black` is 1 and the rest 0.
fn clip(matte: &mut Matte, black: f32, white: f32) {
    if black == 0.0 && white == 1.0 {
        return;
    }
    for value in &mut matte.data {
        *value = if white <= black {
            if *value > black {
                1.0
            } else {
                0.0
            }
        } else {
            ((*value - black) / (white - black)).clamp(0.0, 1.0)
        };
    }
}

/// `matte` blurred by a Gaussian of `sigma` pixels and stretched by In/Out Ratio `ratio` (−1 to
/// 1), as the qualifier's spread is.
fn spread(matte: &Matte, sigma: f64, ratio: f32) -> Matte {
    let blurred = gaussian(matte, sigma);
    let low = (-ratio).max(0.0) * 0.5;
    let high = 1.0 - ratio.max(0.0) * 0.5;
    blurred.like(
        blurred
            .data
            .iter()
            .map(|&value| ((value - low) / (high - low)).clamp(0.0, 1.0))
            .collect(),
    )
}

/// `matte` through the shape `shape` of a box of `radius` pixels.
fn shaped(matte: &Matte, shape: FinesseShape, radius: usize) -> Matte {
    match shape {
        FinesseShape::None => matte.clone(),
        FinesseShape::Shrink => morph(matte, radius, false),
        FinesseShape::Grow => morph(matte, radius, true),
        FinesseShape::Opening => morph(&morph(matte, radius, false), radius, true),
        FinesseShape::Closing => morph(&morph(matte, radius, true), radius, false),
    }
}

/// A pass of the shape of a box of `radius` pixels, grown or shrunk, as the qualifier's Morph
/// Operation is: grown, a pixel is at least the mean of the box about it over [`MORPH_EDGE`];
/// shrunk, at most what that mean leaves over it.
fn morph(matte: &Matte, radius: usize, grow: bool) -> Matte {
    let mean = box_mean(matte, radius);
    matte.like(
        matte
            .data
            .iter()
            .zip(&mean.data)
            .map(|(&value, &around)| {
                if grow {
                    value.max((around / MORPH_EDGE).clamp(0.0, 1.0))
                } else {
                    value.min(1.0 - ((1.0 - around) / MORPH_EDGE).clamp(0.0, 1.0))
                }
            })
            .collect(),
    )
}

/// The median of each pixel's run of `2 × radius + 1` pixels across, then down, the edges held.
fn median(matte: &Matte, radius: usize) -> Matte {
    let across = median_pass(matte, radius, true);
    median_pass(&across, radius, false)
}

/// The median of each pixel's run of `2 × radius + 1` pixels across, or down, the edges held.
fn median_pass(matte: &Matte, radius: usize, across: bool) -> Matte {
    let (width, height) = (matte.width as usize, matte.height as usize);
    if radius == 0 || width == 0 || height == 0 {
        return matte.clone();
    }
    let mut out = vec![0.0_f32; matte.data.len()];
    let mut run: Vec<f32> = Vec::with_capacity(2 * radius + 1);
    for y in 0..height {
        for x in 0..width {
            run.clear();
            for offset in 0..=2 * radius {
                let (sx, sy) = if across {
                    (held(x, offset, radius, width), y)
                } else {
                    (x, held(y, offset, radius, height))
                };
                run.push(matte.data[sy * width + sx]);
            }
            run.select_nth_unstable_by(radius, f32::total_cmp);
            out[y * width + x] = run[radius];
        }
    }
    matte.like(out)
}

/// The place `at + offset − radius` held within `0..count`.
fn held(at: usize, offset: usize, radius: usize, count: usize) -> usize {
    (at + offset)
        .saturating_sub(radius)
        .min(count.saturating_sub(1))
}

/// The mean of each pixel's box of side `2 × radius + 1`, the box cut to the matte (a pixel near
/// an edge is the mean of fewer), made of the matte's summed areas in floats of 64 bits.
fn box_mean(matte: &Matte, radius: usize) -> Matte {
    let (width, height) = (matte.width as usize, matte.height as usize);
    if radius == 0 || width == 0 || height == 0 || matte.data.len() != width * height {
        return matte.clone();
    }
    let stride = width + 1;
    let mut sums = vec![0.0_f64; stride * (height + 1)];
    for y in 0..height {
        let mut row = 0.0;
        for x in 0..width {
            row += f64::from(matte.data[y * width + x]);
            sums[(y + 1) * stride + x + 1] = sums[y * stride + x + 1] + row;
        }
    }
    let mut data = vec![0.0_f32; width * height];
    for y in 0..height {
        let (top, bottom) = (y.saturating_sub(radius), (y + radius + 1).min(height));
        for x in 0..width {
            let (left, right) = (x.saturating_sub(radius), (x + radius + 1).min(width));
            let sum = sums[bottom * stride + right]
                - sums[top * stride + right]
                - sums[bottom * stride + left]
                + sums[top * stride + left];
            data[y * width + x] = (sum / ((right - left) * (bottom - top)) as f64) as f32;
        }
    }
    matte.like(data)
}

/// `matte` blurred by a Gaussian of `sigma` pixels: of its own weights (to three σ, made to sum
/// to 1, the edges held) up to [`EXACT_SIGMA`], of [`BOXES`] box means beyond, their widths those
/// whose variances add up to σ² as nearly as odd widths can (Kovesi, "Fast Almost-Gaussian
/// Filtering", 2010). One of no σ, or of none to speak of, is the matte as it is.
fn gaussian(matte: &Matte, sigma: f64) -> Matte {
    if sigma.is_nan() || sigma < SHARP {
        return matte.clone();
    }
    if sigma <= EXACT_SIGMA {
        return separable(matte, &weights(sigma));
    }
    let mut out = matte.clone();
    for radius in box_radii(sigma) {
        out = box_mean(&out, radius);
    }
    out
}

/// The weights of a Gaussian of `sigma` pixels, to three σ each side, made to sum to 1.
fn weights(sigma: f64) -> Vec<f32> {
    let reach = (3.0 * sigma).ceil().max(1.0) as usize;
    let raw: Vec<f64> = (0..=2 * reach)
        .map(|at| {
            let distance = at as f64 - reach as f64;
            (-distance * distance / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|weight| (weight / sum) as f32).collect()
}

/// `matte` filtered by `weights` (odd in number, the middle one the pixel's) across and then
/// down, the edges held.
fn separable(matte: &Matte, weights: &[f32]) -> Matte {
    let (width, height) = (matte.width as usize, matte.height as usize);
    if width == 0 || height == 0 || matte.data.len() != width * height {
        return matte.clone();
    }
    let reach = weights.len() / 2;
    let mut across = vec![0.0_f32; width * height];
    for y in 0..height {
        for x in 0..width {
            across[y * width + x] = weights
                .iter()
                .enumerate()
                .map(|(offset, weight)| {
                    weight * matte.data[y * width + held(x, offset, reach, width)]
                })
                .sum();
        }
    }
    let mut down = vec![0.0_f32; width * height];
    for y in 0..height {
        for x in 0..width {
            down[y * width + x] = weights
                .iter()
                .enumerate()
                .map(|(offset, weight)| weight * across[held(y, offset, reach, height) * width + x])
                .sum();
        }
    }
    matte.like(down)
}

/// The radii of the [`BOXES`] box means of a Gaussian of `sigma` pixels.
fn box_radii(sigma: f64) -> [usize; BOXES] {
    let n = BOXES as f64;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut lower = ideal.floor() as usize;
    if lower.is_multiple_of(2) {
        lower = lower.saturating_sub(1);
    }
    let lower = lower.max(1);
    let upper = lower + 2;
    let l = lower as f64;
    let narrower = ((12.0 * sigma * sigma - n * l * l - 4.0 * n * l - 3.0 * n) / (-4.0 * l - 4.0))
        .round()
        .clamp(0.0, n) as usize;
    std::array::from_fn(|at| {
        let width = if at < narrower { lower } else { upper };
        (width - 1) / 2
    })
}

/// `matte` filtered by itself (He, Sun and Tang's guided filter, the matte its own guide): in
/// each box of `radius` the output is `a × value + b`, `a = var / (var + epsilon)` and
/// `b = mean − a × mean`, each pixel taking the means of the `a` and `b` of the boxes over it.
fn self_guided(matte: &Matte, radius: usize, epsilon: f32) -> Matte {
    let mean = box_mean(matte, radius);
    let squares = matte.like(matte.data.iter().map(|value| value * value).collect());
    let mean_squares = box_mean(&squares, radius);
    let (slopes, offsets): (Vec<f32>, Vec<f32>) = mean
        .data
        .iter()
        .zip(&mean_squares.data)
        .map(|(&m, &square)| {
            let variance = (square - m * m).max(0.0);
            let slope = variance / (variance + epsilon.max(1e-12));
            (slope, m - slope * m)
        })
        .unzip();
    let slopes = box_mean(&matte.like(slopes), radius);
    let offsets = box_mean(&matte.like(offsets), radius);
    matte.like(
        matte
            .data
            .iter()
            .zip(&slopes.data)
            .zip(&offsets.data)
            .map(|((&value, &slope), &offset)| (slope * value + offset).clamp(0.0, 1.0))
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------------
// The parts of people
// ---------------------------------------------------------------------------------------------

/// A person of a frame as the series of parts keeps it: the points of its body and of its face.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    /// The [`BODY_POINTS`] points of its body (the pose's): x and y in shares of the upright
    /// picture, and how visible each is, from 0 to 1.
    pub body: Vec<[f32; 3]>,
    /// The [`MESH_POINTS`] points of the mesh of its face, x and y in shares of the upright
    /// picture, where one was found.
    pub face: Option<Vec<[f32; 2]>>,
}

/// What the series of parts keeps of a frame: how much each pixel is of each of the
/// [`CLASSES`] classes of Selfie Multiclass (each a matte over the whole picture, of any size),
/// and the people found there.
#[derive(Clone, Debug, PartialEq)]
pub struct Parts {
    pub classes: Vec<Matte>,
    pub people: Vec<Person>,
}

/// The matte of the parts `asked` of the people of `parts`, of `width × height` pixels: the
/// union of each part's (§14.2), which the server multiplies by the matte of the objects:
///
/// - Face: the skin of the face, and the oval of each face's mesh.
/// - Hair: hair.
/// - Torso: the skin of the body within the polygon of each person's shoulders and hips, grown
///   a little.
/// - Clothing Top and Clothing Bottom: clothes above, or below, the line of each person's hips,
///   within what the person reaches; clothes that no person reaches are of the top.
/// - Arms and Legs: the skin of the body within the bones of the arms (shoulder, elbow, wrist)
///   and of the legs (hip, knee, ankle), each a line of a width of its own.
/// - Shoes: the rest (what is neither skin, hair nor clothes) below each person's ankles.
/// - Hat: the rest above each face's brows, over its head.
///
/// A part of a class that `parts` does not hold, or of a point that is not seen, is nothing.
#[must_use]
pub fn parts_matte(parts: &Parts, asked: &[PersonPart], width: u32, height: u32) -> Matte {
    let mut united = Matte::new(width, height, 0.0);
    if asked.is_empty() || width == 0 || height == 0 {
        return united;
    }
    let mut classes = Classes {
        planes: &parts.classes,
        sized: std::array::from_fn(|_| None),
        width,
        height,
    };
    let bodies: Vec<Body> = parts
        .people
        .iter()
        .map(|person| Body::of(person, width, height))
        .collect();
    for &part in asked {
        if let Some(made) = part_of(part, &mut classes, &bodies, width, height) {
            for (one, two) in united.data.iter_mut().zip(&made.data) {
                *one = one.max(*two);
            }
        }
    }
    united
}

/// The classes of a frame, each resized to the matte's size the first time it is asked for.
struct Classes<'a> {
    planes: &'a [Matte],
    sized: [Option<Matte>; CLASSES],
    width: u32,
    height: u32,
}

impl Classes<'_> {
    /// The class `class` at the matte's size; none of one that the frame does not hold.
    fn get(&mut self, class: usize) -> Option<&Matte> {
        let plane = self.planes.get(class)?;
        let slot = self.sized.get_mut(class)?;
        if slot.is_none() {
            *slot = Some(resized(plane, self.width, self.height));
        }
        slot.as_ref()
    }
}

/// The matte of `part` of the frame, of `width × height` pixels.
fn part_of(
    part: PersonPart,
    classes: &mut Classes<'_>,
    bodies: &[Body],
    width: u32,
    height: u32,
) -> Option<Matte> {
    let soft = LINE_SOFTNESS * height as f32;
    let mut cover = Cover::new(width, height);
    let class = match part {
        PersonPart::Hair => return classes.get(HAIR).cloned(),
        PersonPart::Face => {
            for body in bodies {
                body.oval(&mut cover);
            }
            let skin = classes.get(FACE_SKIN)?;
            return Some(
                skin.like(
                    skin.data
                        .iter()
                        .zip(&cover.matte.data)
                        .map(|(a, b)| a.max(*b))
                        .collect(),
                ),
            );
        }
        PersonPart::Torso => {
            for body in bodies {
                body.torso(&mut cover);
            }
            BODY_SKIN
        }
        PersonPart::Arms => {
            for body in bodies {
                body.arms(&mut cover);
            }
            BODY_SKIN
        }
        PersonPart::Legs => {
            for body in bodies {
                body.legs(&mut cover);
            }
            BODY_SKIN
        }
        PersonPart::ClothingTop | PersonPart::ClothingBottom => {
            cover = clothes_side(bodies, part == PersonPart::ClothingTop, width, height, soft);
            CLOTHES
        }
        PersonPart::Shoes => {
            let margin = ANKLE_MARGIN * height as f32;
            for body in bodies {
                if let (Some(reach), Some(ankles)) = (body.reach, body.ankles()) {
                    cover.rows(reach, ankles - margin, false, soft);
                }
            }
            OTHERS
        }
        PersonPart::Hat => {
            for body in bodies {
                if let Some((line, [left, right])) = body.brows() {
                    cover.rows([left, 0.0, right, line + soft], line, true, soft);
                }
            }
            OTHERS
        }
    };
    Some(times(classes.get(class)?, &cover.matte))
}

/// Where clothes are of the top (`top`) or of the bottom: within what each person reaches, above
/// or below the line of its hips (all of its reach of the top where its hips are not seen); and,
/// of the top, every pixel that no person reaches.
fn clothes_side(bodies: &[Body], top: bool, width: u32, height: u32, soft: f32) -> Cover {
    let mut side = Cover::new(width, height);
    let mut reached = Cover::new(width, height);
    for body in bodies {
        let Some(reach) = body.reach else {
            continue;
        };
        reached.rows(reach, f32::INFINITY, true, 1.0);
        match body.hips() {
            Some(line) => side.rows(reach, line, top, soft),
            None if top => side.rows(reach, f32::INFINITY, true, 1.0),
            None => {}
        }
    }
    if top {
        for (value, covered) in side.matte.data.iter_mut().zip(&reached.matte.data) {
            *value = value.max(1.0 - covered);
        }
    }
    side
}

/// A person of a frame in the pixels of a matte.
struct Body {
    /// Its points, where they are seen enough ([`LEAST_VISIBLE`]).
    points: Vec<Option<[f32; 2]>>,
    /// The points of the mesh of its face, where it has one.
    face: Option<Vec<[f32; 2]>>,
    /// Left, top, right and bottom of what it reaches: the box of its points and of its face,
    /// grown by [`REACH_GROWTH`] of its longer side; none where none of them is seen.
    reach: Option<[f32; 4]>,
    /// The width of its shoulders, or a guess of it of what it reaches, at least
    /// [`LEAST_SHOULDERS`].
    shoulders: f32,
}

impl Body {
    /// `person` in the pixels of a matte of `width × height`.
    fn of(person: &Person, width: u32, height: u32) -> Body {
        let (w, h) = (width as f32, height as f32);
        let points: Vec<Option<[f32; 2]>> = person
            .body
            .iter()
            .map(|&[x, y, visible]| (visible >= LEAST_VISIBLE).then_some([x * w, y * h]))
            .collect();
        let face: Option<Vec<[f32; 2]>> = person
            .face
            .as_ref()
            .map(|mesh| mesh.iter().map(|&[x, y]| [x * w, y * h]).collect());
        let seen: Vec<[f32; 2]> = points
            .iter()
            .flatten()
            .copied()
            .chain(face.iter().flatten().copied())
            .collect();
        let reach = bounds(&seen).map(|[left, top, right, bottom]| {
            let grow = REACH_GROWTH * (right - left).max(bottom - top);
            [left - grow, top - grow, right + grow, bottom + grow]
        });
        let at = |index: usize| points.get(index).copied().flatten();
        let shoulders = match (at(pose::SHOULDERS[0]), at(pose::SHOULDERS[1])) {
            (Some(a), Some(b)) => (a[0] - b[0]).hypot(a[1] - b[1]),
            _ => reach.map_or(0.0, |[left, _, right, _]| {
                SHOULDERS_OF_REACH * (right - left)
            }),
        }
        .max(LEAST_SHOULDERS);
        Body {
            points,
            face,
            reach,
            shoulders,
        }
    }

    /// Its point `index`, where it is seen.
    fn at(&self, index: usize) -> Option<[f32; 2]> {
        self.points.get(index).copied().flatten()
    }

    /// The row of its hips: the mean of those seen.
    fn hips(&self) -> Option<f32> {
        mean_row(&[self.at(pose::HIPS[0]), self.at(pose::HIPS[1])])
    }

    /// The row of its higher ankle seen.
    fn ankles(&self) -> Option<f32> {
        [self.at(pose::ANKLES[0]), self.at(pose::ANKLES[1])]
            .into_iter()
            .flatten()
            .map(|[_, y]| y)
            .reduce(f32::min)
    }

    /// The row of its brows, and the left and right of the head above them: of the mesh's
    /// brows and oval where it has a face, else above its eyes, between its ears or its eyes.
    fn brows(&self) -> Option<(f32, [f32; 2])> {
        if let Some(face) = &self.face {
            let brows: Vec<[f32; 2]> = mesh::RIGHT_BROW
                .iter()
                .chain(&mesh::LEFT_BROW)
                .filter_map(|&index| face.get(index).copied())
                .collect();
            let oval: Vec<[f32; 2]> = mesh::OVAL
                .iter()
                .filter_map(|&index| face.get(index).copied())
                .collect();
            if let (Some([_, top, _, _]), Some([left, _, right, _])) =
                (bounds(&brows), bounds(&oval))
            {
                let grow = HEAD_GROWTH * (right - left);
                return Some((top, [left - grow, right + grow]));
            }
        }
        let (a, b) = (self.at(EYES[0])?, self.at(EYES[1])?);
        let apart = (a[0] - b[0]).hypot(a[1] - b[1]);
        let line = a[1].min(b[1]) - BROWS_ABOVE_EYES * apart;
        let ends: Vec<[f32; 2]> = [self.at(EARS[0]), self.at(EARS[1]), Some(a), Some(b)]
            .into_iter()
            .flatten()
            .collect();
        let [left, _, right, _] = bounds(&ends)?;
        let grow = HEAD_GROWTH * (right - left).max(apart);
        Some((line, [left - grow, right + grow]))
    }

    /// The oval of its face's mesh, where it has one.
    fn oval(&self, cover: &mut Cover) {
        let Some(face) = &self.face else {
            return;
        };
        let oval: Vec<[f32; 2]> = mesh::OVAL
            .iter()
            .filter_map(|&index| face.get(index).copied())
            .collect();
        cover.polygon(&oval, 0.0);
    }

    /// Its torso: the polygon of its shoulders and hips, grown by [`TORSO_GROWTH`] of the width
    /// of its shoulders, where all four are seen.
    fn torso(&self, cover: &mut Cover) {
        let corners = [
            self.at(pose::SHOULDERS[0]),
            self.at(pose::SHOULDERS[1]),
            self.at(pose::HIPS[1]),
            self.at(pose::HIPS[0]),
        ];
        if let [Some(a), Some(b), Some(c), Some(d)] = corners {
            cover.polygon(&[a, b, c, d], TORSO_GROWTH * self.shoulders);
        }
    }

    /// Its arms: shoulder to elbow to wrist, each side, of a radius of [`ARM_RADIUS`] of the
    /// width of its shoulders.
    fn arms(&self, cover: &mut Cover) {
        for side in 0..2 {
            let bones = [pose::SHOULDERS[side], ELBOWS[side], WRISTS[side]];
            self.bones(cover, &bones, ARM_RADIUS * self.shoulders);
        }
    }

    /// Its legs: hip to knee to ankle, each side, of a radius of [`LEG_RADIUS`] of the width of
    /// its shoulders.
    fn legs(&self, cover: &mut Cover) {
        for side in 0..2 {
            let bones = [pose::HIPS[side], pose::KNEES[side], pose::ANKLES[side]];
            self.bones(cover, &bones, LEG_RADIUS * self.shoulders);
        }
    }

    /// The lines between the points `chain` that follow one another, where both are seen.
    fn bones(&self, cover: &mut Cover, chain: &[usize], radius: f32) {
        for pair in chain.windows(2) {
            if let (Some(a), Some(b)) = (self.at(pair[0]), self.at(pair[1])) {
                cover.capsule(a, b, radius);
            }
        }
    }
}

/// The mean row of the points of `points` that are there.
fn mean_row(points: &[Option<[f32; 2]>]) -> Option<f32> {
    let rows: Vec<f32> = points.iter().flatten().map(|[_, y]| *y).collect();
    (!rows.is_empty()).then(|| rows.iter().sum::<f32>() / rows.len() as f32)
}

/// Left, top, right and bottom of `points`; none of none.
fn bounds(points: &[[f32; 2]]) -> Option<[f32; 4]> {
    let (first, rest) = points.split_first()?;
    let mut bounds = [first[0], first[1], first[0], first[1]];
    for &[x, y] in rest {
        bounds = [
            bounds[0].min(x),
            bounds[1].min(y),
            bounds[2].max(x),
            bounds[3].max(y),
        ];
    }
    Some(bounds)
}

#[cfg(test)]
#[path = "mask_tests.rs"]
mod tests;
