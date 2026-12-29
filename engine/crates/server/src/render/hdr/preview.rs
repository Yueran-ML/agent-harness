//! `render.hdr.preview`: what an export of PQ would say of the light of one frame of a
//! timeline, and what the dynamic metadata of HDR Vivid would make of it, for the panel that
//! sets `hdr.vivid` of `render.start`: the light of the frame, its four statistics, the scene
//! that it is in, the curve that a display of each luminance asked for makes of the statistics
//! itself (9.2.2 and 9.2.3 of T/UWA 005.1, [`clavilux_media::vivid`]), and, of sets of
//! parameters that are given, the base curve that they say and whether each is one that the
//! writer takes. Each curve is given as points, so that a page draws it without the formulas.
//! Nothing is written, and nothing of the project changes.
//!
//! # The frame that is measured
//!
//! The frame is drawn off screen as `timeline.thumbnail` and `scopes.statistics` draw theirs
//! ([`crate::probe`]): the scene of the frame, graded, through the output transform of the
//! project. An export measures the frames that it gives its encoder
//! ([`clavilux_media::light`]), and this is not one of them:
//!
//! - it is the R'G'B' of the output as the card has it, in half floats, not the Y'CbCr of 10
//!   bits and 4:2:0 that the encoder takes;
//! - it is small, 270 pixels high unless `height` says more: the statistics are of the whole
//!   picture and hardly move with its size, but the greatest light of a frame is that of its
//!   brightest pixel, and a highlight of a few pixels is dimmer in a small picture than in the
//!   film, since each pixel of the small one is a mean of several. A `height` of the height of
//!   the timeline measures every pixel;
//! - it is the frame of the timeline itself: not scaled to another size of file (with its
//!   bars), nothing burned in, and not a frame mixed of two where the film has another rate.
//!
//! # The scene
//!
//! The scenes are those of the timeline, the frames between two cuts (wherever a clip of
//! picture that is on, of a track that is on, begins or ends); the first scene of an export of
//! a range begins where the range does. With `scene`, the statistics of the scene of the frame
//! are measured too, of no more than [`MOST_SCENE_FRAMES`] frames of it, evenly apart: an export
//! measures every frame. They are kept for the next request of the same scene of the same
//! project.
//!
//! # The curves
//!
//! A curve here is the base curve (formula 16 of the standard) of a display whose most
//! luminance is the target of the set, which uses the parameters as they are (9.2.1, step 4
//! b). What a display does after it is not drawn: the linear and cubic splines of 9.3, those
//! that a display puts in the dark itself and those of the set, and the conversion of 9.4.
//! A set for SDR (the target 2080) is checked and not drawn: its curve is of another process
//! (10.2).

use std::sync::{Arc, Mutex, PoisonError};

use clavilux_media::light::{pq_nits, pq_value, FrameLight, Histogram, BINS};
use clavilux_media::vivid::{
    self, BaseCurve, Curve, Display, Metadata, Spline, Statistics, ToneMapping,
};
use clavilux_model::{resolve, Project};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::{cuts_of, refused, CurveOf, StatisticsOf};
use crate::managed;
use crate::probe::{drawing, Probe};
use crate::rpc::{self, Fault};
use crate::snapshot::Snapshot;

/// How many pixels high the frame is drawn, where the request does not say.
pub const DEFAULT_HEIGHT: u32 = 270;
/// The least and the most pixels high that the frame is drawn.
pub const HEIGHTS: (u32, u32) = (16, 2160);
/// The most frames of a scene that are drawn for its statistics.
pub const MOST_SCENE_FRAMES: i64 = 240;
/// The most displays whose curve is asked for at once.
pub const MOST_TARGETS: usize = 4;
/// How many points a curve is given as, where the request does not say.
const DEFAULT_POINTS: u32 = 65;

/// The params of `render.hdr.preview`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    timeline: String,
    frame: i64,
    #[serde(default = "default_height")]
    height: u32,
    /// Whether the statistics of the scene of the frame are measured too.
    #[serde(default)]
    scene: bool,
    /// The most nits of the displays whose own curve is asked for.
    #[serde(default)]
    targets: Vec<f64>,
    /// How many points each curve is given as.
    #[serde(default = "default_points")]
    points: u32,
    /// The `hdr` of `render.start`, of which `vivid` is looked at.
    #[serde(default)]
    hdr: Option<HdrAsked>,
}

fn default_height() -> u32 {
    DEFAULT_HEIGHT
}

fn default_points() -> u32 {
    DEFAULT_POINTS
}

