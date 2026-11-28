//! The models of a lens that a profile holds, as Lensfun writes them, and those of a DNG's
//! opcodes; each as the factor by which it maps a radius.
//!
//! Lensfun's models (its documentation of `lfDistortionModel`, `lfTCAModel` and
//! `lfVignettingModel`), `r_u` a radius of the corrected picture and `r_d` the radius of the
//! picture taken that it comes from:
//!
//! - distortion `poly3`: `r_d = r_u (1 - k1 + k1 r_u²)`; `poly5`: `r_d = r_u (1 + k1 r_u² +
//!   k2 r_u⁴)`; `ptlens`: `r_d = r_u (a r_u³ + b r_u² + c r_u + 1 - a - b - c)`;
//! - lateral chromatic aberration, of red and of blue against green: `linear`: `r_d = r_u k`;
//!   `poly3`: `r_d = r_u (b r_u² + c r_u + v)`;
//! - vignetting `pa`: the picture taken is the corrected one times
//!   `1 + k1 r² + k2 r⁴ + k3 r⁶`.
//!
//! Distortion and TCA are in units of half the shorter side of the picture that the lens was
//! measured on; vignetting in units of half its diagonal (as Hugin, whose model it is, measures
//! it).

/// A model of distortion: what radius of the picture taken a radius of the corrected one comes
/// from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Distortion {
    Poly3 { k1: f64 },
    Poly5 { k1: f64, k2: f64 },
    Ptlens { a: f64, b: f64, c: f64 },
}

impl Distortion {
    /// `r_d / r_u` at `r_u`.
    #[must_use]
    pub fn factor(self, r: f64) -> f64 {
        let r2 = r * r;
        match self {
            Self::Poly3 { k1 } => 1.0 - k1 + k1 * r2,
            Self::Poly5 { k1, k2 } => 1.0 + k1 * r2 + k2 * r2 * r2,
            Self::Ptlens { a, b, c } => a * r2 * r + b * r2 + c * r + 1.0 - a - b - c,
        }
    }

    /// Its terms, in its order, for interpolation.
    #[must_use]
    pub fn terms(self) -> [f64; 3] {
        match self {
            Self::Poly3 { k1 } => [k1, 0.0, 0.0],
            Self::Poly5 { k1, k2 } => [k1, k2, 0.0],
            Self::Ptlens { a, b, c } => [a, b, c],
        }
    }

    /// A model of its kind with `terms`.
    #[must_use]
    pub fn with_terms(self, terms: [f64; 3]) -> Distortion {
        match self {
            Self::Poly3 { .. } => Self::Poly3 { k1: terms[0] },
            Self::Poly5 { .. } => Self::Poly5 {
                k1: terms[0],
                k2: terms[1],
            },
            Self::Ptlens { .. } => Self::Ptlens {
                a: terms[0],
                b: terms[1],
                c: terms[2],
            },
        }
    }

    /// Whether `other` is of its kind.
    #[must_use]
    pub fn same_kind(self, other: Distortion) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

/// A model of lateral chromatic aberration: what radius of the red and of the blue of the
/// picture taken a radius of the green comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tca {
    Linear {
        kr: f64,
        kb: f64,
    },
    /// Of red `[v, c, b]` and of blue the same.
    Poly3 {
        red: [f64; 3],
        blue: [f64; 3],
    },
}

impl Tca {
    /// `r_d / r_u` of red (`blue` false) or of blue at `r_u`.
    #[must_use]
    pub fn factor(self, blue: bool, r: f64) -> f64 {
        match self {
            Self::Linear {
                kr: of_red,
                kb: of_blue,
            } => {
                if blue {
                    of_blue
                } else {
                    of_red
                }
            }
            Self::Poly3 { red, blue: of_blue } => {
                let [v, c, b] = if blue { of_blue } else { red };
                b * r * r + c * r + v
            }
        }
    }

    /// Its terms, red then blue, for interpolation.
    #[must_use]
    pub fn terms(self) -> [f64; 6] {
        match self {
            Self::Linear { kr, kb } => [kr, 0.0, 0.0, kb, 0.0, 0.0],
            Self::Poly3 { red, blue } => [red[0], red[1], red[2], blue[0], blue[1], blue[2]],
        }
    }

