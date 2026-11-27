//! The eyes enlarged (§13.4.1, the beauty research §2.1): Gustafsson's local scaling in an
//! ellipse along each eye. Of an eye of centre `c` (the mean of its contour), its axis `e1`
//! from the inner corner to the outer, its width `we` and the radii `R1 = we`, `R2 = 0.75·we`
//! (at most 0.9 of the distance to the brow),
//!
//! ```text
//! ρ = |((x − c)·e1 / R1, (x − c)·e2 / R2)|
//! u = c + (x − c)·(1 − a·(1 − ρ)²)    for ρ < 1, u = x beyond
//! a = 1 − 1/M,  M = 1 + 0.15·v
//! ```
//!
//! so that the centre is enlarged by M and nothing at or beyond the ellipse moves; along each
//! ray the map is monotonic for `a` in (−3, 1), so it does not fold. Both eyes take one M, at
//! most 1.15 and such that neither iris is wider than 0.22 of E after; neither is enlarged where
//! either is closed or out of the picture.
//!
//! Glasses: where the straight lines of the grey picture about an eye ([`lines::detect`]) hold
//! one that lies on the ring from 1.0 to 1.6 of its ellipse for at least 0.8 of its width (and
//! not along its brow, whose lower edge lies on that ring too), the ellipse is shrunk to end 0.1
//! of the eye's width inside that frame, and M of both eyes is held to `1 + 0.5·(M − 1)`.

use super::{
    distance, dot, ellipse_bounds, mean, mesh, minus, perpendicular, plus, point, polygon_distance,
    times, union, unit_of, Measured, Pictures,
};
use crate::falloff::unit;
use crate::lines::{self, Segment};

/// The enlargement of the centre of an eye at a slider of 1, less 1.
pub const PER: f64 = 0.15;

/// The most enlargement.
pub const MOST: f64 = 1.15;

/// The widest that an iris may be made, over the distance E between the irises.
pub const IRIS: f64 = 0.22;

/// The lids nearer than this share of its width close an eye.
pub const CLOSED: f64 = 0.12;

/// The ring about an eye's ellipse where the frame of glasses is looked for, in ρ.
pub const RING: [f64; 2] = [1.0, 1.6];

/// The least length of a frame on the ring, over the eye's width.
pub const FRAME: f64 = 0.8;

/// How far inside a frame an ellipse is shrunk to end, over the eye's width.
pub const INSIDE: f64 = 0.1;

/// How near its brow a line on the ring is not taken for a frame, over the eye's width.
pub const BROW: f64 = 0.1;

/// The side of the grey picture of a ring that is asked for, at most, pixels.
const RING_PIXELS: f64 = 256.0;

/// One eye's ellipse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// Its centre, picture pixels.
    pub centre: [f64; 2],
    /// The unit axis from its inner corner to its outer.
    pub along: [f64; 2],
    /// The radii of its ellipse along that axis and across it.
    pub radii: [f64; 2],
    /// Its width, from corner to corner.
    pub width: f64,
}

impl Eye {
    /// The eye of `contour` (its 16 points), `corners` (outer, inner) and `brow` of
    /// `landmarks`; none for an eye of no width.
    fn of(
        landmarks: &[[f64; 3]],
        contour: &[usize],
        corners: [usize; 2],
        brow: &[usize],
    ) -> Option<Eye> {
        let points: Vec<[f64; 2]> = contour
            .iter()
            .map(|&index| point(landmarks, index))
            .collect();
        let centre = mean(&points);
        let (outer, inner) = (point(landmarks, corners[0]), point(landmarks, corners[1]));
        let width = distance(outer, inner);
        let along = unit_of(minus(outer, inner))?;
        let brow: Vec<[f64; 2]> = brow.iter().map(|&index| point(landmarks, index)).collect();
        let across = (0.75 * width).min(0.9 * distance(centre, mean(&brow)));
        if across.is_nan() || across <= 0.0 {
            return None;
        }
        Some(Eye {
            centre,
            along,
            radii: [width, across],
            width,
        })
    }

    /// The distance of `at` from its centre in its ellipse, ρ: 1 on the ellipse.
    #[must_use]
    pub fn rho(&self, at: [f64; 2]) -> f64 {
        let offset = minus(at, self.centre);
        (dot(offset, self.along) / self.radii[0])
            .hypot(dot(offset, perpendicular(self.along)) / self.radii[1])
    }