/// The `hdr` of a request: as `render.start` takes it, but that a number of a set is taken
/// whatever it is, to be said wrong and not refused.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HdrAsked {
    /// The light of the content is of an export: taken, and not looked at.
    #[serde(default)]
    #[allow(dead_code, reason = "taken so that the hdr of render.start is")]
    light: Option<Value>,
    #[serde(default)]
    vivid: Option<VividAsked>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct VividAsked {
    /// Whether it is written is nothing to the preview: taken, and not looked at.
    #[serde(default)]
    #[allow(dead_code, reason = "taken so that the hdr.vivid of render.start is")]
    enabled: Option<bool>,
    #[serde(default)]
    statistics: Option<StatisticsOf>,
    #[serde(default)]
    curve: Option<CurveOf>,
    #[serde(default)]
    targets: Option<Vec<f64>>,
    #[serde(default)]
    sets: Option<Vec<SetAsked>>,
    #[serde(default)]
    saturation: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetAsked {
    target: i64,
    #[serde(default)]
    base: Option<BaseAsked>,
    #[serde(default)]
    splines: Vec<SplineAsked>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BaseAsked {
    m_p: i64,
    m_m: i64,
    m_a: i64,
    m_b: i64,
    m_n: i64,
    k1: i64,
    k2: i64,
    k3: i64,
    #[serde(default)]
    delta_mode: i64,
    #[serde(default)]
    delta: i64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SplineAsked {
    mode: i64,
    #[serde(default)]
    mb: Option<i64>,
    th: i64,
    delta1: i64,
    delta2: i64,
    strength: i64,
}

impl Request {
    /// The params of `render.hdr.preview`.
    ///
    /// # Errors
    /// They are not what it takes; or the height, the number of points or the displays are
    /// more or fewer than it draws (`-32602`, `{"reason": "height" | "points" | "targets"}`).
    pub fn read(params: Option<&RawValue>) -> Result<Request, Fault> {
        let request: Request = rpc::params(
            "render.hdr.preview",
            r#"{"timeline": "t1", "frame": 0, "height"?: 270, "scene"?: false, "targets"?: [500], "points"?: 65, "hdr"?: {"vivid"?: {…}}}"#,
            params,
        )?;
        let wrong = |reason: &str, message: String| {
            Err(Fault::params(message).with_data(json!({ "reason": reason })))
        };
        if !(HEIGHTS.0..=HEIGHTS.1).contains(&request.height) {
            return wrong(
                "height",
                format!(
                    "the frame is drawn from {} to {} pixels high, not {}",
                    HEIGHTS.0, HEIGHTS.1, request.height
                ),
            );
        }
        if !(2..=257).contains(&request.points) {
            return wrong(
                "points",
                format!(
                    "a curve is given as 2 to 257 points, not {}",
                    request.points
                ),
            );
        }
        if request.targets.len() > MOST_TARGETS {
            return wrong(
                "targets",
                format!("the curves of no more than {MOST_TARGETS} displays are asked for at once"),
            );
        }
        Ok(request)
    }

    fn vivid(&self) -> Option<&VividAsked> {
        self.hdr.as_ref().and_then(|hdr| hdr.vivid.as_ref())
    }
}

/// What is wrong with what a request says of HDR Vivid: the field, by its path in
/// `hdr.vivid`; why, for a program (`range`, `reserved`, `mb`, `count`, `curve`, `syntax`);
/// and why, for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wrong {
    field: String,
    reason: &'static str,
    message: String,
}

impl Wrong {
    fn told(&self) -> Value {
        json!({"field": self.field, "reason": self.reason, "message": self.message})
    }
}

/// Say a field wrong where its value is none of the codes that its `bits` bits hold.
fn held(wrong: &mut Vec<Wrong>, field: String, name: &str, value: i64, bits: u32) {
    let most = (1i64 << bits) - 1;
    if !(0..=most).contains(&value) {
        wrong.push(Wrong {
            field,
            reason: "range",
            message: format!("{name} is {value}: its {bits} bits hold 0 to {most}"),
        });
    }
}

/// What is wrong with set `index` of the sets given: each field that the writer would refuse
/// ([`Metadata::check`]).
#[allow(
    clippy::too_many_lines,
    reason = "each field of a set in turn, as the syntax has them"
)]
fn set_wrongs(index: usize, set: &SetAsked) -> Vec<Wrong> {
    let mut wrong = Vec::new();
    let at = |field: &str| format!("sets[{index}].{field}");
    held(
        &mut wrong,
        at("target"),
        "targeted_system_display_maximum_luminance_pq",
        set.target,
        12,
    );
    if let Some(base) = &set.base {
        for (field, name, value, bits) in [
            ("m_p", "base_param_m_p", base.m_p, 14),
            ("m_m", "base_param_m_m", base.m_m, 6),
            ("m_a", "base_param_m_a", base.m_a, 10),
            ("m_b", "base_param_m_b", base.m_b, 10),
            ("m_n", "base_param_m_n", base.m_n, 6),
            (
                "delta_mode",
                "base_param_Delta_enable_mode",
                base.delta_mode,
                3,
            ),
            ("delta", "base_param_enable_Delta", base.delta, 7),
        ] {
            held(&mut wrong, at(&format!("base.{field}")), name, value, bits);
        }
        for (field, name, value) in [
            ("k1", "base_param_K1", base.k1),
            ("k2", "base_param_K2", base.k2),
        ] {
            if !(0..=1).contains(&value) {
                wrong.push(Wrong {
                    field: at(&format!("base.{field}")),
                    reason: "reserved",
                    message: format!("{name} is {value}: it is 0 or 1, and more is reserved"),
                });
            }
        }
        if !matches!(base.k3, 1 | 2) {
            wrong.push(Wrong {
                field: at("base.k3"),
                reason: "reserved",
                message: format!(
                    "base_param_K3 is {}: it is 1, or 2 for the maximum of the frame, and \
                     anything else is reserved",
                    base.k3
                ),
            });
        }
    }
    if set.splines.len() > 2 {
        wrong.push(Wrong {
            field: at("splines"),
            reason: "count",
            message: "a set of parameters has no more than two intervals of cubic spline".into(),
        });
    }
    for (number, spline) in set.splines.iter().enumerate() {
        let of = |field: &str| at(&format!("splines[{number}].{field}"));
        for (field, name, value, bits) in [
            ("mode", "3Spline_TH_enable_mode", spline.mode, 2),
            ("th", "3Spline_TH_enable", spline.th, 12),
            ("delta1", "3Spline_TH_enable_Delta1", spline.delta1, 10),
            ("delta2", "3Spline_TH_enable_Delta2", spline.delta2, 10),
            ("strength", "3Spline_enable_Strength", spline.strength, 8),
        ] {
            held(&mut wrong, of(field), name, value, bits);
        }
        let carries = matches!(spline.mode, 0 | 2);
        match (carries, spline.mb) {
            (true, Some(mb)) => held(&mut wrong, of("mb"), "3Spline_TH_enable_MB", mb, 8),
            (true, None) => wrong.push(Wrong {
                field: of("mb"),
                reason: "mb",
                message: "3Spline_TH_enable_MB is carried of the modes 0 and 2: it is missing"
                    .into(),
            }),
            (false, Some(_)) => wrong.push(Wrong {
                field: of("mb"),
                reason: "mb",
                message: format!(
                    "3Spline_TH_enable_MB is carried of the modes 0 and 2, and of no other: the \
                     mode is {}",
                    spline.mode
                ),
            }),
            (false, None) => {}
        }
    }
    wrong
}

/// The set as the codes of the stream; none where a number of it is no code of its field.
fn tone_mapping(set: &SetAsked) -> Option<ToneMapping> {
    let wide = |value: i64| u16::try_from(value).ok();
    let narrow = |value: i64| u8::try_from(value).ok();
    let base = match &set.base {
        Some(base) => Some(BaseCurve {
            m_p: wide(base.m_p)?,
            m_m: narrow(base.m_m)?,
            m_a: wide(base.m_a)?,
            m_b: wide(base.m_b)?,
            m_n: narrow(base.m_n)?,
            k1: narrow(base.k1)?,
            k2: narrow(base.k2)?,
            k3: narrow(base.k3)?,
            delta_mode: narrow(base.delta_mode)?,
            delta: narrow(base.delta)?,
        }),
        None => None,
    };
    let mut splines = Vec::with_capacity(set.splines.len());
    for spline in &set.splines {
        splines.push(Spline {
            mode: narrow(spline.mode)?,
            mb: match spline.mb {
                Some(mb) => Some(narrow(mb)?),
                None => None,
            },
            th: wide(spline.th)?,
            delta1: wide(spline.delta1)?,
            delta2: wide(spline.delta2)?,
            strength: narrow(spline.strength)?,
        });
    }
    Some(ToneMapping {
        target: wide(set.target)?,
        base,
        splines,
    })
}

