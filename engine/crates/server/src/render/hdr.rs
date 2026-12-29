//! The HDR of an export (plan T5): the light of the content of a film of PQ (`MaxCLL` and
//! `MaxFALL` of CTA-861.3), measured of every frame as it is given to the encoder
//! ([`clavilux_media::light`]), and the dynamic metadata of HDR Vivid (T/UWA 005.1,
//! [`clavilux_media::vivid`]) made of the same count of each frame, written into the stream
//! of HEVC as an SEI of each frame and said by a `cuvv` box of the file.
//!
//! # The light of the content
//!
//! Left to itself an export measures while it writes, and the file alone says the light
//! (`clli`), written with its index when it is finished: the stream cannot, since its first
//! frames are written before the last is seen. `hdr.light` of `render.start` has it known
//! before the first frame: given as numbers, or measured in a pass of its own over the whole
//! range (`"measure"`), which draws every frame and writes none. Then the encoder and every
//! frame are given it, and an encoder that writes it into the stream does (the SEI of HEVC,
//! the metadata OBU of AV1). The pass is run for HEVC and AV1, whose streams carry it;
//! `ProRes` and `DNxHR` have nowhere to say it but the file, which says it either way. What
//! was measured of the frames written is told at the end, whatever was written.
//!
//! # HDR Vivid
//!
//! `hdr.vivid` asks for it: of an output of PQ, written as HEVC of 10 bits into MP4 or
//! `QuickTime`; anything else is refused before anything is written. Each frame carries the
//! statistics of its own picture, or, with `"statistics": "scene"`, of its whole scene (the
//! frames between two cuts of the timeline: measured in the pass before the film is written).
//! Its curve is left to the display (`"curve": "display"`: the statistics alone), said
//! outright as the base curve that a display of each of `targets` would make of the statistics
//! itself (`"base"`), or given as the sets of parameters of the syntax (`"given"`). Once the
//! file is whole it is given its `cuvv` box and read back
//! ([`clavilux_media::vivid_check`]): an export whose file does not say what was written of
//! every frame fails.
//!
//! The curve that Appendix A of the standard would choose for a scene is not made: the text
//! that is published does not fix it (see [`clavilux_media::vivid`]).

use std::path::Path;
use std::sync::Arc;

use clavilux_media::light::{ContentMeter, Histogram};
use clavilux_media::vivid::{self, BaseCurve, Metadata, Spline, Statistics, ToneMapping};
use clavilux_media::{
    cuvv, vivid_check, Codec, ContentLight, Hardware, VideoSettings, Writer, YuvMatrix,
};
use clavilux_model::{Project, Timeline, TrackKind};
use serde::Deserialize;
use serde_json::{json, Value};

use super::sound::Container;
use super::{Shot, Worker};
use crate::managed::Output;
use crate::play::sources::Sources;
use crate::rpc::Fault;

// `render.hdr.preview`: what an export would say of the light of one frame, for the panel of
// HDR Vivid.
pub(crate) mod preview;

/// The `hdr` of `render.start`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    /// The light of the content, known before the first frame: `"measure"`, or
    /// `{"max_cll", "max_fall"}`. Left out, it is measured as the film is written.
    #[serde(default)]
    light: Option<LightRequest>,
    /// HDR Vivid.
    #[serde(default)]
    vivid: Option<VividRequest>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
