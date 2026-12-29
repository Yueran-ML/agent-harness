//! Grades carried as ASC CDL: the Primaries of a corrector made into slope, offset, power and
//! saturation, and the files and comments that carry them (`.cdl`, `.ccc`, `.cc`, and the
//! `*ASC_SOP` and `*ASC_SAT` comments of an EDL).
//!
//! # The CDL
//!
//! A CDL (version 1.2) is, on each of R, G and B, `out = clamp(in × slope + offset) ^ power`,
//! and then a saturation about the luma of BT.709, `luma + saturation × (out − luma)`, held
//! within 0 and 1 again ([`Cdl::apply`]). `DaVinci Resolve` writes one of the Primaries of the
//! first node of each clip, and asks that its Lum Mix be 0 (Reference Manual 20, p. 4095); it
//! reads one as `Out = (In × Slope + Offset) ^ Power` (pp. 3402–3404).
//!
//! # The Primaries of the engine
//!
//! What the engine makes of the Primaries palette is in `crates/compose/src/grade`: the
//! reference on the processor in `maths.rs` (`shadows`, line 289, and `after_detail`, lines
//! 337–378, with `lgg`, line 135), which the shader `corrector.wgsl` is held to line for line
//! (`grade_shadows`, line 226, and `grade_after_detail`, lines 267–310), and the units that
//! the settings of the model are turned into in `layout.rs` (`corrector`, lines 353–384, with
//! `gamma_exponent`, line 288, and `balance`, line 295). It is written again here in doubles
//! ([`primaries`]), since this crate is beneath the compositor and is to stay so. On a pixel,
//! in this order:
//!
//! 1. Shadows and Highlights, tone curves of its luma;
//! 2. Midtone Detail, which reads the pixels about it and so is no function of a colour;
//! 3. Color Boost, a saturation that is more where the colour has less;
//! 4. Temp and Tint, a gain `b` of each channel;
//! 5. Lift, Gamma and Gain: `o = gain · (x + lift (1 − x)) ^ e` on each channel, with
//!    `e = 2 ^ (−2 gamma)`, and then `o + m (lgg_Y(Y(x)) − Y(o))`, where `m` is Lum Mix over
//!    100, `Y` the luma and `lgg_Y` the same formula with the Y settings of the wheels;
//! 6. Contrast about Pivot, an S-curve, or the line `x + (x − p)(k − 1)` where the project has
//!    "Use S-curve for contrast" off;
//! 7. Offset, which adds `(offset − 25) / 100` to each channel;
//! 8. Hue, a turn about the grey axis;
//! 9. Saturation, `Y + k (x − Y)` with `k` the setting over 50, about the luma of the working
//!    space.
//!
//! # When the CDL is exact
//!
//! Steps 4, 5, 6 where it is a line, and 7 are, on a channel, a line, a power, and a line
//! again: `a · (s x + o) ^ e + c`, with `s = (1 − lift) b`, `o = lift`, `a = gain · k` and
//! `c = (offset − 25) / 100 − p (k − 1)`. That is a slope, an offset and a power where the
//! power is 1 (slope `a s`, offset `a o + c`), and where nothing is added after the power
//! (slope `a^(1/e) s`, offset `a^(1/e) o`, power `e`). So the Primaries are a CDL exactly
//! ([`Fit::Exact`]) when all of these hold ([`Inexact`] names the one that does not):
//!
//! - Shadows, Highlights and Color Boost are 0, and Hue is 50;
//! - Contrast is 1, or it is a line (the S-curve off);
//! - on each channel, Gamma is 0, or nothing is added after it: Offset is 25 and Contrast
//!   adds nothing (it is 1, or its Pivot is 0);
//! - Lum Mix is 0; or the wheels are moved by their master rings alone, Y, R, G and B alike,
//!   with Gamma at 0, for then `lgg_Y(Y(x))` is `Y(o)` whatever Lum Mix is; or the wheels are
//!   not moved at all;
//! - Saturation is 50, or the luma of the working space is that of BT.709, which a CDL
//!   saturates about.
//!
//! Temp and Tint are carried exactly, in the slope. Midtone Detail is not looked at here, nor
//! is anything of the node but its Primaries: [`from_grade`] tells them ([`Beyond`]).
//!
//! The engine holds nothing within 0 and 1, and a CDL does, twice. Exact is therefore said of
//! the engine's result held within 0 and 1: it is the CDL's wherever what slope, offset and
//! power make lies within 0 and 1, and everywhere where Saturation is 50.
//!
//! # When it is not
//!
//! Slope, offset, power and saturation are fitted by least squares
//! ([`fit`]: Levenberg–Marquardt from the nearest exact conversion) to what the engine makes,
//! held within 0 and 1, of a lattice of 9 × 9 × 9 colours, and the largest difference that is
//! left on any channel of any of them is told with it ([`Fit::Fitted`]).

use std::fmt::Write as _;

use clavilux_model::grade::{Grade, NodeKind, Param, Primaries};

use crate::xml;

/// The weights of R, G and B in the luma of BT.709, which a CDL saturates about.
pub const REC709_LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// How many values of each of R, G and B the colours that a fit is made over have, from 0 to
/// 1: 729 colours.
pub const LATTICE: usize = 9;

/// How near two weights of luma, or the sum of three and 1, are to be taken for the same: the
/// engine keeps them as floats.
const NEAR: f64 = 1e-6;

/// An ASC CDL: slope, offset and power of R, G and B, and saturation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cdl {
    /// What each channel is multiplied by: 0 or more.
    pub slope: [f64; 3],
    /// What is added to each channel then.
    pub offset: [f64; 3],
    /// The power that each channel is raised to then: above 0.
    pub power: [f64; 3],
    /// How much of its difference from its luma each channel keeps: 0 or more, 1 as it is.
    pub saturation: f64,
}

impl Default for Cdl {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Cdl {
    /// The CDL that changes nothing.
    pub const IDENTITY: Cdl = Cdl {
        slope: [1.0; 3],
        offset: [0.0; 3],
        power: [1.0; 3],
        saturation: 1.0,
    };

    /// What it makes of a colour, as version 1.2 has it: slope, offset and power of each
    /// channel, held within 0 and 1 before the power, and the saturation about the luma of
    /// BT.709, held within 0 and 1 again.
    #[must_use]
    pub fn apply(&self, rgb: [f64; 3]) -> [f64; 3] {
        let sop: [f64; 3] = std::array::from_fn(|i| {
            (rgb[i] * self.slope[i] + self.offset[i])
                .clamp(0.0, 1.0)
                .powf(self.power[i])
        });
        let luma = luma(REC709_LUMA, sop);
        sop.map(|v| (v + (self.saturation - 1.0) * (v - luma)).clamp(0.0, 1.0))
    }

    /// Whether what slope, offset and power make of a colour lies within 0 and 1 on every
    /// channel, so that nothing of it is held back before the saturation.
    #[must_use]
    pub fn within(&self, rgb: [f64; 3]) -> bool {
        (0..3).all(|i| (0.0..=1.0).contains(&(rgb[i] * self.slope[i] + self.offset[i])))
    }
}

/// The working space that a grade is made in, as far as the Primaries read it: the options
/// of the engine's grades (`GradeOptions` of the compositor).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Working {
    /// The weights of R, G and B in luma.
    pub luma: [f64; 3],
    /// Whether Contrast is an S-curve: the project's "Use S-curve for contrast".
    pub s_curve_contrast: bool,
}

impl Default for Working {
    /// BT.709, with the S-curve: what a project is at first.
    fn default() -> Self {
        Self {
            luma: REC709_LUMA,
            s_curve_contrast: true,
        }
    }
}

/// Why the Primaries are not a CDL exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Inexact {
    /// Shadows or Highlights is not 0.
    ShadowsHighlights,
    /// Color Boost is not 0.
    ColorBoost,
    /// Lum Mix is not 0, and the wheels are moved otherwise than by their master rings with
    /// Gamma at 0.
    LumMix,
    /// Contrast is not 1, and it is an S-curve.
    Contrast,
    /// Something is added after a Gamma that is not 0: Offset is not 25, or Contrast is a
    /// line about a Pivot that is not 0.
    AfterGamma,
    /// Hue is not 50.
    Hue,
    /// Saturation is not 50, and the luma of the working space is not that of BT.709.
    Luma,
}

impl Inexact {
    /// Its name as a program is told it: lowercase, with underscores.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ShadowsHighlights => "shadows_highlights",
            Self::ColorBoost => "color_boost",
            Self::LumMix => "lum_mix",
            Self::Contrast => "contrast",
            Self::AfterGamma => "after_gamma",
            Self::Hue => "hue",
            Self::Luma => "luma",
        }
    }

    /// What it is, for a reader.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::ShadowsHighlights => "Shadows or Highlights is not 0",
            Self::ColorBoost => "Color Boost is not 0",
            Self::LumMix => {
                "Lum Mix is not 0 while the wheels are moved otherwise than by their master \
                 rings with Gamma at 0"
            }
            Self::Contrast => "Contrast is not 1 and is an S-curve",
            Self::AfterGamma => "Offset or Contrast adds to a channel whose Gamma is not 0",
            Self::Hue => "Hue is not 50",
            Self::Luma => {
                "Saturation is not 50 and the luma of the working space is not that of BT.709"
            }
        }
    }
}

/// How well a CDL says what the Primaries do.
#[derive(Clone, Debug, PartialEq)]
pub enum Fit {
    /// Exactly (see the module).
    Exact,
    /// As nearly as slope, offset, power and saturation can, by least squares.
    Fitted {
        /// The largest difference that is left between the CDL and the engine, on any channel
        /// of any colour of the lattice, each held within 0 and 1 (white is 1).
        max_error: f64,
        /// The root of the mean of the squares of those differences.
        rms_error: f64,
        /// Why it is not exact.
        because: Vec<Inexact>,
    },
}

/// The Primaries of a corrector as a CDL, and how well it says them.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    /// The CDL.
    pub cdl: Cdl,
    /// How well it says the Primaries.
    pub fit: Fit,
}

/// The settings of the Primaries at one frame, in the units of the maths (`layout.rs`).
struct Settings {
    /// Lift of R, G, B and Y.
    lift: [f64; 4],
    /// The exponents of Gamma of R, G, B and Y.
    exponent: [f64; 4],
    /// Gain of R, G, B and Y.
    gain: [f64; 4],
    /// Lum Mix, from 0 to 1.
    mix: f64,
    /// What Offset adds to R, G and B.
    offset: [f64; 3],
    /// Contrast.
    contrast: f64,
    /// Pivot.
    pivot: f64,
    /// Saturation, as a factor.
    saturation: f64,
    /// The turn of Hue, in radians.
    turn: f64,
    /// Color Boost, from -1 to 1.
    boost: f64,
    /// The gains of R, G and B of Temp and Tint.
    balance: [f64; 3],
    /// What Shadows adds at black, and Highlights at white.
    zones: [f64; 2],
}

