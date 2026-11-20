//! The dynamic metadata of HDR Vivid (T/UWA 005.1-2022, "HDR Video Technology, Part 1: Metadata
//! and Tone Mapping", of the UHD World Association; first of CUVA, the China UHD Video Industry
//! Alliance): what a frame of PQ says of its own light, so that a display that is dimmer than
//! the one it was mastered on maps it down by a curve made for that frame.
//!
//! - [`Metadata`] is `dynamic_metadata()` of the standard (7.3, Table 10), every field of it as
//!   the code that the stream carries, with a writer ([`Metadata::to_bytes`]) and a reader
//!   ([`Metadata::from_bytes`]) that are exact to the bit. [`t35`] and [`from_t35`] wrap it as
//!   the payload of ITU-T T.35 that a stream of HEVC carries in an SEI (8.2, Tables 15 and 17;
//!   [`crate::hevc_sei`]).
//! - [`Statistics::of`] measures the four statistics of a frame, or of a scene, of its
//!   [`Histogram`] (7.4.2 to 7.4.5, Appendix A.6 and A.7).
//! - [`max_lum`] and [`base_curve_0`] are what a display does with those statistics where the
//!   stream carries no curve (9.2.3 and 9.2.2, with the values that the standard presets), and
//!   [`Curve::coded`] writes that curve out for one display ([`reference_set`]).
//!
//! # What is not here
//!
//! Appendix A of the standard (informative) describes how a curve is chosen for a scene before
//! it is encoded: four "base curve mode processes" chosen by the share of dark and of bright
//! pixels, and the making of the cubic splines. The text that the association publishes does
//! not fix it: the gains `q` and `w` that the choice is made by have no value; A.2.2 and A.2.4
//! name the same threshold as `PQ_EOTF⁻¹(0.005)` and as `PQ_EOTF⁻¹(5)`, of a function of 0 to 1;
//! A.2.1 asks for the "maximum contrast" of two constants that it does not define; A.3 gives no
//! mode of spline and repeats a formula of A.2.1 in the place of its own; and the queue of A.4
//! has no length. Nothing of it is guessed here: no function of this module makes a curve by
//! Appendix A, and the cubic splines are written only as they are given.
//!
//! HDR Vivid is carried by HEVC and VVC in an SEI and by AVS2 and AVS3 in an extension of their
//! own (8.1); the standard has no carriage in AV1. Only the SEI of HEVC is written here.

use crate::light::{pq_value, Histogram};

/// `itu_t_t35_country_code` of the SEI: China.
pub const COUNTRY_CODE: u8 = 0x26;
/// `terminal_provide_code`: HDR Vivid.
pub const PROVIDER_CODE: u16 = 0x0004;
/// `terminal_provide_oriented_code`: version 1.0 of HDR Vivid.
pub const ORIENTED_CODE: u16 = 0x0005;
/// `system_start_code` of the metadata of a picture of PQ.
pub const SYSTEM_START_CODE: u8 = 0x01;
/// The code of `targeted_system_display_maximum_luminance_pq` that says a set of parameters is
/// for SDR (7.4.8).
pub const SDR_TARGET: u16 = 2080;

/// Why metadata cannot be written, or read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VividError {
    /// A field holds what the syntax has no room for, or what the standard reserves.
    #[error("HDR Vivid metadata: {0}")]
    Invalid(String),
    /// The bytes end before the field named.
    #[error("HDR Vivid metadata ends before {0}")]
    Truncated(&'static str),
}

fn invalid<T>(why: impl Into<String>) -> Result<T, VividError> {
    Err(VividError::Invalid(why.into()))
}

/// The four statistics of the greatest of R', G' and B' of the pixels of a frame or of a scene
/// (`maxRGB`), each a code of 12 bits: the value of PQ times 4095.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Statistics {
    /// `minimum_maxrgb_pq`: the least of them.
    pub minimum: u16,
    /// `average_maxrgb_pq`: their mean, taken of their linear light and said in PQ (A.6).
    pub average: u16,
    /// `variance_maxrgb_pq`: what 90% of them are at or below, less what 10% are (A.7).
    pub variance: u16,
    /// `maximum_maxrgb_pq`: the greatest of them.
    pub maximum: u16,
}

/// The value from 0 to 1 of a code of 12 bits.
#[must_use]
pub fn value_of(code: u16) -> f64 {
    f64::from(code) / 4095.0
}

/// The code of 12 bits nearest to a value from 0 to 1.
#[must_use]
pub fn code_of(value: f64) -> u16 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a code from 0 to 4095"
    )]
    let code = (value.clamp(0.0, 1.0) * 4095.0).round() as u16;
    code
}

impl Statistics {
    /// The statistics of the pixels that `histogram` counts, of one frame or of the frames of a
    /// scene; none where it counts no pixel.
    #[must_use]
    pub fn of(histogram: &Histogram) -> Option<Self> {
        let minimum = histogram.least()?;
        let maximum = histogram.most()?;
        let low = histogram.at_fraction(0.1)?;
        let high = histogram.at_fraction(0.9)?;
        Some(Statistics {
            minimum,
            average: code_of(pq_value(histogram.mean_nits())),
            variance: high.saturating_sub(low),
            maximum,
        })
    }
}

/// The base curve of a set of parameters (7.4.10 to 7.4.19), each field the code of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BaseCurve {
    /// `base_param_m_p`, 14 bits: `m_p` is 10 × code / 16383.
    pub m_p: u16,
    /// `base_param_m_m`, 6 bits: `m_m` is code / 10.
    pub m_m: u8,
    /// `base_param_m_a`, 10 bits: `m_a` is code / 1023.
    pub m_a: u16,
    /// `base_param_m_b`, 10 bits: `m_b` is code × 0.25 / 1023.
    pub m_b: u16,
    /// `base_param_m_n`, 6 bits: `m_n` is code / 10.
    pub m_n: u8,
    /// `base_param_K1`, 2 bits: 0 or 1; more is reserved.
    pub k1: u8,
    /// `base_param_K2`, 2 bits: 0 or 1; more is reserved.
    pub k2: u8,
    /// `base_param_K3`, 4 bits: 1, or 2 for `maximum_maxrgb`; anything else is reserved.
    pub k3: u8,
    /// `base_param_Delta_enable_mode`, 3 bits: how a display of another luminance than the
    /// target adjusts the curve (9.2.1).
    pub delta_mode: u8,
    /// `base_param_enable_Delta`, 7 bits: the factor of that adjustment is code / 127, negative
    /// of the modes 2 and 6.
    pub delta: u8,
}