enum LightRequest {
    Word(LightWord),
    Given(GivenLight),
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LightWord {
    Measure,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GivenLight {
    max_cll: u32,
    max_fall: u32,
}

/// The `hdr.vivid` of `render.start`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VividRequest {
    enabled: bool,
    /// `frame` (the default) or `scene`.
    #[serde(default)]
    statistics: Option<StatisticsOf>,
    /// `display` (the default), `base` or `given`.
    #[serde(default)]
    curve: Option<CurveOf>,
    /// Of `base`: the most nits of one or two displays.
    #[serde(default)]
    targets: Option<Vec<f64>>,
    /// Of `given`: one or two sets of parameters, as the codes of the syntax.
    #[serde(default)]
    sets: Option<Vec<SetRequest>>,
    /// The gains of colour saturation, each code / 128: no more than seven.
    #[serde(default)]
    saturation: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum StatisticsOf {
    Frame,
    Scene,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum CurveOf {
    Display,
    Base,
    Given,
}

/// A set of tone mapping parameters of `hdr.vivid.sets`: the fields of the syntax by their
/// codes ([`ToneMapping`]).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetRequest {
    target: u16,
    #[serde(default)]
    base: Option<BaseRequest>,
    #[serde(default)]
    splines: Vec<SplineRequest>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BaseRequest {
    m_p: u16,
    m_m: u8,
    m_a: u16,
    m_b: u16,
    m_n: u8,
    k1: u8,
    k2: u8,
    k3: u8,
    #[serde(default)]
    delta_mode: u8,
    #[serde(default)]
    delta: u8,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SplineRequest {
    mode: u8,
    #[serde(default)]
    mb: Option<u8>,
    th: u16,
    delta1: u16,
    delta2: u16,
    strength: u8,
}

impl From<&SetRequest> for ToneMapping {
    fn from(set: &SetRequest) -> Self {
        ToneMapping {
            target: set.target,
            base: set.base.map(|base| BaseCurve {
                m_p: base.m_p,
                m_m: base.m_m,
                m_a: base.m_a,
                m_b: base.m_b,
                m_n: base.m_n,
                k1: base.k1,
                k2: base.k2,
                k3: base.k3,
                delta_mode: base.delta_mode,
                delta: base.delta,
            }),
            splines: set
                .splines
                .iter()
                .map(|spline| Spline {
                    mode: spline.mode,
                    mb: spline.mb,
                    th: spline.th,
                    delta1: spline.delta1,
                    delta2: spline.delta2,
                    strength: spline.strength,
                })
                .collect(),
        }
    }
}

/// How the light of the content is had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Light {
    /// Measured as the film is written, and said by the file alone.
    Written,
    /// Measured in a pass before the film is written.
    Pass,
    /// Given.
    Given(ContentLight),
}

/// The curve of the metadata of HDR Vivid.
#[derive(Clone, Debug, PartialEq)]
enum Curve {
    /// None: a display makes its own of the statistics.
    Display,
    /// The base curve of a display of each of these nits.
    Base(Vec<f64>),
    /// These sets of parameters, of every frame.
    Given(Vec<ToneMapping>),
}

/// HDR Vivid, as an export writes it.
#[derive(Clone, Debug, PartialEq)]
struct Vivid {
    /// Whether a frame carries the statistics of its scene, not of itself.
    scenes: bool,
    curve: Curve,
    saturation: Option<Vec<u8>>,
}

impl Vivid {
    /// The metadata of a frame of these statistics, of a film mastered for `mastering` nits.
    fn metadata(&self, statistics: Statistics, mastering: f64) -> Result<Metadata, String> {
        let tone_mapping = match &self.curve {
            Curve::Display => Vec::new(),
            Curve::Base(targets) => targets
                .iter()
                .map(|target| vivid::reference_set(&statistics, mastering, *target))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string())?,
            Curve::Given(sets) => sets.clone(),
        };
        Ok(Metadata {
            system_start_code: vivid::SYSTEM_START_CODE,
            statistics,
            tone_mapping,
            saturation: self.saturation.clone(),
        })
    }

    fn curve_name(&self) -> &'static str {
        match self.curve {
            Curve::Display => "display",
            Curve::Base(_) => "base",
            Curve::Given(_) => "given",
        }
    }
}

/// What the pass before the film found: the light of its frames, and the statistics of each
/// scene.
#[derive(Clone, Debug, Default)]
struct Found {
    light: ContentMeter,
    scenes: Vec<Statistics>,
}

/// The HDR of an export: what was asked of it, what it measures as it goes, and what it tells.
#[derive(Debug)]
pub(super) struct Metering {
    /// The matrix of the Y'CbCr of the frames, of an output of PQ with a picture: the light of
    /// nothing else is measured.
    matrix: Option<YuvMatrix>,
    /// The most nits of the display that the film is mastered on.
    mastering: f64,
    light: Light,
    /// Whether the stream of the codec carries the light of the content (HEVC, AV1).
    carried: bool,
    vivid: Option<Vivid>,
    /// The frames of the export, counted from its first, at which a scene after the first
    /// begins.
    cuts: Vec<i64>,
    /// How far the pass before the film is, while it runs: frames done, of how many.
    passing: Option<(i64, i64)>,
    found: Option<Found>,
    /// The light of the frames written.
    meter: ContentMeter,
    /// The metadata of HDR Vivid given of each frame written, in their order.
    written: Vec<Metadata>,
    /// What `render.progress` says of the light and of HDR Vivid, once it is known.
    told: Vec<(&'static str, Value)>,
}

fn refused(reason: &str, field: &str, message: impl Into<String>) -> Fault {
    Fault::params(message).with_data(json!({"reason": reason, "field": field}))
}

impl Metering {
    /// Check the `hdr` of a request against what the export writes, before anything is
    /// written: `output` as the project puts its frames out, `video` the picture of the file
    /// (none of sound alone), `container` its file.
    ///
    /// # Errors
    /// `-32602` with `{"reason": "hdr" | "hdr_light" | "hdr_vivid", "field"}`: `hdr` of an
    /// export that is not of PQ or has no picture; a light that cannot be; HDR Vivid of a
    /// codec, a file or parameters that it cannot be written with.
    pub(super) fn new(
        request: Option<Request>,
        output: &Output,
        video: Option<&VideoSettings>,
        container: Container,
    ) -> Result<Self, Fault> {
        let pq = output.hdr.filter(|hdr| hdr.pq);
        let pictured = video.is_some();
        let mut metering = Metering {
            matrix: pq.filter(|_| pictured).map(|_| output.matrix),
            mastering: pq.map_or(0.0, |hdr| hdr.peak),
            light: Light::Written,
            carried: video.is_some_and(|video| matches!(video.codec, Codec::Hevc | Codec::Av1)),
            vivid: None,
            cuts: Vec::new(),
            passing: None,
            found: None,
            meter: ContentMeter::default(),
            written: Vec::new(),
            told: Vec::new(),
        };
        let Some(request) = request else {
            return Ok(metering);
        };
        let asks_vivid = request.vivid.as_ref().is_some_and(|vivid| vivid.enabled);
        if (request.light.is_some() || asks_vivid) && metering.matrix.is_none() {
            return Err(refused(
                "hdr",
                "hdr",
                "hdr: the light of the content and HDR Vivid are of a film whose output is of \
                 PQ (ST 2084): the output space of the project is another, or the sound is \
                 exported alone",
            ));
        }
        match request.light {
            None => {}
            Some(LightRequest::Word(LightWord::Measure)) => metering.light = Light::Pass,
            Some(LightRequest::Given(given)) => {
                let fits = (1..=10_000).contains(&given.max_cll)
                    && (1..=given.max_cll).contains(&given.max_fall);
                if !fits {
                    return Err(refused(
                        "hdr_light",
                        "light",
                        "hdr.light: max_cll is from 1 to 10000 nits, and max_fall from 1 to \
                         max_cll",
                    ));
                }
                metering.light = Light::Given(ContentLight {
                    max_cll: given.max_cll,
                    max_fall: given.max_fall,
                });
            }
        }
        if let Some(asked) = request.vivid.filter(|vivid| vivid.enabled) {
            metering.vivid = Some(vivid_of(&asked, video, container)?);
        }
        Ok(metering)
    }