/// How far Gamma bends: the exponent of a Gamma of `g` is `2^(-GAMMA_POWER · g)`
/// (`layout::GAMMA_POWER`).
const GAMMA_POWER: f64 = 2.0;
/// The change of Shadows or Highlights at 100 (`layout::ZONE_REACH`).
const ZONE_REACH: f64 = 0.25;
/// The stops of gain of R, G and B for Temp at 4000 (`layout::TEMPERATURE_STOPS`).
const TEMPERATURE_STOPS: [f64; 3] = [0.5, 0.0, -0.5];
/// The stops of gain of R, G and B for Tint at 100 (`layout::TINT_STOPS`).
const TINT_STOPS: [f64; 3] = [0.25, -0.5, 0.25];

fn luma(weights: [f64; 3], x: [f64; 3]) -> f64 {
    weights[0] * x[0] + weights[1] * x[1] + weights[2] * x[2]
}

/// `x` to the power `e`, of the sign of `x` (`maths::spow`).
#[allow(clippy::float_cmp, reason = "as the maths of the engine compares them")]
fn spow(x: f64, e: f64) -> f64 {
    if e == 1.0 || x == 0.0 {
        return x;
    }
    x.signum() * x.abs().powf(e)
}

/// The smooth step of WGSL.
fn smoothstep(low: f64, high: f64, x: f64) -> f64 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Lift, Gamma (as an exponent) and Gain of one value (`maths::lgg`).
fn lgg(x: f64, lift: f64, e: f64, gain: f64) -> f64 {
    gain * spow(x + lift * (1.0 - x), e)
}

impl Settings {
    /// The settings of `primaries` at `frame`, as `layout::corrector` turns them into the
    /// units of the maths.
    fn of(primaries: &Primaries, frame: f64, working: &Working) -> Self {
        let p = primaries;
        let at = |param: &Param| param.value_at(frame);
        let wheel = |wheel: &clavilux_model::grade::Wheel| {
            [at(&wheel.r), at(&wheel.g), at(&wheel.b), at(&wheel.y)]
        };
        let (u, v) = (at(&p.temperature) / 4000.0, at(&p.tint) / 100.0);
        let gains: [f64; 3] =
            std::array::from_fn(|i| (TEMPERATURE_STOPS[i] * u + TINT_STOPS[i] * v).exp2());
        // Divided by what they make of the luma of a grey, so that a grey keeps its luma.
        let grey = 1.0
            + (0..3)
                .map(|i| working.luma[i] * (gains[i] - 1.0))
                .sum::<f64>();
        Self {
            lift: wheel(&p.lift),
            exponent: wheel(&p.gamma).map(|gamma| (-GAMMA_POWER * gamma).exp2()),
            gain: wheel(&p.gain),
            mix: at(&p.lum_mix) / 100.0,
            offset: [&p.offset.r, &p.offset.g, &p.offset.b].map(|o| (at(o) - 25.0) / 100.0),
            contrast: at(&p.contrast),
            pivot: at(&p.pivot),
            saturation: at(&p.saturation) / 50.0,
            turn: (at(&p.hue) - 50.0) / 50.0 * std::f64::consts::PI,
            boost: at(&p.color_boost) / 100.0,
            balance: gains.map(|gain| gain / grey),
            zones: [
                at(&p.shadows) / 100.0 * ZONE_REACH,
                at(&p.highlights) / 100.0 * ZONE_REACH,
            ],
        }
    }

    /// Whether Lift, Gamma and Gain are all as they are at first: the step is then left out.
    #[allow(
        clippy::float_cmp,
        reason = "settings are compared with their neutral values"
    )]
    fn wheels_at_rest(&self) -> bool {
        self.lift == [0.0; 4] && self.exponent == [1.0; 4] && self.gain == [1.0; 4]
    }

    /// What the engine makes of a colour: `maths::shadows` and `maths::after_detail`, a step
    /// at its neutral setting left out as there, without the curves and the Log wheels, which
    /// are not of the Primaries.
    #[allow(
        clippy::float_cmp,
        clippy::many_single_char_names,
        reason = "settings are compared with their neutral values, under the short names of \
                  the formulas"
    )]
    fn apply(&self, working: &Working, rgb: [f64; 3]) -> [f64; 3] {
        let weights = working.luma;
        let mut x = rgb;
        if self.zones != [0.0; 2] {
            let y = luma(weights, x);
            let change = self.zones[0] * (1.0 - smoothstep(0.0, 0.5, y))
                + self.zones[1] * smoothstep(0.5, 1.0, y);
            x = x.map(|v| v + change);
        }
        if self.boost != 0.0 {
            let most = x[0].max(x[1].max(x[2]));
            let least = x[0].min(x[1].min(x[2]));
            let saturation = if most <= 0.0 {
                0.0
            } else {
                ((most - least) / most).clamp(0.0, 1.0)
            };
            let y = luma(weights, x);
            x = x.map(|v| v + (v - y) * (self.boost * (1.0 - saturation)));
        }
        if self.balance != [1.0; 3] {
            x = std::array::from_fn(|i| x[i] * self.balance[i]);
        }
        if !self.wheels_at_rest() {
            let o: [f64; 3] =
                std::array::from_fn(|i| lgg(x[i], self.lift[i], self.exponent[i], self.gain[i]));
            let y = lgg(
                luma(weights, x),
                self.lift[3],
                self.exponent[3],
                self.gain[3],
            );
            let change = self.mix * (y - luma(weights, o));
            x = o.map(|v| v + change);
        }
        if self.contrast != 1.0 {
            x = x.map(|v| self.contrasted(working, v));
        }
        if self.offset != [0.0; 3] {
            x = std::array::from_fn(|i| x[i] + self.offset[i]);
        }
        if self.turn != 0.0 {
            // Rodrigues' formula about the grey axis (`maths::rotate`).
            let half = (self.turn / 2.0).sin();
            let (cm1, s) = (-2.0 * half * half, self.turn.sin());
            let mean = (x[0] + x[1] + x[2]) / 3.0;
            let across = [x[2] - x[1], x[0] - x[2], x[1] - x[0]].map(|v| v / 3.0_f64.sqrt());
            x = std::array::from_fn(|i| x[i] + (x[i] - mean) * cm1 + across[i] * s);
        }
        if self.saturation != 1.0 {
            let y = luma(weights, x);
            x = x.map(|v| v + (v - y) * (self.saturation - 1.0));
        }
        x
    }

    /// Contrast about Pivot of one value (`maths::contrast` and `maths::s_contrast`).
    fn contrasted(&self, working: &Working, x: f64) -> f64 {
        let (k, pivot) = (self.contrast, self.pivot);
        if !working.s_curve_contrast {
            return x + (x - pivot) * (k - 1.0);
        }
        if x <= 0.0 || x >= 1.0 {
            return x;
        }
        if x < pivot {
            return pivot * (x / pivot).powf(k);
        }
        1.0 - (1.0 - pivot) * ((1.0 - x) / (1.0 - pivot)).powf(k)
    }

    /// The CDL of the settings, and why it is not exact, if it is not (see the module): then
    /// it is the CDL of the settings that a CDL can say, which a fit begins from.
    #[allow(
        clippy::float_cmp,
        clippy::many_single_char_names,
        clippy::needless_range_loop,
        reason = "settings are compared with their neutral values, channel by channel, under \
                  the short names of the formulas"
    )]
    fn convert(&self, working: &Working) -> (Cdl, Vec<Inexact>) {
        let mut because = vec![];
        if self.zones != [0.0; 2] {
            because.push(Inexact::ShadowsHighlights);
        }
        if self.boost != 0.0 {
            because.push(Inexact::ColorBoost);
        }
        let whole = (working.luma.iter().sum::<f64>() - 1.0).abs() < NEAR;
        let (y_lift, y_gain) = (self.lift[3], self.gain[3]);
        let master = whole
            && self.exponent == [1.0; 4]
            && self.lift.iter().all(|lift| *lift == y_lift)
            && self.gain.iter().all(|gain| *gain == y_gain);
        if self.mix != 0.0 && !self.wheels_at_rest() && !master {
            because.push(Inexact::LumMix);
        }
        // Contrast as a line multiplies by `k` and adds `-p (k - 1)`; as an S-curve it is no
        // line, and is left out of what the CDL says.
        let line = if working.s_curve_contrast {
            1.0
        } else {
            self.contrast
        };
        if working.s_curve_contrast && self.contrast != 1.0 {
            because.push(Inexact::Contrast);
        }
        let mut cdl = Cdl::IDENTITY;
        let mut after_gamma = false;
        for i in 0..3 {
            // On the channel: a (s x + o)^e + c.
            let (s, o) = ((1.0 - self.lift[i]) * self.balance[i], self.lift[i]);
            let a = self.gain[i] * line;
            let c = self.offset[i] - self.pivot * (line - 1.0);
            let e = self.exponent[i];
            if e == 1.0 {
                cdl.slope[i] = a * s;
                cdl.offset[i] = a * o + c;
            } else {
                let root = a.powf(1.0 / e);
                cdl.slope[i] = root * s;
                cdl.offset[i] = root * o + c;
                cdl.power[i] = e;
                after_gamma |= c != 0.0;
            }
        }
        if after_gamma {
            because.push(Inexact::AfterGamma);
        }
        if self.turn != 0.0 {
            because.push(Inexact::Hue);
        }
        let bt709 = (0..3).all(|i| (working.luma[i] - REC709_LUMA[i]).abs() < NEAR);
        if self.saturation != 1.0 && !bt709 {
            because.push(Inexact::Luma);
        }
        cdl.saturation = self.saturation;
        (cdl, because)
    }
}

/// What the engine makes of a colour with the Primaries `primaries` at `frame`, in the working
/// space `working`: every step of the palette but Midtone Detail, which is no function of a
/// colour (see the module for where the engine has it).
#[must_use]
pub fn primaries(primaries: &Primaries, frame: f64, working: &Working, rgb: [f64; 3]) -> [f64; 3] {
    Settings::of(primaries, frame, working).apply(working, rgb)
}

/// Why the Primaries made of a CDL ([`to_primaries`]) are not that CDL exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unsaid {
    /// A channel has a power other than 1 with a slope and an offset that do not add up to
    /// more than nothing: the Primaries add an offset after their Gamma, not before it.
    OffsetAfterPower,
    /// A setting would lie beyond what the Primaries take, and is held at the nearest that
    /// they do: a Gain above 16, a power below a quarter or above 4, a saturation above 2.
    Range,
}

