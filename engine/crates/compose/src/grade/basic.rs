//! The node of the Photo tab of a photo (`columbina_model::grade::basic`): the basic sliders of
//! Lightroom's Basic panel, on the processor and, in `basic.wgsl`, on the card, line for line;
//! the filters of the neighbourhoods that they read; and where their settings go in the
//! parameters of the grade.
//!
//! # What each slider does
//!
//! Like every node of a grade, it works on R'G'B' of the space that grades are done in, 0 black
//! and 1 white, values beyond kept; `Y` is luma by the weights of that space. Where a control of
//! the Primaries means the same thing, its maths is the Primaries' (`maths.rs`), so that the two
//! pages agree; the rest is new. In the order that they are done:
//!
//! 1. **Temperature and Tint** (±100): the Temp and Tint of the Primaries (gains of R, G and B
//!    that keep the luma of a grey, `layout::balance`), a Temperature of 100 being a Temp of
//!    [`TEMPERATURE_REACH`] and a Tint of 100 a Tint of [`TINT_REACH`].
//! 2. **Exposure** (±5 stops): a gain of every channel, as the Primaries' Gain is, of
//!    `2^(EV / γ)`: so many stops of linear light where R'G'B' is light to the power `1/γ`,
//!    `γ` = [`DISPLAY_GAMMA`], as the sRGB of a photo graded in `DaVinci YRGB` nearly is.
//! 3. **Dehaze** (±100), by the dark channel of He, Sun and Tang (2009): above 0, with `d` the
//!    setting over 100 and `m` the least of R, G and B, the haze of a pixel is `m` taken over its
//!    neighbourhood (a Gaussian of [`DEHAZE_SIGMA`]) and no more than its own `m`, so that a dark
//!    pixel beside a bright sky gets no halo; the light let through is
//!    `t = max(1 - d ω haze / A, t0)` (`ω` = [`DEHAZE_OMEGA`], `A` = [`DEHAZE_AIR`], the light
//!    of the air, `t0` = [`DEHAZE_FLOOR`]), and the pixel `A + (x - A) / t`. Below 0 it adds a veil
//!    of the air: `x + (A - x) |d|` [`DEHAZE_VEIL`]. The light of the air is a constant, not the
//!    brightest haze of the picture, so that a part of a photo drawn alone (a tile) is that part
//!    of the photo drawn whole.
//! 4. **Contrast** (±100): the S-curve of the Primaries' Contrast about their Pivot (0.435),
//!    always the S-curve, of a slope at the pivot of `2^(c / 100 ·` [`CONTRAST_STOPS`]`)`.
//! 5. **Highlights and Shadows** (±100), a local tone mapping: of `Y`, a base `B` that follows
//!    the large regions of the picture and keeps their edges (`B = m + a (Y - m)`, `m` the mean
//!    of `Y` over a Gaussian of [`TONE_SIGMA`], `a = v / (v + ε)` with `v` the variance there and
//!    `ε` [`TONE_EPSILON`], one pass of the guided filter of He, Sun and Tang (2010)), is moved by
//!    `s φ_s(B) + h φ_h(B)`, and so is every pixel of the region, its detail kept: `φ_s(B) =
//!    B (1 - B/R)²` below `R` = [`TONE_REACH`] (0 at black and from `R` on, the most at `R/3`), and
//!    `φ_h` the same from white down. `s` is the Shadows over 100 times [`SHADOWS_LIFT`] above 0
//!    and [`SHADOWS_DEEPEN`] below, `h` the Highlights over 100 times [`HIGHLIGHTS_LIFT`] above 0
//!    and [`HIGHLIGHTS_RECOVER`] below: each so that the base never turns back on itself.
//! 6. **Whites and Blacks** (±100): the ends of the tones, of `Y` alone: Whites adds
//!    `w` [`WHITES_REACH`] `t²` with `t = (Y - W) / (1 - W)` from `W` = [`WHITES_KNEE`] (and
//!    `2t - 1` above white, so that what is beyond white is brought down or pushed up too), and
//!    Blacks `b` [`BLACKS_REACH`] `u²` with `u = (K - Y) / K` below `K` = [`BLACKS_KNEE`] (and
//!    `2u - 1` below black); `w` and `b` the settings over 100.
//! 7. **Clarity** (±100): the contrast of the regions about each pixel, in the midtones: `c (Y -
//!    m) ε / (v + ε)` · `4 t (1 - t)` added, `m` and `v` the mean and variance of `Y` over a
//!    Gaussian of [`CLARITY_SIGMA`], `ε` [`CLARITY_EPSILON`] (which keeps strong edges from a
//!    halo), `t` = `Y` held within 0 and 1, `c` the setting over 100 times [`CLARITY_GAIN`].
//! 8. **Texture** (±100): the band of detail between a Gaussian of [`TEXTURE_FINE`] and one of
//!    [`TEXTURE_SIGMA`] of `Y`, times `x` the setting over 100, times [`TEXTURE_GAIN`] above 0
//!    and [`TEXTURE_SMOOTH`] below (at −100 the band is taken away, the finest detail kept).
//! 9. The change of `Y` that 5 to 8 make is added to R, G and B alike, as the Primaries'
//!    Shadows and Highlights add theirs.
//! 10. **Vibrance** (±100): the Primaries' Color Boost, `x + (x - Y) v (1 - S)`, `S` the
//!     saturation `(max - min) / max`: the less saturated colours most.
//! 11. **Saturation** (±100): the Primaries' Saturation, `x + (x - Y) s / 100`: −100 grey.
//!
//! Every step at 0 is left out, the identity to the bit; and a node whose every slider is at 0
//! is no step at all ([`super::graph`] makes it a pass), so that it changes nothing, to the bit.
//! The constants are ours, to be set against Lightroom and `DaVinci` 21.
//!
//! # Neighbourhoods
//!
//! A node reads the neighbourhood of the haze where Dehaze is above 0, that of the tones where
//! Highlights or Shadows is not 0, that of clarity where Clarity is not 0, and the fine and the
//! wide neighbourhoods of texture where Texture is not 0; each of the picture that came into the
//! node through its steps 1 to 4 (the haze, through 1 and 2), and each a Gaussian whose reach is
//! said in pixels of a frame 1080 high, as Midtone Detail's and the Blur palette's are: so a
//! photo drawn in tiles, each with the pixels about it that the neighbourhoods reach, is the
//! photo drawn whole.