/// What is wrong with what the request says of HDR Vivid beside the fields of its sets: a
/// curve without what it is made of, or what is of another curve; more sets or gains than
/// the syntax has; a gain that is no code of 8 bits. As `render.start` refuses them.
fn vivid_wrongs(vivid: &VividAsked) -> Vec<Wrong> {
    let mut wrong = Vec::new();
    let curve = vivid.curve.unwrap_or(CurveOf::Display);
    let mut say = |field: &str, reason: &'static str, message: &str| {
        wrong.push(Wrong {
            field: field.to_owned(),
            reason,
            message: message.to_owned(),
        });
    };
    match (&vivid.targets, curve) {
        (Some(targets), CurveOf::Base) => {
            let fit = matches!(targets.len(), 1 | 2)
                && targets
                    .iter()
                    .all(|nits| nits.is_finite() && *nits > 100.0 && *nits <= 10_000.0)
                && targets.first() != targets.get(1);
            if !fit {
                say(
                    "targets",
                    "range",
                    "one or two displays, each of more than 100 and no more than 10000 nits, \
                     and no display twice",
                );
            }
        }
        (None, CurveOf::Base) => say(
            "targets",
            "count",
            "the curve base is of one or two displays",
        ),
        (Some(_), _) => say(
            "targets",
            "curve",
            "the displays are those of the curve base",
        ),
        (None, _) => {}
    }
    match (&vivid.sets, curve) {
        (Some(sets), CurveOf::Given) if matches!(sets.len(), 1 | 2) => {}
        (_, CurveOf::Given) => say(
            "sets",
            "count",
            "the curve given is of one or two sets of tone mapping parameters",
        ),
        (Some(_), _) => say(
            "sets",
            "curve",
            "the sets of parameters are those of the curve given",
        ),
        (None, _) => {}
    }
    if let Some(gains) = &vivid.saturation {
        if gains.len() > 7 {
            say(
                "saturation",
                "count",
                "metadata has no more than seven gains of colour saturation",
            );
        }
        for (index, gain) in gains.iter().enumerate() {
            held(
                &mut wrong,
                format!("saturation[{index}]"),
                "color_saturation_enable_gain",
                *gain,
                8,
            );
        }
    }
    wrong
}

/// A number kept to `places` decimals, as it is told.
fn kept(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

/// A level of light as it is told: the code of 12 bits, the value of PQ and the nits.
fn level(code: u16) -> Value {
    let value = vivid::value_of(code);
    json!({"code": code, "pq": kept(value, 6), "nits": kept(pq_nits(value), 3)})
}

/// The four statistics as they are told. The variance is a width of PQ, and has no nits.
fn statistics_told(statistics: Statistics) -> Value {
    json!({
        "minimum": level(statistics.minimum),
        "average": level(statistics.average),
        "variance": {
            "code": statistics.variance,
            "pq": kept(vivid::value_of(statistics.variance), 6),
        },
        "maximum": level(statistics.maximum),
    })
}

/// A base curve as the codes of the stream, as `hdr.vivid.sets` of `render.start` takes it.
fn base_told(base: &BaseCurve) -> Value {
    json!({
        "m_p": base.m_p, "m_m": base.m_m, "m_a": base.m_a, "m_b": base.m_b, "m_n": base.m_n,
        "k1": base.k1, "k2": base.k2, "k3": base.k3,
        "delta_mode": base.delta_mode, "delta": base.delta,
    })
}

/// The parameters of a curve as numbers.
fn values_told(curve: &Curve) -> Value {
    json!({
        "m_p": kept(curve.m_p, 6), "m_m": kept(curve.m_m, 6), "m_a": kept(curve.m_a, 6),
        "m_b": kept(curve.m_b, 6), "m_n": kept(curve.m_n, 6),
        "k1": kept(curve.k1, 6), "k2": kept(curve.k2, 6), "k3": kept(curve.k3, 6),
    })
}

/// A curve as `count` points from black to the light `upto` (in PQ), evenly apart in PQ: what
/// goes in and what comes out, each in PQ and in nits. None where the curve has no number at
/// one of them.
fn points_of(curve: &Curve, upto: f64, count: u32) -> Option<Vec<Value>> {
    let mut points = Vec::with_capacity(count as usize);
    for at in 0..count {
        let light = upto * f64::from(at) / f64::from(count.max(2) - 1);
        let out = curve.at(light);
        if !out.is_finite() {
            return None;
        }
        points.push(json!({
            "in": kept(light, 6),
            "out": kept(out, 6),
            "in_nits": kept(pq_nits(light), 3),
            "out_nits": kept(pq_nits(out), 3),
        }));
    }
    Some(points)
}

/// What a display of the target `target` (the code of 12 bits of its most luminance) makes of
/// `statistics` itself, of a film mastered for `mastering` nits: `max_lum` of the frame for
/// it, and its base curve as the codes that a file would carry, as numbers and as points.
fn reference(
    statistics: Statistics,
    mastering: f64,
    (target, nits): (u16, f64),
    count: u32,
) -> Value {
    let display = Display {
        max_pq: vivid::value_of(target),
        min_pq: 0.0,
    };
    let most = vivid::max_lum(&statistics, pq_value(mastering), display.max_pq);
    let curve = vivid::base_curve_0(&statistics, most, display);
    let mut told = json!({
        "target": target,
        "target_nits": kept(nits, 3),
        "max_lum": {"pq": kept(most, 6), "nits": kept(pq_nits(most), 3)},
    });
    match curve.coded() {
        Ok(base) => {
            // As the codes say it: what a file would carry, and a display would read.
            let said = base.curve(vivid::value_of(statistics.maximum));
            told["base"] = base_told(&base);
            told["values"] = values_told(&said);
            told["points"] = json!(points_of(&said, most, count));
        }
        Err(error) => told["fault"] = json!(error.to_string()),
    }
    told
}

/// The curve of a display of `nits` asked for by its nits; a fault where it is none that a
/// curve is made for.
fn reference_of_nits(statistics: Statistics, mastering: f64, nits: f64, count: u32) -> Value {
    if !(nits.is_finite() && nits > 100.0 && nits <= 10_000.0) {
        return json!({
            "target_nits": if nits.is_finite() { json!(nits) } else { Value::Null },
            "fault": "a curve is made for a display of more than 100 and no more than 10000 nits",
        });
    }
    let target = vivid::code_of(pq_value(nits));
    reference(statistics, mastering, (target, nits), count)
}

/// Set `index` of the sets given, as it is told: its target, what is wrong with it, and,
/// where nothing is, the curve that it says and the one that its display would make itself.
fn set_told(
    index: usize,
    set: &SetAsked,
    statistics: Statistics,
    mastering: f64,
    count: u32,
) -> (Value, Vec<Wrong>) {
    let mut wrong = set_wrongs(index, set);
    let mut told = json!({"target": set.target, "sdr": set.target == i64::from(vivid::SDR_TARGET)});
    let Some(coded) = tone_mapping(set).filter(|_| wrong.is_empty()) else {
        told["faults"] = json!(wrong.iter().map(Wrong::told).collect::<Vec<_>>());
        return (told, wrong);
    };
    let nits = pq_nits(vivid::value_of(coded.target));
    told["target_nits"] = json!(kept(nits, 3));
    if coded.target != vivid::SDR_TARGET {
        let own = reference(statistics, mastering, (coded.target, nits), count);
        // The curve of the set: its base curve; or, of a set without one, the display's own.
        match &coded.base {
            Some(base) => {
                let display = vivid::value_of(coded.target);
                let most = vivid::max_lum(&statistics, pq_value(mastering), display);
                let curve = base.curve(vivid::value_of(statistics.maximum));
                told["values"] = values_told(&curve);
                told["delta"] = json!(kept(base.delta_value(), 6));
                match points_of(&curve, most, count) {
                    Some(points) => told["points"] = json!(points),
                    None => wrong.push(Wrong {
                        field: format!("sets[{index}].base"),
                        reason: "curve",
                        message: "the base curve of these parameters has no value at some light"
                            .into(),
                    }),
                }
            }
            None => told["points"] = own["points"].clone(),
        }
        told["reference"] = own;
    }
    told["faults"] = json!(wrong.iter().map(Wrong::told).collect::<Vec<_>>());
    (told, wrong)
}

/// The scene of a frame: which it is, counted from 0, its first frame and the frame after its
/// last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scene {
    index: usize,
    from: i64,
    to: i64,
}

