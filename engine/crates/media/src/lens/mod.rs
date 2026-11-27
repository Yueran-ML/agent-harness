//! Lens corrections of photographs (photo plan P10): the distortion, the lateral chromatic
//! aberration and the vignetting of a lens taken out by a profile of Lensfun's database
//! ([`lensfun`]) at what the photo's file says of it ([`facts`]), or by what a DNG holds
//! ([`dng`]); a distortion and a vignetting of the photographer's own; and a Transform of the
//! perspective, as `columbina_model::lens` sets them.
//!
//! # How a point of the corrected picture is found
//!
//! The correction is a map from each point of the corrected picture to the points of the picture
//! taken that its red, green and blue come from, and the gain of each ([`Correction::lookup`]):
//! what the card does for each pixel (`lens.wgsl` of the server) and what the processor does
//! here, for the tests. Both are of the picture as it is stored, of `size` pixels, about its
//! middle, in units of half its shorter side:
//!
//! 1. the Transform taken back: the inverse of its homography, which is made in the picture as
//!    it is shown (turned and flipped as the photo's media and frame say) and so moved into the
//!    picture as it is stored;
//! 2. the distortion of one's own: `r · (1 − 0.1 · amount · r²)`;
//! 3. the profile's distortion, by its amount: `r · (1 + amount · (f(r · s) − 1))`, `f` the
//!    factor of its model and `s` the scale of the picture's radius to the profile's (below);
//!    or, where there is no profile of distortion, the DNG's `WarpRectilinear`, by the amount;
//! 4. the profile's TCA of red and blue, by its amount, about that point (or the planes of the
//!    DNG's warp);
//! 5. the gain at each of the three points: the inverse of the profile's vignetting by its
//!    amount (or the DNG's `FixVignetteRadial`), times `1 + amount · r²` of one's own, `r` in
//!    units of half the diagonal.
//!
//! A point that the Transform puts behind the eye, or that falls outside the picture taken, is
//! transparent.
//!
//! # Scales
//!
//! Lensfun measures distortion and TCA in units of half the shorter side of the picture of the
//! camera that the lens was measured on (its crop factor `c₀` and aspect `a₀`), and vignetting
//! in units of half its diagonal. A picture of a camera of crop factor `c` and aspect `a` has a
//! half diagonal `c₀ / c` times as long as that camera's, so a radius of the picture is
//! `s = (c₀ / c) · √(a₀² + 1) / √(a² + 1)` of the profile's radius of distortion and `c₀ / c` of
//! its radius of vignetting. The crop factor of the picture's camera is that of the database
//! where it knows the camera, else what the EXIF's focal length in 35 mm film says, else that of
//! the profile.

pub mod dng;
pub mod facts;
pub mod lensfun;
pub mod models;

pub use dng::Embedded;
pub use facts::Facts;
pub use models::{Distortion, Tca, VignetteRadial, Vignetting, Warp, WarpPlane};

use columbina_model::lens::{Lens as Settings, Transform};

/// How much a distortion of one's own of 1 bends: `r (1 − 0.1 r²)`.
pub const MANUAL_DISTORTION: f64 = 0.1;

/// How far a perspective of 1 tilts the picture: the third row of its homography.
pub const PERSPECTIVE: f64 = 0.35;

/// How much more a side of the picture is made by an aspect of 1.
pub const ASPECT: f64 = 0.5;

/// The least that a vignetting of a profile is taken to leave of the light, so that its inverse
/// is bounded.
pub const LEAST_FALLOFF: f64 = 0.05;

/// A profile of Lensfun at a photo's focal length, aperture and distance, with the scales of the
/// picture's radii to its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profiled {
    pub distortion: Option<Distortion>,
    pub tca: Option<Tca>,
    pub vignetting: Option<Vignetting>,
    /// A radius of the picture (in half its shorter side) in the profile's units of distortion.
    pub scale: f64,
    /// A radius of the picture (in half its diagonal) in the profile's units of vignetting.
    pub vignetting_scale: f64,
}