    /// A model of its kind with `terms`.
    #[must_use]
    pub fn with_terms(self, terms: [f64; 6]) -> Tca {
        match self {
            Self::Linear { .. } => Self::Linear {
                kr: terms[0],
                kb: terms[3],
            },
            Self::Poly3 { .. } => Self::Poly3 {
                red: [terms[0], terms[1], terms[2]],
                blue: [terms[3], terms[4], terms[5]],
            },
        }
    }

    /// Whether `other` is of its kind.
    #[must_use]
    pub fn same_kind(self, other: Tca) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

/// The vignetting model `pa`: `k1`, `k2`, `k3`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vignetting {
    pub k: [f64; 3],
}

impl Vignetting {
    /// How much of the light of the corrected picture the picture taken has at radius `r`.
    #[must_use]
    pub fn falloff(self, r: f64) -> f64 {
        let r2 = r * r;
        1.0 + self.k[0] * r2 + self.k[1] * r2 * r2 + self.k[2] * r2 * r2 * r2
    }
}

/// A plane of the opcode `WarpRectilinear` of DNG: its radial terms `kr0..kr3` and its
/// tangential `kt0`, `kt1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WarpPlane {
    pub radial: [f64; 4],
    pub tangential: [f64; 2],
}

/// The opcode `WarpRectilinear` of DNG: one plane for all colours, or one each; and the optical
/// centre, as fractions of the width and the height of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Warp {
    pub planes: Vec<WarpPlane>,
    pub center: (f64, f64),
}

impl Warp {
    /// The plane of channel `channel` (0 red, 1 green, 2 blue): the last where there are fewer.
    #[must_use]
    pub fn plane(&self, channel: usize) -> Option<WarpPlane> {
        self.planes
            .get(channel)
            .or_else(|| self.planes.last())
            .copied()
    }

    /// Where the point `(x, y)` of the corrected picture of `size` pixels comes from in the
    /// picture taken, of channel `channel`, as DNG maps it: from the centre, in units of the
    /// distance from the centre to the farthest corner.
    #[must_use]
    pub fn source(&self, channel: usize, point: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        let Some(plane) = self.plane(channel) else {
            return point;
        };
        let (cx, cy) = (self.center.0 * size.0, self.center.1 * size.1);
        let far = farthest((cx, cy), size);
        let (dx, dy) = ((point.0 - cx) / far, (point.1 - cy) / far);
        let r2 = dx * dx + dy * dy;
        let k = plane.radial;
        let f = k[0] + r2 * (k[1] + r2 * (k[2] + r2 * k[3]));
        let [t0, t1] = plane.tangential;
        let tx = t0 * 2.0 * dx * dy + t1 * (r2 + 2.0 * dx * dx);
        let ty = t1 * 2.0 * dx * dy + t0 * (r2 + 2.0 * dy * dy);
        (cx + far * (f * dx + tx), cy + far * (f * dy + ty))
    }
}

/// The opcode `FixVignetteRadial` of DNG: `k0..k4` and the optical centre, as fractions of the
/// width and the height of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VignetteRadial {
    pub k: [f64; 5],
    pub center: (f64, f64),
}

impl VignetteRadial {
    /// The gain that DNG gives the point `(x, y)` of the picture taken of `size` pixels:
    /// `1 + k0 r² + k1 r⁴ + k2 r⁶ + k3 r⁸ + k4 r¹⁰`, `r` from the centre in units of the distance
    /// to the farthest corner.
    #[must_use]
    pub fn gain(&self, point: (f64, f64), size: (f64, f64)) -> f64 {
        let (cx, cy) = (self.center.0 * size.0, self.center.1 * size.1);
        let far = farthest((cx, cy), size);
        let (dx, dy) = ((point.0 - cx) / far, (point.1 - cy) / far);
        let r2 = dx * dx + dy * dy;
        let k = self.k;
        1.0 + r2 * (k[0] + r2 * (k[1] + r2 * (k[2] + r2 * (k[3] + r2 * k[4]))))
    }
}