/// An interval of cubic spline of a set of parameters (7.4.22 to 7.4.27), each field the code of
/// the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spline {
    /// `3Spline_TH_enable_mode`, 2 bits.
    pub mode: u8,
    /// `3Spline_TH_enable_MB`, 8 bits, carried of the modes 0 and 2 alone: there, and nowhere
    /// else. Of the mode 0 its six high bits are a slope (over 63) and its two low bits an
    /// offset (times 0.1 / 3).
    pub mb: Option<u8>,
    /// `3Spline_TH_enable`, 12 bits: the threshold is code / 4095.
    pub th: u16,
    /// `3Spline_TH_enable_Delta1`, 10 bits: code × 0.25 / 1023 above the threshold.
    pub delta1: u16,
    /// `3Spline_TH_enable_Delta2`, 10 bits: code × 0.25 / 1023 above that.
    pub delta2: u16,
    /// `3Spline_enable_Strength`, 8 bits: the strength is 2 × code / 255 − 1.
    pub strength: u8,
}

/// A set of tone mapping parameters, for one display (7.4.8 to 7.4.27).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToneMapping {
    /// `targeted_system_display_maximum_luminance_pq`, 12 bits: the most luminance of the
    /// display that the set is for, in PQ times 4095; [`SDR_TARGET`] says SDR.
    pub target: u16,
    /// The base curve, where `base_enable_flag` is 1.
    pub base: Option<BaseCurve>,
    /// The intervals of cubic spline: none (`3Spline_enable_flag` 0), one or two.
    pub splines: Vec<Spline>,
}

/// `dynamic_metadata()` of a frame (7.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// `system_start_code`: [`SYSTEM_START_CODE`] of a picture of PQ.
    pub system_start_code: u8,
    pub statistics: Statistics,
    /// The sets of tone mapping parameters: none (`tone_mapping_enable_mode_flag` 0: a display
    /// makes its curve of the statistics itself), one or two.
    pub tone_mapping: Vec<ToneMapping>,
    /// The gains of colour saturation, each code / 128: none where
    /// `color_saturation_mapping_enable_flag` is 0, else as many as `color_saturation_enable_num`
    /// says, from none to seven.
    pub saturation: Option<Vec<u8>>,
}

impl Metadata {
    /// The metadata that carries the statistics alone: a display makes its curve of them itself
    /// (9.2.1, step 4 a).
    #[must_use]
    pub fn of_statistics(statistics: Statistics) -> Self {
        Metadata {
            system_start_code: SYSTEM_START_CODE,
            statistics,
            tone_mapping: Vec::new(),
            saturation: None,
        }
    }
}

/// Bits written one after another, the high bit of each value first.
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    /// How many bits of the last byte are written.
    used: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, count: u32) {
        for at in (0..count).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            if (value >> at) & 1 == 1 {
                if let Some(last) = self.bytes.last_mut() {
                    *last |= 0x80 >> self.used;
                }
            }
            self.used = (self.used + 1) % 8;
        }
    }
}

/// Bits read one after another, the high bit of each value first.
struct BitReader<'a> {
    bytes: &'a [u8],
    /// The bit that is read next, counted from the first of the bytes.
    at: usize,
}

impl BitReader<'_> {
    fn take(&mut self, count: u32, what: &'static str) -> Result<u32, VividError> {
        let count = count as usize;
        if self.bytes.len() * 8 < self.at + count {
            return Err(VividError::Truncated(what));
        }
        let mut value = 0u32;
        for _ in 0..count {
            let bit = (self.bytes[self.at / 8] >> (7 - self.at % 8)) & 1;
            value = (value << 1) | u32::from(bit);
            self.at += 1;
        }
        Ok(value)
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "no more than 8 bits are taken"
    )]
    fn take_u8(&mut self, count: u32, what: &'static str) -> Result<u8, VividError> {
        debug_assert!(count <= 8);
        Ok(self.take(count, what)? as u8)
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "no more than 16 bits are taken"
    )]
    fn take_u16(&mut self, count: u32, what: &'static str) -> Result<u16, VividError> {
        debug_assert!(count <= 16);
        Ok(self.take(count, what)? as u16)
    }
}

/// Refuse a field whose value has more than `bits` bits.
fn fits(field: &str, value: u32, bits: u32) -> Result<(), VividError> {
    if value >> bits == 0 {
        Ok(())
    } else {
        invalid(format!(
            "{field} is {value}, more than its {bits} bits hold"
        ))
    }
}

impl BaseCurve {
    /// Refuse what the syntax has no room for and what the standard reserves.
    fn check(&self) -> Result<(), VividError> {
        fits("base_param_m_p", u32::from(self.m_p), 14)?;
        fits("base_param_m_m", u32::from(self.m_m), 6)?;
        fits("base_param_m_a", u32::from(self.m_a), 10)?;
        fits("base_param_m_b", u32::from(self.m_b), 10)?;
        fits("base_param_m_n", u32::from(self.m_n), 6)?;
        fits(
            "base_param_Delta_enable_mode",
            u32::from(self.delta_mode),
            3,
        )?;
        fits("base_param_enable_Delta", u32::from(self.delta), 7)?;
        if self.k1 > 1 || self.k2 > 1 {
            return invalid("base_param_K1 and base_param_K2 are 0 or 1: more is reserved");
        }
        if !matches!(self.k3, 1 | 2) {
            return invalid("base_param_K3 is 1 or 2: anything else is reserved");
        }
        Ok(())
    }

    fn write(&self, bits: &mut BitWriter) {
        bits.put(u32::from(self.m_p), 14);
        bits.put(u32::from(self.m_m), 6);
        bits.put(u32::from(self.m_a), 10);
        bits.put(u32::from(self.m_b), 10);
        bits.put(u32::from(self.m_n), 6);
        bits.put(u32::from(self.k1), 2);
        bits.put(u32::from(self.k2), 2);
        bits.put(u32::from(self.k3), 4);
        bits.put(u32::from(self.delta_mode), 3);
        bits.put(u32::from(self.delta), 7);
    }