    /// The light of the content where it is known before the first frame is written: given,
    /// or found by the pass.
    pub(super) fn known_light(&self) -> Option<ContentLight> {
        match (self.light, &self.found) {
            (Light::Given(light), _) => Some(light),
            (Light::Pass, Some(found)) => Some(found.light.content_light()),
            _ => None,
        }
    }

    /// Whether the film is drawn once before it is written: to measure its light where the
    /// stream carries it, or the statistics of its scenes.
    pub(super) fn vivid(&self) -> bool {
        self.vivid.is_some()
    }

    pub(super) fn wants_pass(&self) -> bool {
        self.matrix.is_some()
            && ((self.light == Light::Pass && self.carried)
                || self.vivid.as_ref().is_some_and(|vivid| vivid.scenes))
    }

    /// Begin a film: what was measured, found and written of the film before it is forgotten.
    fn begin(&mut self) {
        self.cuts.clear();
        self.passing = None;
        self.found = None;
        self.meter = ContentMeter::default();
        self.written.clear();
        self.told.clear();
    }

    /// The scene of frame `frame` of the export, counted from 0.
    fn scene_of(&self, frame: i64) -> usize {
        self.cuts.partition_point(|cut| *cut <= frame)
    }

    /// Measure the frame that is about to be given to `writer`, the next of the film, and give
    /// the writer its metadata of HDR Vivid first where the film has it.
    ///
    /// # Errors
    /// The frame cannot be measured for HDR Vivid, or its metadata cannot be written.
    pub(super) fn frame(
        &mut self,
        writer: &mut Writer,
        shot: &Shot,
        kept: bool,
    ) -> Result<(), String> {
        let Some(matrix) = self.matrix else {
            return Ok(());
        };
        let histogram = histogram_of(shot, kept, matrix);
        if let Some(histogram) = &histogram {
            self.meter.frame(histogram.light());
        }
        let Some(vivid) = &self.vivid else {
            return Ok(());
        };
        let frame = i64::try_from(self.written.len()).unwrap_or(i64::MAX);
        // The statistics of its scene where the pass found them, else its own.
        let of_scene = self
            .found
            .as_ref()
            .filter(|_| vivid.scenes)
            .and_then(|found| found.scenes.get(self.scene_of(frame)).copied());
        let statistics = of_scene
            .or_else(|| histogram.as_ref().and_then(Statistics::of))
            .ok_or("a frame of the export could not be measured for HDR Vivid")?;
        let metadata = vivid.metadata(statistics, self.mastering)?;
        // A film that fell back to another codec (no encoder of HEVC of 10 bits opens here) has
        // nowhere to carry it, and fails here, at its first frame.
        writer.set_vivid(&metadata).map_err(|error| {
            format!(
                "HDR Vivid metadata could not be written (it is carried by HEVC of 10 bits \
                 alone, by an encoder of it that opens on this machine): {error}"
            )
        })?;
        self.written.push(metadata);
        Ok(())
    }

