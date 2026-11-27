//! The tone items of the beauty layer (spec §13.5 items 2 to 4) on a plane of `OKLab`, and the
//! two refinements of §13.5 that they need: the sclera by colour, and catchlights.
//!
//! Each item changes a pixel by its mask times the item's value v (0..=1); at v = 0, or where
//! its mask is 0, it changes nothing at all. The lightness that the sclera and the teeth are
//! raised to is held to a cap ([`cap`]: `Lcap = min(0.95, the face skin's 95th percentile of
//! L + 0.05)`), so that they are never much whiter than the brightest skin; a pixel already above
//! the cap is left where it is, never darkened. Hue is kept: a and b are scaled alike.
//!
//! Whether a mouth is open enough for its teeth (`|P13 − P14| > 0.02 H`), whether a face is large
//! enough (48 pixels), and the masks themselves are the caller's: these take what the analysis
//! of a face gives, made into planes of the plane's size.

use crate::{channel, filter, oklab, quantile, same_size, smoothstep, weighed, Plane};

/// Brightening raises the skin by the curve of β = 1 + this × v.
const BETA: f32 = 4.0;

/// The share of the skin's chroma that brightening takes at v = 1.
const SKIN_CHROMA: f32 = 0.15;

/// What the sclera's lightness is raised by at v = 1.
const SCLERA_LIGHT: f32 = 0.08;

/// The share of the sclera's chroma (its redness) taken at v = 1.
const SCLERA_CHROMA: f32 = 0.4;

/// The local contrast that the iris gains at v = 1.
const IRIS_CONTRAST: f32 = 0.4;

/// The σ of the iris's local mean, in iris radii.
const IRIS_SIGMA: f32 = 0.15;

/// What the iris's lightness is raised by at v = 1.
const IRIS_LIGHT: f32 = 0.03;

/// The share of the teeth's yellow (b above 0) taken at v = 1.
const TEETH_YELLOW: f32 = 0.6;

/// What the teeth's lightness is raised by at v = 1, as a share of what it lacks of 1.
const TEETH_LIGHT: f32 = 0.05;

/// The chroma over which a pixel of the mouth stops being a tooth, by a smoothstep.
const TEETH_CHROMA: [f32; 2] = [0.04, 0.08];

/// From this a (redness) on, a pixel of the mouth is gum, tongue or lip.
const TEETH_RED: f32 = 0.03;

/// The highest cap.
const CAP_MOST: f32 = 0.95;

/// What the cap is above the face skin's 95th percentile of lightness.
const CAP_ABOVE: f32 = 0.05;

/// The most chroma of the sclera.
const SCLERA_MOST_CHROMA: f32 = 0.06;

/// The width of each smoothstep of the sclera's colour, about its threshold.
const SCLERA_EDGE: f32 = 0.02;

/// The radius of the guided filter that snaps the sclera to its edges, in eye widths.
const SCLERA_SNAP: f32 = 0.05;

/// The ε of that guided filter.
const SCLERA_EPSILON: f32 = 1e-3;

/// The percentile of the eye's lightness above which catchlights are compressed.
const CATCHLIGHT: f32 = 0.98;

/// The softness of the knee: above it, a catchlight is at most this much lighter.
const KNEE: f32 = 0.1;

/// Brighten skin (§13.5 item 2) where `mask` (face and body skin) is, by v = `brighten`:
/// `L′ = L + m·(log(1 + (β − 1)·L) / log β − L)` with β = 1 + 4v, for L within 0..=1 (the curve
/// meets the line at both ends, and leaves what is beyond them as it is), and `C′ = C·(1 −
/// 0.15·v·m)`, the hue kept.
pub fn brighten_skin(lab: &mut Plane<[f32; 3]>, mask: &Plane<f32>, v: f32) {
    if !same_size(lab, mask) || v.is_nan() || v <= 0.0 {
        return;
    }
    let lift = BETA * v;
    let log_beta = lift.ln_1p();
    for (pixel, &m) in lab.data.iter_mut().zip(&mask.data) {
        let m = unit(m);
        if m == 0.0 {
            continue;
        }
        let l = pixel[0];
        if (0.0..=1.0).contains(&l) {
            pixel[0] = l + m * ((lift * l).ln_1p() / log_beta - l);
        }
        let kept = (1.0 - SKIN_CHROMA * v * m).max(0.0);
        pixel[1] *= kept;
        pixel[2] *= kept;
    }
}