/// The scene of `frame` of a timeline of `duration` frames whose scenes after the first begin
/// at `cuts`.
fn scene_at(cuts: &[i64], frame: i64, duration: i64) -> Scene {
    let index = cuts.partition_point(|cut| *cut <= frame);
    Scene {
        index,
        from: index
            .checked_sub(1)
            .and_then(|before| cuts.get(before))
            .copied()
            .unwrap_or(0),
        to: cuts.get(index).copied().unwrap_or(duration),
    }
}

/// The frames of a scene that are drawn for its statistics: all of them, or, of a scene of
/// more than [`MOST_SCENE_FRAMES`], that many evenly apart, from its first.
fn scene_frames(scene: Scene) -> Vec<i64> {
    let length = (scene.to - scene.from).max(0);
    let step = (length + MOST_SCENE_FRAMES - 1)
        .div_euclid(MOST_SCENE_FRAMES)
        .max(1);
    (0..length)
        .step_by(usize::try_from(step).unwrap_or(1))
        .map(|at| scene.from + at)
        .collect()
}

/// The count of a frame read back as half floats, R', G', B' and A of each pixel, of the
/// output of PQ: each pixel by the greatest of its R', G' and B', kept from 0 to 1. None where
/// there is no pixel.
fn count_of(floats: &[f32]) -> Option<Histogram> {
    let mut counts = vec![0u64; BINS];
    for [red, green, blue, _] in floats.as_chunks::<4>().0 {
        let most = f64::from(red.max(*green).max(*blue)).clamp(0.0, 1.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a code from 0 to 4095; what is no number is 0"
        )]
        let code = (most * 4095.0).round() as usize;
        counts[code.min(BINS - 1)] += 1;
    }
    Histogram::from_counts(&counts).filter(|histogram| histogram.pixels() > 0)
}

/// Draw a frame of the timeline off screen, `height` pixels high, and count it: its count,
/// and the size that it was drawn at.
fn counted(
    probe: &Probe,
    project: &Arc<Project>,
    timeline: &str,
    frame: i64,
    height: u32,
) -> Result<(Histogram, (u32, u32)), Fault> {
    let (drawn, _) = probe.draw_small(project, timeline, frame, None, height)?;
    let floats = drawn
        .target
        .read_floats()
        .map_err(|error| drawing(&error.to_string()))?;
    let histogram = count_of(&floats).ok_or_else(|| drawing("the frame drawn has no pixel"))?;
    Ok((histogram, drawn.target.size()))
}

/// Which statistics of a scene are kept: those of a scene of a timeline of a project at a
/// revision, drawn at a height.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SceneKey {
    revision: u64,
    timeline: String,
    scene: Scene,
    height: u32,
}

/// The statistics of a scene, and of how many of its frames they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneFound {
    statistics: Statistics,
    drawn: usize,
}

/// The statistics of the scene measured last, for the requests that follow the playhead
/// through it.
static KEPT: Mutex<Vec<(SceneKey, SceneFound)>> = Mutex::new(Vec::new());

/// The statistics of a scene: kept from the request before where it asked for the same scene,
/// else of its frames drawn and counted together ([`scene_frames`]).
fn scene_statistics(
    probe: &Probe,
    project: &Arc<Project>,
    key: SceneKey,
    cancelled: &dyn Fn() -> bool,
) -> Result<SceneFound, Fault> {
    let before = KEPT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(of, _)| *of == key)
        .map(|(_, found)| *found);
    if let Some(found) = before {
        return Ok(found);
    }
    let frames = scene_frames(key.scene);
    let mut sum = Histogram::empty();
    for frame in &frames {
        if cancelled() {
            return Err(
                Fault::params("HDR preview cancelled").with_data(json!({"reason":"cancelled"}))
            );
        }
        let (histogram, _) = counted(probe, project, &key.timeline, *frame, key.height)?;
        sum.add(&histogram);
    }
    let statistics =
        Statistics::of(&sum).ok_or_else(|| drawing("the scene of the frame has no frame"))?;
    let found = SceneFound {
        statistics,
        drawn: frames.len(),
    };
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() >= 8 {
        kept.remove(0);
    }
    kept.push((key, found));
    Ok(found)
}

/// What was measured for a request.
#[derive(Clone, Debug)]
struct Measured {
    /// The size that the frame was drawn at.
    size: (u32, u32),
    light: FrameLight,
    statistics: Statistics,
    scene: Scene,
    of_scene: Option<SceneFound>,
}

/// The decades of nits of an axis of light, each with its place in PQ.
fn axis() -> Vec<Value> {
    [0.01, 0.1, 1.0, 10.0, 100.0, 1000.0, 10_000.0]
        .iter()
        .map(|nits| json!({"nits": nits, "pq": kept(pq_value(*nits), 6)}))
        .collect()
}