    /// Say the light of the film to its file, before it is finished: what was given or found
    /// by the pass, else what was measured of the frames written.
    ///
    /// # Errors
    /// libav cannot keep it.
    pub(super) fn finish(&mut self, writer: &mut Writer) -> Result<(), String> {
        if self.matrix.is_none() {
            return Ok(());
        }
        let measured = self.meter.content_light();
        let known = self.known_light();
        let said = known.unwrap_or(measured);
        writer
            .set_content_light(said)
            .map_err(|error| format!("the light of the movie could not be said: {error}"))?;
        self.told.push((
            "light",
            json!({
                "max_cll": measured.max_cll,
                "max_fall": measured.max_fall,
                "written": {"max_cll": said.max_cll, "max_fall": said.max_fall},
                // Whether the encoder was given it before the first frame, for the stream.
                "stream": known.is_some(),
            }),
        ));
        Ok(())
    }

    /// Once the file is whole: give it its `cuvv` box and read it back, of a film of HDR Vivid.
    /// `part` is the partial file of the film, not yet given its name.
    ///
    /// # Errors
    /// The box cannot be put into the file; or the file does not say, of every frame in the
    /// order that they are shown in, the metadata that was written of it.
    pub(super) fn close(
        &mut self,
        part: &Path,
        mut progress: impl FnMut(&str, u64, u64) -> std::io::Result<()>,
    ) -> Result<(), String> {
        let Some(vivid) = &self.vivid else {
            return Ok(());
        };
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(part)
            .map_err(|error| error.to_string())?;
        cuvv::patch_reporting(&mut file, |done, total| {
            progress("vivid_patch", done, total)
        })
        .map_err(|error| format!("the film could not be said to be HDR Vivid: {error}"))?;
        file.sync_all().map_err(|error| error.to_string())?;
        let report = vivid_check::check_reporting(&mut file, |done, total| {
            progress("vivid_check", done, total)
        })
        .map_err(|error| format!("the HDR Vivid metadata could not be read back: {error}"))?;
        let mut faults = report.faults(Some(self.written.len()));
        if faults.is_empty() {
            let wrong = report
                .shown()
                .iter()
                .zip(&self.written)
                .position(|(frame, written)| frame.metadata.first() != Some(&Ok(written.clone())));
            if let Some(frame) = wrong {
                faults.push(format!(
                    "frame {frame} of the film carries the metadata of another frame"
                ));
            }
        }
        if !faults.is_empty() {
            return Err(format!(
                "the HDR Vivid metadata of the film is not what was written: {}",
                faults.join("; ")
            ));
        }
        self.told.push((
            "vivid",
            json!({
                "frames": self.written.len(),
                "statistics": if vivid.scenes { "scene" } else { "frame" },
                "curve": vivid.curve_name(),
                // Read back of the file: its box, and the SEI of every frame.
                "verified": true,
            }),
        ));
        Ok(())
    }