#![allow(
    clippy::float_cmp,
    clippy::many_single_char_names,
    reason = "the maths of the shader, line for line: exact comparisons with neutral settings, \
              and the short names of the formulas"
)]

use columbina_model::grade::{bounds, Basic};

use super::layout;
use super::maths::{luma, s_contrast, sat, Constants, Params, Rgb};
use crate::color::Filter;

/// The maths of the node on the card.
pub(crate) const LIBRARY: &str = include_str!("basic.wgsl");

/// The gamma of the display that the R'G'B' of a grade is taken to be light to the power of, for
/// Exposure.
pub const DISPLAY_GAMMA: f64 = 2.2;
/// The Temp of the Primaries of a Temperature of 100 (and of −4000 at −100): their whole range.
pub const TEMPERATURE_REACH: f64 = 4000.0;
/// The Tint of the Primaries of a Tint of 100: their whole range.
pub const TINT_REACH: f64 = 100.0;
/// The stops of slope at the pivot of a Contrast of 100: a slope of 2, and of 1/2 at −100.
pub const CONTRAST_STOPS: f64 = 1.0;
/// How much of the haze a Dehaze of 100 takes away (He's `ω`).
pub const DEHAZE_OMEGA: f64 = 0.95;
/// The light of the air that haze is of, white.
pub const DEHAZE_AIR: f64 = 1.0;
/// The least light let through, so that the thickest haze is not made noise.
pub const DEHAZE_FLOOR: f64 = 0.1;
/// How much of a veil of the air a Dehaze of −100 lays over the picture.
pub const DEHAZE_VEIL: f64 = 0.5;
/// The standard deviation of the Gaussian that the haze is taken over, in pixels of a frame 1080
/// high: about the patch of the dark channel.
pub const DEHAZE_SIGMA: f64 = 8.0;
/// The standard deviation of the Gaussian of the regions that Highlights and Shadows move, in
/// pixels of a frame 1080 high.
pub const TONE_SIGMA: f64 = 30.0;
/// How much the variance of luma about a pixel keeps the base of the tones on it rather than on
/// the mean: from about a standard deviation of 0.1 on, an edge is kept.
pub const TONE_EPSILON: f64 = 0.01;
/// How far from black the Shadows reach, and from white the Highlights, in luma.
pub const TONE_REACH: f64 = 0.75;
/// What a Shadows of 100 is multiplied by: the most that the base never turns back from is 3.
pub const SHADOWS_LIFT: f64 = 2.0;
/// What a Shadows of −100 is multiplied by: the most is 1.
pub const SHADOWS_DEEPEN: f64 = 1.0;
/// What a Highlights of −100 is multiplied by: the most is 3.
pub const HIGHLIGHTS_RECOVER: f64 = 2.0;
/// What a Highlights of 100 is multiplied by: the most is 1.
pub const HIGHLIGHTS_LIFT: f64 = 1.0;
/// The luma from which Whites works.
pub const WHITES_KNEE: f64 = 0.5;
/// How far a Whites of ±100 moves white: no more than `(1 - WHITES_KNEE) / 2`, so that the tones
/// never turn back.
pub const WHITES_REACH: f64 = 0.2;
/// The luma below which Blacks works.
pub const BLACKS_KNEE: f64 = 0.5;
/// How far a Blacks of ±100 moves black: no more than `BLACKS_KNEE / 2`.
pub const BLACKS_REACH: f64 = 0.2;
/// The standard deviation of the Gaussian of the regions whose contrast Clarity changes, in
/// pixels of a frame 1080 high.
pub const CLARITY_SIGMA: f64 = 12.0;
/// How much more the contrast of those regions is at a Clarity of 100, and less at −100.
pub const CLARITY_GAIN: f64 = 1.0;
/// The variance of luma about a pixel from which Clarity lets the edge be, so as to make no halo.
pub const CLARITY_EPSILON: f64 = 0.02;
/// The standard deviation of the finer Gaussian of Texture, in pixels of a frame 1080 high: what
/// is finer than it (noise) Texture leaves.
pub const TEXTURE_FINE: f64 = 1.0;
/// The standard deviation of the wider Gaussian of Texture.
pub const TEXTURE_SIGMA: f64 = 4.0;
/// How much more of the band of Texture a Texture of 100 adds.
pub const TEXTURE_GAIN: f64 = 1.5;
/// How much of the band of Texture a Texture of −100 takes away.
pub const TEXTURE_SMOOTH: f64 = 1.0;