/// The answer to a request, of what was measured for it, of a film mastered for `mastering`
/// nits.
fn answer(request: &Request, measured: &Measured, mastering: f64) -> Value {
    let vivid = request.vivid();
    // The curves are made of the statistics that the film would carry: those of the scene
    // where it is asked for them, and they were measured.
    let by_scene = vivid.is_some_and(|vivid| vivid.statistics == Some(StatisticsOf::Scene));
    let (basis, statistics) = match measured.of_scene.filter(|_| by_scene) {
        Some(found) => ("scene", found.statistics),
        None => ("frame", measured.statistics),
    };
    // The displays asked for; else those of the curve base.
    let asked: &[f64] = if request.targets.is_empty() {
        vivid
            .and_then(|vivid| vivid.targets.as_deref())
            .unwrap_or(&[])
    } else {
        &request.targets
    };
    let references: Vec<Value> = asked
        .iter()
        .take(MOST_TARGETS)
        .map(|nits| reference_of_nits(statistics, mastering, *nits, request.points))
        .collect();
    let mut wrong = vivid.map(vivid_wrongs).unwrap_or_default();
    let mut sets = Vec::new();
    let mut coded = Vec::new();
    for (index, set) in vivid
        .and_then(|vivid| vivid.sets.as_deref())
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let (told, wrongs) = set_told(index, set, statistics, mastering, request.points);
        sets.push(told);
        wrong.extend(wrongs);
        coded.extend(tone_mapping(set));
    }
    // What the writer itself says of it all, where nothing was found wrong: the two agree, or
    // the request is said wrong by the writer's word.
    if wrong.is_empty() {
        let gains = vivid.and_then(|vivid| vivid.saturation.as_ref());
        let whole = Metadata {
            system_start_code: vivid::SYSTEM_START_CODE,
            statistics,
            tone_mapping: coded.into_iter().take(2).collect(),
            saturation: gains.map(|gains| {
                gains
                    .iter()
                    .map(|gain| u8::try_from(*gain).unwrap_or(u8::MAX))
                    .collect()
            }),
        };
        if let Err(error) = whole.check() {
            wrong.push(Wrong {
                field: "sets".into(),
                reason: "syntax",
                message: error.to_string(),
            });
        }
    }
    let mut scene = json!({
        "index": measured.scene.index,
        "from": measured.scene.from,
        "to": measured.scene.to,
    });
    if let Some(found) = &measured.of_scene {
        scene["statistics"] = statistics_told(found.statistics);
        scene["drawn"] = json!(found.drawn);
    }
    json!({
        "timeline": request.timeline,
        "frame": request.frame,
        "width": measured.size.0,
        "height": measured.size.1,
        "mastering_nits": mastering,
        "light": {
            "max": kept(measured.light.most, 3),
            "average": kept(measured.light.mean, 3),
        },
        "statistics": statistics_told(measured.statistics),
        "scene": scene,
        "basis": basis,
        "axis": axis(),
        "references": references,
        "sets": sets,
        "faults": wrong.iter().map(Wrong::told).collect::<Vec<_>>(),
        "valid": wrong.is_empty(),
    })
}

/// What `request` asks of `project` at `revision`: see the module. This blocks: every frame
/// that it measures is drawn off screen and read back.
///
/// # Errors
/// The colour management of the project cannot say its output (`-32001`, `color`); its
/// output is not of PQ (`-32602`, `{"reason": "hdr", "field": "hdr"}`, as `render.start`
/// refuses `hdr`); the timeline is not there (`missing`) or has no such frame
/// (`out_of_range`); or a frame cannot be drawn or read (`-32004`, `draw`).
#[cfg(test)]
pub fn preview(
    probe: &Probe,
    held: &impl Snapshot,
    revision: u64,
    request: &Request,
) -> Result<Value, Fault> {
    preview_while(probe, held, revision, request, &|| false)
}