    /// Add to a `render.progress` what is known of the light and of HDR Vivid: how far the
    /// pass before the film is, while it runs (`light_pass`); `light` and `vivid` once the
    /// film is written.
    pub(super) fn tell(&self, note: &mut Value) {
        if let Some((frame, frames)) = self.passing {
            note["light_pass"] = json!({"frame": frame, "frames": frames});
        }
        for (name, value) in &self.told {
            note[*name] = value.clone();
        }
    }
}

/// HDR Vivid as `asked`, of the picture and the file of the export.
#[allow(
    clippy::too_many_lines,
    reason = "each thing asked of HDR Vivid in turn"
)]
fn vivid_of(
    asked: &VividRequest,
    video: Option<&VideoSettings>,
    container: Container,
) -> Result<Vivid, Fault> {
    let refuse = |field: &str, message: &str| Err(refused("hdr_vivid", field, message));
    let hevc = video.is_some_and(|video| video.codec == Codec::Hevc && video.bits == 10);
    if !hevc {
        return refuse(
            "codec",
            "hdr.vivid: HDR Vivid metadata is written into HEVC of 10 bits (codec hevc): the \
             standard carries it in HEVC, VVC, AVS2 and AVS3, and not in AV1, ProRes or DNxHR",
        );
    }
    if !matches!(container, Container::Mp4 | Container::Mov) {
        return refuse(
            "path",
            "hdr.vivid: HDR Vivid metadata is written into an .mp4 or a .mov",
        );
    }
    let curve = asked.curve.unwrap_or(CurveOf::Display);
    if asked.targets.is_some() && curve != CurveOf::Base {
        return refuse(
            "targets",
            "hdr.vivid.targets: the displays are those of the curve base",
        );
    }
    if asked.sets.is_some() && curve != CurveOf::Given {
        return refuse(
            "sets",
            "hdr.vivid.sets: the sets of parameters are those of the curve given",
        );
    }
    let curve = match curve {
        CurveOf::Display => Curve::Display,
        CurveOf::Base => {
            let targets = asked.targets.clone().unwrap_or_default();
            let fit = matches!(targets.len(), 1 | 2)
                && targets
                    .iter()
                    .all(|nits| nits.is_finite() && *nits > 100.0 && *nits <= 10_000.0)
                && targets.first() != targets.get(1);
            if !fit {
                return refuse(
                    "targets",
                    "hdr.vivid.targets: one or two displays, each of more than 100 and no more \
                     than 10000 nits, and no display twice (a set of parameters for SDR is not \
                     made)",
                );
            }
            Curve::Base(targets)
        }
        CurveOf::Given => {
            let sets: Vec<ToneMapping> =
                asked.sets.iter().flatten().map(ToneMapping::from).collect();
            if !matches!(sets.len(), 1 | 2) {
                return refuse(
                    "sets",
                    "hdr.vivid.sets: one or two sets of tone mapping parameters",
                );
            }
            Curve::Given(sets)
        }
    };
    let vivid = Vivid {
        scenes: asked.statistics == Some(StatisticsOf::Scene),
        curve,
        saturation: asked.saturation.clone(),
    };
    // What the syntax does not hold is refused now, not at the first frame: the sets and the
    // gains are those of every frame, whatever its statistics.
    let field = if matches!(vivid.curve, Curve::Given(_)) {
        "sets"
    } else {
        "saturation"
    };
    let sample = Metadata {
        system_start_code: vivid::SYSTEM_START_CODE,
        statistics: Statistics::default(),
        tone_mapping: match &vivid.curve {
            Curve::Given(sets) => sets.clone(),
            _ => Vec::new(),
        },
        saturation: vivid.saturation.clone(),
    };
    if let Err(error) = sample.check() {
        return Err(refused("hdr_vivid", field, format!("hdr.vivid: {error}")));
    }
    Ok(vivid)
}

/// The count of the frame read back for the export, as its chroma was read.
fn histogram_of(shot: &Shot, kept: bool, matrix: YuvMatrix) -> Option<Histogram> {
    if kept {
        Histogram::of_native(&shot.native, matrix)
    } else {
        Histogram::of(&shot.picture, matrix)
    }
}

/// The frames of an export of `range` of a timeline, counted from its first, at which a scene
/// after the first begins: wherever a clip of picture that is on, of a track that is on, begins
/// or ends within the range.
fn cuts_of(timeline: &Timeline, range: &std::ops::Range<i64>) -> Vec<i64> {
    let mut cuts: Vec<i64> = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == TrackKind::Video && track.enabled)
        .flat_map(|track| track.clips.iter().filter(|clip| clip.enabled))
        .flat_map(|clip| [clip.start, clip.start + clip.length])
        .filter(|frame| *frame > range.start && *frame < range.end)
        .map(|frame| frame - range.start)
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    cuts
}