impl Profiled {
    /// The profile `lens` at what `facts` says, of a picture of `size` pixels whose camera has
    /// the crop factor `crop` where it is known (see the scales in the head of this module).
    /// Where the file does not say the focal length, the shortest measured; the aperture or the
    /// distance, the widest measured and the farthest.
    #[must_use]
    pub fn of(
        lens: &lensfun::Lens,
        facts: &Facts,
        crop: Option<f64>,
        size: (u32, u32),
    ) -> Profiled {
        let focal = facts.focal_length.unwrap_or(0.0);
        let measured = lens.crop_factor;
        let ratio = match (measured, crop.or_else(|| facts.crop_factor())) {
            (Some(measured), Some(crop)) if crop > 0.0 => measured / crop,
            _ => 1.0,
        };
        let (long, short) = (
            f64::from(size.0.max(size.1)),
            f64::from(size.0.min(size.1).max(1)),
        );
        let aspect = long / short;
        let scale = ratio * (lens.aspect.mul_add(lens.aspect, 1.0)).sqrt()
            / (aspect.mul_add(aspect, 1.0)).sqrt();
        Profiled {
            distortion: lensfun::distortion_at(lens, focal),
            tca: lensfun::tca_at(lens, focal),
            vignetting: lensfun::vignetting_at(lens, focal, facts.aperture, facts.distance),
            scale,
            vignetting_scale: ratio,
        }
    }
}

/// Where the red, the green and the blue of a point of the corrected picture come from in the
/// picture taken, in its pixels (their centres at `n + 0.5`), and the gain of each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lookup {
    pub at: [(f64, f64); 3],
    pub gain: [f64; 3],
}

/// The correction of a picture of a photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Correction {
    /// The size of the picture as it is stored, in pixels.
    pub size: (f64, f64),
    pub profile: Option<Profiled>,
    pub embedded: Option<Embedded>,
    /// The amounts of the profile's distortion, TCA and vignetting.
    pub amounts: [f64; 3],
    pub manual_distortion: f64,
    pub manual_vignetting: f64,
    /// The inverse of the Transform's homography, in the coordinates of the stored picture
    /// about its middle in units of half its shorter side; none where it is the identity.
    pub inverse: Option<[[f64; 3]; 3]>,
}

/// The product of two matrices.
fn product(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..3).map(|at| a[row][at] * b[at][column]).sum())
    })
}

/// The inverse of the homography of `transform`, made in the picture as it is shown and moved
/// into the picture as it is stored by `upright`, the matrix that takes a direction of the
/// stored picture to the shown one (a turn by quarters and a flip: its inverse is its
/// transpose); none where it is the identity. Forward, the Transform is the perspective
/// `[1 0 0; 0 1 0; h·k v·k 1]` (`k` = [`PERSPECTIVE`]), then the turn clockwise, then the aspect
/// and the scale.
#[must_use]
pub fn transform_inverse(transform: &Transform, upright: [[f64; 2]; 2]) -> Option<[[f64; 3]; 3]> {
    if transform.is_identity() {
        return None;
    }
    let sx = transform.scale * ASPECT.mul_add(transform.aspect.max(0.0), 1.0);
    let sy = transform.scale * ASPECT.mul_add((-transform.aspect).max(0.0), 1.0);
    let (sin, cos) = transform.rotate.to_radians().sin_cos();
    // The turn taken back, then the aspect and the scale taken back.
    let turned = [[cos / sx, sin / sy], [-sin / sx, cos / sy]];
    let (h, v) = (
        -transform.horizontal * PERSPECTIVE,
        -transform.vertical * PERSPECTIVE,
    );
    let shown = [
        [turned[0][0], turned[0][1], 0.0],
        [turned[1][0], turned[1][1], 0.0],
        [
            h * turned[0][0] + v * turned[1][0],
            h * turned[0][1] + v * turned[1][1],
            1.0,
        ],
    ];
    let d = [
        [upright[0][0], upright[0][1], 0.0],
        [upright[1][0], upright[1][1], 0.0],
        [0.0, 0.0, 1.0],
    ];
    let back = [
        [upright[0][0], upright[1][0], 0.0],
        [upright[0][1], upright[1][1], 0.0],
        [0.0, 0.0, 1.0],
    ];
    Some(product(product(back, shown), d))
}