    fn read(bits: &mut BitReader<'_>) -> Result<Self, VividError> {
        Ok(BaseCurve {
            m_p: bits.take_u16(14, "base_param_m_p")?,
            m_m: bits.take_u8(6, "base_param_m_m")?,
            m_a: bits.take_u16(10, "base_param_m_a")?,
            m_b: bits.take_u16(10, "base_param_m_b")?,
            m_n: bits.take_u8(6, "base_param_m_n")?,
            k1: bits.take_u8(2, "base_param_K1")?,
            k2: bits.take_u8(2, "base_param_K2")?,
            k3: bits.take_u8(4, "base_param_K3")?,
            delta_mode: bits.take_u8(3, "base_param_Delta_enable_mode")?,
            delta: bits.take_u8(7, "base_param_enable_Delta")?,
        })
    }

    /// The curve that the codes say, of a frame whose `maximum_maxrgb` is `maximum` (a `K3` of
    /// 2 is that value).
    #[must_use]
    pub fn curve(&self, maximum: f64) -> Curve {
        Curve {
            m_p: 10.0 * f64::from(self.m_p) / 16383.0,
            m_m: f64::from(self.m_m) / 10.0,
            m_n: f64::from(self.m_n) / 10.0,
            m_a: f64::from(self.m_a) / 1023.0,
            m_b: f64::from(self.m_b) * 0.25 / 1023.0,
            k1: f64::from(self.k1),
            k2: f64::from(self.k2),
            k3: if self.k3 == 2 {
                maximum
            } else {
                f64::from(self.k3)
            },
        }
    }

    /// The factor of adjustment, `base_param_Delta`: code / 127, negative of the modes 2 and 6.
    #[must_use]
    pub fn delta_value(&self) -> f64 {
        let delta = f64::from(self.delta) / 127.0;
        if matches!(self.delta_mode, 2 | 6) {
            -delta
        } else {
            delta
        }
    }
}

impl Spline {
    /// Whether the mode carries `3Spline_TH_enable_MB`.
    fn carries_mb(mode: u8) -> bool {
        matches!(mode, 0 | 2)
    }

    fn check(&self) -> Result<(), VividError> {
        fits("3Spline_TH_enable_mode", u32::from(self.mode), 2)?;
        fits("3Spline_TH_enable", u32::from(self.th), 12)?;
        fits("3Spline_TH_enable_Delta1", u32::from(self.delta1), 10)?;
        fits("3Spline_TH_enable_Delta2", u32::from(self.delta2), 10)?;
        if Self::carries_mb(self.mode) != self.mb.is_some() {
            return invalid(
                "3Spline_TH_enable_MB is carried of the modes 0 and 2, and of no other",
            );
        }
        Ok(())
    }

    fn write(&self, bits: &mut BitWriter) {
        bits.put(u32::from(self.mode), 2);
        if let Some(mb) = self.mb {
            bits.put(u32::from(mb), 8);
        }
        bits.put(u32::from(self.th), 12);
        bits.put(u32::from(self.delta1), 10);
        bits.put(u32::from(self.delta2), 10);
        bits.put(u32::from(self.strength), 8);
    }

    fn read(bits: &mut BitReader<'_>) -> Result<Self, VividError> {
        let mode = bits.take_u8(2, "3Spline_TH_enable_mode")?;
        let mb = if Self::carries_mb(mode) {
            Some(bits.take_u8(8, "3Spline_TH_enable_MB")?)
        } else {
            None
        };
        Ok(Spline {
            mode,
            mb,
            th: bits.take_u16(12, "3Spline_TH_enable")?,
            delta1: bits.take_u16(10, "3Spline_TH_enable_Delta1")?,
            delta2: bits.take_u16(10, "3Spline_TH_enable_Delta2")?,
            strength: bits.take_u8(8, "3Spline_enable_Strength")?,
        })
    }
}

impl ToneMapping {
    fn check(&self) -> Result<(), VividError> {
        fits(
            "targeted_system_display_maximum_luminance_pq",
            u32::from(self.target),
            12,
        )?;
        if let Some(base) = &self.base {
            base.check()?;
        }
        if self.splines.len() > 2 {
            return invalid("a set of parameters has one or two intervals of cubic spline");
        }
        self.splines.iter().try_for_each(Spline::check)
    }

    fn write(&self, bits: &mut BitWriter) {
        bits.put(u32::from(self.target), 12);
        bits.put(u32::from(self.base.is_some()), 1);
        if let Some(base) = &self.base {
            base.write(bits);
        }
        bits.put(u32::from(!self.splines.is_empty()), 1);
        if !self.splines.is_empty() {
            // 3Spline_enable_num: the intervals, less one.
            bits.put(u32::from(self.splines.len() == 2), 1);
            for spline in &self.splines {
                spline.write(bits);
            }
        }
    }

    fn read(bits: &mut BitReader<'_>) -> Result<Self, VividError> {
        let target = bits.take_u16(12, "targeted_system_display_maximum_luminance_pq")?;
        let base = if bits.take(1, "base_enable_flag")? == 1 {
            Some(BaseCurve::read(bits)?)
        } else {
            None
        };
        let mut splines = Vec::new();
        if bits.take(1, "3Spline_enable_flag")? == 1 {
            let count = bits.take(1, "3Spline_enable_num")? + 1;
            for _ in 0..count {
                splines.push(Spline::read(bits)?);
            }
        }
        Ok(ToneMapping {
            target,
            base,
            splines,
        })
    }
}

impl Metadata {
    /// Refuse what cannot be written: a field with more bits than the syntax gives it, a value
    /// that the standard reserves, more sets or gains than it has room for, or a
    /// `system_start_code` other than that of PQ.
    ///
    /// # Errors
    /// What is wrong, by the name of the field.
    pub fn check(&self) -> Result<(), VividError> {
        if self.system_start_code != SYSTEM_START_CODE {
            return invalid(format!(
                "system_start_code is {:#04x}: the metadata of PQ is written with 0x01",
                self.system_start_code
            ));
        }
        let Statistics {
            minimum,
            average,
            variance,
            maximum,
        } = self.statistics;
        fits("minimum_maxrgb_pq", u32::from(minimum), 12)?;
        fits("average_maxrgb_pq", u32::from(average), 12)?;
        fits("variance_maxrgb_pq", u32::from(variance), 12)?;
        fits("maximum_maxrgb_pq", u32::from(maximum), 12)?;
        if self.tone_mapping.len() > 2 {
            return invalid("metadata has one or two sets of tone mapping parameters");
        }
        self.tone_mapping.iter().try_for_each(ToneMapping::check)?;
        if self
            .saturation
            .as_ref()
            .is_some_and(|gains| gains.len() > 7)
        {
            return invalid("metadata has no more than seven gains of colour saturation");
        }
        Ok(())
    }