impl Worker {
    /// HDR (studio5-vivid). Draw every frame of the range once, writing none, where the export
    /// is to know the light of its content, or the statistics of its scenes, before its first
    /// frame is written; nothing where it is not. `render.progress` says how far it is
    /// (`light_pass`), and `frame` stays 0: no frame is written yet.
    ///
    /// The frames are drawn as the film draws them: the scene of each frame, graded, read back
    /// as the encoder takes it. What the film does to its frames beside that is to be done
    /// here too.
    pub(super) fn light_pass(
        &mut self,
        project: &Arc<Project>,
        timeline: &Timeline,
    ) -> Result<(), String> {
        // Each film begins anew: of an export of each clip as a file of its own, what the film
        // before this one measured and wrote is not this one's.
        self.plan.hdr.begin();
        let Some(matrix) = self.plan.hdr.matrix else {
            return Ok(());
        };
        // The frames of the film at which a scene begins: of a film of another rate than its
        // timeline's, the first that shows a frame of the timeline at or after the cut.
        let frames = self.plan.frames();
        let start = self.plan.range.start;
        let mut cuts = cuts_of(timeline, &self.plan.range).into_iter().peekable();
        let mut begins = Vec::new();
        for number in 0..frames {
            let at = self.plan.shown(number).frame - start;
            while cuts.next_if(|cut| *cut <= at).is_some() {
                begins.push(number);
            }
        }
        begins.dedup();
        self.plan.hdr.cuts = begins;
        if !self.plan.hdr.wants_pass() {
            return Ok(());
        }
        let mut drawing = self.drawing(timeline)?;
        drawing
            .grading
            .update(&drawing.gpu, project, self.plan.timeline);
        let mut sources = Sources::new(Hardware::Auto, Arc::new(|_, _| {}));
        sources.demand(&crate::play::timeline::demand(project, timeline));
        // What models make of its clips is drawn as the film draws it (video spec §7.8).
        sources.set_video(self.video.clone(), crate::video_ai::draw::Wanted::Export);
        let mut shot = Shot::default();
        let mut found = Found::default();
        // The index of the timeline, made once for all the frames of the pass.
        let indexed = clavilux_model::resolve::Indexed::of(timeline);
        // The count of the scene that is being drawn, and which scene it is.
        let mut scene_count = (Histogram::empty(), 0usize);
        let passed = 'pass: {
            for done in 0..frames {
                if let Err(error) = self.cancelled() {
                    break 'pass Err(error);
                }
                self.plan.hdr.passing = Some((done, frames));
                self.tell("running");
                // The very frame that the film is given, by the function that gives it.
                let kept = match self.frame_of(&mut drawing, &indexed, &sources, done, &mut shot) {
                    Ok(kept) => kept,
                    Err(error) => break 'pass Err(error),
                };
                let Some(histogram) = histogram_of(&shot, kept, matrix) else {
                    break 'pass Err("a frame of the export could not be measured".to_owned());
                };
                found.light.frame(histogram.light());
                let scene_now = self.plan.hdr.scene_of(done);
                if scene_now != scene_count.1 {
                    found
                        .scenes
                        .push(Statistics::of(&scene_count.0).unwrap_or_default());
                    scene_count = (Histogram::empty(), scene_now);
                }
                scene_count.0.add(&histogram);
                std::thread::yield_now();
            }
            Ok(())
        };
        // However the pass ended, it is over: a progress told after it, the last of an export
        // that failed or was cancelled in it too, says nothing of how far it was.
        self.plan.hdr.passing = None;
        passed?;
        found
            .scenes
            .push(Statistics::of(&scene_count.0).unwrap_or_default());
        self.plan.hdr.found = Some(found);
        // The next progress is told at once: the pass is over.
        self.told = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managed::Hdr;
    use clavilux_media::Quality;
    use clavilux_model::Rate;

    fn pq() -> Output {
        Output {
            primaries: 9,
            transfer: 16,
            matrix_code: 9,
            matrix: YuvMatrix::Bt2020,
            hdr: Some(Hdr {
                pq: true,
                peak: 1000.0,
                primaries: [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
                white: [0.3127, 0.329],
                min_nits: 0.0001,
            }),
            ..Output::default()
        }
    }

    fn hlg() -> Output {
        let mut output = pq();
        output.transfer = 18;
        if let Some(hdr) = &mut output.hdr {
            hdr.pq = false;
        }
        output
    }

    fn picture(codec: Codec, bits: u8) -> VideoSettings {
        VideoSettings {
            codec,
            width: 64,
            height: 36,
            rate: Rate { num: 24, den: 1 },
            bits,
            quality: Quality::High,
        }
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "a request as a plan takes it, which may be none"
    )]
    fn asked(json: Value) -> Option<Request> {
        Some(serde_json::from_value(json).unwrap())
    }

    /// What a request is refused with: its reason and its field.
    fn refusal(
        json: Value,
        output: &Output,
        video: Option<&VideoSettings>,
        container: Container,
    ) -> (String, String) {
        let fault = Metering::new(asked(json), output, video, container).unwrap_err();
        let data = fault.data.unwrap();
        (
            data["reason"].as_str().unwrap().to_owned(),
            data["field"].as_str().unwrap().to_owned(),
        )
    }

    #[test]
    fn an_export_without_hdr_measures_the_light_of_pq_as_it_always_did() {
        let hevc = picture(Codec::Hevc, 10);
        let metering = Metering::new(None, &pq(), Some(&hevc), Container::Mp4).unwrap();
        assert_eq!(metering.matrix, Some(YuvMatrix::Bt2020));
        assert_eq!(metering.light, Light::Written);
        assert!(metering.vivid.is_none() && !metering.wants_pass());
        assert_eq!(metering.known_light(), None);
        // Nothing is measured of SDR, of HLG, or of sound alone.
        let sdr = Metering::new(None, &Output::default(), Some(&hevc), Container::Mp4).unwrap();
        assert_eq!(sdr.matrix, None);
        let relative = Metering::new(None, &hlg(), Some(&hevc), Container::Mp4).unwrap();
        assert_eq!(relative.matrix, None);
        let sound = Metering::new(None, &pq(), None, Container::Wav).unwrap();
        assert_eq!(sound.matrix, None);
        // An empty hdr, and HDR Vivid that is not enabled, ask for nothing.
        let empty = Metering::new(asked(json!({})), &pq(), Some(&hevc), Container::Mp4).unwrap();
        assert!(empty.vivid.is_none() && empty.light == Light::Written);
        let off = json!({"vivid": {"enabled": false, "curve": "base"}});
        let off = Metering::new(asked(off), &Output::default(), Some(&hevc), Container::Mp4);
        assert!(off.unwrap().vivid.is_none());
    }