impl Unsaid {
    /// Its name as a program is told it: lowercase, with underscores.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::OffsetAfterPower => "offset_after_power",
            Self::Range => "range",
        }
    }

    /// What it is, for a reader.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::OffsetAfterPower => {
                "a channel has a power other than 1 and a slope and an offset that add up to \
                 nothing or less: its offset is added after its Gamma"
            }
            Self::Range => "a setting lies beyond what the Primaries take, and is held there",
        }
    }
}

/// Primaries made of a CDL, and why they are not it exactly, if they are not.
#[derive(Clone, Debug, PartialEq)]
pub struct FromCdl {
    /// The Primaries.
    pub primaries: Primaries,
    /// Why they are not the CDL exactly: nothing, where they are.
    pub because: Vec<Unsaid>,
}

/// The Primaries that do what `cdl` does: the inverse of [`from_primaries`], so that the two
/// in turn give the CDL back wherever it is said exactly.
///
/// Lum Mix is 0, as `DaVinci` asks of a grade that is a CDL, and Saturation is the CDL's, 50
/// for 1. On each channel, where the power is 1, the slope is the Gain and the offset the
/// Offset (25 and a hundred times it). Where it is not, `(s x + o) ^ p` is
/// `(s + o) ^ p · (x + l (1 − x)) ^ p` with `l = o / (s + o)`: a Gain of `(s + o) ^ p`, a Lift
/// of `l` and the Gamma whose exponent is `p`, which needs `s + o` above 0. The saturation of
/// a CDL is about the luma of BT.709: it is that of the engine where the project works there.
#[must_use]
pub fn to_primaries(cdl: &Cdl) -> FromCdl {
    use clavilux_model::grade::bounds;
    let mut because = vec![];
    // A setting held within what it may be.
    let mut held = |value: f64, low: f64, high: f64| {
        let within = if value.is_finite() {
            value.clamp(low, high)
        } else {
            high
        };
        if !value.is_finite() || (within - value).abs() > NEAR {
            because.push(Unsaid::Range);
        }
        Param::Fixed(within)
    };
    // Lift, Gamma, Gain and Offset of each channel.
    let mut wheels = [[0.0, 0.0, 1.0, bounds::OFFSET.default]; 3];
    let mut after = false;
    for (channel, wheel) in wheels.iter_mut().enumerate() {
        let (slope, offset, power) = (cdl.slope[channel], cdl.offset[channel], cdl.power[channel]);
        // The Gamma whose exponent is the power: beyond every Gamma, for a power of nothing.
        let gamma = if power > 0.0 {
            -power.log2() / GAMMA_POWER
        } else {
            f64::INFINITY
        };
        *wheel = if (power - 1.0).abs() < NEAR {
            [0.0, 0.0, slope, bounds::OFFSET.default + 100.0 * offset]
        } else if slope + offset > 0.0 {
            let whole = slope + offset;
            [
                offset / whole,
                gamma,
                whole.powf(power),
                bounds::OFFSET.default,
            ]
        } else {
            after = true;
            [
                0.0,
                gamma,
                slope.max(0.0).powf(power.max(0.0)),
                bounds::OFFSET.default + 100.0 * offset,
            ]
        };
    }
    let mut primaries = Primaries {
        lum_mix: Param::Fixed(0.0),
        ..Primaries::default()
    };
    let [red, green, blue] = wheels;
    let lift = bounds::LIFT;
    primaries.lift.r = held(red[0], lift.low, lift.high);
    primaries.lift.g = held(green[0], lift.low, lift.high);
    primaries.lift.b = held(blue[0], lift.low, lift.high);
    let gamma = bounds::GAMMA;
    primaries.gamma.r = held(red[1], gamma.low, gamma.high);
    primaries.gamma.g = held(green[1], gamma.low, gamma.high);
    primaries.gamma.b = held(blue[1], gamma.low, gamma.high);
    let gain = bounds::GAIN;
    primaries.gain.r = held(red[2], gain.low, gain.high);
    primaries.gain.g = held(green[2], gain.low, gain.high);
    primaries.gain.b = held(blue[2], gain.low, gain.high);
    let offset = bounds::OFFSET;
    primaries.offset.r = held(red[3], offset.low, offset.high);
    primaries.offset.g = held(green[3], offset.low, offset.high);
    primaries.offset.b = held(blue[3], offset.low, offset.high);
    let saturation = bounds::SATURATION;
    primaries.saturation = held(
        cdl.saturation * saturation.default,
        saturation.low,
        saturation.high,
    );
    if after {
        because.push(Unsaid::OffsetAfterPower);
    }
    because.dedup();
    FromCdl { primaries, because }
}

/// The Primaries `primaries` at `frame` as a CDL: exactly where they are one, and fitted
/// where they are not (see the module). The settings that have keys are taken as they are at
/// `frame`, a frame of their keys: `DaVinci` writes those of the first frame of a clip.
#[must_use]
pub fn from_primaries(primaries: &Primaries, frame: f64, working: &Working) -> Conversion {
    let settings = Settings::of(primaries, frame, working);
    let (cdl, because) = settings.convert(working);
    if because.is_empty() {
        return Conversion {
            cdl,
            fit: Fit::Exact,
        };
    }
    let fitted = fit(|rgb| settings.apply(working, rgb), cdl);
    Conversion {
        cdl: fitted.cdl,
        fit: Fit::Fitted {
            max_error: fitted.max_error,
            rms_error: fitted.rms_error,
            because,
        },
    }
}

// ---------------------------------------------------------------------------------------------
// The fit
// ---------------------------------------------------------------------------------------------

/// A CDL fitted to a function of colour, and what is left between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitted {
    /// The CDL.
    pub cdl: Cdl,
    /// The largest difference between the CDL and the function, on any channel of any colour
    /// of the lattice, each held within 0 and 1.
    pub max_error: f64,
    /// The root of the mean of the squares of those differences.
    pub rms_error: f64,
}

/// The colours that a fit is made over: [`LATTICE`] values of each of R, G and B, from 0 to 1.
fn lattice() -> Vec<[f64; 3]> {
    #[allow(clippy::cast_precision_loss, reason = "a place among nine")]
    let value = |index: usize| index as f64 / (LATTICE - 1) as f64;
    let mut colours = Vec::with_capacity(LATTICE * LATTICE * LATTICE);
    for r in 0..LATTICE {
        for g in 0..LATTICE {
            for b in 0..LATTICE {
                colours.push([value(r), value(g), value(b)]);
            }
        }
    }
    colours
}

/// How many numbers a CDL is: three slopes, three offsets, three powers and a saturation.
const NUMBERS: usize = 10;

/// The least and the most that a fit lets a power be.
const POWERS: (f64, f64) = (0.05, 20.0);

fn numbers_of(cdl: &Cdl) -> [f64; NUMBERS] {
    let mut numbers = [0.0; NUMBERS];
    numbers[..3].copy_from_slice(&cdl.slope);
    numbers[3..6].copy_from_slice(&cdl.offset);
    numbers[6..9].copy_from_slice(&cdl.power);
    numbers[9] = cdl.saturation;
    numbers
}

/// The CDL of ten numbers, each held to what a CDL may have: a slope and a saturation of 0 or
/// more, and a power within [`POWERS`].
fn cdl_of(numbers: &[f64; NUMBERS]) -> Cdl {
    let three = |from: usize| [numbers[from], numbers[from + 1], numbers[from + 2]];
    Cdl {
        slope: three(0).map(|slope| slope.max(0.0)),
        offset: three(3),
        power: three(6).map(|power| power.clamp(POWERS.0, POWERS.1)),
        saturation: numbers[9].max(0.0),
    }
}

/// The differences between `cdl` and the `wanted` colours, over the `colours`, channel by
/// channel.
fn residuals(cdl: &Cdl, colours: &[[f64; 3]], wanted: &[[f64; 3]]) -> Vec<f64> {
    colours
        .iter()
        .zip(wanted)
        .flat_map(|(colour, wanted)| {
            let made = cdl.apply(*colour);
            [
                made[0] - wanted[0],
                made[1] - wanted[1],
                made[2] - wanted[2],
            ]
        })
        .collect()
}

fn sum_of_squares(values: &[f64]) -> f64 {
    values.iter().map(|v| v * v).sum()
}

/// The solution of `matrix · x = right` by elimination with the largest pivot of each
/// column, or none where the matrix has no inverse.
#[allow(
    clippy::needless_range_loop,
    reason = "the rows and the columns of a matrix"
)]
fn solve(matrix: &[[f64; NUMBERS]; NUMBERS], right: &[f64; NUMBERS]) -> Option<[f64; NUMBERS]> {
    let (mut matrix, mut right) = (*matrix, *right);
    for column in 0..NUMBERS {
        let pivot = (column..NUMBERS).max_by(|a, b| {
            matrix[*a][column]
                .abs()
                .total_cmp(&matrix[*b][column].abs())
        })?;
        if matrix[pivot][column].abs() < f64::MIN_POSITIVE {
            return None;
        }
        matrix.swap(column, pivot);
        right.swap(column, pivot);
        for row in column + 1..NUMBERS {
            let factor = matrix[row][column] / matrix[column][column];
            for k in column..NUMBERS {
                matrix[row][k] -= factor * matrix[column][k];
            }
            right[row] -= factor * right[column];
        }
    }
    let mut solution = [0.0; NUMBERS];
    for row in (0..NUMBERS).rev() {
        let known: f64 = (row + 1..NUMBERS)
            .map(|k| matrix[row][k] * solution[k])
            .sum();
        solution[row] = (right[row] - known) / matrix[row][row];
    }
    solution.iter().all(|v| v.is_finite()).then_some(solution)
}