/// Bright eyes (§13.5 item 3) by v = `eyes`: within the sclera (its mask ms),
/// `L′ = min(L + 0.08·v·ms, cap)` (never lower than L) and `C′ = C·(1 − 0.4·v·ms)`; within the
/// iris (mi), `L′ = L + 0.4·v·mi·(L − G(0.15 r) * L) + 0.03·v·mi`, its local contrast raised, r
/// the iris's radius in the plane's pixels. The two masks are of the plane's size; where they
/// overlap (at their feathered edges) both changes are made.
pub fn bright_eyes(
    lab: &mut Plane<[f32; 3]>,
    sclera: &Plane<f32>,
    iris: &Plane<f32>,
    iris_radius: f32,
    v: f32,
    cap: f32,
) {
    if !same_size(lab, sclera) || !same_size(lab, iris) || v.is_nan() || v <= 0.0 {
        return;
    }
    let lightness = channel(lab, 0);
    let local = filter::gaussian(&lightness, IRIS_SIGMA * iris_radius);
    for (i, pixel) in lab.data.iter_mut().enumerate() {
        let (ms, mi) = (unit(sclera.data[i]), unit(iris.data[i]));
        if ms == 0.0 && mi == 0.0 {
            continue;
        }
        let l = lightness.data[i];
        let contrast = IRIS_CONTRAST * v * mi * (l - local.data[i]) + IRIS_LIGHT * v * mi;
        pixel[0] = raised(l, SCLERA_LIGHT * v * ms, cap) + contrast;
        let kept = (1.0 - SCLERA_CHROMA * v * ms).max(0.0);
        pixel[1] *= kept;
        pixel[2] *= kept;
    }
}

/// White teeth (§13.5 item 4) by v = `teeth` within `mouth` (the inner lips, mo): the likelihood
/// of a tooth `t = smoothstep(L50, L80, L)·(1 − smoothstep(0.04, 0.08, C))·[a < 0.03]` (L50 and
/// L80 the 50th and 80th percentiles of L in the mouth: light, of little chroma, not red), then
/// `b′ = b − 0.6·v·t·mo·max(b, 0)` (less yellow) and `L′ = min(L + 0.05·v·t·mo·(1 − L), cap)`
/// (never lower than L). Whether the mouth is open is the caller's.
pub fn white_teeth(lab: &mut Plane<[f32; 3]>, mouth: &Plane<f32>, v: f32, cap: f32) {
    if !same_size(lab, mouth) || v.is_nan() || v <= 0.0 {
        return;
    }
    let samples = weighed(lab, 0, mouth);
    let (Some(l50), Some(l80)) = (quantile(samples.clone(), 0.5), quantile(samples, 0.8)) else {
        return;
    };
    for (pixel, &m) in lab.data.iter_mut().zip(&mouth.data) {
        let mo = unit(m);
        let [l, a, b] = *pixel;
        if mo == 0.0 || a >= TEETH_RED {
            continue;
        }
        let t = smoothstep(l50, l80, l)
            * (1.0 - smoothstep(TEETH_CHROMA[0], TEETH_CHROMA[1], a.hypot(b)));
        if t <= 0.0 {
            continue;
        }
        let k = v * t * mo;
        pixel[2] = b - TEETH_YELLOW * k * b.max(0.0);
        pixel[0] = raised(l, TEETH_LIGHT * k * (1.0 - l), cap);
    }
}