    #[test]
    fn the_light_is_given_or_measured_in_a_pass_where_the_stream_carries_it() {
        let hevc = picture(Codec::Hevc, 10);
        let given = json!({"light": {"max_cll": 1000, "max_fall": 400}});
        let metering = Metering::new(asked(given), &pq(), Some(&hevc), Container::Mp4).unwrap();
        let light = ContentLight {
            max_cll: 1000,
            max_fall: 400,
        };
        assert_eq!(metering.known_light(), Some(light));
        assert!(!metering.wants_pass());
        // A pass for HEVC and AV1; none for ProRes, whose file alone says the light.
        let measure = json!({"light": "measure"});
        for (codec, pass) in [
            (Codec::Hevc, true),
            (Codec::Av1, true),
            (Codec::ProRes, false),
            (Codec::DnxHr, false),
        ] {
            let video = picture(codec, 10);
            let container = if codec == Codec::Av1 {
                Container::Mp4
            } else {
                Container::Mov
            };
            let metering =
                Metering::new(asked(measure.clone()), &pq(), Some(&video), container).unwrap();
            assert_eq!(metering.wants_pass(), pass, "{codec:?}");
            // Nothing is known until the pass has run.
            assert_eq!(metering.known_light(), None);
        }
        // What cannot be.
        let mp4 = Container::Mp4;
        for wrong in [
            json!({"light": {"max_cll": 0, "max_fall": 0}}),
            json!({"light": {"max_cll": 10001, "max_fall": 100}}),
            json!({"light": {"max_cll": 400, "max_fall": 401}}),
        ] {
            assert_eq!(
                refusal(wrong, &pq(), Some(&hevc), mp4),
                ("hdr_light".to_owned(), "light".to_owned())
            );
        }
        for output in [Output::default(), hlg()] {
            assert_eq!(refusal(measure.clone(), &output, Some(&hevc), mp4).0, "hdr");
        }
        assert_eq!(refusal(measure, &pq(), None, Container::Wav).0, "hdr");
        // What is not the light of a request is not read as one.
        for unread in [
            json!({"light": "guess"}),
            json!({"light": {"max_cll": 1000}}),
            json!({"light": {"max_cll": 1000, "max_fall": 400, "more": 1}}),
            json!({"lights": "measure"}),
        ] {
            assert!(serde_json::from_value::<Request>(unread).is_err());
        }
    }

    #[test]
    fn hdr_vivid_is_of_hevc_of_10_bits_of_pq_in_mp4_or_quicktime() {
        let on = json!({"vivid": {"enabled": true}});
        let hevc = picture(Codec::Hevc, 10);
        for container in [Container::Mp4, Container::Mov] {
            let metering = Metering::new(asked(on.clone()), &pq(), Some(&hevc), container).unwrap();
            let vivid = metering.vivid.unwrap();
            assert_eq!((vivid.scenes, &vivid.curve), (false, &Curve::Display));
            assert_eq!(vivid.saturation, None);
        }
        let mov = Container::Mov;
        for (video, container, reason, field) in [
            (
                picture(Codec::Av1, 10),
                Container::Mp4,
                "hdr_vivid",
                "codec",
            ),
            (picture(Codec::ProRes, 10), mov, "hdr_vivid", "codec"),
            (picture(Codec::DnxHr, 10), mov, "hdr_vivid", "codec"),
            (picture(Codec::Hevc, 8), mov, "hdr_vivid", "codec"),
            (
                picture(Codec::Hevc, 10),
                Container::Mxf,
                "hdr_vivid",
                "path",
            ),
        ] {
            assert_eq!(
                refusal(on.clone(), &pq(), Some(&video), container),
                (reason.to_owned(), field.to_owned()),
                "{video:?}"
            );
        }
        // Of PQ alone: HLG and SDR are refused as no output for it.
        for output in [hlg(), Output::default()] {
            assert_eq!(refusal(on.clone(), &output, Some(&hevc), mov).0, "hdr");
        }
        // The statistics of scenes are measured in a pass.
        let scenes = json!({"vivid": {"enabled": true, "statistics": "scene"}});
        let metering = Metering::new(asked(scenes), &pq(), Some(&hevc), mov).unwrap();
        assert!(metering.wants_pass());
    }