/// The CDL nearest `target`, a function of colour, by least squares over the colours of the
/// lattice, each result held within 0 and 1 as a CDL holds its own: Levenberg–Marquardt from
/// `from`, with the derivatives taken by differences. It is never further from the target
/// than `from` is, by the sum of the squares.
#[must_use]
pub fn fit(target: impl Fn([f64; 3]) -> [f64; 3], from: Cdl) -> Fitted {
    let colours = lattice();
    let wanted: Vec<[f64; 3]> = colours
        .iter()
        .map(|colour| target(*colour).map(|v| v.clamp(0.0, 1.0)))
        .collect();
    let mut numbers = numbers_of(&cdl_of(&numbers_of(&from)));
    let mut left = residuals(&cdl_of(&numbers), &colours, &wanted);
    let mut cost = sum_of_squares(&left);
    let mut damping = 1e-3;
    for _ in 0..200 {
        // The derivative of each difference by each number, by differences either way.
        let columns: Vec<Vec<f64>> = (0..NUMBERS)
            .map(|j| {
                let step = 1e-6 * numbers[j].abs().max(1.0);
                let moved = |by: f64| {
                    let mut moved = numbers;
                    moved[j] += by;
                    residuals(&cdl_of(&moved), &colours, &wanted)
                };
                let (above, below) = (moved(step), moved(-step));
                above
                    .iter()
                    .zip(&below)
                    .map(|(a, b)| (a - b) / (2.0 * step))
                    .collect()
            })
            .collect();
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let gradient: [f64; NUMBERS] = std::array::from_fn(|i| -dot(&columns[i], &left));
        let normal: [[f64; NUMBERS]; NUMBERS] =
            std::array::from_fn(|i| std::array::from_fn(|j| dot(&columns[i], &columns[j])));
        // A step is tried with more damping until it brings the two nearer, or cannot.
        let mut better = false;
        while damping < 1e12 {
            let mut damped = normal;
            for (i, row) in damped.iter_mut().enumerate() {
                row[i] += damping * normal[i][i] + 1e-12;
            }
            let tried = solve(&damped, &gradient).map(|step| {
                let mut tried = numbers;
                for (number, by) in tried.iter_mut().zip(step) {
                    *number += by;
                }
                numbers_of(&cdl_of(&tried))
            });
            if let Some(tried) = tried {
                let tried_left = residuals(&cdl_of(&tried), &colours, &wanted);
                let tried_cost = sum_of_squares(&tried_left);
                if tried_cost < cost {
                    better = cost - tried_cost > 1e-14 * (1.0 + cost);
                    (numbers, left, cost) = (tried, tried_left, tried_cost);
                    damping = (damping * 0.3).max(1e-12);
                    break;
                }
            }
            damping *= 10.0;
        }
        if !better {
            break;
        }
    }
    let cdl = cdl_of(&numbers);
    let (max_error, rms_error) = error_over(&left);
    Fitted {
        cdl,
        max_error,
        rms_error,
    }
}

/// The largest of the differences, and the root of the mean of their squares.
fn error_over(differences: &[f64]) -> (f64, f64) {
    let most = differences
        .iter()
        .fold(0.0_f64, |most, v| most.max(v.abs()));
    #[allow(clippy::cast_precision_loss, reason = "a count of a few thousand")]
    let mean = sum_of_squares(differences) / differences.len().max(1) as f64;
    (most, mean.sqrt())
}

/// How far `cdl` is from `target`, a function of colour, over the colours of the lattice,
/// each held within 0 and 1: the largest difference on any channel, and the root of the mean
/// of the squares of them all.
#[must_use]
pub fn error(cdl: &Cdl, target: impl Fn([f64; 3]) -> [f64; 3]) -> (f64, f64) {
    let colours = lattice();
    let wanted: Vec<[f64; 3]> = colours
        .iter()
        .map(|colour| target(*colour).map(|v| v.clamp(0.0, 1.0)))
        .collect();
    error_over(&residuals(cdl, &colours, &wanted))
}

// ---------------------------------------------------------------------------------------------
// A grade
// ---------------------------------------------------------------------------------------------

/// What a grade has that its CDL does not say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Beyond {
    /// It has other nodes than its first corrector: so many.
    Nodes(usize),
    /// A setting of the Primaries has keys: the CDL is of one frame.
    Keys,
    /// Midtone Detail, which reads the pixels about each.
    MidtoneDetail,
    /// The custom curves.
    Curves,
    /// The Log wheels.
    LogWheels,
    /// The LUT of the node.
    Lut,
    /// The HSL curves.
    HslCurves,
    /// Soft Clip.
    SoftClip,
    /// The Blur palette.
    Blur,
    /// The Key palette.
    Key,
    /// The adjustment of Shot Match.
    ShotMatch,
    /// The qualifier, which the CDL is written without, for the whole picture.
    Qualifier,
    /// The windows, which the CDL is written without, for the whole picture.
    Windows,
}

/// The grade of a clip as a CDL, how well the CDL says the Primaries that it is made of, and
/// what the grade has beyond it.
#[derive(Clone, Debug, PartialEq)]
pub struct Graded {
    /// The CDL.
    pub cdl: Cdl,
    /// How well it says the Primaries of the first corrector.
    pub fit: Fit,
    /// What the grade has that the CDL does not say.
    pub beyond: Vec<Beyond>,
}

/// The grade `grade` as a CDL, as `DaVinci` writes one (p. 4095): of the Primaries of its
/// first corrector, the first of its nodes in the order that they are numbered in, at
/// `frame`, a frame of its keys; with what the grade has beyond them.
///
/// A grade whose first node is no corrector, one that has no node, and one that is not whole
/// (which the engine passes the picture through unchanged) give the CDL that changes nothing;
/// so does a first corrector that is turned off.
#[allow(
    clippy::float_cmp,
    reason = "a setting is compared with its neutral value"
)]
#[must_use]
pub fn from_grade(grade: &Grade, frame: f64, working: &Working) -> Graded {
    let nothing = |beyond: Vec<Beyond>| Graded {
        cdl: Cdl::IDENTITY,
        fit: Fit::Exact,
        beyond,
    };
    if !grade.is_complete() {
        return nothing(vec![]);
    }
    let others = |count: usize| (count > 0).then_some(Beyond::Nodes(count));
    let Some(first) = grade.nodes.first() else {
        return nothing(vec![]);
    };
    let NodeKind::Corrector(corrector) = &first.kind else {
        return nothing(others(grade.nodes.len()).into_iter().collect());
    };
    let mut beyond: Vec<Beyond> = others(grade.nodes.len() - 1).into_iter().collect();
    if !first.enabled {
        return nothing(beyond);
    }
    let p = &corrector.primaries;
    let settings = [
        &p.lift.y,
        &p.lift.r,
        &p.lift.g,
        &p.lift.b,
        &p.gamma.y,
        &p.gamma.r,
        &p.gamma.g,
        &p.gamma.b,
        &p.gain.y,
        &p.gain.r,
        &p.gain.g,
        &p.gain.b,
        &p.offset.r,
        &p.offset.g,
        &p.offset.b,
        &p.contrast,
        &p.pivot,
        &p.saturation,
        &p.hue,
        &p.lum_mix,
        &p.temperature,
        &p.tint,
        &p.color_boost,
        &p.midtone_detail,
        &p.shadows,
        &p.highlights,
    ];
    if settings.iter().any(|setting| setting.is_animated()) {
        beyond.push(Beyond::Keys);
    }
    if p.midtone_detail.is_animated() || p.midtone_detail.value_at(frame) != 0.0 {
        beyond.push(Beyond::MidtoneDetail);
    }
    let neutral = clavilux_model::Corrector::default();
    let palettes = [
        (corrector.curves != neutral.curves, Beyond::Curves),
        (corrector.log != neutral.log, Beyond::LogWheels),
        (corrector.lut.is_some(), Beyond::Lut),
        (corrector.hsl != neutral.hsl, Beyond::HslCurves),
        (corrector.soft_clip != neutral.soft_clip, Beyond::SoftClip),
        (corrector.blur != neutral.blur, Beyond::Blur),
        (corrector.key != neutral.key, Beyond::Key),
        (corrector.shot_match.is_some(), Beyond::ShotMatch),
        (corrector.qualifier.is_some(), Beyond::Qualifier),
        (!corrector.windows.is_empty(), Beyond::Windows),
    ];
    beyond.extend(
        palettes
            .iter()
            .filter(|(set, _)| *set)
            .map(|(_, what)| *what),
    );
    let Conversion { cdl, fit } = from_primaries(p, frame, working);
    Graded { cdl, fit, beyond }
}

// ---------------------------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------------------------

/// The namespace of the XML of ASC CDL 1.2.
pub const NAMESPACE: &str = "urn:ASC:CDL:v1.2";

/// Why a CDL cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CdlError {
    /// The text is not XML.
    #[error("the CDL is not XML: {0}")]
    Xml(String),
    /// It is not safe to parse the text: what there is too much of.
    #[error("the CDL is not safe to read: {0}")]
    TooMuch(String),
    /// The XML has no `ColorCorrection`.
    #[error("the CDL has no ColorCorrection")]
    NoCorrection,
    /// A list of numbers is not as many numbers as it is to be.
    #[error("the {what} of a CDL is not {count} numbers: {text:?}")]
    Numbers {
        /// What the numbers are.
        what: &'static str,
        /// How many there are to be.
        count: usize,
        /// What was written.
        text: String,
    },
    /// A number is one that a CDL may not have: a slope, a power or a saturation below 0, or
    /// one that is not finite. A power of 0, which a CDL is not to have, is read, as files
    /// of other programs have it.
    #[error("the {what} of a CDL may not be {value}")]
    Range {
        /// What the number is.
        what: &'static str,
        /// The number, as it was written.
        value: String,
    },
}

/// A CDL by the id that a file names it by: that of a clip, or of a shot.
#[derive(Clone, Debug, PartialEq)]
pub struct Correction {
    /// The id: what an EDL names it by (`*ASC_CC_XML`), and what tells it from the others of
    /// a collection.
    pub id: String,
    /// The CDL.
    pub cdl: Cdl,
}

/// A number as a CDL is written: with six decimals, as `DaVinci` writes them. What six
/// decimals say as nought is written without a sign.
fn number(value: f64) -> String {
    let written = format!("{value:.6}");
    let unsigned = written.trim_start_matches('-');
    if unsigned.bytes().all(|b| b == b'0' || b == b'.') {
        unsigned.to_owned()
    } else {
        written
    }
}

fn three(values: [f64; 3]) -> String {
    values.map(number).join(" ")
}

/// A text within XML, or within an attribute of it in double quotes.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// A `ColorCorrection` element at `indent`, with `attributes` after its name.
fn correction_xml(xml: &mut String, indent: &str, attributes: &str, correction: &Correction) {
    let Cdl {
        slope,
        offset,
        power,
        saturation,
    } = correction.cdl;
    // Writing to a `String` never fails.
    let _ = write!(
        xml,
        "{indent}<ColorCorrection{attributes} id=\"{id}\">\n\
         {indent}    <SOPNode>\n\
         {indent}        <Slope>{slope}</Slope>\n\
         {indent}        <Offset>{offset}</Offset>\n\
         {indent}        <Power>{power}</Power>\n\
         {indent}    </SOPNode>\n\
         {indent}    <SatNode>\n\
         {indent}        <Saturation>{saturation}</Saturation>\n\
         {indent}    </SatNode>\n\
         {indent}</ColorCorrection>\n",
        id = escaped(&correction.id),
        slope = three(slope),
        offset = three(offset),
        power = three(power),
        saturation = number(saturation),
    );
}

const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

/// One CDL as the text of a `.cc` file: a `ColorCorrection`.
#[must_use]
pub fn write_cc(correction: &Correction) -> String {
    let mut xml = String::from(XML_HEAD);
    let namespace = format!(" xmlns=\"{NAMESPACE}\"");
    correction_xml(&mut xml, "", &namespace, correction);
    xml
}