    /// `dynamic_metadata()` as its bytes, the bits after its last field 0 up to a whole byte.
    ///
    /// # Errors
    /// As [`Metadata::check`]: nothing is written of metadata that cannot be.
    pub fn to_bytes(&self) -> Result<Vec<u8>, VividError> {
        self.check()?;
        let mut bits = BitWriter::default();
        bits.put(u32::from(self.system_start_code), 8);
        bits.put(u32::from(self.statistics.minimum), 12);
        bits.put(u32::from(self.statistics.average), 12);
        bits.put(u32::from(self.statistics.variance), 12);
        bits.put(u32::from(self.statistics.maximum), 12);
        bits.put(u32::from(!self.tone_mapping.is_empty()), 1);
        if !self.tone_mapping.is_empty() {
            // tone_mapping_param_enable_num: the sets, less one.
            bits.put(u32::from(self.tone_mapping.len() == 2), 1);
            for set in &self.tone_mapping {
                set.write(&mut bits);
            }
        }
        bits.put(u32::from(self.saturation.is_some()), 1);
        if let Some(gains) = &self.saturation {
            // color_saturation_enable_num: no more than seven, checked.
            bits.put(u32::try_from(gains.len()).unwrap_or(7), 3);
            for gain in gains {
                bits.put(u32::from(*gain), 8);
            }
        }
        Ok(bits.bytes)
    }

    /// Read `dynamic_metadata()`. The bits after its last field are not looked at. The
    /// `system_start_code`s 0x01 to 0x07 are read alike, as FFmpeg's reader reads them
    /// (`libavcodec/dynamic_hdr_vivid.c`); the standard defines 0x01, and names 0x02 for HLG
    /// (B.3).
    ///
    /// # Errors
    /// The bytes end before a field ([`VividError::Truncated`]), or the `system_start_code` is
    /// none that is known ([`VividError::Invalid`]).
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, VividError> {
        let mut bits = BitReader { bytes, at: 0 };
        let system_start_code = bits.take_u8(8, "system_start_code")?;
        if !(0x01..=0x07).contains(&system_start_code) {
            return invalid(format!(
                "system_start_code is {system_start_code:#04x}, which is not known"
            ));
        }
        let statistics = Statistics {
            minimum: bits.take_u16(12, "minimum_maxrgb_pq")?,
            average: bits.take_u16(12, "average_maxrgb_pq")?,
            variance: bits.take_u16(12, "variance_maxrgb_pq")?,
            maximum: bits.take_u16(12, "maximum_maxrgb_pq")?,
        };
        let mut tone_mapping = Vec::new();
        if bits.take(1, "tone_mapping_enable_mode_flag")? == 1 {
            let count = bits.take(1, "tone_mapping_param_enable_num")? + 1;
            for _ in 0..count {
                tone_mapping.push(ToneMapping::read(&mut bits)?);
            }
        }
        let saturation = if bits.take(1, "color_saturation_mapping_enable_flag")? == 1 {
            let count = bits.take(3, "color_saturation_enable_num")?;
            let mut gains = Vec::new();
            for _ in 0..count {
                gains.push(bits.take_u8(8, "color_saturation_enable_gain")?);
            }
            Some(gains)
        } else {
            None
        };
        Ok(Metadata {
            system_start_code,
            statistics,
            tone_mapping,
            saturation,
        })
    }
}

/// The payload of `user_data_registered_itu_t_t35()` that carries `metadata`: the country code,
/// `terminal_provide_code`, `terminal_provide_oriented_code`, and `dynamic_metadata()`.
///
/// # Errors
/// As [`Metadata::check`].
pub fn t35(metadata: &Metadata) -> Result<Vec<u8>, VividError> {
    let mut payload = vec![COUNTRY_CODE];
    payload.extend_from_slice(&PROVIDER_CODE.to_be_bytes());
    payload.extend_from_slice(&ORIENTED_CODE.to_be_bytes());
    payload.extend_from_slice(&metadata.to_bytes()?);
    Ok(payload)
}

/// Whether a payload of T.35 is HDR Vivid's, of any version: of China, and of the provider code
/// of HDR Vivid.
#[must_use]
pub fn is_vivid(payload: &[u8]) -> bool {
    payload.len() >= 5 && payload[0] == COUNTRY_CODE && payload[1..3] == PROVIDER_CODE.to_be_bytes()
}

/// The metadata of a payload of T.35; none where the payload is not HDR Vivid's of version 1.0
/// (another country, another provider, or the code of another version).
///
/// # Errors
/// As [`Metadata::from_bytes`], of a payload that is HDR Vivid's of version 1.0.
pub fn from_t35(payload: &[u8]) -> Result<Option<Metadata>, VividError> {
    if !is_vivid(payload) || payload[3..5] != ORIENTED_CODE.to_be_bytes() {
        return Ok(None);
    }
    Metadata::from_bytes(&payload[5..]).map(Some)
}

/// The base curve of formula (16) of the standard, its parameters as numbers:
/// `H(L) = m_a × (m_p × L^m_n / ((K1 × m_p − K2) × L^m_n + K3))^m_m + m_b`, of light in PQ from
/// 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub m_p: f64,
    pub m_m: f64,
    pub m_n: f64,
    pub m_a: f64,
    pub m_b: f64,
    pub k1: f64,
    pub k2: f64,
    pub k3: f64,
}

impl Curve {
    /// The curve without `m_a` and `m_b` at `light`: formula (20).
    #[must_use]
    pub fn shape(&self, light: f64) -> f64 {
        let powered = light.max(0.0).powf(self.m_n);
        let ratio = self.m_p * powered / ((self.k1 * self.m_p - self.k2) * powered + self.k3);
        ratio.max(0.0).powf(self.m_m)
    }

    /// The light, in PQ, that the curve makes of `light`: formula (16).
    #[must_use]
    pub fn at(&self, light: f64) -> f64 {
        self.m_a * self.shape(light) + self.m_b
    }

