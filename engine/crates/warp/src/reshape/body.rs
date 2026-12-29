//! The waist, the upper arms and the thighs slimmed (§13.4.4; the beauty research §2.4 slims
//! the waist, "以腰为例，手臂、大腿同理", and the arms and thighs alike). Of a bone from A to B of
//! length `Lt`, its unit axis `a` and normal `n`,
//!
//! ```text
//! s = (x − A)·a / Lt,   d = (x − A)·n,   k = 0.12·v·f(s)
//! u = x + n·d·k·m(x)
//! ```
//!
//! so that the picture at `x` is taken from farther from the bone's line and the body looks
//! narrower about it. The waist runs from the middle of the shoulders (11, 12) to the middle of
//! the hips (23, 24), `f(s) = w(|s − 0.65| / 0.45)`; each upper arm from its shoulder to its
//! elbow (11–13, 12–14) and each thigh from its hip to its knee (23–25, 24–26),
//! `f(s) = w(|s − 0.5| / 0.5)`, and only where both of its keypoints are visible (0.5 and up).
//! `m` is the protection of the background ([`protect`]): 1 in the person's mask
//! (the pose's mask where the multiclass model finds no background), `w(r/μ)` at `r` outside it
//! with μ a quarter of the shoulders' width, 0 in other people's masks. The five bones' fields
//! are summed, each held to the cap of the nearest face (§13.3).
//!
//! An arm or a thigh is narrow beside what its strip of the mask holds (the chest beside the
//! upper arms, the other thigh): its field is also times `w(|d| / (0.5·Lt))`, which leaves the
//! limb and a band about it, so that the arms do not squeeze the chest as a second waist.
//!
//! With the second level of protection the straight lines in the band about the person (found
//! on the picture at a quarter of its size, at least a tenth of the person's height long) lose
//! the normal component of the displacement near them; then the whole is checked against
//! folding and scaled down until it does not.

use super::protect::{self, Weights};
use super::{distance, dot, minus, perpendicular, plus, pose, times, visible};
use super::{Caps, Part, Pictures, Scene, Settings};
use crate::falloff::{unit, w};
use crate::lines::{self, Segment};
use crate::{jacobian, Plane, Window, CELL, LEAST};

/// κ: how much slimmer the body is made at a slider of 1.
pub const SLIMMER: f64 = 0.12;

/// The place along the waist's bone of its narrowest, and how far either side its slimming
/// reaches, over the bone's length.
pub const WAIST: [f64; 2] = [0.65, 0.45];

/// The same of a limb's bone.
pub const LIMB: [f64; 2] = [0.5, 0.5];

/// How far from its line a limb's slimming reaches, over its bone's length.
pub const LATERAL: f64 = 0.5;

/// μ: the band of the protection about the person, over the width of the shoulders.
pub const BAND: f64 = 0.25;

/// The least length of a line that is protected, over the person's height.
pub const LONG: f64 = 0.1;

/// How far from a line its protection reaches, over μ.
pub const NEAR_LINE: f64 = 0.25;

/// The scale of the grey picture that the lines are found in: a quarter.
pub const QUARTER: f64 = 0.25;

/// What a bone is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// From the middle of the shoulders to the middle of the hips.
    Waist,
    /// From a shoulder to its elbow.
    Arm,
    /// From a hip to its knee.
    Thigh,
}

/// A bone of the body that is slimmed about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bone {
    /// Its first end, A.
    pub from: [f64; 2],
    /// Its other end, B.
    pub to: [f64; 2],
    /// What it is of.
    pub kind: Kind,
}

impl Bone {
    /// The displacement at `at` of its slimming at the slider `value` (0 to 1), before the
    /// protection `m` and the cap.
    #[must_use]
    pub fn displacement(&self, at: [f64; 2], value: f64) -> [f64; 2] {
        let length = distance(self.from, self.to);
        if length.is_nan() || length <= 0.0 {
            return [0.0, 0.0];
        }
        let along = times(minus(self.to, self.from), 1.0 / length);
        let normal = perpendicular(along);
        let offset = minus(at, self.from);
        let (s, d) = (dot(offset, along) / length, dot(offset, normal));
        let (place, reach) = match self.kind {
            Kind::Waist => (WAIST[0], WAIST[1]),
            Kind::Arm | Kind::Thigh => (LIMB[0], LIMB[1]),
        };
        let lateral = match self.kind {
            Kind::Waist => 1.0,
            Kind::Arm | Kind::Thigh => w(d.abs() / (LATERAL * length)),
        };
        let k = SLIMMER * unit(value) * w((s - place).abs() / reach);
        times(normal, d * k * lateral)
    }
}

/// The bones of a person of `keypoints` whose keypoints are visible: the waist where both
/// shoulders and both hips are, each upper arm and each thigh where both of its ends are.
#[must_use]
pub fn bones(keypoints: &[[f64; 4]]) -> Vec<Bone> {
    let at = |index: usize| visible(keypoints, index);
    let mut bones = Vec::new();
    let [left_shoulder, right_shoulder] = pose::SHOULDERS;
    let [left_hip, right_hip] = pose::HIPS;
    if let (Some(a), Some(b), Some(c), Some(d)) = (
        at(left_shoulder),
        at(right_shoulder),
        at(left_hip),
        at(right_hip),
    ) {
        bones.push(Bone {
            from: middle(a, b),
            to: middle(c, d),
            kind: Kind::Waist,
        });
    }
    let limbs = [
        (pose::SHOULDERS[0], pose::ELBOWS[0], Kind::Arm),
        (pose::SHOULDERS[1], pose::ELBOWS[1], Kind::Arm),
        (pose::HIPS[0], pose::KNEES[0], Kind::Thigh),
        (pose::HIPS[1], pose::KNEES[1], Kind::Thigh),
    ];
    for (from, to, kind) in limbs {
        if let (Some(from), Some(to)) = (at(from), at(to)) {
            bones.push(Bone { from, to, kind });
        }
    }
    bones
}