/// CDLs as the text of a `.ccc` file: a `ColorCorrectionCollection`, which an EDL names the
/// corrections of by their ids.
#[must_use]
pub fn write_ccc(corrections: &[Correction]) -> String {
    let mut xml = format!("{XML_HEAD}<ColorCorrectionCollection xmlns=\"{NAMESPACE}\">\n");
    for correction in corrections {
        correction_xml(&mut xml, "    ", "", correction);
    }
    xml.push_str("</ColorCorrectionCollection>\n");
    xml
}

/// CDLs as the text of a `.cdl` file: a `ColorDecisionList`, each in a `ColorDecision`.
#[must_use]
pub fn write_cdl(corrections: &[Correction]) -> String {
    let mut xml = format!("{XML_HEAD}<ColorDecisionList xmlns=\"{NAMESPACE}\">\n");
    for correction in corrections {
        xml.push_str("    <ColorDecision>\n");
        correction_xml(&mut xml, "        ", "", correction);
        xml.push_str("    </ColorDecision>\n");
    }
    xml.push_str("</ColorDecisionList>\n");
    xml
}

/// `count` numbers of `text`, with blanks between them.
fn numbers_in<const N: usize>(what: &'static str, text: &str) -> Result<[f64; N], CdlError> {
    let wrong = || CdlError::Numbers {
        what,
        count: N,
        text: text.to_owned(),
    };
    let mut numbers = [0.0_f64; N];
    let mut words = text.split_whitespace();
    for number in &mut numbers {
        let word = words.next().ok_or_else(wrong)?;
        *number = word.parse().map_err(|_| wrong())?;
        if !number.is_finite() {
            return Err(CdlError::Range {
                what,
                value: word.to_owned(),
            });
        }
    }
    if words.next().is_some() {
        return Err(wrong());
    }
    Ok(numbers)
}

/// The CDL of these numbers, if they are ones that a CDL may have.
fn checked(
    slope: [f64; 3],
    offset: [f64; 3],
    power: [f64; 3],
    saturation: f64,
) -> Result<Cdl, CdlError> {
    let refused = |what: &'static str, value: f64| CdlError::Range {
        what,
        value: value.to_string(),
    };
    if let Some(slope) = slope.iter().find(|slope| **slope < 0.0) {
        return Err(refused("slope", *slope));
    }
    if let Some(power) = power.iter().find(|power| **power < 0.0) {
        return Err(refused("power", *power));
    }
    if saturation < 0.0 {
        return Err(refused("saturation", saturation));
    }
    Ok(Cdl {
        slope,
        offset,
        power,
        saturation,
    })
}

/// Whether `node` is an element named one of `names`, in whatever namespace.
fn is_named(node: roxmltree::Node, names: &[&str]) -> bool {
    node.is_element() && names.iter().any(|name| *name == node.tag_name().name())
}

/// The first child of `of` that is an element named one of `names`.
fn child_named<'a, 'input>(
    of: roxmltree::Node<'a, 'input>,
    names: &[&str],
) -> Option<roxmltree::Node<'a, 'input>> {
    of.children().find(|child| is_named(*child, names))
}

/// The text of the child of `of` named `name`, if `of` is there and has that child: empty
/// where the child has no text.
fn text_of<'a>(of: Option<roxmltree::Node<'a, '_>>, name: &str) -> Option<&'a str> {
    of.and_then(|of| child_named(of, &[name]))
        .map(|child| child.text().unwrap_or(""))
}

/// The CDLs of the XML of a `.cdl`, a `.ccc` or a `.cc` file, in the order of the file, each
/// with its id (empty where it has none). The namespace is not looked at, so that a file of
/// an earlier version of the CDL is read too. A correction with no `SOPNode` has the slope,
/// offset and power that change nothing, and one with no `SatNode` a saturation of 1; the
/// nodes are read under the names `ASC_SOP` and `ASC_SAT` as well.
///
/// # Errors
/// The text is not safe to parse ([`clavilux_model::xml`]) or not XML, it has no
/// `ColorCorrection`, a list of numbers is not three numbers (one, for the saturation), or a
/// number is one that a CDL may not have.
pub fn read_xml(text: &str) -> Result<Vec<Correction>, CdlError> {
    let document = xml::parsed(text, CdlError::TooMuch, CdlError::Xml)?;
    let mut corrections = vec![];
    for element in document
        .descendants()
        .filter(|node| is_named(*node, &["ColorCorrection"]))
    {
        let sop = child_named(element, &["SOPNode", "ASC_SOP"]);
        let sat = child_named(element, &["SatNode", "ASC_SAT"]);
        let list = |what: &'static str, name: &str, otherwise: f64| match text_of(sop, name) {
            Some(text) => numbers_in::<3>(what, text),
            None => Ok([otherwise; 3]),
        };
        let saturation = match text_of(sat, "Saturation") {
            Some(text) => numbers_in::<1>("saturation", text)?[0],
            None => 1.0,
        };
        corrections.push(Correction {
            id: element.attribute("id").unwrap_or("").to_owned(),
            cdl: checked(
                list("slope", "Slope", 1.0)?,
                list("offset", "Offset", 0.0)?,
                list("power", "Power", 1.0)?,
                saturation,
            )?,
        });
    }
    if corrections.is_empty() {
        return Err(CdlError::NoCorrection);
    }
    Ok(corrections)
}

/// A CDL as the two comments that an EDL carries it in after an event, as `DaVinci` writes
/// them (p. 4095): `*ASC_SOP (s s s)(o o o)(p p p)` and `*ASC_SAT s`.
#[must_use]
pub fn edl_comments(cdl: &Cdl) -> [String; 2] {
    [
        format!(
            "*ASC_SOP ({})({})({})",
            three(cdl.slope),
            three(cdl.offset),
            three(cdl.power)
        ),
        format!("*ASC_SAT {}", number(cdl.saturation)),
    ]
}

/// The CDL that the comments of an event of an EDL carry, if any of them is `*ASC_SOP` or
/// `*ASC_SAT`: the one that is not there is as it changes nothing. The star may be followed by
/// blanks, the name by a colon, and the three lists of `*ASC_SOP` may have blanks between
/// them, as other programs write them (`* ASC_SOP: (1 1 1) (0 0 0) (1 1 1)`).
///
/// # Errors
/// An `*ASC_SOP` is not three lists of three numbers, an `*ASC_SAT` is not one number, or a
/// number is one that a CDL may not have.
pub fn from_edl_comments<'a>(
    lines: impl IntoIterator<Item = &'a str>,
) -> Result<Option<Cdl>, CdlError> {
    let (mut sop, mut saturation) = (None, None);
    for line in lines {
        let comment = line.trim().trim_start_matches('*').trim_start();
        let Some((key, rest)) = comment.split_at_checked(7) else {
            continue;
        };
        if key.eq_ignore_ascii_case("ASC_SOP") {
            let lists = rest;
            let numbers = numbers_in::<9>(
                "slope, offset and power",
                &lists.replace(['(', ')', ':'], " "),
            )?;
            let three = |from: usize| [numbers[from], numbers[from + 1], numbers[from + 2]];
            sop = Some((three(0), three(3), three(6)));
        } else if key.eq_ignore_ascii_case("ASC_SAT") {
            let value = rest.trim_start().trim_start_matches(':');
            saturation = Some(numbers_in::<1>("saturation", value)?[0]);
        }
    }
    if sop.is_none() && saturation.is_none() {
        return Ok(None);
    }
    let (slope, offset, power) = sop.unwrap_or(([1.0; 3], [0.0; 3], [1.0; 3]));
    checked(slope, offset, power, saturation.unwrap_or(1.0)).map(Some)
}

#[cfg(test)]
mod tests {
    use clavilux_model::grade::{Link, Node, OUTPUT, SOURCE};

    use super::*;

    fn fixed(value: f64) -> Param {
        Param::Fixed(value)
    }

    /// The Primaries as they are at first, changed by `change`.
    fn primaries_with(change: impl FnOnce(&mut Primaries)) -> Primaries {
        let mut primaries = Primaries::default();
        change(&mut primaries);
        primaries
    }

    /// Lum Mix at 0, as `DaVinci` asks of a grade that goes into a CDL.
    fn unmixed(change: impl FnOnce(&mut Primaries)) -> Primaries {
        primaries_with(|p| {
            p.lum_mix = fixed(0.0);
            change(p);
        })
    }

    const BT709: Working = Working {
        luma: REC709_LUMA,
        s_curve_contrast: true,
    };

    /// BT.709 with Contrast as a line: "Use S-curve for contrast" off.
    const LINEAR: Working = Working {
        luma: REC709_LUMA,
        s_curve_contrast: false,
    };

    /// The luma of BT.2020, as a project that works in it has.
    const BT2020: Working = Working {
        luma: [0.2627, 0.6780, 0.0593],
        s_curve_contrast: true,
    };

    fn engine(primaries: &Primaries, working: &Working, rgb: [f64; 3]) -> [f64; 3] {
        super::primaries(primaries, 0.0, working, rgb)
    }

    fn near(made: [f64; 3], wanted: [f64; 3], within: f64) -> bool {
        (0..3).all(|i| (made[i] - wanted[i]).abs() <= within)
    }

    /// A colour that is no grey, for the formulas.
    const COLOUR: [f64; 3] = [0.2, 0.5, 0.8];

    #[test]
    fn the_primaries_at_first_change_nothing() {
        let primaries = Primaries::default();
        for colour in lattice() {
            assert_eq!(engine(&primaries, &BT709, colour), colour);
        }
        assert_eq!(
            from_primaries(&primaries, 0.0, &BT709),
            Conversion {
                cdl: Cdl::IDENTITY,
                fit: Fit::Exact
            }
        );
    }

