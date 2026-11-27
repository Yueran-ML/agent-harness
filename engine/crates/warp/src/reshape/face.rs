//! The face slimmed (§13.4.2, the beauty research §2.2): a local translation at each of the 21
//! points of the jaw, towards the line of the face's middle (P168 to P152),
//!
//! ```text
//! t_i = δ·v·ω_i·F·n_i,   δ = 0.05,   R_i = 0.25·F
//! D(x) = −Σ w(|x − P_i| / R_i)·t_i / max(1, Σ w(|x − P_i| / R_i)),  times (1 − the features)
//! ```
//!
//! `ω_i` 1 at the angles of the jaw, 0.5 under the cheekbones, 0.2 in front of the ears and 0 at
//! the chin, linear between by their order; `n_i` the unit normal from `P_i` to the middle
//! line. Since `|t_i| ≤ 0.2·R_i` and the falloff does not depend on how far a point is moved,
//! one kernel's least derivative is about 0.69: it does not fold. A radius is at most 0.8 of the
//! distance to the nearest point of an eye or of the mouth, and half the distance to another
//! face, and a kernel made smaller moves less in step, so that its translation stays within
//! 0.2 of its radius. The far side of a turned face is drawn in by its visible width over the
//! near side's, and not at all beyond 30° of yaw. The field is held off the eyes, the brows and
//! the lips by a soft mask of 0.05 F about them.

use std::cmp::Ordering;

use super::{
    distance, dot, mesh, minus, nearest, plus, point, polygon_distance, times, unit_of, Measured,
};
use crate::falloff::{smoothstep, unit, w};

/// δ: the share of the face's width that a jaw angle is drawn in by at a slider of 1.
pub const DELTA: f64 = 0.05;

/// The radius of a kernel, over the face's width.
pub const RADIUS: f64 = 0.25;

/// The most a kernel's radius is of its distance to the nearest point of an eye or the mouth.
pub const FEATURES: f64 = 0.8;

/// The soft edge of the mask of the eyes, brows and lips, over the face's width.
pub const FEATHER: f64 = 0.05;

/// The yaw beyond which the far side of a face is not drawn in, degrees.
pub const TURNED: f64 = 30.0;

/// ω of each point of [`mesh::JAW`], in its order.
pub const WEIGHTS: [f64; 21] = [
    0.2,
    0.5,
    2.0 / 3.0,
    5.0 / 6.0,
    1.0,
    1.0,
    0.75,
    0.5,
    0.25,
    0.0,
    0.0,
    0.0,
    0.25,
    0.5,
    0.75,
    1.0,
    1.0,
    5.0 / 6.0,
    2.0 / 3.0,
    0.5,
    0.2,
];

/// The place of the chin in [`mesh::JAW`]: the points before it are of the face's right side.
const CHIN_PLACE: usize = 10;

/// One kernel of the slimming.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kernel {
    /// Its centre, a point of the jaw.
    pub centre: [f64; 2],
    /// Its radius.
    pub radius: f64,
    /// Its translation `t`, towards the face's middle.
    pub shift: [f64; 2],
}

/// The slimming of one face.
#[derive(Clone, Debug, PartialEq)]
pub struct Slimming {
    /// Its kernels.
    pub kernels: Vec<Kernel>,
    /// The loops of the eyes, the brows and the lips that it is held off.
    features: Vec<Vec<[f64; 2]>>,
    /// The soft edge about them.
    feather: f64,
}