    /// The curve as the codes of a stream, each parameter rounded to the nearest that its field
    /// holds, with no adjustment for another display (`base_param_Delta_enable_mode` 0 and a
    /// factor of 0).
    ///
    /// # Errors
    /// A parameter lies outside what its field holds (`m_p` over 10, `m_m` or `m_n` over 6.3,
    /// `m_a` over 1, `m_b` over 0.25, any below 0), or `K1`, `K2` or `K3` is none of the values
    /// that are written as they are (0 or 1; 1): nothing is clamped.
    pub fn coded(&self) -> Result<BaseCurve, VividError> {
        Ok(BaseCurve {
            m_p: code_in("m_p", self.m_p, 16383, 16383.0 / 10.0)?,
            m_m: narrow(code_in("m_m", self.m_m, 63, 10.0)?),
            m_a: code_in("m_a", self.m_a, 1023, 1023.0)?,
            m_b: code_in("m_b", self.m_b, 1023, 1023.0 / 0.25)?,
            m_n: narrow(code_in("m_n", self.m_n, 63, 10.0)?),
            k1: whole("K1", self.k1, &[0, 1])?,
            k2: whole("K2", self.k2, &[0, 1])?,
            k3: whole("K3", self.k3, &[1])?,
            delta_mode: 0,
            delta: 0,
        })
    }
}

/// The code nearest to `value × scale`, where it lies from 0 to `most`.
fn code_in(field: &str, value: f64, most: u16, scale: f64) -> Result<u16, VividError> {
    let nearest = (value * scale).round();
    if !value.is_finite() || !(0.0..=f64::from(most)).contains(&nearest) {
        return invalid(format!("{field} is {value}, which its field does not hold"));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to lie from 0 to the most of the field"
    )]
    let code = nearest as u16;
    Ok(code)
}

/// A code of no more than 8 bits, as a byte.
fn narrow(code: u16) -> u8 {
    u8::try_from(code).unwrap_or(u8::MAX)
}

/// The one of `allowed` that `value` is.
fn whole(field: &str, value: f64, allowed: &[u8]) -> Result<u8, VividError> {
    allowed
        .iter()
        .copied()
        .find(|each| (f64::from(*each) - value).abs() < 1e-9)
        .ok_or_else(|| {
            VividError::Invalid(format!("{field} is {value}, which is not written as it is"))
        })
}

/// The display that a curve is made for: the most and the least luminance that it shows, in PQ
/// from 0 to 1 (`MaxDisplayPQ` and `MinDisplayPQ` of the standard; the least is 0 by default).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub max_pq: f64,
    pub min_pq: f64,
}

/// The highest luminance correction value of a frame, `max_lum` (9.2.3): of its statistics, held
/// between 0.5081 and the most luminance of the display that the film was mastered on
/// (`reference_max_pq`, in PQ), and no less than the most of the display that shows it. The
/// weights are those that the standard presets: A 0.4 and B 0.2.
#[must_use]
pub fn max_lum(statistics: &Statistics, reference_max_pq: f64, display_max_pq: f64) -> f64 {
    const A: f64 = 0.4;
    const B: f64 = 0.2;
    const LEAST: f64 = 0.5081;
    let max1 = B * value_of(statistics.maximum)
        + A * (2.0 * value_of(statistics.average))
        + (1.0 - A - B) * value_of(statistics.variance);
    let held = if max1 > reference_max_pq {
        reference_max_pq
    } else if max1 < LEAST {
        LEAST
    } else {
        max1
    };
    held.max(display_max_pq)
}

/// `low_value` at or below `low`, `high_value` at or above `high`, and between them the line
/// from one to the other: the two steps of 9.2.2 that weigh by `g0` and `g1`, which are `y = x`
/// by default.
fn between(at: f64, (low, high): (f64, f64), (low_value, high_value): (f64, f64)) -> f64 {
    if at > high {
        high_value
    } else if at < low {
        low_value
    } else {
        let weight = (at - low) / (high - low);
        high_value * weight + low_value * (1.0 - weight)
    }
}

/// The base curve that a display makes of the statistics of a frame where the stream carries no
/// curve: "base curve parameter acquisition process 0" (9.2.2), with the values that the
/// standard presets. `max_lum` is that of the frame for this display ([`max_lum`]).
#[must_use]
pub fn base_curve_0(statistics: &Statistics, max_lum: f64, display: Display) -> Curve {
    // Step 3: m_p of the average, 4.0 at or below 0.3 and 3.5 at or above 0.6.
    let mut m_p = between(value_of(statistics.average), (0.3, 0.6), (4.0, 3.5));
    // Step 4: more of it for a brighter frame, nothing at or below 0.75 and 0.6 at or above 0.9.
    m_p += between(max_lum, (0.75, 0.9), (0.0, 0.6));
    let mut curve = Curve {
        m_p,
        m_m: 2.4,
        m_n: 1.0,
        m_a: 1.0,
        m_b: display.min_pq,
        k1: 1.0,
        k2: 1.0,
        k3: 1.0,
    };
    // Step 5: the brightest of the frame is shown at the most of the display, formula (21).
    curve.m_a = (display.max_pq - display.min_pq) / curve.shape(max_lum);
    curve
}