    /// Each step of the Primaries on one colour, against what the formulas of the engine
    /// (`maths.rs`) give of it, worked out apart from this crate.
    #[test]
    fn each_step_is_the_formula_of_the_engine() {
        let steps: [(Primaries, Working, [f64; 3]); 10] = [
            // Lift 0.1, Gamma 0.2 and Gain 1.2 of red alone: 1.2 (0.2 + 0.1 0.8)^(2^-0.4).
            (
                unmixed(|p| {
                    p.lift.r = fixed(0.1);
                    p.gamma.r = fixed(0.2);
                    p.gain.r = fixed(1.2);
                }),
                BT709,
                [0.457_304_400_800_958_7, 0.5, 0.8],
            ),
            // The same with Lum Mix at 100: the luma that red gained is taken from all three.
            (
                primaries_with(|p| {
                    p.lift.r = fixed(0.1);
                    p.gamma.r = fixed(0.2);
                    p.gain.r = fixed(1.2);
                }),
                BT709,
                [
                    0.402_601_485_190_674_85,
                    0.445_297_084_389_716_16,
                    0.745_297_084_389_716_2,
                ],
            ),
            // The Y of Gain alone: half the luma again, added to all three.
            (
                primaries_with(|p| p.gain.y = fixed(1.5)),
                BT709,
                [0.428_94, 0.728_94, 1.028_94],
            ),
            // Contrast 1.5 about the Pivot, as an S-curve and as a line.
            (
                primaries_with(|p| p.contrast = fixed(1.5)),
                BT709,
                [
                    0.135_612_700_724_162_1,
                    0.529_639_565_808_201_4,
                    0.881_007_176_538_254_1,
                ],
            ),
            (
                primaries_with(|p| p.contrast = fixed(1.5)),
                LINEAR,
                [0.0825, 0.5325, 0.9825],
            ),
            // Saturation 75: half as much again of the difference from luma.
            (
                primaries_with(|p| p.saturation = fixed(75.0)),
                BT709,
                [0.071_06, 0.521_06, 0.971_06],
            ),
            // Hue 60: a tenth of a turn.
            (
                primaries_with(|p| p.hue = fixed(60.0)),
                BT709,
                [
                    0.359_102_293_778_541_25,
                    0.296_385_215_817_949_1,
                    0.844_512_490_403_509_7,
                ],
            ),
            // Color Boost 50.
            (
                primaries_with(|p| p.color_boost = fixed(50.0)),
                BT709,
                [0.167_765, 0.505_265, 0.842_765],
            ),
            // Temp 2000: red up a quarter of a stop and blue down, a grey keeping its luma.
            (
                primaries_with(|p| p.temperature = fixed(2000.0)),
                BT709,
                [
                    0.231_197_241_119_959_93,
                    0.486_032_328_185_807_44,
                    0.653_924_547_950_179_8,
                ],
            ),
            // Shadows 40 and Highlights -20.
            (
                primaries_with(|p| {
                    p.shadows = fixed(40.0);
                    p.highlights = fixed(-20.0);
                }),
                BT709,
                [
                    0.202_009_353_510_195_22,
                    0.502_009_353_510_195_2,
                    0.802_009_353_510_195_2,
                ],
            ),
        ];
        for (index, (primaries, working, wanted)) in steps.iter().enumerate() {
            let made = engine(primaries, working, COLOUR);
            assert!(near(made, *wanted, 1e-12), "step {index}: {made:?}");
        }
        // Offset 35 adds a tenth to each channel.
        let offset = primaries_with(|p| {
            p.offset.r = fixed(35.0);
            p.offset.g = fixed(15.0);
        });
        assert!(near(
            engine(&offset, &BT709, COLOUR),
            [0.3, 0.4, 0.8],
            1e-12
        ));
    }

    /// The CDL of `primaries`, which is to be exact: it is the engine's result held within 0
    /// and 1 on every colour of the lattice that slope, offset and power keep within 0 and 1,
    /// and on every colour where its saturation is 1.
    #[allow(clippy::float_cmp, reason = "a saturation that was not set")]
    fn exact(primaries: &Primaries, working: &Working) -> Cdl {
        let Conversion { cdl, fit } = from_primaries(primaries, 0.0, working);
        assert_eq!(fit, Fit::Exact);
        let mut compared = 0;
        for colour in lattice() {
            if cdl.saturation != 1.0 && !cdl.within(colour) {
                continue;
            }
            let wanted = engine(primaries, working, colour).map(|v| v.clamp(0.0, 1.0));
            let made = cdl.apply(colour);
            assert!(
                near(made, wanted, 1e-12),
                "{colour:?}: {made:?} for {wanted:?}"
            );
            compared += 1;
        }
        assert!(compared > 100, "{compared} colours compared");
        cdl
    }

    /// The CDL of `primaries`, which is not to be exact, with the largest difference that is
    /// left: it is fitted, for the reasons `because`, no worse than the conversion that it
    /// began from.
    fn fitted(primaries: &Primaries, working: &Working, because: &[Inexact]) -> (Cdl, f64) {
        let Conversion { cdl, fit } = from_primaries(primaries, 0.0, working);
        let Fit::Fitted {
            max_error,
            rms_error,
            because: reasons,
        } = fit
        else {
            panic!("an exact conversion");
        };
        assert_eq!(reasons, because);
        let target = |colour| engine(primaries, working, colour);
        // The differences that are told are those that are there.
        let (max, rms) = error(&cdl, target);
        assert!((max - max_error).abs() < 1e-12 && (rms - rms_error).abs() < 1e-12);
        assert!(rms <= max && max > 0.0);
        let (begun, _) = Settings::of(primaries, 0.0, working).convert(working);
        let (_, begun_rms) = error(&begun, target);
        assert!(rms <= begun_rms, "{rms} after {begun_rms}");
        (cdl, max)
    }