impl Correction {
    /// The correction of a picture of `size` pixels by `settings`, with the profile and what
    /// the DNG holds that are found for it; `upright` as [`transform_inverse`] takes it.
    #[must_use]
    pub fn new(
        settings: &Settings,
        size: (u32, u32),
        profile: Option<Profiled>,
        embedded: Option<Embedded>,
        upright: [[f64; 2]; 2],
    ) -> Correction {
        Correction {
            size: (f64::from(size.0.max(1)), f64::from(size.1.max(1))),
            profile,
            embedded: embedded.filter(|embedded| !embedded.is_empty()),
            amounts: [settings.distortion, settings.tca, settings.vignetting],
            manual_distortion: settings.manual_distortion,
            manual_vignetting: settings.manual_vignetting,
            inverse: transform_inverse(&settings.transform, upright),
        }
    }

    /// Whether it leaves every pixel as it is.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        let [distortion, tca, vignetting] = self.amounts;
        let profiled = self.profile.is_some_and(|profile| {
            (profile.distortion.is_some() && distortion != 0.0)
                || (profile.tca.is_some() && tca != 0.0)
                || (profile.vignetting.is_some() && vignetting != 0.0)
        });
        let embedded = self.embedded.as_ref().is_some_and(|embedded| {
            (embedded.warp.is_some() && distortion != 0.0)
                || (embedded.vignette.is_some() && vignetting != 0.0)
        });
        !profiled
            && !embedded
            && self.manual_distortion == 0.0
            && self.manual_vignetting == 0.0
            && self.inverse.is_none()
    }

    /// Where the colours of the point `point` of the corrected picture (in pixels of the stored
    /// picture, from its top left) come from, and their gains; none where the Transform puts it
    /// behind the eye (see the head of this module).
    #[must_use]
    pub fn lookup(&self, point: (f64, f64)) -> Option<Lookup> {
        let (width, height) = self.size;
        let half = width.min(height) / 2.0;
        let middle = (width / 2.0, height / 2.0);
        let mut n = ((point.0 - middle.0) / half, (point.1 - middle.1) / half);
        if let Some(matrix) = &self.inverse {
            let row = |at: usize| matrix[at][0] * n.0 + matrix[at][1] * n.1 + matrix[at][2];
            let depth = row(2);
            if depth <= 1e-6 {
                return None;
            }
            n = (row(0) / depth, row(1) / depth);
        }
        if self.manual_distortion != 0.0 {
            let r2 = n.0 * n.0 + n.1 * n.1;
            let factor = 1.0 - MANUAL_DISTORTION * self.manual_distortion * r2;
            n = (n.0 * factor, n.1 * factor);
        }
        let [distortion, tca, vignetting] = self.amounts;
        let profile = self.profile.as_ref();
        if let Some(profile) = profile {
            if let Some(model) = profile.distortion.filter(|_| distortion != 0.0) {
                let factor =
                    distortion.mul_add(model.factor(n.0.hypot(n.1) * profile.scale) - 1.0, 1.0);
                n = (n.0 * factor, n.1 * factor);
            }
        }
        let pixel = |unit: (f64, f64)| {
            (
                unit.0.mul_add(half, middle.0),
                unit.1.mul_add(half, middle.1),
            )
        };
        let green = pixel(n);
        let mut at = [green; 3];
        if let Some(profile) = profile {
            if let Some(model) = profile.tca.filter(|_| tca != 0.0) {
                let radius = n.0.hypot(n.1) * profile.scale;
                for (channel, blue) in [(0, false), (2, true)] {
                    let factor = tca.mul_add(model.factor(blue, radius) - 1.0, 1.0);
                    at[channel] = pixel((n.0 * factor, n.1 * factor));
                }
            }
        }
        let embedded = self.embedded.as_ref();
        let profiled_distortion = profile.is_some_and(|profile| profile.distortion.is_some());
        if let Some(warp) = embedded
            .and_then(|embedded| embedded.warp.as_ref())
            .filter(|_| !profiled_distortion && distortion != 0.0)
        {
            for (channel, to) in at.iter_mut().enumerate() {
                let plane = if tca == 0.0 { 1 } else { channel };
                let source = warp.source(plane, green, self.size);
                *to = (
                    distortion.mul_add(source.0 - green.0, green.0),
                    distortion.mul_add(source.1 - green.1, green.1),
                );
            }
        }
        let diagonal = width.hypot(height) / 2.0;
        let profiled_vignetting = profile.and_then(|profile| {
            profile
                .vignetting
                .map(|model| (model, profile.vignetting_scale))
        });
        let vignette = embedded.and_then(|embedded| embedded.vignette);
        let gain = at.map(|source| {
            let radius = (source.0 - middle.0).hypot(source.1 - middle.1) / diagonal;
            let mut gain = 1.0;
            if vignetting != 0.0 {
                if let Some((model, scale)) = profiled_vignetting {
                    let falloff = vignetting.mul_add(model.falloff(radius * scale) - 1.0, 1.0);
                    gain /= falloff.max(LEAST_FALLOFF);
                } else if let Some(fix) = vignette {
                    gain *= vignetting.mul_add(fix.gain(source, self.size) - 1.0, 1.0);
                }
            }
            if self.manual_vignetting != 0.0 {
                gain *= (self.manual_vignetting * radius)
                    .mul_add(radius, 1.0)
                    .max(0.0);
            }
            gain
        });
        Some(Lookup { at, gain })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use columbina_model::lens::LensProfile;

    const UPRIGHT: [[f64; 2]; 2] = [[1.0, 0.0], [0.0, 1.0]];

    fn none() -> Settings {
        Settings {
            profile: LensProfile::None,
            ..Settings::default()
        }
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn a_correction_of_nothing_leaves_every_point_where_it_is_with_no_gain() {
        let correction = Correction::new(&none(), (600, 400), None, None, UPRIGHT);
        assert!(correction.is_identity());
        for point in [(0.5, 0.5), (300.0, 200.0), (599.5, 17.25)] {
            let lookup = correction.lookup(point).expect("in front");
            assert_eq!(lookup.at, [point; 3]);
            assert_eq!(lookup.gain, [1.0; 3]);
        }
    }

    #[test]
    fn a_profile_whose_amounts_are_0_is_the_identity() {
        let profile = Profiled {
            distortion: Some(Distortion::Poly3 { k1: -0.1 }),
            tca: None,
            vignetting: Some(Vignetting {
                k: [-0.5, 0.0, 0.0],
            }),
            scale: 1.0,
            vignetting_scale: 1.0,
        };
        let settings = Settings {
            distortion: 0.0,
            vignetting: 0.0,
            ..Settings::default()
        };
        let correction = Correction::new(&settings, (600, 400), Some(profile), None, UPRIGHT);
        assert!(correction.is_identity());
        let lookup = correction.lookup((10.0, 20.0)).expect("in front");
        assert!(close(lookup.at[1], (10.0, 20.0)));
        assert_eq!(lookup.gain, [1.0; 3]);
    }

    #[test]
    fn the_distortion_of_a_profile_maps_by_its_formula_at_the_scale_of_the_picture() {
        // A picture of 400 × 400: half its side is 200; a point 100 right of the middle is at
        // r = 0.5, which is r = 1 of the profile at a scale of 2. Poly3 of k1 = 0.1 at r = 1 is
        // 1; at the scale of 1.5, r = 0.75: 1 - 0.1 + 0.1 · 0.5625 = 0.95625.
        let profile = |scale: f64| Profiled {
            distortion: Some(Distortion::Poly3 { k1: 0.1 }),
            tca: None,
            vignetting: None,
            scale,
            vignetting_scale: 1.0,
        };
        let settings = Settings::default();
        let correction = Correction::new(&settings, (400, 400), Some(profile(1.5)), None, UPRIGHT);
        let lookup = correction.lookup((300.0, 200.0)).expect("in front");
        assert!(
            close(lookup.at[1], (200.0 + 100.0 * 0.95625, 200.0)),
            "{lookup:?}"
        );
        // Half the amount, half the change.
        let half = Settings {
            distortion: 0.5,
            ..Settings::default()
        };
        let correction = Correction::new(&half, (400, 400), Some(profile(1.5)), None, UPRIGHT);
        let lookup = correction.lookup((300.0, 200.0)).expect("in front");
        assert!(
            close(lookup.at[1], (200.0 + 100.0 * 0.978_125, 200.0)),
            "{lookup:?}"
        );
    }

    #[test]
    fn tca_moves_red_and_blue_apart_from_green() {
        let profile = Profiled {
            distortion: None,
            tca: Some(Tca::Linear { kr: 1.01, kb: 0.99 }),
            vignetting: None,
            scale: 1.0,
            vignetting_scale: 1.0,
        };
        let correction = Correction::new(
            &Settings::default(),
            (400, 400),
            Some(profile),
            None,
            UPRIGHT,
        );
        let lookup = correction.lookup((300.0, 200.0)).expect("in front");
        assert!(close(lookup.at[0], (301.0, 200.0)));
        assert!(close(lookup.at[1], (300.0, 200.0)));
        assert!(close(lookup.at[2], (299.0, 200.0)));
    }

    #[test]
    fn vignetting_is_taken_out_by_the_inverse_of_its_falloff_at_the_half_diagonal() {
        let profile = Profiled {
            distortion: None,
            tca: None,
            vignetting: Some(Vignetting {
                k: [-0.5, 0.0, 0.0],
            }),
            scale: 1.0,
            vignetting_scale: 1.0,
        };
        let correction = Correction::new(
            &Settings::default(),
            (300, 400),
            Some(profile),
            None,
            UPRIGHT,
        );
        // The corner is r = 1 of half the diagonal: a falloff of 0.5, a gain of 2.
        let lookup = correction.lookup((0.0, 0.0)).expect("in front");
        assert!(
            lookup.gain.iter().all(|gain| (gain - 2.0).abs() < 1e-9),
            "{lookup:?}"
        );
        let middle = correction.lookup((150.0, 200.0)).expect("in front");
        assert!(middle.gain.iter().all(|gain| (gain - 1.0).abs() < 1e-12));
    }

    #[test]
    fn a_vignetting_of_ones_own_lightens_the_corners_by_its_amount() {
        let settings = Settings {
            manual_vignetting: 0.5,
            ..none()
        };
        let correction = Correction::new(&settings, (300, 400), None, None, UPRIGHT);
        let lookup = correction.lookup((300.0, 400.0)).expect("in front");
        assert!(lookup.gain.iter().all(|gain| (gain - 1.5).abs() < 1e-9));
    }

    #[test]
    fn a_straight_line_bent_by_a_barrel_is_straight_after_the_correction() {
        // The picture taken is bent by a barrel: a point at r_u of the scene is seen at
        // r_d = r_u (1 - 0.08 r_u²), as poly5 of k1 = -0.08 says. A straight line of the scene,
        // y = 0.6 (in half the shorter side), is a bowed curve in it. The correction finds,
        // for each point of the corrected picture on that line, the point of the picture taken
        // where the line is seen: so the line, drawn from the picture taken, is straight.
        let profile = Profiled {
            distortion: Some(Distortion::Poly5 { k1: -0.08, k2: 0.0 }),
            tca: None,
            vignetting: None,
            scale: 1.0,
            vignetting_scale: 1.0,
        };
        let size = (600_u32, 400_u32);
        let correction = Correction::new(&Settings::default(), size, Some(profile), None, UPRIGHT);
        let (half, middle) = (200.0, (300.0, 200.0));
        let bent = |x: f64, y: f64| {
            let r2 = x * x + y * y;
            let f = 1.0 - 0.08 * r2;
            (x * f, y * f)
        };
        for step in 0..=10 {
            let x = -1.4 + 0.28 * f64::from(step);
            let corrected = (x.mul_add(half, middle.0), 0.6_f64.mul_add(half, middle.1));
            let found = correction.lookup(corrected).expect("in front").at[1];
            let (bx, by) = bent(x, 0.6);
            let seen = (bx.mul_add(half, middle.0), by.mul_add(half, middle.1));
            assert!(close(found, seen), "at {x}: {found:?} and {seen:?}");
        }
        // And the curve of the picture taken is not straight: its middle is farther out.
        assert!(bent(0.0, 0.6).1 > bent(1.4, 0.6).1);
    }

    #[test]
    fn the_transform_turns_and_scales_about_the_middle() {
        let settings = Settings {
            transform: Transform {
                rotate: 10.0,
                scale: 1.25,
                ..Transform::default()
            },
            ..none()
        };
        let correction = Correction::new(&settings, (400, 400), None, None, UPRIGHT);
        assert!(!correction.is_identity());
        // The middle stays.
        let middle = correction.lookup((200.0, 200.0)).expect("in front");
        assert!(close(middle.at[1], (200.0, 200.0)));
        // A point at r = 0.5 to the right comes from r = 0.4, turned back 10°.
        let lookup = correction.lookup((300.0, 200.0)).expect("in front");
        let (sin, cos) = 10_f64.to_radians().sin_cos();
        let expected = (200.0 + 200.0 * 0.4 * cos, 200.0 - 200.0 * 0.4 * sin);
        assert!(close(lookup.at[1], expected), "{lookup:?} {expected:?}");
    }

    #[test]
    fn a_vertical_perspective_widens_the_top_and_follows_the_picture_as_it_is_shown() {
        let settings = Settings {
            transform: Transform {
                vertical: 1.0,
                ..Transform::default()
            },
            ..none()
        };
        let correction = Correction::new(&settings, (400, 400), None, None, UPRIGHT);
        // A point of the top row of the corrected picture comes from nearer the middle line.
        let top = correction.lookup((300.0, 0.0)).expect("in front").at[1];
        assert!(top.0 < 300.0, "{top:?}");
        let bottom = correction.lookup((300.0, 400.0)).expect("in front").at[1];
        assert!(bottom.0 > 300.0, "{bottom:?}");
        // Stored turned a quarter (shown = stored turned clockwise: (x, y) → (−y, x)), the top
        // of what is shown is the left of what is stored.
        let quarter = [[0.0, -1.0], [1.0, 0.0]];
        let turned = Correction::new(&settings, (400, 400), None, None, quarter);
        let left = turned.lookup((0.0, 100.0)).expect("in front").at[1];
        assert!(left.1 > 100.0, "{left:?}");
    }

    #[test]
    fn the_scale_of_a_profile_follows_the_crop_factors_and_the_aspects() {
        let mut database = lensfun::Database::default();
        database.add_xml(
            r#"<lensdatabase version="2"><lens><maker>Canon</maker><model>Canon EF-S 18-55mm</model>
            <mount>Canon EF-S</mount><cropfactor>1.6</cropfactor><calibration>
            <distortion model="poly3" focal="18" k1="-0.05"/></calibration></lens></lensdatabase>"#,
        );
        let lens = &database.lenses[0];
        let facts = Facts {
            focal_length: Some(18.0),
            ..Facts::default()
        };
        // The same crop factor and aspect: 1.
        let same = Profiled::of(lens, &facts, Some(1.6), (3000, 2000));
        assert!((same.scale - 1.0).abs() < 1e-12);
        assert!((same.vignetting_scale - 1.0).abs() < 1e-12);
        // Full frame: the picture's half side is 1.6 times the profile's.
        let full = Profiled::of(lens, &facts, Some(1.0), (3000, 2000));
        assert!((full.scale - 1.6).abs() < 1e-12);
        // Of 4:3 on the same camera size: √(1.5² + 1) / √((4/3)² + 1) = 1.8028 / 1.6667.
        let square = Profiled::of(lens, &facts, Some(1.6), (4000, 3000));
        assert!((square.scale - 3.25_f64.sqrt() / (25.0_f64 / 9.0).sqrt()).abs() < 1e-12);
        assert_eq!(same.distortion, Some(Distortion::Poly3 { k1: -0.05 }));
    }
}