pub(crate) fn preview_while(
    probe: &Probe,
    held: &impl Snapshot,
    revision: u64,
    request: &Request,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value, Fault> {
    let project = held.project();
    let output = managed::output_of_settings(&project.color).map_err(|message| {
        Fault::new(rpc::REFUSED, format!("colour management: {message}"))
            .with_data(json!({"reason": "color"}))
    })?;
    let Some(hdr) = output.hdr.filter(|hdr| hdr.pq) else {
        return Err(refused(
            "hdr",
            "hdr",
            "render.hdr.preview: the light of the content and HDR Vivid are of a film whose \
             output is of PQ (ST 2084): the output space of the project is another",
        ));
    };
    let timeline = project
        .timelines
        .iter()
        .find(|timeline| timeline.id == request.timeline)
        .ok_or_else(|| {
            Fault::params(format!(
                "there is no timeline {} in the project",
                request.timeline
            ))
            .with_data(json!({"reason": "missing", "timeline": request.timeline}))
        })?;
    let duration = resolve::duration(timeline);
    if !(0..duration).contains(&request.frame) {
        return Err(Fault::params(format!(
            "the timeline has no frame {}: it has {duration} frames",
            request.frame
        ))
        .with_data(json!({"reason": "out_of_range", "frame": request.frame})));
    }
    // The frames are drawn of one project, kept by the pointer that it is shared by: a scene
    // is many frames, and none of them copies it.
    let shared = held.shared();
    let (histogram, size) = counted(
        probe,
        &shared,
        &request.timeline,
        request.frame,
        request.height,
    )?;
    let statistics =
        Statistics::of(&histogram).ok_or_else(|| drawing("the frame drawn has no pixel"))?;
    let scene = scene_at(&cuts_of(timeline, &(0..duration)), request.frame, duration);
    let of_scene = if request.scene {
        let key = SceneKey {
            revision,
            timeline: request.timeline.clone(),
            scene,
            height: request.height,
        };
        Some(scene_statistics(probe, &shared, key, cancelled)?)
    } else {
        None
    };
    let measured = Measured {
        size,
        light: histogram.light(),
        statistics,
        scene,
        of_scene,
    };
    Ok(answer(request, &measured, hdr.peak))
}

#[cfg(test)]
mod tests {
    use clavilux_model::color_management::{Preset, Science};
    use clavilux_model::ColorSettings;

    use super::*;
    use crate::grading::LutPlaces;

    fn read(params: &str) -> Result<Request, Fault> {
        let raw = RawValue::from_string(params.to_owned()).unwrap();
        Request::read(Some(&raw))
    }

    /// A tenth of the pixels at 5 nits, eight tenths at 100 and a tenth at 1000.
    fn statistics() -> Statistics {
        let mut counts = vec![0u64; BINS];
        for (nits, pixels) in [(5.0, 100), (100.0, 800), (1000.0, 100)] {
            counts[usize::from(vivid::code_of(pq_value(nits)))] = pixels;
        }
        Statistics::of(&Histogram::from_counts(&counts).unwrap()).unwrap()
    }

    fn measured(of_scene: Option<SceneFound>) -> Measured {
        let statistics = statistics();
        Measured {
            size: (480, 270),
            light: FrameLight {
                most: 1000.2,
                mean: 180.4,
            },
            statistics,
            scene: Scene {
                index: 1,
                from: 40,
                to: 100,
            },
            of_scene,
        }
    }

    /// A set that says nothing wrong: a base curve, and a spline of each kind of mode.
    fn good_set() -> Value {
        json!({
            "target": 2771,
            "base": {"m_p": 6553, "m_m": 24, "m_a": 900, "m_b": 0, "m_n": 10,
                "k1": 1, "k2": 1, "k3": 1},
            "splines": [
                {"mode": 0, "mb": 200, "th": 600, "delta1": 100, "delta2": 100, "strength": 128},
                {"mode": 1, "th": 3000, "delta1": 10, "delta2": 10, "strength": 0},
            ],
        })
    }

    fn asked(vivid: &Value) -> Request {
        let params = json!({"timeline": "t1", "frame": 50, "hdr": {"vivid": vivid}});
        read(&params.to_string()).unwrap()
    }

    #[test]
    fn a_preview_is_asked_of_a_frame_at_a_height_and_of_displays_within_what_it_draws() {
        let request = read(r#"{"timeline": "t1", "frame": 12}"#).unwrap();
        assert_eq!(
            (request.height, request.points, request.scene),
            (DEFAULT_HEIGHT, 65, false)
        );
        assert_eq!(request.targets.len(), 0);
        let request = read(
            r#"{"timeline": "t1", "frame": 0, "height": 1080, "scene": true, "targets": [500, 300],
                "points": 33, "hdr": {"light": "measure", "vivid": {"enabled": true}}}"#,
        )
        .unwrap();
        assert_eq!((request.height, request.points), (1080, 33));
        assert!(request.scene && request.vivid().is_some());
        for (params, reason) in [
            (
                r#"{"timeline": "t1", "frame": 0, "height": 15}"#,
                Some("height"),
            ),
            (
                r#"{"timeline": "t1", "frame": 0, "height": 2161}"#,
                Some("height"),
            ),
            (
                r#"{"timeline": "t1", "frame": 0, "points": 1}"#,
                Some("points"),
            ),
            (
                r#"{"timeline": "t1", "frame": 0, "points": 258}"#,
                Some("points"),
            ),
            (
                r#"{"timeline": "t1", "frame": 0, "targets": [200, 300, 400, 500, 600]}"#,
                Some("targets"),
            ),
            (r#"{"timeline": "t1"}"#, None),
            (r#"{"timeline": "t1", "frame": 0, "size": 9}"#, None),
            (
                r#"{"timeline": "t1", "frame": 0, "hdr": {"vivid": {"curve": "auto"}}}"#,
                None,
            ),
            (
                r#"{"timeline": "t1", "frame": 0, "hdr": {"vivid": {"sets": [{}]}}}"#,
                None,
            ),
        ] {
            let fault = read(params).unwrap_err();
            assert_eq!(fault.code, rpc::INVALID_PARAMS, "{params}");
            assert_eq!(
                fault.data.as_ref().map(|data| data["reason"].clone()),
                reason.map(|reason| json!(reason)),
                "{params}"
            );
        }
    }

    #[test]
    fn a_frame_of_floats_is_counted_by_the_greatest_channel_of_each_pixel() {
        // Four pixels: grey, a red brighter than its green and blue, one beyond 1, one below 0.
        let floats = [
            0.5, 0.5, 0.5, 1.0, 0.75, 0.25, 0.1, 1.0, 1.5, 0.2, 0.2, 1.0, -0.5, -0.1, -0.2, 1.0,
        ];
        let histogram = count_of(&floats).unwrap();
        assert_eq!(histogram.pixels(), 4);
        for (code, pixels) in [(2048, 1), (3071, 1), (4095, 1), (0, 1)] {
            assert_eq!(histogram.count(code), pixels, "{code}");
        }
        // What is no number is counted as black, and nothing is no frame.
        let odd = count_of(&[f32::NAN, f32::NAN, f32::NAN, 1.0]).unwrap();
        assert_eq!(odd.count(0), 1);
        assert_eq!(count_of(&[]), None);
        assert_eq!(count_of(&[0.5, 0.5, 0.5]), None);
    }

    #[test]
    fn the_scene_of_a_frame_is_the_frames_between_the_cuts_about_it() {
        let cuts = [40, 100];
        let scene = |frame: i64| scene_at(&cuts, frame, 250);
        assert_eq!(
            scene(0),
            Scene {
                index: 0,
                from: 0,
                to: 40
            }
        );
        assert_eq!(
            scene(39),
            Scene {
                index: 0,
                from: 0,
                to: 40
            }
        );
        assert_eq!(
            scene(40),
            Scene {
                index: 1,
                from: 40,
                to: 100
            }
        );
        assert_eq!(
            scene(249),
            Scene {
                index: 2,
                from: 100,
                to: 250
            }
        );
        assert_eq!(
            scene_at(&[], 7, 250),
            Scene {
                index: 0,
                from: 0,
                to: 250
            }
        );
        // Every frame of a short scene is drawn; of a long one, no more than the most, evenly.
        assert_eq!(scene_frames(scene(40)), (40..100).collect::<Vec<_>>());
        let long = scene_frames(Scene {
            index: 0,
            from: 10,
            to: 1010,
        });
        assert_eq!(long.len(), 200);
        assert_eq!((long[0], long[1], long[199]), (10, 15, 1005));
        let longest = scene_frames(Scene {
            index: 0,
            from: 0,
            to: 241,
        });
        assert_eq!((longest.len(), longest[120]), (121, 240));
        assert_eq!(
            scene_frames(Scene {
                index: 0,
                from: 5,
                to: 5
            }),
            [] as [i64; 0]
        );
    }

    /// Whatever is said wrong here the writer refuses, and what is not it takes: every field
    /// at its ends and beyond them.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "each field of a set in turn, at its ends and beyond them"
    )]
    fn a_set_is_said_wrong_by_the_field_exactly_where_the_writer_would_refuse_it() {
        let wrongs = |set: &Value| {
            let set: SetAsked = serde_json::from_value(set.clone()).unwrap();
            let wrong = set_wrongs(0, &set);
            // The writer's own word, of the set as its codes where it has them.
            let written = tone_mapping(&set).map(|coded| {
                Metadata {
                    tone_mapping: vec![coded],
                    ..Metadata::of_statistics(Statistics::default())
                }
                .check()
            });
            assert_eq!(
                wrong.is_empty(),
                matches!(written, Some(Ok(()))),
                "{set:?}: {wrong:?}"
            );
            wrong
        };
        assert_eq!(wrongs(&good_set()), [] as [Wrong; 0]);
        // A copy of the good set with the field at `path` (its parts joined by points) changed.
        let with = |path: &str, value: Value| {
            let mut set = good_set();
            let mut at = &mut set;
            for part in path.split('.') {
                at = match part.parse::<usize>() {
                    Ok(index) => &mut at[index],
                    Err(_) => &mut at[part],
                };
            }
            *at = value;
            set
        };
        for (path, most) in [
            ("target", 4095),
            ("base.m_p", 16383),
            ("base.m_m", 63),
            ("base.m_a", 1023),
            ("base.m_b", 1023),
            ("base.m_n", 63),
            ("base.delta_mode", 7),
            ("base.delta", 127),
            ("splines.0.mb", 255),
            ("splines.0.th", 4095),
            ("splines.1.delta1", 1023),
            ("splines.1.delta2", 1023),
            ("splines.1.strength", 255),
        ] {
            assert_eq!(wrongs(&with(path, json!(0))), [] as [Wrong; 0], "{path}");
            assert_eq!(wrongs(&with(path, json!(most))), [] as [Wrong; 0], "{path}");
            for beyond in [-1, most + 1, 70_000] {
                let wrong = wrongs(&with(path, json!(beyond)));
                assert_eq!(wrong.len(), 1, "{path} {beyond}");
                assert_eq!(wrong[0].reason, "range", "{path} {beyond}");
            }
        }
        let field = |set: &Value| {
            let wrong = wrongs(set);
            assert_eq!(wrong.len(), 1, "{wrong:?}");
            (wrong[0].field.clone(), wrong[0].reason)
        };
        let named = |field: &str, reason: &'static str| (field.to_owned(), reason);
        assert_eq!(
            field(&with("base.m_p", json!(16384))),
            named("sets[0].base.m_p", "range")
        );
        assert_eq!(
            field(&with("base.k1", json!(2))),
            named("sets[0].base.k1", "reserved")
        );
        assert_eq!(
            field(&with("base.k2", json!(-1))),
            named("sets[0].base.k2", "reserved")
        );
        for reserved in [0, 3, 15] {
            assert_eq!(
                field(&with("base.k3", json!(reserved))),
                named("sets[0].base.k3", "reserved")
            );
        }
        assert_eq!(wrongs(&with("base.k3", json!(2))), [] as [Wrong; 0]);
        // The modes 0 and 2 carry MB, and no other does.
        assert_eq!(
            field(&with("splines.0.mb", Value::Null)),
            named("sets[0].splines[0].mb", "mb")
        );
        assert_eq!(
            field(&with("splines.1.mb", json!(9))),
            named("sets[0].splines[1].mb", "mb")
        );
        assert_eq!(
            field(&with("splines.1.mode", json!(4))),
            named("sets[0].splines[1].mode", "range")
        );
        assert_eq!(wrongs(&with("splines.0.mode", json!(2))), [] as [Wrong; 0]);
        // Three splines are one too many; none at all, and no base curve, are a set.
        let spline = good_set()["splines"][1].clone();
        let three = with("splines", json!([spline.clone(), spline.clone(), spline]));
        assert_eq!(field(&three), named("sets[0].splines", "count"));
        assert_eq!(wrongs(&json!({"target": 2771})), [] as [Wrong; 0]);
    }

    #[test]
    fn what_goes_with_a_curve_is_said_wrong_without_it_as_render_start_refuses_it() {
        let fields = |vivid: Value| -> Vec<(String, &'static str)> {
            let vivid: VividAsked = serde_json::from_value(vivid).unwrap();
            vivid_wrongs(&vivid)
                .into_iter()
                .map(|wrong| (wrong.field, wrong.reason))
                .collect()
        };
        let named = |field: &str, reason: &'static str| vec![(field.to_owned(), reason)];
        let none = [] as [(String, &'static str); 0];
        assert_eq!(fields(json!({})), none);
        assert_eq!(
            fields(json!({"curve": "display", "saturation": [0, 255]})),
            none
        );
        assert_eq!(
            fields(json!({"curve": "base", "targets": [500, 300.5]})),
            none
        );
        assert_eq!(
            fields(json!({"curve": "given", "sets": [good_set()]})),
            none
        );
        assert_eq!(fields(json!({"curve": "base"})), named("targets", "count"));
        for targets in [json!([]), json!([100]), json!([10001]), json!([500, 500])] {
            assert_eq!(
                fields(json!({"curve": "base", "targets": targets})),
                named("targets", "range")
            );
        }
        assert_eq!(fields(json!({"targets": [500]})), named("targets", "curve"));
        assert_eq!(fields(json!({"curve": "given"})), named("sets", "count"));
        assert_eq!(
            fields(json!({"curve": "given", "sets": []})),
            named("sets", "count")
        );
        assert_eq!(
            fields(json!({"sets": [good_set()]})),
            named("sets", "curve")
        );
        assert_eq!(
            fields(json!({"saturation": [1, 2, 3, 4, 5, 6, 7, 8]})),
            named("saturation", "count")
        );
        assert_eq!(
            fields(json!({"saturation": [128, 256, -1]})),
            vec![
                ("saturation[1]".to_owned(), "range"),
                ("saturation[2]".to_owned(), "range")
            ]
        );
    }

    #[test]
    fn the_curve_of_a_display_is_the_set_that_a_file_would_carry_for_it_as_points() {
        let statistics = statistics();
        let told = reference_of_nits(statistics, 1000.0, 500.0, 9);
        let set = vivid::reference_set(&statistics, 1000.0, 500.0).unwrap();
        assert_eq!(told["target"], json!(set.target));
        assert_eq!(told["target_nits"], json!(500.0));
        assert_eq!(told["base"], base_told(&set.base.unwrap()));
        // From black to max_lum, which the curve shows at the most of the display, to the
        // step of the code of m_a.
        let points = told["points"].as_array().unwrap();
        assert_eq!(points.len(), 9);
        assert_eq!(
            (points[0]["in"].clone(), points[0]["out"].clone()),
            (json!(0.0), json!(0.0))
        );
        assert_eq!(points[8]["in"], told["max_lum"]["pq"]);
        let out = points[8]["out"].as_f64().unwrap();
        assert!((out - vivid::value_of(set.target)).abs() < 2e-3, "{out}");
        assert!((points[8]["out_nits"].as_f64().unwrap() - 500.0).abs() < 12.0);
        let rising = points
            .windows(2)
            .all(|two| two[0]["out"].as_f64() < two[1]["out"].as_f64());
        assert!(rising, "{points:?}");
        // A display that is none of HDR has no curve here, and says why.
        for nits in [100.0, 99.0, 10_001.0, f64::NAN] {
            let told = reference_of_nits(statistics, 1000.0, nits, 9);
            assert!(
                told["fault"].is_string() && told["points"].is_null(),
                "{nits}"
            );
        }
    }

    #[test]
    fn the_answer_says_the_light_the_statistics_the_scene_and_the_curves_asked_for() {
        let mut request = read(
            r#"{"timeline": "t1", "frame": 50, "targets": [500, 300], "points": 5,
                "hdr": {"vivid": {"enabled": true}}}"#,
        )
        .unwrap();
        let told = answer(&request, &measured(None), 1000.0);
        assert_eq!(
            (told["timeline"].clone(), told["frame"].clone()),
            (json!("t1"), json!(50))
        );
        assert_eq!(
            (told["width"].clone(), told["height"].clone()),
            (json!(480), json!(270))
        );
        assert_eq!(told["mastering_nits"], json!(1000.0));
        assert_eq!(told["light"], json!({"max": 1000.2, "average": 180.4}));
        let statistics = statistics();
        assert_eq!(
            told["statistics"]["minimum"]["code"],
            json!(statistics.minimum)
        );
        assert_eq!(
            told["statistics"]["maximum"]["code"],
            json!(statistics.maximum)
        );
        assert!((told["statistics"]["maximum"]["nits"].as_f64().unwrap() - 1000.0).abs() < 3.0);
        assert_eq!(
            told["statistics"]["variance"]["code"],
            json!(statistics.variance)
        );
        assert!(told["statistics"]["variance"]["nits"].is_null());
        assert_eq!(told["scene"], json!({"index": 1, "from": 40, "to": 100}));
        assert_eq!(told["basis"], "frame");
        assert_eq!(told["axis"].as_array().unwrap().len(), 7);
        assert_eq!(told["axis"][4]["nits"], json!(100.0));
        let references = told["references"].as_array().unwrap();
        assert_eq!(references.len(), 2);
        assert_eq!(
            references[0],
            reference_of_nits(statistics, 1000.0, 500.0, 5)
        );
        assert_eq!(references[1]["target_nits"], json!(300.0));
        assert_eq!(told["sets"], json!([]));
        assert_eq!(
            (told["faults"].clone(), told["valid"].clone()),
            (json!([]), json!(true))
        );

        // The statistics of the scene are told where they were measured, and the curves are
        // made of them where the film would carry them.
        let flat = Statistics {
            minimum: 1000,
            average: 1000,
            variance: 0,
            maximum: 1000,
        };
        let found = SceneFound {
            statistics: flat,
            drawn: 60,
        };
        let told = answer(&request, &measured(Some(found)), 1000.0);
        assert_eq!(told["scene"]["statistics"], statistics_told(flat));
        assert_eq!(told["scene"]["drawn"], json!(60));
        assert_eq!(told["basis"], "frame");
        request = asked(&json!({"statistics": "scene", "curve": "base", "targets": [500]}));
        let told = answer(&request, &measured(Some(found)), 1000.0);
        assert_eq!(told["basis"], "scene");
        // The displays of the curve base are those whose curve is told, where no other is.
        assert_eq!(
            told["references"],
            json!([reference_of_nits(flat, 1000.0, 500.0, 65)])
        );
        let told = answer(&request, &measured(None), 1000.0);
        assert_eq!(told["basis"], "frame");
    }

    #[test]
    fn a_set_given_is_drawn_as_its_base_curve_and_told_with_the_curve_of_its_display() {
        let statistics = statistics();
        // The set that a display of 500 nits would make itself, given: it says that curve.
        let own = reference_of_nits(statistics, 1000.0, 500.0, 65);
        let given = json!({"target": own["target"], "base": own["base"]});
        let request = asked(&json!({"curve": "given", "sets": [given], "saturation": [128]}));
        let told = answer(&request, &measured(None), 1000.0);
        assert_eq!(
            (told["faults"].clone(), told["valid"].clone()),
            (json!([]), json!(true))
        );
        let set = &told["sets"][0];
        assert_eq!(set["points"], own["points"]);
        assert_eq!(set["values"], own["values"]);
        assert_eq!(set["reference"]["base"], own["base"]);
        assert_eq!(
            (set["sdr"].clone(), set["faults"].clone()),
            (json!(false), json!([]))
        );
        assert!((set["target_nits"].as_f64().unwrap() - 500.0).abs() < 1.0);
        // A set without a base curve leaves it to its display: the curve told is the display's.
        let request = asked(&json!({"curve": "given", "sets": [{"target": own["target"]}]}));
        let told = answer(&request, &measured(None), 1000.0);
        assert_eq!(told["sets"][0]["points"], own["points"]);
        assert!(told["sets"][0]["values"].is_null());
        // A set for SDR is checked, and not drawn.
        let request = asked(&json!({"curve": "given", "sets": [{"target": 2080}]}));
        let told = answer(&request, &measured(None), 1000.0);
        assert_eq!(told["sets"][0]["sdr"], json!(true));
        assert!(told["sets"][0]["points"].is_null() && told["sets"][0]["reference"].is_null());
        assert_eq!(told["valid"], json!(true));
        // What is wrong is told of its set and of the whole, and that set is not drawn.
        let mut bad = good_set();
        bad["base"]["m_p"] = json!(20_000);
        bad["splines"][1]["mb"] = json!(1);
        let request = asked(&json!({"curve": "given", "sets": [good_set(), bad]}));
        let told = answer(&request, &measured(None), 1000.0);
        assert_eq!(told["valid"], json!(false));
        assert!(told["sets"][0]["points"].is_array());
        assert_eq!(told["sets"][0]["faults"], json!([]));
        assert!(told["sets"][1]["points"].is_null());
        let fields: Vec<&str> = told["faults"]
            .as_array()
            .unwrap()
            .iter()
            .map(|fault| fault["field"].as_str().unwrap())
            .collect();
        assert_eq!(fields, ["sets[1].base.m_p", "sets[1].splines[1].mb"]);
        assert_eq!(told["sets"][1]["faults"], told["faults"]);
        assert!(told["faults"][0]["message"]
            .as_str()
            .unwrap()
            .contains("16383"));
        // Parameters whose curve has no number at some light are said wrong, not drawn.
        // With m_n 0, K1 0 and K2 1 the curve divides by nothing at every light.
        let mut flat = good_set();
        flat["splines"] = json!([]);
        flat["base"]["m_n"] = json!(0);
        flat["base"]["k1"] = json!(0);
        flat["base"]["k2"] = json!(1);
        let request = asked(&json!({"curve": "given", "sets": [flat]}));
        let told = answer(&request, &measured(None), 1000.0);
        let reasons: Vec<&str> = told["faults"]
            .as_array()
            .unwrap()
            .iter()
            .map(|fault| fault["reason"].as_str().unwrap())
            .collect();
        assert_eq!(reasons, ["curve"]);
        assert!(told["sets"][0]["points"].is_null());
    }

    #[test]
    fn a_project_whose_output_is_not_pq_and_a_frame_that_is_not_there_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let probe = Probe::new(
            crate::gpu::Graphics::new(),
            LutPlaces::with_library(dir.path(), vec![]),
        );
        let request = read(r#"{"timeline": "t1", "frame": 0}"#).unwrap();
        // The sample is of SDR: refused as render.start refuses hdr, before anything is drawn.
        let fault = preview(&probe, &Project::sample(), 1, &request).unwrap_err();
        assert_eq!(fault.code, rpc::INVALID_PARAMS);
        assert_eq!(
            fault.data.unwrap(),
            json!({"reason": "hdr", "field": "hdr"})
        );
        // Of PQ: a timeline or a frame that is not there is refused before anything is drawn.
        let mut project = Project::sample();
        project.color = ColorSettings {
            science: Science::YrgbManaged,
            preset: Preset::HdrRec2020,
            output: "Rec.2100 ST2084".into(),
            ..ColorSettings::default()
        };
        let other = read(r#"{"timeline": "t9", "frame": 0}"#).unwrap();
        let fault = preview(&probe, &project, 1, &other).unwrap_err();
        assert_eq!(
            fault.data.unwrap(),
            json!({"reason": "missing", "timeline": "t9"})
        );
        for frame in [-1, 100_000] {
            let beyond = read(&format!(r#"{{"timeline": "t1", "frame": {frame}}}"#)).unwrap();
            let fault = preview(&probe, &project, 1, &beyond).unwrap_err();
            assert_eq!(
                fault.data.unwrap(),
                json!({"reason": "out_of_range", "frame": frame})
            );
        }
    }
}