/// The distance from `center` to the farthest corner of a picture of `size`, at least 1.
fn farthest(center: (f64, f64), size: (f64, f64)) -> f64 {
    let dx = center.0.max(size.0 - center.0);
    let dy = center.1.max(size.1 - center.1);
    dx.hypot(dy).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn each_distortion_model_is_its_formula() {
        // r = 0.5: r² = 0.25, r³ = 0.125.
        assert!(close(Distortion::Poly3 { k1: 0.1 }.factor(0.5), 0.925));
        assert!(close(
            Distortion::Poly5 { k1: 0.1, k2: -0.2 }.factor(0.5),
            1.0 + 0.025 - 0.0125
        ));
        assert!(close(
            Distortion::Ptlens {
                a: 0.01,
                b: -0.02,
                c: 0.03
            }
            .factor(0.5),
            0.00125 - 0.005 + 0.015 + 1.0 - 0.02
        ));
        // Every model maps a radius of 1 to itself where it is as Lensfun fits them: poly3 and
        // ptlens by their form.
        assert!(close(Distortion::Poly3 { k1: 0.3 }.factor(1.0), 1.0));
        assert!(close(
            Distortion::Ptlens {
                a: 0.2,
                b: -0.1,
                c: 0.05
            }
            .factor(1.0),
            1.0
        ));
    }

    #[test]
    fn each_tca_model_is_its_formula_of_red_and_of_blue() {
        let linear = Tca::Linear {
            kr: 1.0002,
            kb: 0.9997,
        };
        assert!(close(linear.factor(false, 0.7), 1.0002));
        assert!(close(linear.factor(true, 0.7), 0.9997));
        let poly = Tca::Poly3 {
            red: [1.001, 0.002, -0.003],
            blue: [0.999, -0.001, 0.004],
        };
        assert!(close(
            poly.factor(false, 0.5),
            -0.003 * 0.25 + 0.002 * 0.5 + 1.001
        ));
        assert!(close(
            poly.factor(true, 0.5),
            0.004 * 0.25 - 0.001 * 0.5 + 0.999
        ));
    }

    #[test]
    fn vignetting_pa_is_its_polynomial() {
        let pa = Vignetting {
            k: [-0.3, 0.1, -0.05],
        };
        assert!(close(pa.falloff(0.0), 1.0));
        assert!(close(pa.falloff(1.0), 0.75));
        assert!(close(pa.falloff(0.5), 1.0 - 0.075 + 0.00625 - 0.000_781_25));
    }

    #[test]
    fn the_terms_of_a_model_make_it_again() {
        let ptlens = Distortion::Ptlens {
            a: 0.1,
            b: 0.2,
            c: 0.3,
        };
        assert_eq!(ptlens.with_terms(ptlens.terms()), ptlens);
        let poly = Tca::Poly3 {
            red: [1.0, 0.1, 0.2],
            blue: [0.9, 0.3, 0.4],
        };
        assert_eq!(poly.with_terms(poly.terms()), poly);
        assert!(!ptlens.same_kind(Distortion::Poly3 { k1: 0.0 }));
    }

    #[test]
    fn a_dng_warp_of_the_identity_leaves_every_point_where_it_is() {
        let warp = Warp {
            planes: vec![WarpPlane {
                radial: [1.0, 0.0, 0.0, 0.0],
                tangential: [0.0, 0.0],
            }],
            center: (0.5, 0.5),
        };
        let (x, y) = warp.source(2, (10.0, 30.0), (200.0, 100.0));
        assert!(close(x, 10.0) && close(y, 30.0));
    }

    #[test]
    fn a_dng_warp_maps_by_the_radius_to_the_farthest_corner() {
        // A picture of 300 × 400 centred: the farthest corner is 250 away.
        let warp = Warp {
            planes: vec![WarpPlane {
                radial: [1.0, 0.1, 0.0, 0.0],
                tangential: [0.0, 0.0],
            }],
            center: (0.5, 0.5),
        };
        // 125 to the right of the centre: r = 0.5, f = 1.025.
        let (x, y) = warp.source(0, (275.0, 200.0), (300.0, 400.0));
        assert!(close(x, 150.0 + 250.0 * 1.025 * 0.5), "{x}");
        assert!(close(y, 200.0));
    }

    #[test]
    fn a_dng_vignette_gains_by_its_polynomial_of_the_radius() {
        let fix = VignetteRadial {
            k: [0.5, 0.25, 0.0, 0.0, 0.0],
            center: (0.5, 0.5),
        };
        assert!(close(fix.gain((150.0, 200.0), (300.0, 400.0)), 1.0));
        // The corner: r = 1.
        assert!(close(fix.gain((0.0, 0.0), (300.0, 400.0)), 1.75));
    }
}