/// A set of parameters that says outright the curve that a display of `target_nits` would make
/// of `statistics` itself ([`base_curve_0`]), of a film mastered for `mastering_nits`: its base
/// curve, with no cubic spline and no adjustment. The display is taken to show black as 0.
///
/// # Errors
/// The target is that of SDR ([`SDR_TARGET`], about 100 nits), whose curve is made by another
/// process of the standard (10.2) that is not written here; or the curve has a parameter that
/// its field does not hold ([`Curve::coded`]).
pub fn reference_set(
    statistics: &Statistics,
    mastering_nits: f64,
    target_nits: f64,
) -> Result<ToneMapping, VividError> {
    let target = code_of(pq_value(target_nits));
    if target == SDR_TARGET {
        return invalid(
            "a set of parameters for SDR (about 100 nits) is not made: its curve is that of \
             another process of the standard",
        );
    }
    let display = Display {
        max_pq: value_of(target),
        min_pq: 0.0,
    };
    let most = max_lum(statistics, pq_value(mastering_nits), display.max_pq);
    let curve = base_curve_0(statistics, most, display);
    Ok(ToneMapping {
        target,
        base: Some(curve.coded()?),
        splines: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::{pq_nits, BINS};

    fn statistics() -> Statistics {
        Statistics {
            minimum: 0x000,
            average: 0x800,
            variance: 0x001,
            maximum: 0xFFF,
        }
    }

    fn base() -> BaseCurve {
        BaseCurve {
            m_p: 0x1999,
            m_m: 24,
            m_a: 0x2AA,
            m_b: 0,
            m_n: 10,
            k1: 1,
            k2: 1,
            k3: 1,
            delta_mode: 0,
            delta: 0,
        }
    }

    /// The bytes of metadata that carries the statistics alone, written out by hand from Table
    /// 10: 8 bits of start code, four fields of 12, two flags of 0, and six bits to the byte.
    #[test]
    fn metadata_of_statistics_alone_is_eight_bytes_that_are_known() {
        let metadata = Metadata::of_statistics(Statistics {
            minimum: 0x000,
            average: 0x123,
            variance: 0x456,
            maximum: 0xFFF,
        });
        let bytes = metadata.to_bytes().unwrap();
        assert_eq!(bytes, [0x01, 0x00, 0x01, 0x23, 0x45, 0x6F, 0xFF, 0x00]);
        assert_eq!(Metadata::from_bytes(&bytes).unwrap(), metadata);
        // As the payload of T.35: China, HDR Vivid, version 1.0, and those bytes: 13 in all.
        let payload = t35(&metadata).unwrap();
        assert_eq!(
            payload,
            [0x26, 0x00, 0x04, 0x00, 0x05, 0x01, 0x00, 0x01, 0x23, 0x45, 0x6F, 0xFF, 0x00]
        );
        assert_eq!(from_t35(&payload).unwrap(), Some(metadata));
    }

    /// The bytes of metadata with one set of parameters that has a base curve, written out by
    /// hand from Table 10: 137 bits, so 18 bytes.
    #[test]
    fn metadata_with_a_base_curve_is_the_bits_of_the_table_in_their_order() {
        let metadata = Metadata {
            system_start_code: 0x01,
            statistics: statistics(),
            tone_mapping: vec![ToneMapping {
                target: 0xA49,
                base: Some(base()),
                splines: Vec::new(),
            }],
            saturation: None,
        };
        let bytes = metadata.to_bytes().unwrap();
        assert_eq!(
            bytes,
            [
                0x01, 0x00, 0x08, 0x00, 0x00, 0x1F, 0xFF, 0xA9, 0x26, 0xCC, 0xCB, 0x15, 0x50, 0x00,
                0x52, 0x88, 0x00, 0x00
            ]
        );
        assert_eq!(Metadata::from_bytes(&bytes).unwrap(), metadata);
    }

    /// Every field at the least and at the most that it holds, in every shape of the syntax,
    /// is read back as it was written, and is as long as the widths of Table 10 add up to.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "each shape of the syntax in turn, with its bits"
    )]
    fn metadata_is_read_back_as_it_was_written_over_the_range_of_every_field() {
        let widest = BaseCurve {
            m_p: 0x3FFF,
            m_m: 63,
            m_a: 1023,
            m_b: 1023,
            m_n: 63,
            k1: 1,
            k2: 1,
            k3: 2,
            delta_mode: 7,
            delta: 127,
        };
        let least = BaseCurve {
            m_p: 0,
            m_m: 0,
            m_a: 0,
            m_b: 0,
            m_n: 0,
            k1: 0,
            k2: 0,
            k3: 1,
            delta_mode: 0,
            delta: 0,
        };
        let spline = |mode: u8, most: bool| Spline {
            mode,
            mb: matches!(mode, 0 | 2).then_some(if most { 255 } else { 0 }),
            th: if most { 4095 } else { 0 },
            delta1: if most { 1023 } else { 0 },
            delta2: if most { 1023 } else { 0 },
            strength: if most { 255 } else { 0 },
        };
        let all = Statistics {
            minimum: 4095,
            average: 4095,
            variance: 4095,
            maximum: 4095,
        };
        // (metadata, its bits)
        let cases = [
            (Metadata::of_statistics(Statistics::default()), 58),
            (Metadata::of_statistics(all), 58),
            (
                Metadata {
                    saturation: Some(Vec::new()),
                    ..Metadata::of_statistics(all)
                },
                58 + 3,
            ),
            (
                Metadata {
                    saturation: Some(vec![0, 255, 128, 1, 2, 3, 4]),
                    ..Metadata::of_statistics(all)
                },
                58 + 3 + 7 * 8,
            ),
            (
                // One set with nothing in it: the flag of the sets, their number, the target and
                // the two flags of the set.
                Metadata {
                    tone_mapping: vec![ToneMapping {
                        target: 4095,
                        base: None,
                        splines: Vec::new(),
                    }],
                    ..Metadata::of_statistics(all)
                },
                58 + 1 + 14,
            ),
            (
                // Two sets: a base curve and two splines, of the modes with MB and without; and
                // a base curve and one spline.
                Metadata {
                    tone_mapping: vec![
                        ToneMapping {
                            target: SDR_TARGET,
                            base: Some(widest),
                            splines: vec![spline(0, true), spline(1, true)],
                        },
                        ToneMapping {
                            target: 0,
                            base: Some(least),
                            splines: vec![spline(3, false)],
                        },
                    ],
                    saturation: Some(vec![128, 64]),
                    ..Metadata::of_statistics(Statistics::default())
                },
                58 + 1
                    + (14 + 64 + 1 + (2 + 8 + 40) + (2 + 40))
                    + (14 + 64 + 1 + (2 + 40))
                    + 3
                    + 16,
            ),
            (
                Metadata {
                    tone_mapping: vec![ToneMapping {
                        target: 2633,
                        base: None,
                        splines: vec![spline(2, false), spline(2, true)],
                    }],
                    ..Metadata::of_statistics(all)
                },
                58 + 1 + 14 + 1 + 2 * (2 + 8 + 40),
            ),
        ];
        for (metadata, bits) in cases {
            let bytes = metadata.to_bytes().unwrap();
            assert_eq!(bytes.len(), usize::div_ceil(bits, 8), "{metadata:?}");
            assert_eq!(Metadata::from_bytes(&bytes).unwrap(), metadata);
            // A byte less ends before a field, unless what is cut is the bits after the last.
            let cut = Metadata::from_bytes(&bytes[..bytes.len() - 1]);
            if bits > (bytes.len() - 1) * 8 {
                assert!(matches!(cut, Err(VividError::Truncated(_))), "{metadata:?}");
            }
            // Bytes after it change nothing.
            let mut longer = bytes.clone();
            longer.extend_from_slice(&[0xFF, 0xFF]);
            assert_eq!(Metadata::from_bytes(&longer).unwrap(), metadata);
        }
    }

    #[test]
    fn what_the_syntax_does_not_hold_is_refused_and_nothing_is_written() {
        let wrong = |change: &dyn Fn(&mut Metadata)| {
            let mut metadata = Metadata {
                tone_mapping: vec![ToneMapping {
                    target: 2633,
                    base: Some(base()),
                    splines: vec![Spline {
                        mode: 1,
                        mb: None,
                        th: 0,
                        delta1: 0,
                        delta2: 0,
                        strength: 0,
                    }],
                }],
                saturation: Some(vec![128]),
                ..Metadata::of_statistics(statistics())
            };
            assert!(metadata.to_bytes().is_ok());
            change(&mut metadata);
            assert!(
                matches!(metadata.to_bytes(), Err(VividError::Invalid(_))),
                "{metadata:?}"
            );
        };
        wrong(&|m| m.system_start_code = 0x02);
        wrong(&|m| m.statistics.maximum = 4096);
        wrong(&|m| m.statistics.variance = 0xFFFF);
        wrong(&|m| m.tone_mapping[0].target = 4096);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().m_p = 0x4000);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().m_m = 64);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().m_a = 1024);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().m_b = 1024);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().m_n = 64);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().k1 = 2);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().k2 = 3);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().k3 = 0);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().k3 = 3);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().delta_mode = 8);
        wrong(&|m| m.tone_mapping[0].base.as_mut().unwrap().delta = 128);
        wrong(&|m| m.tone_mapping[0].splines[0].mode = 4);
        wrong(&|m| m.tone_mapping[0].splines[0].mb = Some(1));
        wrong(&|m| m.tone_mapping[0].splines[0].mode = 0);
        wrong(&|m| m.tone_mapping[0].splines[0].th = 4096);
        wrong(&|m| m.tone_mapping[0].splines[0].delta1 = 1024);
        wrong(&|m| m.tone_mapping[0].splines[0].delta2 = 1024);
        wrong(&|m| {
            let spline = m.tone_mapping[0].splines[0];
            m.tone_mapping[0].splines = vec![spline; 3];
        });
        wrong(&|m| {
            let set = m.tone_mapping[0].clone();
            m.tone_mapping = vec![set.clone(), set.clone(), set];
        });
        wrong(&|m| m.saturation = Some(vec![0; 8]));
    }

    #[test]
    fn a_payload_of_another_provider_or_version_is_not_read_as_hdr_vivid() {
        let metadata = Metadata::of_statistics(statistics());
        let payload = t35(&metadata).unwrap();
        // HDR10+ is of the United States (0xB5), provider 0x003C.
        let mut other = payload.clone();
        other[0] = 0xB5;
        assert!(!is_vivid(&other));
        assert_eq!(from_t35(&other).unwrap(), None);
        let mut provider = payload.clone();
        provider[2] = 0x05;
        assert_eq!(from_t35(&provider).unwrap(), None);
        // Version 2.0 is HDR Vivid's, and is not read as version 1.0.
        let mut later = payload.clone();
        later[4] = 0x06;
        assert!(is_vivid(&later));
        assert_eq!(from_t35(&later).unwrap(), None);
        assert_eq!(from_t35(&payload[..4]).unwrap(), None);
        assert!(matches!(
            from_t35(&payload[..9]),
            Err(VividError::Truncated(_))
        ));
        // A start code that is not known is refused, whatever follows.
        let mut unknown = payload;
        unknown[5] = 0x00;
        assert!(matches!(from_t35(&unknown), Err(VividError::Invalid(_))));
    }

    #[test]
    fn the_statistics_of_a_frame_are_those_of_its_count() {
        // A tenth of the pixels at 5 nits, eight tenths at 100 and a tenth at 1000.
        let (dark, grey, bright) = (
            code_of(pq_value(5.0)),
            code_of(pq_value(100.0)),
            code_of(pq_value(1000.0)),
        );
        let mut counts = vec![0u64; BINS];
        counts[usize::from(dark)] = 100;
        counts[usize::from(grey)] = 800;
        counts[usize::from(bright)] = 100;
        let histogram = Histogram::from_counts(&counts).unwrap();
        let found = Statistics::of(&histogram).unwrap();
        assert_eq!(found.minimum, dark);
        assert_eq!(found.maximum, bright);
        // The tenth and the nine tenths are at the darkest and at the grey.
        assert_eq!(found.variance, grey - dark);
        // The mean is of the light, not of the codes: about 180.5 nits, far above the grey.
        let mean = 0.1 * pq_nits(value_of(dark))
            + 0.8 * pq_nits(value_of(grey))
            + 0.1 * pq_nits(value_of(bright));
        assert_eq!(found.average, code_of(pq_value(mean)));
        assert!(found.average > grey + 200, "{}", found.average);
        assert_eq!(Statistics::of(&Histogram::empty()), None);
        // One flat frame has no spread, and its mean is its code.
        let mut flat = vec![0u64; BINS];
        flat[1000] = 64;
        let flat = Statistics::of(&Histogram::from_counts(&flat).unwrap()).unwrap();
        assert_eq!(
            flat,
            Statistics {
                minimum: 1000,
                average: 1000,
                variance: 0,
                maximum: 1000
            }
        );
    }

    /// 9.2.3 with its presets: `MAX1 = 0.2 × max + 0.4 × 2 × avg + 0.4 × variance`, held from
    /// 0.5081 to the display of the master, and no less than the display that shows it.
    #[test]
    fn max_lum_is_held_between_its_least_and_the_display_of_the_master() {
        let of = |maximum: f64, average: f64, variance: f64| Statistics {
            minimum: 0,
            average: code_of(average),
            variance: code_of(variance),
            maximum: code_of(maximum),
        };
        let master = pq_value(1000.0);
        // 0.2 × 0.7 + 0.8 × 0.3 + 0.4 × 0.5 = 0.58.
        let middle = max_lum(&of(0.7, 0.3, 0.5), master, 0.5);
        assert!((middle - 0.58).abs() < 1e-3, "{middle}");
        // A dark frame is held at 0.5081.
        let dark = max_lum(&of(0.3, 0.1, 0.1), master, 0.5);
        assert!((dark - 0.5081).abs() < 1e-12, "{dark}");
        // A bright frame is held at the display of the master.
        let bright = max_lum(&of(1.0, 0.7, 0.6), master, 0.5);
        assert!((bright - master).abs() < 1e-12, "{bright}");
        // And never below the display that shows it.
        let shown = max_lum(&of(0.3, 0.1, 0.1), master, 0.65);
        assert!((shown - 0.65).abs() < 1e-12, "{shown}");
    }

    /// 9.2.2 with its presets, at the ends and in the middle of its two steps.
    #[test]
    fn the_curve_of_a_display_is_that_of_process_0_of_the_standard() {
        let display = Display {
            max_pq: pq_value(500.0),
            min_pq: 0.0,
        };
        let of = |average: f64| Statistics {
            minimum: 0,
            average: code_of(average),
            variance: 0,
            maximum: 4095,
        };
        for (average, most, m_p) in [
            (0.2, 0.7, 4.0),
            (0.7, 0.7, 3.5),
            (0.45, 0.7, 3.75),
            (0.2, 0.95, 4.6),
            (0.2, 0.825, 4.3),
            (0.45, 0.825, 4.05),
        ] {
            let curve = base_curve_0(&of(average), most, display);
            assert!(
                (curve.m_p - m_p).abs() < 1e-3,
                "{average} {most}: {curve:?}"
            );
            assert_eq!(
                (curve.m_m, curve.m_n, curve.k1, curve.k2, curve.k3, curve.m_b),
                (2.4, 1.0, 1.0, 1.0, 1.0, 0.0)
            );
            // The brightest of the frame is shown at the most of the display, and black as
            // black.
            assert!((curve.at(most) - display.max_pq).abs() < 1e-12);
            assert!(curve.at(0.0).abs() < 1e-12);
            // The curve rises all the way.
            let mut last = -1.0;
            for step in 0..=100 {
                let now = curve.at(most * f64::from(step) / 100.0);
                assert!(now > last);
                last = now;
            }
        }
        // A display that does not show black as 0 has its least as m_b.
        let lifted = Display {
            min_pq: 0.01,
            ..display
        };
        let curve = base_curve_0(&of(0.2), 0.7, lifted);
        assert!((curve.at(0.0) - 0.01).abs() < 1e-12);
        assert!((curve.at(0.7) - display.max_pq).abs() < 1e-12);
    }

    #[test]
    fn a_curve_is_coded_to_the_nearest_of_its_fields_or_refused() {
        let curve = Curve {
            m_p: 4.0,
            m_m: 2.4,
            m_n: 1.0,
            m_a: 0.75,
            m_b: 0.125,
            k1: 1.0,
            k2: 1.0,
            k3: 1.0,
        };
        let coded = curve.coded().unwrap();
        assert_eq!(
            coded,
            BaseCurve {
                m_p: 6553,
                m_m: 24,
                m_a: 767,
                m_b: 512,
                m_n: 10,
                k1: 1,
                k2: 1,
                k3: 1,
                delta_mode: 0,
                delta: 0,
            }
        );
        // The codes say the curve again, to the step of each field.
        let back = coded.curve(1.0);
        assert!((back.m_p - 4.0).abs() < 10.0 / 16383.0);
        assert!((back.m_a - 0.75).abs() < 1.0 / 1023.0);
        assert!((back.m_b - 0.125).abs() < 0.25 / 1023.0);
        assert_eq!((back.m_m, back.m_n), (2.4, 1.0));
        // K3 of 2 is the maximum of the frame.
        let of_maximum = BaseCurve { k3: 2, ..coded };
        assert!((of_maximum.curve(0.8).k3 - 0.8).abs() < 1e-12);
        // The factor is negative of the modes 2 and 6.
        let adjusted = BaseCurve {
            delta_mode: 2,
            delta: 127,
            ..coded
        };
        assert!((adjusted.delta_value() + 1.0).abs() < 1e-12);
        for wrong in [
            Curve { m_p: 10.1, ..curve },
            Curve { m_p: -0.1, ..curve },
            Curve { m_m: 6.4, ..curve },
            Curve { m_a: 1.01, ..curve },
            Curve { m_b: 0.26, ..curve },
            Curve {
                m_n: f64::NAN,
                ..curve
            },
            Curve { k1: 0.5, ..curve },
            Curve { k3: 2.0, ..curve },
        ] {
            assert!(
                matches!(wrong.coded(), Err(VividError::Invalid(_))),
                "{wrong:?}"
            );
        }
    }

    #[test]
    fn a_reference_set_says_the_curve_of_its_display_and_is_refused_for_sdr() {
        let statistics = Statistics {
            minimum: 0,
            average: code_of(0.45),
            variance: code_of(0.3),
            maximum: code_of(pq_value(1000.0)),
        };
        let set = reference_set(&statistics, 1000.0, 500.0).unwrap();
        assert_eq!(set.target, code_of(pq_value(500.0)));
        assert_eq!(set.splines, [] as [Spline; 0]);
        let display = Display {
            max_pq: value_of(set.target),
            min_pq: 0.0,
        };
        let most = max_lum(&statistics, pq_value(1000.0), display.max_pq);
        let wanted = base_curve_0(&statistics, most, display);
        let said = set.base.unwrap().curve(value_of(statistics.maximum));
        assert!((said.m_p - wanted.m_p).abs() < 10.0 / 16383.0);
        assert!((said.m_a - wanted.m_a).abs() < 1.0 / 1023.0);
        // It is written as it is.
        let metadata = Metadata {
            tone_mapping: vec![set],
            ..Metadata::of_statistics(statistics)
        };
        let bytes = metadata.to_bytes().unwrap();
        assert_eq!(Metadata::from_bytes(&bytes).unwrap(), metadata);
        // 100 nits is the code of SDR, whose curve is another's.
        assert_eq!(code_of(pq_value(100.0)), SDR_TARGET + 1);
        assert!(reference_set(&statistics, 1000.0, 99.95).is_err());
    }
}