/// The point halfway between two points.
fn middle(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])]
}

/// The body's warp over the samples about the person, and the straight lines about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Warped {
    /// Its field, over the person and the band about them.
    pub part: Part,
    /// The straight lines in the band about the person (picture pixels), which its warp is to
    /// keep straight; what [`Reshaped::bent`](super::Reshaped::bent) counts.
    pub lines: Vec<Segment>,
    /// The share of it kept by its check against folding.
    pub share: f64,
}

/// The body's warp of `settings` (its slider `body`, its person and its protection) in
/// `scene`, held to `caps`, the lines found in the grey that `pictures` gives; none where
/// nothing is slimmed: no slider, no such person, no mask, no visible shoulders or no bone.
pub fn warp(
    scene: &Scene,
    settings: &Settings,
    caps: &Caps,
    pictures: &mut dyn Pictures,
) -> Option<Warped> {
    let value = unit(settings.body);
    if value <= 0.0 {
        return None;
    }
    let place = settings.person.unwrap_or(0);
    let person = scene.people.get(place)?;
    let mask = person.mask.as_ref()?;
    let shoulders = (
        visible(&person.keypoints, pose::SHOULDERS[0])?,
        visible(&person.keypoints, pose::SHOULDERS[1])?,
    );
    let reach = BAND * distance(shoulders.0, shoulders.1);
    let bones = bones(&person.keypoints);
    if reach.is_nan() || reach <= 0.0 || bones.is_empty() {
        return None;
    }
    let cell = f64::from(CELL);
    let size = crate::samples(scene.picture, CELL);
    let background = scene.background.as_ref();
    let own = |column: u32, row: u32| inside(mask, background, column, row);
    let bounds = held(mask, background)?;
    let window = bounds.grown((reach / cell).ceil() as u32 + 1, size);
    let others: Vec<&Plane<u8>> = scene
        .people
        .iter()
        .enumerate()
        .filter(|&(other, _)| other != place)
        .filter_map(|(_, other)| other.mask.as_ref())
        .collect();
    let weights = protect::weights(&own, &others, window, cell, reach);
    let mut part = slimmed(&bones, &weights, value, caps);
    let [dx, dy] = [
        shoulders.1[0] - shoulders.0[0],
        shoulders.1[1] - shoulders.0[1],
    ];
    // Project the stored mask window onto the normal to the shoulder line.
    let height = (dy.abs() * f64::from(bounds.columns()) + dx.abs() * f64::from(bounds.rows()))
        / dx.hypot(dy)
        * cell;
    let lines = lines_about(&weights, height, pictures);
    if settings.protect >= protect::LINES {
        protect::straighten(&mut part.field, window, cell, &lines, NEAR_LINE * reach);
    }
    let share = jacobian::share(&part.field, LEAST);
    if share < 1.0 {
        part.scale(share);
    }
    Some(Warped { part, lines, share })
}

/// Whether sample (column, row) is in the person's mask: the pose's mask at least half where the
/// multiclass model does not find background.
fn inside(mask: &Plane<u8>, background: Option<&Plane<u8>>, column: u32, row: u32) -> bool {
    if column >= mask.width || row >= mask.height {
        return false;
    }
    let person = mask.at(column, row);
    let not_background = background.map_or(255, |background| {
        if column < background.width && row < background.height {
            255 - background.at(column, row)
        } else {
            255
        }
    });
    person.min(not_background) >= 128
}

/// The samples that the person's mask holds; none where it holds none.
fn held(mask: &Plane<u8>, background: Option<&Plane<u8>>) -> Option<Window> {
    let mut found: Option<Window> = None;
    for row in 0..mask.height {
        for column in 0..mask.width {
            if inside(mask, background, column, row) {
                let here = Window {
                    i0: column,
                    j0: row,
                    i1: column,
                    j1: row,
                };
                found = Some(found.map_or(here, |found| found.union(here)));
            }
        }
    }
    found
}

/// The bones' fields summed over the window of `weights`, each times the weight there and held
/// to the cap.
fn slimmed(bones: &[Bone], weights: &Weights, value: f64, caps: &Caps) -> Part {
    let window = weights.window;
    let mut part = Part::zero(window, CELL as f32);
    for row in 0..window.rows() {
        for column in 0..window.columns() {
            let weight = weights.at(window.i0 + column, window.j0 + row);
            if weight <= 0.0 {
                continue;
            }
            let at = part.point(column, row);
            let sum = bones.iter().fold([0.0, 0.0], |sum, bone| {
                plus(
                    sum,
                    caps.held(at, times(bone.displacement(at, value), weight)),
                )
            });
            *part.field.data.at_mut(column, row) = [sum[0] as f32, sum[1] as f32];
        }
    }
    part
}

/// The straight lines in the band of `weights` at least [`LONG`] of the person's `height` long,
/// found on the grey of the window at a [`QUARTER`] of the picture's size; none without it.
fn lines_about(weights: &Weights, height: f64, pictures: &mut dyn Pictures) -> Vec<Segment> {
    let cell = f64::from(CELL);
    let rect = weights.window.picture(cell);
    pictures.grey(rect, QUARTER).map_or_else(Vec::new, |grey| {
        lines::detect(&grey.plane, LONG * height * grey.scale)
            .into_iter()
            .map(|segment| segment.mapped(|at| grey.picture_of(at)))
            .filter(|line| protect::crosses(line, weights, cell))
            .collect()
    })
}