    /// The displacement at `at` of its local scaling of amount `amount` (a = 1 − 1/M).
    #[must_use]
    pub fn displacement(&self, at: [f64; 2], amount: f64) -> [f64; 2] {
        let rho = self.rho(at);
        if rho.is_nan() || rho >= 1.0 {
            return [0.0, 0.0];
        }
        let fall = 1.0 - rho;
        times(minus(at, self.centre), -amount * fall * fall)
    }

    /// Its ellipse's bounds, `[x0, y0, x1, y1]`, `reach` times its radii.
    #[must_use]
    pub fn bounds(&self, reach: f64) -> [f64; 4] {
        ellipse_bounds(self.centre, self.along, times(self.radii, reach))
    }

    /// It with its radii times `share`.
    #[must_use]
    pub fn shrunk(self, share: f64) -> Eye {
        Eye {
            radii: times(self.radii, share),
            ..self
        }
    }
}

/// The two eyes of a face as they are enlarged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eyes {
    /// The right eye.
    pub right: Eye,
    /// The left eye.
    pub left: Eye,
    /// The enlargement M of both at their centres.
    pub magnification: f64,
    /// Whether the frames of glasses were found about them.
    pub glasses: bool,
}

impl Eyes {
    /// The eyes of the face of `landmarks` (measured as `measured`) enlarged by the slider
    /// `value` (0 to 1), their radii at most `room` of their centres (half the distance to the
    /// nearest other face), in a picture of `picture` pixels, the glasses looked for in the grey
    /// that `pictures` gives; none where nothing is enlarged.
    pub fn of(
        landmarks: &[[f64; 3]],
        measured: &Measured,
        value: f64,
        room: &dyn Fn([f64; 2]) -> f64,
        picture: (u32, u32),
        pictures: &mut dyn Pictures,
    ) -> Option<Eyes> {
        let value = unit(value);
        if value <= 0.0 || landmarks.len() < mesh::POINTS {
            return None;
        }
        let right = Eye::of(
            landmarks,
            &mesh::RIGHT_EYE,
            mesh::RIGHT_CORNERS,
            &mesh::RIGHT_BROW,
        )?;
        let left = Eye::of(
            landmarks,
            &mesh::LEFT_EYE,
            mesh::LEFT_CORNERS,
            &mesh::LEFT_BROW,
        )?;
        let open = !closed(landmarks, &right, mesh::RIGHT_LIDS)
            && !closed(landmarks, &left, mesh::LEFT_LIDS);
        if !open || !shown(&right, picture) || !shown(&left, picture) {
            return None;
        }
        let mut magnification = (1.0 + PER * value).min(MOST);
        for iris in [mesh::RIGHT_IRIS, mesh::LEFT_IRIS] {
            let diameter = 2.0 * iris_radius(landmarks, iris);
            if diameter > 0.0 && measured.eyes > 0.0 {
                magnification = magnification.min(IRIS * measured.eyes / diameter);
            }
        }
        let mut eyes = Eyes {
            right: within(right, room),
            left: within(left, room),
            magnification,
            glasses: false,
        };
        let right_brow = brow_loop(landmarks, &mesh::RIGHT_BROW_LOOP);
        let left_brow = brow_loop(landmarks, &mesh::LEFT_BROW_LOOP);
        let right_frame = frame(&eyes.right, &right_brow, pictures);
        let left_frame = frame(&eyes.left, &left_brow, pictures);
        if right_frame.is_some() || left_frame.is_some() {
            eyes.glasses = true;
            eyes.magnification = 1.0 + 0.5 * (eyes.magnification - 1.0);
        }
        if let Some(share) = right_frame {
            eyes.right = eyes.right.shrunk(share);
        }
        if let Some(share) = left_frame {
            eyes.left = eyes.left.shrunk(share);
        }
        (eyes.magnification > 1.0 + 1e-9).then_some(eyes)
    }

    /// The amount `a = 1 − 1/M` of their scaling.
    #[must_use]
    pub fn amount(&self) -> f64 {
        1.0 - 1.0 / self.magnification
    }

