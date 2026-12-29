//! The falloff of every brush and kernel of the warps (§10): `w(ρ) = (1 − ρ²)²` inside the unit
//! disc and 0 beyond it. Its value and its slope are both 0 at the edge, so that a displacement
//! made of it meets the picture about it without a crease, and its slope is greatest, about
//! 1.54, at `ρ = 1/√3`: a dab that moves its centre by less than 0.65 of its radius cannot fold.
//! Beside it, the smooth steps that the reshapers ramp their gates and bands with.

/// The falloff at `rho`, a distance from a centre over a radius: `(1 − ρ²)²` below 1 (either
/// side of the centre), 0 from 1 on and for a `rho` that is not a number.
#[must_use]
pub fn w(rho: f64) -> f64 {
    let rho = rho.abs();
    if rho < 1.0 {
        let inner = 1.0 - rho * rho;
        inner * inner
    } else {
        0.0
    }
}

/// The slope of [`w`] at `rho`: `−4ρ(1 − ρ²)` inside the unit disc, 0 outside it.
#[must_use]
pub fn slope(rho: f64) -> f64 {
    if rho.abs() < 1.0 {
        -4.0 * rho * (1.0 - rho * rho)
    } else {
        0.0
    }
}

/// At density 0 the weight is flat over the inner quarter of the radius, then
/// tapers smoothly to zero. At density 1 it follows [`w`]. Both vanish at the rim.
#[must_use]
pub fn mixed(rho: f64, density: f64) -> f64 {
    let rho = rho.abs();
    if rho < 1.0 {
        let density = unit(density);
        let flat = 1.0 - smoothstep(0.25, 1.0, rho);
        (1.0 - density) * flat + density * w(rho)
    } else {
        0.0
    }
}

/// The smooth step from `edge0` to `edge1` at `x`: 0 before `edge0`, 1 after `edge1`, and
/// `3t² − 2t³` of `t = (x − edge0) / (edge1 − edge0)` between (falling where `edge1` is the
/// smaller); a step at `edge0` where the two are one.
#[must_use]
pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if edge0 == edge1 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = (x - edge0) / (edge1 - edge0);
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    t * t * (3.0 - 2.0 * t)
}

/// `value` held within 0 to 1, 0 for one that is not a number.
#[must_use]
pub fn unit(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}