impl Slimming {
    /// The slimming of the face of `landmarks` (measured as `measured`, turned by `yaw`
    /// degrees) at the slider `value` (0 to 1), its radii at most `room` of their centres; none
    /// where nothing is drawn in.
    #[must_use]
    pub fn of(
        landmarks: &[[f64; 3]],
        measured: &Measured,
        value: f64,
        yaw: f64,
        room: &dyn Fn([f64; 2]) -> f64,
    ) -> Option<Slimming> {
        let value = unit(value);
        if value <= 0.0 || landmarks.len() < mesh::POINTS {
            return None;
        }
        let width = measured.width;
        let bridge = point(landmarks, mesh::NOSE_BRIDGE);
        let middle = unit_of(minus(point(landmarks, mesh::CHIN), bridge))?;
        let sides = sides(landmarks, yaw);
        let guarded: Vec<[f64; 2]> = mesh::RIGHT_EYE
            .iter()
            .chain(&mesh::LEFT_EYE)
            .chain(&mesh::OUTER_LIPS)
            .map(|&index| point(landmarks, index))
            .collect();
        let mut kernels = Vec::new();
        for (place, (&index, &weight)) in mesh::JAW.iter().zip(&WEIGHTS).enumerate() {
            let side = match place.cmp(&CHIN_PLACE) {
                Ordering::Less => sides[0],
                Ordering::Greater => sides[1],
                Ordering::Equal => 0.0,
            };
            let weight = weight * side;
            if weight <= 0.0 {
                continue;
            }
            let centre = point(landmarks, index);
            let foot = plus(bridge, times(middle, dot(minus(centre, bridge), middle)));
            let Some(inward) = unit_of(minus(foot, centre)) else {
                continue;
            };
            let radius = (RADIUS * width)
                .min(FEATURES * nearest(&guarded, centre))
                .min(room(centre));
            if radius.is_nan() || radius <= 1e-6 {
                continue;
            }
            let share = radius / (RADIUS * width);
            kernels.push(Kernel {
                centre,
                radius,
                shift: times(inward, DELTA * value * weight * width * share),
            });
        }
        if kernels.is_empty() {
            return None;
        }
        let loops: [&[usize]; 5] = [
            &mesh::RIGHT_EYE_LOOP,
            &mesh::LEFT_EYE_LOOP,
            &mesh::RIGHT_BROW_LOOP,
            &mesh::LEFT_BROW_LOOP,
            &mesh::OUTER_LIPS,
        ];
        let features: Vec<Vec<[f64; 2]>> = loops
            .iter()
            .map(|indices| {
                indices
                    .iter()
                    .map(|&index| point(landmarks, index))
                    .collect()
            })
            .collect();
        Some(Slimming {
            kernels,
            features,
            feather: FEATHER * width,
        })
    }

    /// The displacement at `at`.
    #[must_use]
    pub fn displacement(&self, at: [f64; 2]) -> [f64; 2] {
        let mut sum = [0.0, 0.0];
        let mut weights = 0.0;
        for kernel in &self.kernels {
            let weight = w(distance(at, kernel.centre) / kernel.radius);
            if weight > 0.0 {
                sum = plus(sum, times(kernel.shift, weight));
                weights += weight;
            }
        }
        if weights <= 0.0 {
            return [0.0, 0.0];
        }
        let kept = 1.0 - self.guarded(at);
        times(sum, -kept / weights.max(1.0))
    }

    /// How much `at` is of the eyes, the brows and the lips: 1 in them, falling to 0 over the
    /// soft edge about them.
    #[must_use]
    pub fn guarded(&self, at: [f64; 2]) -> f64 {
        self.features
            .iter()
            .map(|polygon| 1.0 - smoothstep(0.0, self.feather, polygon_distance(polygon, at)))
            .fold(0.0, f64::max)
    }

    /// The bounds `[x0, y0, x1, y1]` of its kernels.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        self.kernels.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |bounds, kernel| {
                [
                    bounds[0].min(kernel.centre[0] - kernel.radius),
                    bounds[1].min(kernel.centre[1] - kernel.radius),
                    bounds[2].max(kernel.centre[0] + kernel.radius),
                    bounds[3].max(kernel.centre[1] + kernel.radius),
                ]
            },
        )
    }
}

/// The share of their translations that the kernels of the face's right side (234) and of its
/// left side (454) take: 1 for the side nearer the camera, and for the far side its visible
/// half width over the near side's, or 0 beyond [`TURNED`] of yaw.
fn sides(landmarks: &[[f64; 3]], yaw: f64) -> [f64; 2] {
    let right = point(landmarks, mesh::RIGHT_SIDE);
    let left = point(landmarks, mesh::LEFT_SIDE);
    let nose = point(landmarks, mesh::NOSE_TIP);
    let Some(across) = unit_of(minus(left, right)) else {
        return [1.0, 1.0];
    };
    let right_half = dot(minus(nose, right), across).max(0.0);
    let left_half = dot(minus(left, nose), across).max(0.0);
    let wider = right_half.max(left_half);
    if wider <= 0.0 {
        return [1.0, 1.0];
    }
    let far = if yaw.abs() > TURNED {
        0.0
    } else {
        right_half.min(left_half) / wider
    };
    match right_half.total_cmp(&left_half) {
        Ordering::Less => [far, 1.0],
        Ordering::Greater => [1.0, far],
        Ordering::Equal => [1.0, 1.0],
    }
}