/// The cap of the lightness of the sclera and the teeth (§13.5 item 3): 0.05 above the 95th
/// percentile of the lightness of the face skin (`skin`, of the plane's size), and at most 0.95;
/// 0.95 where there is no skin.
#[must_use]
pub fn cap(lab: &Plane<[f32; 3]>, skin: &Plane<f32>) -> f32 {
    if !same_size(lab, skin) {
        return CAP_MOST;
    }
    quantile(weighed(lab, 0, skin), 0.95).map_or(CAP_MOST, |p95| (p95 + CAP_ABOVE).min(CAP_MOST))
}

/// The sclera by colour (§13.5, "Sclera by colour"): within the eye's polygon grown by 0.1 of
/// its width (`eye_grown`, 0..=1, of the plane's size; landmarks are off by a few pixels), the
/// pixels that are light and of little chroma: `L ≥` the median L of the grown polygon and
/// `C ≤ 0.06`, each by a smoothstep 0.02 wide about its threshold; then snapped to the edges of
/// the lightness by the guided filter (radius 0.05 `we`, ε 1e-3, `we` the eye's width in the
/// plane's pixels), held to 0..=1 and to the grown polygon. The iris circle is the caller's to
/// take out (it is mostly dark and coloured, and so mostly out already). Zeros where there is
/// no polygon or it is not of the plane's size.
#[must_use]
pub fn sclera(lab: &Plane<[f32; 3]>, eye_grown: &Plane<f32>, we: f32) -> Plane<f32> {
    let like = |data: Vec<f32>| Plane {
        width: lab.width,
        height: lab.height,
        data,
    };
    if !same_size(lab, eye_grown) {
        return like(vec![0.0; lab.data.len()]);
    }
    let Some(median) = quantile(weighed(lab, 0, eye_grown), 0.5) else {
        return like(vec![0.0; lab.data.len()]);
    };
    let half = 0.5 * SCLERA_EDGE;
    let light_and_grey = lab
        .data
        .iter()
        .zip(&eye_grown.data)
        .map(|(&pixel, &grown)| {
            let light = smoothstep(median - half, median + half, pixel[0]);
            let grey = 1.0
                - smoothstep(
                    SCLERA_MOST_CHROMA - half,
                    SCLERA_MOST_CHROMA + half,
                    oklab::chroma(pixel),
                );
            unit(grown) * light * grey
        })
        .collect();
    let radius = (SCLERA_SNAP * we).round().max(1.0) as u32;
    let snapped = filter::guided(
        &channel(lab, 0),
        &like(light_and_grey),
        radius,
        SCLERA_EPSILON,
    );
    like(
        snapped
            .data
            .iter()
            .zip(&eye_grown.data)
            .map(|(&value, &grown)| value.clamp(0.0, 1.0) * unit(grown))
            .collect(),
    )
}

/// Catchlights (§13.5, "Sclera by colour") within `eye` (0..=1, of the plane's size): the
/// lightness above Lk, the 98th percentile of the eye's, compressed by a soft knee,
/// `L′ = Lk + (L − Lk)/(1 + (L − Lk)/0.1)`, by the mask. Never clipped: the order of the
/// lightnesses is kept, and a catchlight ends at most 0.1 above Lk.
pub fn catchlights(lab: &mut Plane<[f32; 3]>, eye: &Plane<f32>) {
    if !same_size(lab, eye) {
        return;
    }
    let Some(knee) = quantile(weighed(lab, 0, eye), CATCHLIGHT) else {
        return;
    };
    for (pixel, &m) in lab.data.iter_mut().zip(&eye.data) {
        let (m, l) = (unit(m), pixel[0]);
        if m == 0.0 || l <= knee {
            continue;
        }
        let over = l - knee;
        let compressed = knee + over / (1.0 + over / KNEE);
        pixel[0] = (1.0 - m) * l + m * compressed;
    }
}

/// A mask's value held to 0..=1, 0 for no number.
fn unit(m: f32) -> f32 {
    if m.is_nan() {
        0.0
    } else {
        m.clamp(0.0, 1.0)
    }
}

/// `l` raised by `by` but not above `cap`, and never lowered.
fn raised(l: f32, by: f32, cap: f32) -> f32 {
    l.max((l + by).min(cap))
}