/// The size of the block of the node, in `vec4`s.
pub const BLOCK: u32 = 7;
/// Which steps are not at their neutral settings, a sum of the `…_ON` below, in `x`.
pub const FEATURES: u32 = 0;
/// The gains of R, G and B of Temperature, Tint and Exposure.
pub const GAINS: u32 = 1;
/// The slope of Contrast at its pivot, the pivot, `d ω` of a Dehaze above 0 (else 0), and the
/// veil of one below 0 (else 0).
pub const SHAPE: u32 = 2;
/// `s` of Shadows and `h` of Highlights (each with its multiplier), and how far Whites and
/// Blacks move their ends.
pub const TONE: u32 = 3;
/// [`TONE_REACH`], [`WHITES_KNEE`], [`BLACKS_KNEE`] and [`TONE_EPSILON`].
pub const REACH: u32 = 4;
/// `c` of Clarity, `x` of Texture (each with its gain), [`CLARITY_EPSILON`].
pub const DETAIL: u32 = 5;
/// Vibrance over 100, the factor of Saturation, [`DEHAZE_AIR`] and [`DEHAZE_FLOOR`].
pub const COLOUR: u32 = 6;

/// Temperature, Tint or Exposure.
pub const BALANCE_ON: u32 = 1;
/// Dehaze.
pub const DEHAZE_ON: u32 = 2;
/// Contrast.
pub const CONTRAST_ON: u32 = 4;
/// Highlights or Shadows.
pub const TONE_ON: u32 = 8;
/// Whites or Blacks.
pub const ENDS_ON: u32 = 16;
/// Clarity.
pub const CLARITY_ON: u32 = 32;
/// Texture.
pub const TEXTURE_ON: u32 = 64;
/// Vibrance.
pub const VIBRANCE_ON: u32 = 128;
/// Saturation.
pub const SATURATION_ON: u32 = 256;

/// The steps that change the luma alone (5 to 8).
const LUMA_ON: u32 = TONE_ON | ENDS_ON | CLARITY_ON | TEXTURE_ON;

#[allow(
    clippy::cast_possible_truncation,
    reason = "the card computes in f32; the settings are within its range"
)]
fn f(value: f64) -> f32 {
    value as f32
}

/// The block of the node of `basic`, in a space whose weights of luma are `luma`.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "a sum of nine bits")]
pub fn block(basic: &Basic, luma: [f64; 3]) -> [[f32; 4]; BLOCK as usize] {
    let mut out = [[0.0_f32; 4]; BLOCK as usize];
    let mut features = 0_u32;
    let on = |value: f64| value != 0.0;
    if on(basic.temperature) || on(basic.tint) || on(basic.exposure) {
        features |= BALANCE_ON;
        let balance = layout::balance(
            basic.temperature / 100.0 * TEMPERATURE_REACH,
            basic.tint / 100.0 * TINT_REACH,
            luma,
        );
        let gain = (basic.exposure / DISPLAY_GAMMA).exp2();
        out[GAINS as usize] = [
            f(balance[0] * gain),
            f(balance[1] * gain),
            f(balance[2] * gain),
            0.0,
        ];
    }
    let d = basic.dehaze / 100.0;
    if on(d) {
        features |= DEHAZE_ON;
    }
    if on(basic.contrast) {
        features |= CONTRAST_ON;
    }
    out[SHAPE as usize] = [
        f((basic.contrast / 100.0 * CONTRAST_STOPS).exp2()),
        f(bounds::PIVOT.default),
        f(if d > 0.0 { d * DEHAZE_OMEGA } else { 0.0 }),
        f(if d < 0.0 { -d * DEHAZE_VEIL } else { 0.0 }),
    ];
    if on(basic.shadows) || on(basic.highlights) {
        features |= TONE_ON;
    }
    if on(basic.whites) || on(basic.blacks) {
        features |= ENDS_ON;
    }
    let s = basic.shadows / 100.0;
    let h = basic.highlights / 100.0;
    out[TONE as usize] = [
        f(s * if s > 0.0 {
            SHADOWS_LIFT
        } else {
            SHADOWS_DEEPEN
        }),
        f(h * if h > 0.0 {
            HIGHLIGHTS_LIFT
        } else {
            HIGHLIGHTS_RECOVER
        }),
        f(basic.whites / 100.0 * WHITES_REACH),
        f(basic.blacks / 100.0 * BLACKS_REACH),
    ];
    out[REACH as usize] = [
        f(TONE_REACH),
        f(WHITES_KNEE),
        f(BLACKS_KNEE),
        f(TONE_EPSILON),
    ];
    if on(basic.clarity) {
        features |= CLARITY_ON;
    }
    let t = basic.texture / 100.0;
    if on(t) {
        features |= TEXTURE_ON;
    }
    out[DETAIL as usize] = [
        f(basic.clarity / 100.0 * CLARITY_GAIN),
        f(t * if t > 0.0 {
            TEXTURE_GAIN
        } else {
            TEXTURE_SMOOTH
        }),
        f(CLARITY_EPSILON),
        0.0,
    ];
    if on(basic.vibrance) {
        features |= VIBRANCE_ON;
    }
    if on(basic.saturation) {
        features |= SATURATION_ON;
    }
    out[COLOUR as usize] = [
        f(basic.vibrance / 100.0),
        f(1.0 + basic.saturation / 100.0),
        f(DEHAZE_AIR),
        f(DEHAZE_FLOOR),
    ];
    out[FEATURES as usize][0] = features as f32;
    out
}