    #[test]
    fn lift_gamma_and_gain_are_slope_offset_and_power_where_lum_mix_is_0() {
        let primaries = unmixed(|p| {
            p.lift.r = fixed(0.1);
            p.lift.g = fixed(-0.05);
            p.gamma.r = fixed(0.2);
            p.gamma.b = fixed(-0.3);
            p.gain.r = fixed(1.2);
            p.gain.g = fixed(0.8);
            // The Y of a wheel says nothing where Lum Mix is 0.
            p.gain.y = fixed(1.7);
            p.lift.y = fixed(0.2);
        });
        let cdl = exact(&primaries, &BT709);
        // g (x + l (1 - x))^e = (g^(1/e) (1 - l) x + g^(1/e) l)^e.
        let e = (-0.4_f64).exp2();
        let root = 1.2_f64.powf(1.0 / e);
        assert!(near(cdl.slope, [root * 0.9, 0.8 * 1.05, 1.0], 1e-12));
        assert!(near(cdl.offset, [root * 0.1, 0.8 * -0.05, 0.0], 1e-12));
        assert!(near(cdl.power, [e, 1.0, 0.6_f64.exp2()], 1e-12));
        assert!((cdl.saturation - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn offset_goes_into_the_offset_where_gamma_is_0() {
        let primaries = unmixed(|p| {
            p.gain.r = fixed(1.5);
            p.lift.b = fixed(0.2);
            p.offset.r = fixed(35.0);
            p.offset.b = fixed(20.0);
        });
        let cdl = exact(&primaries, &BT709);
        assert!(near(cdl.slope, [1.5, 1.0, 0.8], 1e-12));
        assert!(near(cdl.offset, [0.1, 0.0, 0.2 - 0.05], 1e-12));
        assert_eq!(cdl.power, [1.0; 3]);
        // After a Gamma it cannot: the power is of the sum.
        let bent = unmixed(|p| {
            p.gamma.r = fixed(0.2);
            p.offset.r = fixed(35.0);
        });
        let (_, max) = fitted(&bent, &BT709, &[Inexact::AfterGamma]);
        assert!(max < 0.05, "{max}");
        // On a channel whose Gamma is 0 it still can, beside a Gamma of another channel.
        let apart = unmixed(|p| {
            p.gamma.r = fixed(0.2);
            p.offset.g = fixed(35.0);
        });
        let cdl = exact(&apart, &BT709);
        assert!(near(cdl.offset, [0.0, 0.1, 0.0], 1e-12));
    }

    #[test]
    fn the_master_rings_are_carried_whatever_lum_mix_is() {
        // Lift and Gain moved by their rings: Y, R, G and B alike, Lum Mix at 100.
        let primaries = primaries_with(|p| {
            for wheel in [&mut p.lift.y, &mut p.lift.r, &mut p.lift.g, &mut p.lift.b] {
                *wheel = fixed(0.05);
            }
            for wheel in [&mut p.gain.y, &mut p.gain.r, &mut p.gain.g, &mut p.gain.b] {
                *wheel = fixed(1.3);
            }
        });
        let cdl = exact(&primaries, &BT709);
        assert!(near(cdl.slope, [1.3 * 0.95; 3], 1e-12));
        assert!(near(cdl.offset, [1.3 * 0.05; 3], 1e-12));
        // The ring of Gamma is not: the luma of a power is not the power of the luma.
        let bent = primaries_with(|p| {
            for wheel in [
                &mut p.gamma.y,
                &mut p.gamma.r,
                &mut p.gamma.g,
                &mut p.gamma.b,
            ] {
                *wheel = fixed(0.2);
            }
        });
        let (_, max) = fitted(&bent, &BT709, &[Inexact::LumMix]);
        assert!(max < 0.1, "{max}");
        // Nor is a colour of a wheel, nor its Y alone.
        let red = primaries_with(|p| p.gain.r = fixed(1.2));
        fitted(&red, &BT709, &[Inexact::LumMix]);
        let y = primaries_with(|p| p.gain.y = fixed(1.2));
        fitted(&y, &BT709, &[Inexact::LumMix]);
    }

    #[test]
    fn temp_and_tint_go_into_the_slope() {
        let primaries = unmixed(|p| {
            p.temperature = fixed(2000.0);
            p.tint = fixed(-30.0);
            p.gain.g = fixed(1.1);
        });
        let cdl = exact(&primaries, &BT709);
        // The gains of the engine for them, a grey keeping its luma.
        let gains = [0.25 - 0.075, 0.15, -0.25 - 0.075].map(f64::exp2);
        let grey = 1.0
            + (0..3)
                .map(|i| REC709_LUMA[i] * (gains[i] - 1.0))
                .sum::<f64>();
        let wanted = [gains[0] / grey, 1.1 * gains[1] / grey, gains[2] / grey];
        assert!(near(cdl.slope, wanted, 1e-12));
        assert_eq!(cdl.offset, [0.0; 3]);
    }

    #[test]
    fn saturation_is_carried_about_the_luma_of_bt_709() {
        let primaries = unmixed(|p| {
            p.saturation = fixed(65.0);
            p.gain.r = fixed(0.9);
        });
        let cdl = exact(&primaries, &BT709);
        assert!((cdl.saturation - 1.3).abs() < 1e-12);
        // About another luma it is fitted.
        let (cdl, max) = fitted(&primaries, &BT2020, &[Inexact::Luma]);
        assert!(max < 0.03, "{max}");
        assert!((cdl.saturation - 1.3).abs() < 0.1);
        // And with no saturation the luma says nothing.
        let plain = unmixed(|p| p.gain.r = fixed(0.9));
        exact(&plain, &BT2020);
    }

    #[test]
    fn contrast_is_carried_where_it_is_a_line() {
        let primaries = unmixed(|p| {
            p.contrast = fixed(1.4);
            p.gain.r = fixed(1.2);
            p.offset.b = fixed(30.0);
        });
        // 1.4 (g x) - 0.435 0.4 + offset.
        let cdl = exact(&primaries, &LINEAR);
        assert!(near(cdl.slope, [1.4 * 1.2, 1.4, 1.4], 1e-12));
        assert!(near(cdl.offset, [-0.174, -0.174, -0.174 + 0.05], 1e-12));
        // The S-curve is no line.
        let (_, max) = fitted(&primaries, &BT709, &[Inexact::Contrast]);
        assert!(max < 0.1, "{max}");
        // After a Gamma the line is carried about a Pivot of 0, which adds nothing.
        let about_black = unmixed(|p| {
            p.contrast = fixed(1.4);
            p.pivot = fixed(0.0);
            p.gamma.g = fixed(0.25);
        });
        let cdl = exact(&about_black, &LINEAR);
        let e = (-0.5_f64).exp2();
        assert!(near(cdl.slope, [1.4, 1.4_f64.powf(1.0 / e), 1.4], 1e-12));
        assert!(near(cdl.power, [1.0, e, 1.0], 1e-12));
        let about_grey = unmixed(|p| {
            p.contrast = fixed(1.4);
            p.gamma.g = fixed(0.25);
        });
        fitted(&about_grey, &LINEAR, &[Inexact::AfterGamma]);
    }

    #[test]
    fn what_a_cdl_cannot_say_is_fitted_and_its_reasons_told() {
        let hue = unmixed(|p| p.hue = fixed(60.0));
        let (_, turned) = fitted(&hue, &BT709, &[Inexact::Hue]);
        // A tenth of a turn of the hues is far from any CDL.
        assert!(turned > 0.05, "{turned}");
        let boost = unmixed(|p| p.color_boost = fixed(50.0));
        fitted(&boost, &BT709, &[Inexact::ColorBoost]);
        let shadows = unmixed(|p| p.shadows = fixed(40.0));
        fitted(&shadows, &BT709, &[Inexact::ShadowsHighlights]);
        // All of them at once, in the order of the steps.
        let all = primaries_with(|p| {
            p.shadows = fixed(10.0);
            p.color_boost = fixed(10.0);
            p.gain.r = fixed(1.1);
            p.gamma.g = fixed(0.1);
            p.contrast = fixed(1.1);
            p.offset.g = fixed(27.0);
            p.hue = fixed(52.0);
            p.saturation = fixed(55.0);
        });
        let because = [
            Inexact::ShadowsHighlights,
            Inexact::ColorBoost,
            Inexact::LumMix,
            Inexact::Contrast,
            Inexact::AfterGamma,
            Inexact::Hue,
            Inexact::Luma,
        ];
        fitted(&all, &BT2020, &because);
        let names: Vec<_> = because.iter().map(|reason| reason.name()).collect();
        assert_eq!(
            names,
            [
                "shadows_highlights",
                "color_boost",
                "lum_mix",
                "contrast",
                "after_gamma",
                "hue",
                "luma"
            ]
        );
        assert!(because.iter().all(|reason| !reason.reason().is_empty()));
    }

    #[test]
    fn a_fit_finds_a_cdl_that_is_there() {
        let wanted = Cdl {
            slope: [1.1, 0.9, 1.0],
            offset: [0.02, -0.01, 0.0],
            power: [0.9, 1.1, 1.0],
            saturation: 1.2,
        };
        let found = fit(|colour| wanted.apply(colour), Cdl::IDENTITY);
        assert!(found.max_error < 1e-6, "{}", found.max_error);
        assert!(near(found.cdl.slope, wanted.slope, 1e-4));
        assert!(near(found.cdl.offset, wanted.offset, 1e-4));
        assert!(near(found.cdl.power, wanted.power, 1e-4));
        assert!((found.cdl.saturation - wanted.saturation).abs() < 1e-4);
        // One that is there already is left as it is.
        let kept = fit(|colour| wanted.apply(colour), wanted);
        assert_eq!(kept.cdl, wanted);
        assert!(kept.max_error < 1e-15);
    }

    #[test]
    fn a_cdl_holds_its_colours_within_0_and_1() {
        let cdl = Cdl {
            slope: [2.0, 1.0, 1.0],
            offset: [0.0, -0.5, 0.0],
            power: [1.0, 1.0, 2.0],
            saturation: 1.0,
        };
        // Red is held at 1 and green at 0 before the power, and blue is squared.
        assert_eq!(cdl.apply([0.8, 0.25, 0.5]), [1.0, 0.0, 0.25]);
        assert!(cdl.within([0.5, 0.75, 0.5]));
        assert!(!cdl.within([0.8, 0.75, 0.5]));
        // No saturation is the luma of BT.709 on every channel.
        let grey = Cdl {
            saturation: 0.0,
            ..Cdl::IDENTITY
        };
        let luma = 0.2126 * 0.2 + 0.7152 * 0.5 + 0.0722 * 0.8;
        assert!(near(grey.apply(COLOUR), [luma; 3], 1e-15));
    }

    /// A grade of one corrector whose Primaries are changed by `change`, with `more` nodes
    /// after it.
    fn grade_with(change: impl FnOnce(&mut clavilux_model::Corrector), more: usize) -> Grade {
        let mut first = Node::corrector("n1");
        if let NodeKind::Corrector(corrector) = &mut first.kind {
            change(corrector);
        }
        let mut nodes = vec![first];
        let mut links = vec![Link::rgb(SOURCE, "n1")];
        for number in 2..2 + more {
            let (before, id) = (format!("n{}", number - 1), format!("n{number}"));
            links.push(Link::rgb(before, id.clone()));
            nodes.push(Node::corrector(id));
        }
        links.push(Link::rgb(format!("n{}", more + 1), OUTPUT));
        let mut grade = Grade { nodes, links };
        grade.sort_links();
        assert!(grade.is_complete());
        grade
    }

    #[test]
    fn the_cdl_of_a_grade_is_of_its_first_corrector() {
        let gain = |corrector: &mut clavilux_model::Corrector| {
            corrector.primaries.lum_mix = fixed(0.0);
            corrector.primaries.gain.r = fixed(1.25);
        };
        let graded = from_grade(&grade_with(gain, 0), 0.0, &BT709);
        assert_eq!(graded.fit, Fit::Exact);
        assert_eq!(graded.cdl.slope, [1.25, 1.0, 1.0]);
        assert_eq!(graded.beyond, Vec::<Beyond>::new());
        // The nodes after it are beyond the CDL.
        let graded = from_grade(&grade_with(gain, 2), 0.0, &BT709);
        assert_eq!(graded.cdl.slope, [1.25, 1.0, 1.0]);
        assert_eq!(graded.beyond, [Beyond::Nodes(2)]);
        // A grade with no node, and one that is not whole, change nothing.
        let nothing = Graded {
            cdl: Cdl::IDENTITY,
            fit: Fit::Exact,
            beyond: vec![],
        };
        assert_eq!(from_grade(&Grade::default(), 0.0, &BT709), nothing);
        let mut broken = grade_with(gain, 0);
        broken.links.pop();
        assert_eq!(from_grade(&broken, 0.0, &BT709), nothing);
        // A first corrector that is off changes nothing either.
        let mut off = grade_with(gain, 1);
        off.nodes[0].enabled = false;
        let graded = from_grade(&off, 0.0, &BT709);
        assert_eq!(graded.cdl, Cdl::IDENTITY);
        assert_eq!(graded.beyond, [Beyond::Nodes(1)]);
    }

    #[test]
    fn what_the_node_has_beyond_its_primaries_is_told() {
        let grade = grade_with(
            |corrector| {
                corrector.primaries.lum_mix = fixed(0.0);
                corrector.primaries.midtone_detail = fixed(20.0);
                corrector.primaries.gain.g = serde_json::from_value(serde_json::json!({
                    "keys": [
                        { "frame": 0, "value": 1.0, "interp": "linear" },
                        { "frame": 10, "value": 2.0, "interp": "linear" },
                    ]
                }))
                .unwrap();
                corrector.log.midtone.r = fixed(0.2);
                corrector.lut = Some("Film Look".into());
            },
            1,
        );
        // The keys are read at the frame that is asked: half way, a gain of 1.5.
        let graded = from_grade(&grade, 5.0, &BT709);
        assert_eq!(graded.fit, Fit::Exact);
        assert!(near(graded.cdl.slope, [1.0, 1.5, 1.0], 1e-12));
        assert_eq!(
            graded.beyond,
            [
                Beyond::Nodes(1),
                Beyond::Keys,
                Beyond::MidtoneDetail,
                Beyond::LogWheels,
                Beyond::Lut,
            ]
        );
    }

    fn sample() -> Vec<Correction> {
        vec![
            Correction {
                id: "c1".into(),
                cdl: Cdl {
                    slope: [1.109_563, 1.717_648, 0.866_061],
                    offset: [-0.238_88, -0.390_357, 0.353_743],
                    power: [0.672_948, 1.384_022, 0.889_876],
                    saturation: 1.0,
                },
            },
            Correction {
                id: "shot \"2\" & <3>".into(),
                cdl: Cdl {
                    saturation: 0.85,
                    ..Cdl::IDENTITY
                },
            },
        ]
    }

    /// The collection of [`sample`], written by hand.
    const COLLECTION: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ColorCorrectionCollection xmlns="urn:ASC:CDL:v1.2">
    <ColorCorrection id="c1">
        <SOPNode>
            <Slope>1.109563 1.717648 0.866061</Slope>
            <Offset>-0.238880 -0.390357 0.353743</Offset>
            <Power>0.672948 1.384022 0.889876</Power>
        </SOPNode>
        <SatNode>
            <Saturation>1.000000</Saturation>
        </SatNode>
    </ColorCorrection>
    <ColorCorrection id="shot &quot;2&quot; &amp; &lt;3&gt;">
        <SOPNode>
            <Slope>1.000000 1.000000 1.000000</Slope>
            <Offset>0.000000 0.000000 0.000000</Offset>
            <Power>1.000000 1.000000 1.000000</Power>
        </SOPNode>
        <SatNode>
            <Saturation>0.850000</Saturation>
        </SatNode>
    </ColorCorrection>
</ColorCorrectionCollection>
"#;

    /// The decision list of the first of [`sample`], written by hand.
    const DECISIONS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ColorDecisionList xmlns="urn:ASC:CDL:v1.2">
    <ColorDecision>
        <ColorCorrection id="c1">
            <SOPNode>
                <Slope>1.109563 1.717648 0.866061</Slope>
                <Offset>-0.238880 -0.390357 0.353743</Offset>
                <Power>0.672948 1.384022 0.889876</Power>
            </SOPNode>
            <SatNode>
                <Saturation>1.000000</Saturation>
            </SatNode>
        </ColorCorrection>
    </ColorDecision>
</ColorDecisionList>
"#;

    /// The one correction of the first of [`sample`], written by hand.
    const ONE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ColorCorrection xmlns="urn:ASC:CDL:v1.2" id="c1">
    <SOPNode>
        <Slope>1.109563 1.717648 0.866061</Slope>
        <Offset>-0.238880 -0.390357 0.353743</Offset>
        <Power>0.672948 1.384022 0.889876</Power>
    </SOPNode>
    <SatNode>
        <Saturation>1.000000</Saturation>
    </SatNode>
</ColorCorrection>
"#;

    #[test]
    fn the_files_are_written_as_those_written_by_hand_and_read_back() {
        let corrections = sample();
        assert_eq!(write_ccc(&corrections), COLLECTION);
        assert_eq!(write_cdl(&corrections[..1]), DECISIONS);
        assert_eq!(write_cc(&corrections[0]), ONE);
        // Six decimals say these numbers whole: they are read back as they were.
        assert_eq!(read_xml(COLLECTION).unwrap(), corrections);
        assert_eq!(read_xml(DECISIONS).unwrap(), corrections[..1]);
        assert_eq!(read_xml(ONE).unwrap(), corrections[..1]);
        // An empty collection is written, and has nothing to read.
        let empty = write_ccc(&[]);
        assert!(empty.ends_with("<ColorCorrectionCollection xmlns=\"urn:ASC:CDL:v1.2\">\n</ColorCorrectionCollection>\n"));
        assert_eq!(read_xml(&empty), Err(CdlError::NoCorrection));
    }

    #[test]
    fn a_number_is_written_with_six_decimals() {
        let cdl = Cdl {
            slope: [1.0 / 3.0, 2.0, 0.000_000_4],
            offset: [-0.0, -1e-9, 0.1 + 0.2],
            power: [1.0; 3],
            saturation: 1.234_567_89,
        };
        let [sop, sat] = edl_comments(&cdl);
        assert_eq!(
            sop,
            "*ASC_SOP (0.333333 2.000000 0.000000)(0.000000 0.000000 0.300000)\
             (1.000000 1.000000 1.000000)"
        );
        assert_eq!(sat, "*ASC_SAT 1.234568");
        // Read back, it is within half a millionth of what was written.
        let read = from_edl_comments([sop.as_str(), sat.as_str()])
            .unwrap()
            .unwrap();
        assert!(near(read.slope, cdl.slope, 5e-7));
        assert!(near(read.offset, cdl.offset, 5e-7));
        assert!((read.saturation - cdl.saturation).abs() < 5e-7);
    }

    #[test]
    fn the_comments_of_an_edl_are_written_as_davinci_writes_them_and_read_back() {
        let cdl = sample()[0].cdl;
        // The event of the manual (p. 3403), whose lists are on two lines there.
        let comments = edl_comments(&cdl);
        assert_eq!(
            comments,
            [
                "*ASC_SOP (1.109563 1.717648 0.866061)(-0.238880 -0.390357 0.353743)\
                 (0.672948 1.384022 0.889876)",
                "*ASC_SAT 1.000000",
            ]
        );
        let lines = [
            "* FROM CLIP NAME:  talk.mp4",
            comments[0].as_str(),
            comments[1].as_str(),
            "M2   talk           050.0                00:00:01:15",
        ];
        assert_eq!(from_edl_comments(lines), Ok(Some(cdl)));
        // As other programs write them: blanks after the star and between the lists.
        let spaced = [
            "* ASC_SOP (1.2 1.0 1.0) (0.0 0.1 0.0) (1.0 1.0 0.9)",
            "*  ASC_SAT 0.5",
        ];
        let read = from_edl_comments(spaced).unwrap().unwrap();
        let alternate = [
            "asc_sop (1.2 1.0 1.0) (0.0 0.1 0.0) (1.0 1.0 0.9)",
            "* Asc_Sat 0.5",
        ];
        assert_eq!(from_edl_comments(alternate).unwrap().unwrap(), read);
        assert_eq!(
            read,
            Cdl {
                slope: [1.2, 1.0, 1.0],
                offset: [0.0, 0.1, 0.0],
                power: [1.0, 1.0, 0.9],
                saturation: 0.5
            }
        );
        // With a colon after the name, as the sample of the adapter of OTIO has them.
        let coloned = [
            "* ASC_SOP: (0.1 0.2 0.3) (1.0 -0.0122 0.0305) (1.0 0.0 1.0)",
            "* ASC_SAT: 0.9",
        ];
        let read = from_edl_comments(coloned).unwrap().unwrap();
        assert_eq!(read.slope, [0.1, 0.2, 0.3]);
        assert_eq!(read.offset, [1.0, -0.0122, 0.0305]);
        assert!((read.saturation - 0.9).abs() < f64::EPSILON);
        // One of the two alone, and neither.
        let sat = from_edl_comments(["*ASC_SAT 0.5"]).unwrap().unwrap();
        assert_eq!(
            sat,
            Cdl {
                saturation: 0.5,
                ..Cdl::IDENTITY
            }
        );
        assert_eq!(from_edl_comments(["* FROM CLIP NAME:  a"]), Ok(None));
        assert_eq!(from_edl_comments([]), Ok(None));
    }

    #[test]
    fn a_file_of_another_program_is_read() {
        // An earlier namespace, a description, the nodes under their other names, and a
        // correction with neither node.
        let text = r#"<ColorCorrectionCollection xmlns="urn:ASC:CDL:v1.01">
            <Description>dailies</Description>
            <ColorCorrection id="a">
                <ASC_SOP>
                    <Description>warmer</Description>
                    <Slope>1.2 1 0.9</Slope>
                    <Offset>0.01
                            0 -0.01</Offset>
                    <Power>1 1 1</Power>
                </ASC_SOP>
                <ASC_SAT><Saturation> 1.1 </Saturation></ASC_SAT>
            </ColorCorrection>
            <ColorCorrection>
                <SOPNode><Slope>0.5 0.5 0.5</Slope></SOPNode>
            </ColorCorrection>
            <ColorCorrection id="plain"/>
        </ColorCorrectionCollection>"#;
        let read = read_xml(text).unwrap();
        let ids: Vec<_> = read
            .iter()
            .map(|correction| correction.id.as_str())
            .collect();
        assert_eq!(ids, ["a", "", "plain"]);
        assert_eq!(
            read[0].cdl,
            Cdl {
                slope: [1.2, 1.0, 0.9],
                offset: [0.01, 0.0, -0.01],
                power: [1.0; 3],
                saturation: 1.1
            }
        );
        assert_eq!(
            read[1].cdl,
            Cdl {
                slope: [0.5; 3],
                ..Cdl::IDENTITY
            }
        );
        assert_eq!(read[2].cdl, Cdl::IDENTITY);
    }

    #[test]
    fn what_is_no_cdl_is_refused() {
        assert!(matches!(
            read_xml("<ColorCorrection>"),
            Err(CdlError::Xml(_))
        ));
        let deep = "<ColorCorrection>".repeat(10_000);
        assert!(matches!(read_xml(&deep), Err(CdlError::TooMuch(_))));
        assert_eq!(read_xml("<Other/>"), Err(CdlError::NoCorrection));
        let with =
            |sop: &str| format!("<ColorCorrection><SOPNode>{sop}</SOPNode></ColorCorrection>");
        assert_eq!(
            read_xml(&with("<Slope>1 1</Slope>")),
            Err(CdlError::Numbers {
                what: "slope",
                count: 3,
                text: "1 1".into()
            })
        );
        assert!(matches!(
            read_xml(&with("<Offset>0 0 0 0</Offset>")),
            Err(CdlError::Numbers { what: "offset", .. })
        ));
        assert!(matches!(
            read_xml(&with("<Power>1 one 1</Power>")),
            Err(CdlError::Numbers { what: "power", .. })
        ));
        assert_eq!(
            read_xml(&with("<Slope>1 -0.5 1</Slope>")),
            Err(CdlError::Range {
                what: "slope",
                value: "-0.5".into()
            })
        );
        assert!(matches!(
            read_xml(&with("<Power>1 -1 1</Power>")),
            Err(CdlError::Range { what: "power", .. })
        ));
        // A power of 0 is none that a CDL is to have, and is read all the same.
        let flat = read_xml(&with("<Power>1 0 1</Power>")).unwrap();
        assert_eq!(flat[0].cdl.power, [1.0, 0.0, 1.0]);
        assert!(matches!(
            read_xml(&with("<Slope>1 inf 1</Slope>")),
            Err(CdlError::Range { what: "slope", .. })
        ));
        assert!(matches!(
            from_edl_comments(["*ASC_SOP (1 1 1)(0 0 0)"]),
            Err(CdlError::Numbers { count: 9, .. })
        ));
        assert!(matches!(
            from_edl_comments(["*ASC_SAT -1"]),
            Err(CdlError::Range {
                what: "saturation",
                ..
            })
        ));
    }

    #[test]
    fn the_primaries_made_of_a_cdl_give_the_cdl_back() {
        let said = [
            Cdl::IDENTITY,
            // A power of 1: the slope is the Gain and the offset the Offset.
            Cdl {
                slope: [1.2, 1.0, 0.8],
                offset: [0.05, 0.0, -0.05],
                power: [1.0; 3],
                saturation: 0.8,
            },
            // Another power: a Lift, a Gamma and a Gain, on the channels that have one.
            Cdl {
                slope: [1.1, 0.9, 1.0],
                offset: [0.02, 0.01, 0.0],
                power: [0.8, 1.25, 1.0],
                saturation: 1.0,
            },
        ];
        for cdl in said {
            let made = to_primaries(&cdl);
            assert_eq!(made.because, Vec::<Unsaid>::new(), "{cdl:?}");
            let back = from_primaries(&made.primaries, 0.0, &BT709);
            assert_eq!(back.fit, Fit::Exact, "{cdl:?}");
            assert!(near(back.cdl.slope, cdl.slope, 1e-9), "{:?}", back.cdl);
            assert!(near(back.cdl.offset, cdl.offset, 1e-9), "{:?}", back.cdl);
            assert!(near(back.cdl.power, cdl.power, 1e-9), "{:?}", back.cdl);
            assert!((back.cdl.saturation - cdl.saturation).abs() < 1e-9);
        }
        // What the Primaries cannot say is told: a Gain above 16, and an offset that a power
        // other than 1 leaves at nothing or less.
        let strong = Cdl {
            slope: [20.0, 1.0, 1.0],
            ..Cdl::IDENTITY
        };
        assert_eq!(to_primaries(&strong).because, [Unsaid::Range]);
        let below = Cdl {
            slope: [0.5, 1.0, 1.0],
            offset: [-0.6, 0.0, 0.0],
            power: [2.0, 1.0, 1.0],
            saturation: 1.0,
        };
        assert_eq!(to_primaries(&below).because, [Unsaid::OffsetAfterPower]);
        assert!(!Unsaid::Range.reason().is_empty() && Unsaid::Range.name() == "range");
    }
}