    #[test]
    fn the_curve_of_hdr_vivid_is_left_to_the_display_or_said_or_given() {
        let hevc = picture(Codec::Hevc, 10);
        let make = |vivid: Value| {
            Metering::new(
                asked(json!({ "vivid": vivid })),
                &pq(),
                Some(&hevc),
                Container::Mp4,
            )
        };
        let statistics = Statistics {
            minimum: 10,
            average: 1800,
            variance: 900,
            maximum: 3000,
        };
        // Left to the display: the statistics alone, 13 bytes of T.35.
        let display = make(json!({"enabled": true})).unwrap().vivid.unwrap();
        let metadata = display.metadata(statistics, 1000.0).unwrap();
        assert_eq!(metadata, Metadata::of_statistics(statistics));
        assert_eq!(vivid::t35(&metadata).unwrap().len(), 13);
        // Said for two displays: a set for each, the base curve of that display.
        let base = json!({"enabled": true, "curve": "base", "targets": [500, 300.5]});
        let base = make(base).unwrap().vivid.unwrap();
        let metadata = base.metadata(statistics, 1000.0).unwrap();
        assert_eq!(
            metadata.tone_mapping,
            [
                vivid::reference_set(&statistics, 1000.0, 500.0).unwrap(),
                vivid::reference_set(&statistics, 1000.0, 300.5).unwrap()
            ]
        );
        assert!(metadata.to_bytes().is_ok());
        // Given: the sets as they are, with the gains of saturation.
        let set = json!({
            "target": 2771,
            "base": {"m_p": 6553, "m_m": 24, "m_a": 900, "m_b": 0, "m_n": 10,
                "k1": 1, "k2": 1, "k3": 1},
            "splines": [{"mode": 0, "mb": 200, "th": 600, "delta1": 100, "delta2": 100,
                "strength": 128}],
        });
        let given = json!({"enabled": true, "curve": "given", "sets": [set],
            "saturation": [128, 120]});
        let given = make(given).unwrap().vivid.unwrap();
        let metadata = given.metadata(statistics, 1000.0).unwrap();
        assert_eq!(metadata.tone_mapping.len(), 1);
        assert_eq!(metadata.tone_mapping[0].target, 2771);
        assert_eq!(metadata.tone_mapping[0].base.unwrap().m_p, 6553);
        assert_eq!(metadata.tone_mapping[0].splines[0].mb, Some(200));
        assert_eq!(metadata.saturation, Some(vec![128, 120]));
        assert!(metadata.to_bytes().is_ok());
        // What cannot be, by its field.
        let field = |vivid: Value| {
            let fault = make(vivid).unwrap_err();
            fault.data.unwrap()["field"].as_str().unwrap().to_owned()
        };
        assert_eq!(field(json!({"enabled": true, "curve": "base"})), "targets");
        for targets in [
            json!([]),
            json!([100]),
            json!([10001]),
            json!([500, 500]),
            json!([500, 300, 200]),
        ] {
            let vivid = json!({"enabled": true, "curve": "base", "targets": targets});
            assert_eq!(field(vivid), "targets");
        }
        assert_eq!(field(json!({"enabled": true, "targets": [500]})), "targets");
        assert_eq!(field(json!({"enabled": true, "curve": "given"})), "sets");
        assert_eq!(field(json!({"enabled": true, "sets": []})), "sets");
        let reserved = json!({"target": 2771, "base": {"m_p": 6553, "m_m": 24, "m_a": 900,
            "m_b": 0, "m_n": 10, "k1": 1, "k2": 1, "k3": 5}});
        assert_eq!(
            field(json!({"enabled": true, "curve": "given", "sets": [reserved]})),
            "sets"
        );
        let wide = json!({"target": 5000});
        assert_eq!(
            field(json!({"enabled": true, "curve": "given", "sets": [wide]})),
            "sets"
        );
        let gains = json!({"enabled": true, "saturation": [1, 2, 3, 4, 5, 6, 7, 8]});
        assert_eq!(field(gains), "saturation");
    }

    #[test]
    fn a_scene_begins_wherever_a_clip_of_picture_begins_or_ends_in_the_range() {
        let mut metering =
            Metering::new(None, &pq(), Some(&picture(Codec::Hevc, 10)), Container::Mp4).unwrap();
        metering.cuts = vec![10, 25];
        let scenes: Vec<usize> = [0, 9, 10, 24, 25, 99]
            .iter()
            .map(|frame| metering.scene_of(*frame))
            .collect();
        assert_eq!(scenes, [0, 0, 1, 1, 2, 2]);
        metering.cuts.clear();
        assert_eq!(metering.scene_of(50), 0);
    }

    #[test]
    fn what_is_told_of_the_light_is_added_to_the_progress_once_it_is_known() {
        let mut metering =
            Metering::new(None, &pq(), Some(&picture(Codec::Hevc, 10)), Container::Mp4).unwrap();
        let mut note = json!({"job": "render-1"});
        metering.tell(&mut note);
        assert_eq!(note, json!({"job": "render-1"}));
        metering.passing = Some((3, 10));
        metering.told.push(("light", json!({"max_cll": 1000})));
        metering.tell(&mut note);
        assert_eq!(
            note,
            json!({"job": "render-1", "light_pass": {"frame": 3, "frames": 10},
                "light": {"max_cll": 1000}})
        );
    }
}
