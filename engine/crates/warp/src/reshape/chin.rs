//! The chin made longer or shorter (§13.4.3, the beauty research §2.3):
//!
//! ```text
//! af = (P152 − P168) / |P152 − P168|          the face's way down, to the chin
//! t  = 0.05·v·H·af                            v of −1 to 1
//! u  = x − w(ρ)·s(x)·t
//! ```
//!
//! ρ in the ellipse about P152 of radius 0.30·H along `af` and 0.35·F across it, and `s` the
//! smooth step of the place of `x` along `af` from the bottom of the lower lip (P17, 0) to the
//! chin (P152, 1), so that the lips stay where they are. A slider above 0 makes the chin longer:
//! the picture at the chin is taken from above it. `|t|` is 0.17 of the radius along `af`: it
//! does not fold. Nothing is done to a face tilted beyond 20°, whose chin is not measured well.

use super::Measured;
use super::{dot, ellipse_bounds, mesh, minus, perpendicular, point, signed, times, unit_of};
use crate::falloff::{smoothstep, w};

/// The share of the face's height that the chin is moved by at a slider of ±1.
pub const LONGER: f64 = 0.05;

/// The radius of the chin's ellipse along the face, over its height.
pub const ALONG: f64 = 0.30;

/// The radius of the chin's ellipse across the face, over its width.
pub const ACROSS: f64 = 0.35;

/// The pitch beyond which the chin is not moved, degrees.
pub const TILTED: f64 = 20.0;

/// The chin's warp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chin {
    /// The chin, P152.
    pub centre: [f64; 2],
    /// The unit way down the face, `af`.
    pub along: [f64; 2],
    /// The radii of its ellipse along `af` and across it.
    pub radii: [f64; 2],
    /// Its translation `t`.
    pub shift: [f64; 2],
    /// The bottom of the lower lip, P17.
    pub lip: [f64; 2],
    /// How far along `af` the chin is from the lip.
    pub span: f64,
}

impl Chin {
    /// The chin of the face of `landmarks` (measured as `measured`, tilted by `pitch` degrees)
    /// at the slider `value` (−1 to 1), its radii at most `room` of its centre; none where
    /// nothing is moved.
    #[must_use]
    pub fn of(
        landmarks: &[[f64; 3]],
        measured: &Measured,
        value: f64,
        pitch: f64,
        room: &dyn Fn([f64; 2]) -> f64,
    ) -> Option<Chin> {
        let value = signed(value);
        if value == 0.0 || pitch.abs() > TILTED || landmarks.len() < mesh::POINTS {
            return None;
        }
        let centre = point(landmarks, mesh::CHIN);
        let along = unit_of(minus(centre, point(landmarks, mesh::NOSE_BRIDGE)))?;
        let lip = point(landmarks, mesh::LOWER_LIP);
        let span = dot(minus(centre, lip), along);
        let mut radii = [ALONG * measured.height, ACROSS * measured.width];
        let mut shift = times(along, LONGER * value * measured.height);
        let largest = radii[0].max(radii[1]);
        let most = room(centre);
        if most < largest && largest > 0.0 {
            let share = (most / largest).max(0.0);
            radii = times(radii, share);
            shift = times(shift, share);
        }
        if span.is_nan() || span <= 0.0 || radii[0] <= 0.0 || radii[1] <= 0.0 {
            return None;
        }
        Some(Chin {
            centre,
            along,
            radii,
            shift,
            lip,
            span,
        })
    }

    /// The displacement at `at`.
    #[must_use]
    pub fn displacement(&self, at: [f64; 2]) -> [f64; 2] {
        let offset = minus(at, self.centre);
        let rho = (dot(offset, self.along) / self.radii[0])
            .hypot(dot(offset, perpendicular(self.along)) / self.radii[1]);
        let weight = w(rho);
        if weight <= 0.0 {
            return [0.0, 0.0];
        }
        let place = smoothstep(0.0, 1.0, dot(minus(at, self.lip), self.along) / self.span);
        times(self.shift, -weight * place)
    }

    /// The bounds `[x0, y0, x1, y1]` of its ellipse.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        ellipse_bounds(self.centre, self.along, self.radii)
    }
}