/// Whether the node reads the neighbourhood of the haze: Dehaze is above 0.
#[must_use]
pub fn reads_haze(basic: &Basic) -> bool {
    basic.dehaze > 0.0
}

/// Whether it reads the neighbourhood of the tones: Highlights or Shadows is not 0.
#[must_use]
pub fn reads_tone(basic: &Basic) -> bool {
    basic.highlights != 0.0 || basic.shadows != 0.0
}

/// Whether it reads the neighbourhood of clarity.
#[must_use]
pub fn reads_clarity(basic: &Basic) -> bool {
    basic.clarity != 0.0
}

/// Whether it reads the two neighbourhoods of texture.
#[must_use]
pub fn reads_texture(basic: &Basic) -> bool {
    basic.texture != 0.0
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a constant of some pixels, far within f32"
)]
fn gaussian(sigma: f64) -> Filter {
    Filter::Gaussian {
        sigma: [sigma as f32; 2],
    }
}

/// The filter of the neighbourhood of the haze.
#[must_use]
pub fn haze_filter() -> Filter {
    gaussian(DEHAZE_SIGMA)
}

/// The filter of the neighbourhood of the tones.
#[must_use]
pub fn tone_filter() -> Filter {
    gaussian(TONE_SIGMA)
}

/// The filter of the neighbourhood of clarity.
#[must_use]
pub fn clarity_filter() -> Filter {
    gaussian(CLARITY_SIGMA)
}

/// The filter of the fine neighbourhood of texture.
#[must_use]
pub fn fine_filter() -> Filter {
    gaussian(TEXTURE_FINE)
}

/// The filter of the wide neighbourhood of texture.
#[must_use]
pub fn texture_filter() -> Filter {
    gaussian(TEXTURE_SIGMA)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a sum of bits, written as a float for the card"
)]
fn features(p: Params, at: u32) -> u32 {
    p.at(at + FEATURES)[0] as u32
}

fn least(x: Rgb) -> f32 {
    x[0].min(x[1].min(x[2]))
}

/// Steps 1 and 2: Temperature, Tint and Exposure.
fn lit(p: Params, at: u32, x: Rgb) -> Rgb {
    if features(p, at) & BALANCE_ON == 0 {
        return x;
    }
    let g = p.at(at + GAINS);
    [x[0] * g[0], x[1] * g[1], x[2] * g[2]]
}

/// Step 3: Dehaze, `haze` the neighbourhood of the haze about the pixel.
fn dehazed(p: Params, at: u32, x: Rgb, haze: f32) -> Rgb {
    if features(p, at) & DEHAZE_ON == 0 {
        return x;
    }
    let shape = p.at(at + SHAPE);
    let colour = p.at(at + COLOUR);
    let air = colour[2];
    if shape[2] > 0.0 {
        let dark = haze.min(least(x)).clamp(0.0, 1.0);
        let t = (1.0 - shape[2] * dark / air).max(colour[3]);
        return x.map(|v| air + (v - air) / t);
    }
    x.map(|v| v + (air - v) * shape[3])
}

/// Step 4: Contrast.
fn contrasted(p: Params, at: u32, x: Rgb) -> Rgb {
    if features(p, at) & CONTRAST_ON == 0 {
        return x;
    }
    let shape = p.at(at + SHAPE);
    x.map(|v| s_contrast(v, shape[0], shape[1]))
}