    /// The displacement at `at` of both eyes' scaling.
    #[must_use]
    pub fn displacement(&self, at: [f64; 2]) -> [f64; 2] {
        let amount = self.amount();
        plus(
            self.right.displacement(at, amount),
            self.left.displacement(at, amount),
        )
    }

    /// The bounds `[x0, y0, x1, y1]` of both ellipses.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        union(self.right.bounds(1.0), self.left.bounds(1.0))
    }
}

/// Whether the lids `lids` (upper, lower) of `eye` are nearer than [`CLOSED`] of its width.
fn closed(landmarks: &[[f64; 3]], eye: &Eye, lids: [usize; 2]) -> bool {
    let apart = distance(point(landmarks, lids[0]), point(landmarks, lids[1]));
    apart < CLOSED * eye.width
}

/// Whether the centre of `eye` is in a picture of `picture` pixels.
fn shown(eye: &Eye, picture: (u32, u32)) -> bool {
    let [x, y] = eye.centre;
    (0.0..=f64::from(picture.0)).contains(&x) && (0.0..=f64::from(picture.1)).contains(&y)
}

/// The mean distance of the four points of `iris` from its centre.
fn iris_radius(landmarks: &[[f64; 3]], iris: [usize; 5]) -> f64 {
    let centre = point(landmarks, iris[0]);
    iris[1..]
        .iter()
        .map(|&index| distance(point(landmarks, index), centre))
        .sum::<f64>()
        / 4.0
}

/// `eye` shrunk so that its radii are at most `room` of its centre.
fn within(eye: Eye, room: &dyn Fn([f64; 2]) -> f64) -> Eye {
    let most = room(eye.centre);
    let largest = eye.radii[0].max(eye.radii[1]);
    if most < largest && largest > 0.0 {
        eye.shrunk((most / largest).max(0.0))
    } else {
        eye
    }
}

/// The points of a brow's loop.
fn brow_loop(landmarks: &[[f64; 3]], indices: &[usize]) -> Vec<[f64; 2]> {
    indices
        .iter()
        .map(|&index| point(landmarks, index))
        .collect()
}

/// The share of its radii that `eye` is shrunk to where a frame of glasses lies on its ring
/// (1 where the frame is far enough), from the straight lines of the grey that `pictures`
/// gives about it; none where no frame is there.
fn frame(eye: &Eye, brow: &[[f64; 2]], pictures: &mut dyn Pictures) -> Option<f64> {
    let outer = eye.bounds(RING[1]);
    let rect = [outer[0], outer[1], outer[2] - outer[0], outer[3] - outer[1]];
    let scale = (RING_PIXELS / rect[2].max(rect[3])).min(1.0);
    let grey = pictures.grey(rect, scale)?;
    let least = FRAME * eye.width * grey.scale;
    let mut share: Option<f64> = None;
    for segment in lines::detect(&grey.plane, least) {
        let line = segment.mapped(|at| grey.picture_of(at));
        if let Some(found) = on_ring(eye, &line, brow) {
            share = Some(share.map_or(found, |share| share.min(found)));
        }
    }
    share.map(|share| share.min(1.0))
}

/// Of `line` (picture pixels): where at least [`FRAME`] of the eye's width of it lies on the
/// ring of `eye` and away from its brow, the share of its radii that the ellipse is shrunk to
/// so as to end [`INSIDE`] of its width inside the line (more than 1 where it does already).
fn on_ring(eye: &Eye, line: &Segment, brow: &[[f64; 2]]) -> Option<f64> {
    let length = line.length();
    if length.is_nan() || length <= 0.0 {
        return None;
    }
    let steps = length.ceil().max(1.0) as u32;
    let piece = length / f64::from(steps + 1);
    let mut on = 0.0;
    let mut share = f64::INFINITY;
    for step in 0..=steps {
        let at = line.point(f64::from(step) / f64::from(steps));
        let rho = eye.rho(at);
        if !(RING[0]..=RING[1]).contains(&rho) || polygon_distance(brow, at) <= BROW * eye.width {
            continue;
        }
        on += piece;
        let away = distance(at, eye.centre);
        if away > 0.0 {
            share = share.min(rho * (1.0 - INSIDE * eye.width / away));
        }
    }
    (on >= FRAME * eye.width && share.is_finite()).then_some(share)
}