/// Steps 1 to 4.
fn toned(p: Params, at: u32, x: Rgb, haze: f32) -> Rgb {
    contrasted(p, at, dehazed(p, at, lit(p, at, x), haze))
}

/// What the neighbourhood of the haze filters of `x`, the input of the node at `at`: the least of
/// its R, G and B through steps 1 and 2.
#[must_use]
pub(crate) fn haze_source(p: Params, at: u32, x: Rgb) -> Rgb {
    [least(lit(p, at, x)), 0.0, 0.0]
}

/// What the neighbourhoods of the tones, of clarity and of texture filter of `x`: its luma
/// through steps 1 to 4, less a half, and the square of that; `haze` the neighbourhood of the
/// haze about it.
#[must_use]
pub(crate) fn luma_source(c: &Constants, p: Params, at: u32, x: Rgb, haze: Rgb) -> Rgb {
    let y = luma(c, toned(p, at, x, haze[0])) - 0.5;
    [y, y * y, 0.0]
}

/// What each neighbourhood is about a pixel of a picture of one colour, `x`: what it filters of
/// `x` (the haze, the tones, clarity, the fine and the wide of texture).
#[must_use]
pub(crate) fn alone(c: &Constants, p: Params, at: u32, x: Rgb) -> [Rgb; 5] {
    let haze = haze_source(p, at, x);
    let tones = luma_source(c, p, at, x, haze);
    [haze, tones, tones, tones, tones]
}

/// Highlights or Shadows of a base `b`, `r` their reach: `b (1 - b/r)²` from 0 to `r`.
#[must_use]
pub fn zone(b: f32, r: f32) -> f32 {
    if b <= 0.0 || b >= r {
        return 0.0;
    }
    let t = 1.0 - b / r;
    b * t * t
}

/// Whites or Blacks of `t`, how far into its end a luma is: `t²` up to 1, `2t - 1` beyond.
#[must_use]
pub fn end(t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t <= 1.0 {
        return t * t;
    }
    2.0 * t - 1.0
}

/// The node at the block `at` on the processor, as `photo_basic` does it on the card: `x` its
/// input, and `around` its neighbourhoods about the pixel (the haze, the tones, clarity, the fine
/// and the wide of texture; any that it does not read, whatever).
#[must_use]
pub(crate) fn apply(c: &Constants, p: Params, at: u32, x0: Rgb, around: [Rgb; 5]) -> Rgb {
    let [haze, tones, clear, fine, wide] = around;
    let features = features(p, at);
    let mut x = toned(p, at, x0, haze[0]);
    let y0 = luma(c, x);
    let mut y = y0;
    let tone = p.at(at + TONE);
    let reach = p.at(at + REACH);
    let detail = p.at(at + DETAIL);
    if features & TONE_ON != 0 {
        let mean = tones[0] + 0.5;
        let spread = (tones[1] - tones[0] * tones[0]).max(0.0);
        let a = spread / (spread + reach[3]);
        let base = mean + a * (y0 - mean);
        y = y + tone[0] * zone(base, reach[0]) + tone[1] * zone(1.0 - base, reach[0]);
    }
    if features & ENDS_ON != 0 {
        let whites = end((y - reach[1]) / (1.0 - reach[1]));
        let blacks = end((reach[2] - y) / reach[2]);
        y = y + tone[2] * whites + tone[3] * blacks;
    }
    if features & CLARITY_ON != 0 {
        let mean = clear[0] + 0.5;
        let spread = (clear[1] - clear[0] * clear[0]).max(0.0);
        let t = y0.clamp(0.0, 1.0);
        let midtones = 4.0 * t * (1.0 - t);
        y = y + detail[0] * midtones * (y0 - mean) * (detail[2] / (spread + detail[2]));
    }
    if features & TEXTURE_ON != 0 {
        y = y + detail[1] * (fine[0] - wide[0]);
    }
    if features & LUMA_ON != 0 {
        let change = y - y0;
        x = x.map(|v| v + change);
    }
    let colour = p.at(at + COLOUR);
    if features & VIBRANCE_ON != 0 {
        let grey = luma(c, x);
        let k = colour[0] * (1.0 - sat(x));
        x = x.map(|v| v + (v - grey) * k);
    }
    if features & SATURATION_ON != 0 {
        let grey = luma(c, x);
        let k = colour[1] - 1.0;
        x = x.map(|v| v + (v - grey) * k);
    }
    x
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, reason = "steps of a ramp of luma")]
mod tests {
    use super::*;
    use crate::grade::REC709_LUMA;

    const C: Constants = Constants {
        luma: REC709_LUMA,
        s_curve: true,
    };

    fn luma709() -> [f64; 3] {
        REC709_LUMA.map(f64::from)
    }

    /// What `basic` makes of `x` on a picture of one colour.
    fn flat(basic: &Basic, x: Rgb) -> Rgb {
        let params = block(basic, luma709());
        let p = Params(&params);
        apply(&C, p, 0, x, alone(&C, p, 0, x))
    }

    /// What `basic` makes of `x` with `around` its neighbourhoods.
    fn about(basic: &Basic, x: Rgb, around: [Rgb; 5]) -> Rgb {
        let params = block(basic, luma709());
        apply(&C, Params(&params), 0, x, around)
    }

    fn with(name: &str, value: f64) -> Basic {
        let mut basic = Basic::default();
        *basic.setting_mut(name).unwrap() = value;
        basic
    }

    fn y(x: Rgb) -> f32 {
        luma(&C, x)
    }

    /// Colours of every kind, and beyond black and white.
    const COLOURS: [Rgb; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.18, 0.18, 0.18],
        [0.8, 0.3, 0.1],
        [0.05, 0.4, 0.9],
        [0.6, 0.62, 0.58],
        [1.4, 0.9, -0.05],
        [-0.1, 0.2, 2.5],
    ];

    #[test]
    fn a_node_at_rest_changes_nothing_to_the_bit_and_neither_does_a_step_at_rest() {
        let rest = block(&Basic::default(), luma709());
        assert_eq!(rest[FEATURES as usize][0], 0.0);
        for x in COLOURS {
            assert_eq!(flat(&Basic::default(), x), x, "{x:?}");
        }
        // One step on, the others at rest: those are left out.
        let exposure = block(&with("exposure", 1.0), luma709());
        assert_eq!(exposure[FEATURES as usize][0], 1.0);
        let saturation = block(&with("saturation", -100.0), luma709());
        assert_eq!(saturation[FEATURES as usize][0], 256.0);
        // A Tint set back to 0, with the others at 0, turns the step off.
        let back = block(&with("tint", 0.0), luma709());
        assert_eq!(back[GAINS as usize], [0.0; 4]);
    }

    #[test]
    fn exposure_is_a_gain_of_stops_of_light_through_the_gamma_of_a_display() {
        let x = [0.2, 0.4, 0.6];
        let up = flat(&with("exposure", 1.0), x);
        let gain = 2.0_f32.powf(1.0 / 2.2);
        for i in 0..3 {
            assert!((up[i] - x[i] * gain).abs() < 1e-6, "{up:?}");
        }
        // Light doubles: (x · g)^2.2 = 2 x^2.2.
        let light = |v: f32| v.powf(2.2);
        assert!((light(up[1]) / light(x[1]) - 2.0).abs() < 1e-4);
        let mut last = -1.0;
        for ev in [-5.0, -2.0, -0.5, 0.0, 0.5, 2.0, 5.0] {
            let out = flat(&with("exposure", ev), x);
            assert!(out[1] > last, "{ev}");
            last = out[1];
        }
    }

    #[test]
    fn temperature_and_tint_are_the_primaries_temp_and_tint_and_keep_a_grey_s_luma() {
        let grey = [0.5, 0.5, 0.5];
        let warm = flat(&with("temperature", 60.0), grey);
        assert!(warm[0] > warm[2], "warmer is more red than blue: {warm:?}");
        assert!((y(warm) - 0.5).abs() < 1e-5);
        let cool = flat(&with("temperature", -60.0), grey);
        assert!(cool[2] > cool[0]);
        let magenta = flat(&with("tint", 50.0), grey);
        assert!(magenta[1] < magenta[0] && magenta[1] < magenta[2]);
        let green = flat(&with("tint", -50.0), grey);
        assert!(green[1] > green[0] && green[1] > green[2]);
        let gains = layout::balance(0.6 * TEMPERATURE_REACH, 0.0, luma709());
        let params = block(&with("temperature", 60.0), luma709());
        for i in 0..3 {
            assert!((f64::from(params[GAINS as usize][i]) - gains[i]).abs() < 1e-6);
        }
        // Warmer and warmer: red rises, blue falls.
        let mut last = [f32::MIN, 0.0, f32::MAX];
        for t in [-100.0, -40.0, 0.0, 40.0, 100.0] {
            let out = flat(&with("temperature", t), grey);
            assert!(out[0] > last[0] && out[2] < last[2], "{t}");
            last = out;
        }
    }

    #[test]
    fn contrast_is_the_s_curve_of_the_primaries_about_their_pivot() {
        let dark = [0.2, 0.2, 0.2];
        let light = [0.8, 0.8, 0.8];
        let more = with("contrast", 100.0);
        assert!(flat(&more, dark)[0] < 0.2);
        assert!(flat(&more, light)[0] > 0.8);
        let less = with("contrast", -100.0);
        assert!(flat(&less, dark)[0] > 0.2);
        assert!(flat(&less, light)[0] < 0.8);
        assert!((flat(&more, dark)[0] - s_contrast(0.2, 2.0, 0.435)).abs() < 1e-6);
        // Black and white are kept, and what is beyond them.
        for v in [0.0, 1.0, 1.3, -0.2] {
            assert_eq!(flat(&more, [v; 3])[0], v);
        }
        let mut last = f32::MAX;
        for c in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            let out = flat(&with("contrast", c), dark)[0];
            assert!(out < last, "{c}");
            last = out;
        }
    }

    #[test]
    fn shadows_lift_the_dark_regions_and_highlights_bring_the_light_ones_down_keeping_detail() {
        // A flat dark region, a flat light one: the base is the pixel.
        let dark = [0.25, 0.25, 0.25];
        let light = [0.75, 0.75, 0.75];
        let mut last = f32::MIN;
        for s in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            let out = flat(&with("shadows", s), dark)[1];
            assert!(out > last, "shadows {s}: {out}");
            last = out;
        }
        assert!(flat(&with("shadows", 100.0), dark)[1] > 0.4);
        // The shadows leave white, black and the light regions alone.
        for v in [0.0, 0.8, 1.0] {
            assert_eq!(flat(&with("shadows", 100.0), [v; 3])[0], v, "{v}");
        }
        let mut last = f32::MIN;
        for h in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            let out = flat(&with("highlights", h), light)[1];
            assert!(out > last, "highlights {h}: {out}");
            last = out;
        }
        assert!(flat(&with("highlights", -100.0), light)[1] < 0.6);
        for v in [0.0, 0.2, 1.0] {
            assert_eq!(flat(&with("highlights", -100.0), [v; 3])[0], v, "{v}");
        }
        // A pixel brighter than the dark region it is in is lifted as much as the region is:
        // its detail is kept. Its base is the mean where the region is of little variance.
        let region = [0.25 - 0.5, (0.25_f32 - 0.5).powi(2) + 0.0001, 0.0];
        let pixel = [0.3, 0.3, 0.3];
        let around = [[0.3, 0.0, 0.0], region, region, region, region];
        let lifted = about(&with("shadows", 100.0), pixel, around);
        let mean_lifted = flat(&with("shadows", 100.0), dark);
        assert!(((lifted[1] - 0.3) - (mean_lifted[1] - 0.25)).abs() < 0.01);
        // The base never turns back on itself, at either end of the settings.
        for (name, value) in [
            ("shadows", 100.0),
            ("shadows", -100.0),
            ("highlights", 100.0),
            ("highlights", -100.0),
        ] {
            let mut last = f32::MIN;
            for step in 0..=200 {
                let v = step as f32 / 200.0;
                let out = flat(&with(name, value), [v; 3])[0];
                assert!(
                    out >= last - 1e-6,
                    "{name} {value} at {v}: {out} after {last}"
                );
                last = out;
            }
        }
    }

    #[test]
    fn whites_and_blacks_move_the_ends_of_the_tones_and_never_turn_them_back() {
        assert!((flat(&with("whites", 100.0), [1.0; 3])[0] - 1.2).abs() < 1e-6);
        assert!((flat(&with("whites", -100.0), [1.0; 3])[0] - 0.8).abs() < 1e-6);
        assert!((flat(&with("blacks", 100.0), [0.0; 3])[0] - 0.2).abs() < 1e-6);
        assert!((flat(&with("blacks", -100.0), [0.0; 3])[0] + 0.2).abs() < 1e-6);
        // The midtones are left alone.
        for name in ["whites", "blacks"] {
            for value in [-100.0, 100.0] {
                assert_eq!(flat(&with(name, value), [0.5; 3])[0], 0.5, "{name}");
            }
        }
        // Beyond white, Whites below 0 brings what is there down, still in order.
        assert!(flat(&with("whites", -100.0), [1.5; 3])[0] < 1.5);
        for (name, value) in [
            ("whites", 100.0),
            ("whites", -100.0),
            ("blacks", 100.0),
            ("blacks", -100.0),
        ] {
            let mut last = f32::MIN;
            for step in -40..=240 {
                let v = step as f32 / 200.0;
                let out = flat(&with(name, value), [v; 3])[0];
                assert!(out > last - 1e-6, "{name} {value} at {v}");
                last = out;
            }
            let mut last = f32::MIN;
            for setting in [-100.0, -50.0, 0.0, 50.0, 100.0] {
                let probe = if name == "whites" { 0.9 } else { 0.1 };
                let out = flat(&with(name, setting), [probe; 3])[0];
                assert!(out > last, "{name} {setting}");
                last = out;
            }
        }
    }

    #[test]
    fn clarity_and_texture_change_the_detail_about_a_pixel_and_nothing_on_a_flat_picture() {
        for name in ["clarity", "texture"] {
            for value in [-100.0, 100.0] {
                for x in COLOURS {
                    let out = flat(&with(name, value), x);
                    for i in 0..3 {
                        assert!((out[i] - x[i]).abs() < 1e-6, "{name} {value} {x:?}");
                    }
                }
            }
        }
        // A pixel a little brighter than the region about it, in the midtones.
        let pixel = [0.55, 0.55, 0.55];
        let region = [0.5 - 0.5, 0.0004, 0.0];
        let around = [[0.55, 0.0, 0.0], region, region, region, region];
        let mut last = f32::MIN;
        for c in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            let out = about(&with("clarity", c), pixel, around)[0];
            assert!(out > last, "clarity {c}: {out}");
            last = out;
        }
        assert!(about(&with("clarity", -100.0), pixel, around)[0] < 0.55);
        // Texture: the fine neighbourhood above the wide one.
        let fine = [0.56 - 0.5, 0.0, 0.0];
        let wide = [0.5 - 0.5, 0.0, 0.0];
        let around = [[0.55, 0.0, 0.0], region, region, fine, wide];
        let mut last = f32::MIN;
        for t in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            let out = about(&with("texture", t), pixel, around)[0];
            assert!(out > last, "texture {t}: {out}");
            last = out;
        }
        // At −100 the band is taken away whole.
        let smooth = about(&with("texture", -100.0), pixel, around)[0];
        assert!((smooth - (0.55 - 0.06)).abs() < 1e-5, "{smooth}");
    }

    #[test]
    fn dehaze_takes_haze_away_above_0_and_lays_a_veil_below() {
        let hazy = [0.7, 0.72, 0.75];
        let mut last = f32::MAX;
        for d in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            let out = flat(&with("dehaze", d), hazy);
            assert!(out[0] < last, "dehaze {d}: {out:?}");
            last = out[0];
        }
        // A veil goes towards the air, white.
        let veiled = flat(&with("dehaze", -100.0), [0.2, 0.3, 0.4]);
        assert!((veiled[0] - 0.6).abs() < 1e-6, "{veiled:?}");
        // Taking the haze away leaves black black, and never makes a dark pixel beside haze
        // negative: its own least channel holds the haze down.
        assert_eq!(flat(&with("dehaze", 100.0), [0.0; 3]), [0.0; 3]);
        let dark = [0.02, 0.05, 0.03];
        let beside_sky = [[0.9, 0.0, 0.0], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]];
        let out = about(&with("dehaze", 100.0), dark, beside_sky);
        assert!(out.iter().all(|v| *v >= 0.0), "{out:?}");
        // It makes the haze more saturated and of more contrast.
        let out = flat(&with("dehaze", 100.0), hazy);
        assert!(out[2] - out[0] > hazy[2] - hazy[0]);
    }

    #[test]
    fn vibrance_and_saturation_are_color_boost_and_saturation_of_the_primaries() {
        let dull = [0.5, 0.45, 0.4];
        let vivid = [0.9, 0.1, 0.05];
        let spread = |x: Rgb| x[0] - x[2];
        let gain = |name: &str, x: Rgb| spread(flat(&with(name, 100.0), x)) / spread(x);
        // Vibrance raises the dull more than the vivid; Saturation both alike.
        assert!(gain("vibrance", dull) > gain("vibrance", vivid));
        assert!((gain("saturation", dull) - gain("saturation", vivid)).abs() < 1e-4);
        assert!((gain("saturation", dull) - 2.0).abs() < 1e-4);
        let grey = flat(&with("saturation", -100.0), vivid);
        assert!((grey[0] - grey[2]).abs() < 1e-6 && (grey[0] - y(vivid)).abs() < 1e-6);
        for name in ["vibrance", "saturation"] {
            let mut last = f32::MIN;
            for value in [-100.0, -50.0, 0.0, 50.0, 100.0] {
                let out = spread(flat(&with(name, value), dull));
                assert!(out > last, "{name} {value}");
                last = out;
            }
            // A grey stays grey.
            let grey = flat(&with(name, 100.0), [0.4; 3]);
            assert!(
                grey.iter().all(|v| (v - 0.4).abs() < 1e-6),
                "{name}: {grey:?}"
            );
        }
    }

    #[test]
    fn each_neighbourhood_is_read_only_where_its_slider_is_moved() {
        let none = Basic::default();
        assert!(!reads_haze(&none) && !reads_tone(&none));
        assert!(!reads_clarity(&none) && !reads_texture(&none));
        assert!(reads_haze(&with("dehaze", 10.0)));
        assert!(!reads_haze(&with("dehaze", -10.0)), "a veil reads none");
        assert!(reads_tone(&with("shadows", -1.0)));
        assert!(reads_tone(&with("highlights", 1.0)));
        assert!(reads_clarity(&with("clarity", 1.0)));
        assert!(reads_texture(&with("texture", -1.0)));
        for (filter, sigma) in [
            (haze_filter(), DEHAZE_SIGMA),
            (tone_filter(), TONE_SIGMA),
            (clarity_filter(), CLARITY_SIGMA),
            (fine_filter(), TEXTURE_FINE),
            (texture_filter(), TEXTURE_SIGMA),
        ] {
            #[allow(clippy::cast_possible_truncation, reason = "a constant")]
            let sigma = sigma as f32;
            assert_eq!(filter, Filter::Gaussian { sigma: [sigma; 2] });
        }
    }
}
