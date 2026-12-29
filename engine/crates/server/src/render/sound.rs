//! The sound of an export (plan T6): the graph of playback built for export from the snapshot of
//! the project, its clips read by readers that wait for them, the bus asked for taken as it is in
//! its own format (`clavilux_audio::deliver`), Audio Normalization after it where it is asked
//! for, at the rate asked for, laid on the speakers of the file and written as AAC, PCM, FLAC,
//! MP3 or Opus. A film may hold several tracks of sound: one for each bus asked for, or one
//! for each channel of a bus.

use std::sync::Arc;

use clavilux_audio::analysis::{Analysis, Analyzer, Level};
use clavilux_audio::deliver::{
    normalization_with_tolerance, Aim, Finish, Mode, Normalization, Render,
};
use clavilux_audio::graph::{Graph, Options, Purpose};
use clavilux_audio::node::{Layout, Role};
use clavilux_audio::standards;
use clavilux_media::{AudioCodec, AudioSettings, SoundTrack, Tracks, AUDIO_BIT_RATE};
use clavilux_model::{Project, Timeline};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::play::mix::Feed;
use crate::rpc::Fault;
use crate::video_ai::Hooks;

/// The most samples that the graph of an export processes at once.
const MAX_BLOCK: usize = 4096;

/// The rates of AAC, MP3 and Opus that an export takes, bits a second (the Deliver page's
/// menu).
const BIT_RATES: [u32; 4] = [128_000, 192_000, 256_000, 320_000];

/// The most tracks of sound that a film holds.
const MOST_TRACKS: usize = 16;

/// The lowest and the highest rate of the sound of a file, samples a second.
const RATES: (u32, u32) = (7_350, 192_000);

/// The rates that AAC is written at: those of the table of MPEG-4 audio (ISO/IEC 14496-3,
/// `samplingFrequencyIndex`) from 7350 to 96000; libav's encoder takes no other.
const AAC_RATES: [u32; 13] = [
    7_350, 8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 64_000, 88_200,
    96_000,
];

/// The most times that Audio Normalization measures the sound: once to Normalize; to Optimize,
/// once as it is, once with the limiter, once more with the loudness given back, and once for
/// each lowering of the ceiling.
const MOST_PASSES: u32 = 3 + clavilux_audio::constants::NORMALIZE_CEILING_LOWERINGS;

/// The `audio` of `render.start`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AudioRequest {
    /// The bus rendered: a main output, or the bus that is monitored; that one where it is left
    /// out.
    #[serde(default)]
    bus: Option<String>,
    /// Several buses, each a main output or the bus that is monitored and each a track of the
    /// film, in this order, named after its bus; in the place of `bus`.
    #[serde(default)]
    buses: Option<Vec<String>>,
    /// Whether each channel of each bus is a track of its own, of one channel, named after its
    /// bus and its speaker.
    #[serde(default)]
    split_channels: bool,
    /// Samples a second: the timeline's where it is left out.
    #[serde(default)]
    rate: Option<u32>,
    #[serde(default)]
    codec: Option<SoundCodec>,
    /// Bits a second of AAC, MP3 or Opus.
    #[serde(default)]
    bitrate: Option<u32>,
    #[serde(default)]
    normalize: Option<NormalizeRequest>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum SoundCodec {
    Aac,
    PcmS24le,
    PcmF32le,
    Flac,
    Mp3,
    Opus,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NormalizeRequest {
    /// The id of a standard of `clavilux_audio::standards`.
    standard: String,
    /// LUFS: the standard's target (or the timeline's Target Loudness) where it is left out.
    #[serde(default)]
    target: Option<f64>,
    mode: NormalizeMode,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum NormalizeMode {
    Normalize,
    Optimize,
}

/// What a file of an export is written as, by the extension of its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Container {
    Mp4,
    Mov,
    /// MXF, of `DNxHR` and PCM of 24 bits at 48 kHz.
    Mxf,
    Wav,
    M4a,
    /// FLAC, MP3 and Opus (in Ogg), each of sound alone.
    Flac,
    Mp3,
    Opus,
}

impl Container {
    /// The container that `extension` names, if an export writes it.
    pub(super) fn of(extension: &str) -> Option<Self> {
        [
            ("mp4", Self::Mp4),
            ("mov", Self::Mov),
            ("mxf", Self::Mxf),
            ("wav", Self::Wav),
            ("m4a", Self::M4a),
            ("flac", Self::Flac),
            ("mp3", Self::Mp3),
            ("opus", Self::Opus),
        ]
        .into_iter()
        .find(|(name, _)| extension.eq_ignore_ascii_case(name))
        .map(|(_, container)| container)
    }

    /// Whether it holds a picture.
    pub(super) fn pictured(self) -> bool {
        matches!(self, Self::Mp4 | Self::Mov | Self::Mxf)
    }

    /// Whether it holds sound of `codec`: AAC in MP4, `QuickTime` and `.m4a`; PCM in
    /// `QuickTime` and WAV, and of 24 bits in MXF; FLAC in MP4 and `.flac`; MP3 in MP4,
    /// `QuickTime` and `.mp3`; Opus in MP4 and `.opus`.
    fn holds(self, codec: SoundCodec) -> bool {
        match codec {
            SoundCodec::Aac => matches!(self, Self::Mp4 | Self::Mov | Self::M4a),
            SoundCodec::PcmS24le => matches!(self, Self::Mov | Self::Mxf | Self::Wav),
            SoundCodec::PcmF32le => matches!(self, Self::Mov | Self::Wav),
            SoundCodec::Flac => matches!(self, Self::Mp4 | Self::Flac),
            SoundCodec::Mp3 => matches!(self, Self::Mp4 | Self::Mov | Self::Mp3),
            SoundCodec::Opus => matches!(self, Self::Mp4 | Self::Opus),
        }
    }

    /// The codec of its sound where none is asked for: PCM of 24 bits in WAV and MXF, FLAC,
    /// MP3 and Opus each in its own file, and AAC else.
    fn codec(self) -> SoundCodec {
        match self {
            Self::Wav | Self::Mxf => SoundCodec::PcmS24le,
            Self::Flac => SoundCodec::Flac,
            Self::Mp3 => SoundCodec::Mp3,
            Self::Opus => SoundCodec::Opus,
            Self::Mp4 | Self::Mov | Self::M4a => SoundCodec::Aac,
        }
    }
}

/// The sound of an export, checked.
#[derive(Clone, Debug)]
pub(super) struct SoundPlan {
    /// The bus rendered: the first, where the film has a track for each of several.
    pub(super) bus: String,
    /// The buses after the first, each a track of the film after its track.
    pub(super) more: Vec<String>,
    /// The name of each bus, the first and those after it, where the tracks of the film are
    /// named after their buses: where its buses were asked for by `buses`, or each channel is
    /// a track. Empty where one bus is one track without a name, as it always was.
    pub(super) names: Vec<String>,
    /// Whether each channel of each bus is a track of its own, of one channel.
    pub(super) split: bool,
    /// Samples a second.
    pub(super) rate: u32,
    pub(super) codec: AudioCodec,
    pub(super) normalize: Option<Normalizing>,
}

/// Audio Normalization asked for (p. 4055).
#[derive(Clone, Copy, Debug)]
pub(super) struct Normalizing {
    standard: &'static str,
    tolerance: f64,
    mode: Mode,
    aim: Aim,
}

/// A refusal of the `audio` of `render.start`, with its reason.
fn refused(message: impl Into<String>, data: Value) -> Fault {
    Fault::params(message).with_data(data)
}

/// The sound of an export of `timeline` into `container`, as `request` asks: its bus (a main
/// output or the bus that is monitored) or its buses, its rate, its codec (that of its
/// container where none is asked for, [`Container::codec`]) and its Audio Normalization. MXF
/// holds PCM of 24 bits at 48 kHz and nothing else: its rate is that where none is asked for.
/// Several buses, or a track for each channel, are of a film; Audio Normalization is of one
/// bus; and a bus has no more channels than its codec is written with, but where each of its
/// channels is a track.
#[allow(
    clippy::too_many_lines,
    reason = "each thing asked of the sound in turn"
)]
pub(super) fn plan(
    request: Option<AudioRequest>,
    timeline: &Timeline,
    container: Container,
) -> Result<SoundPlan, Fault> {
    let request = request.unwrap_or_default();
    let mains: Vec<&str> = timeline
        .buses
        .iter()
        .filter(|bus| bus.strip.outputs.is_empty())
        .map(|bus| bus.id.as_str())
        .collect();
    let monitor = timeline
        .audio
        .monitor
        .as_deref()
        .filter(|monitor| timeline.buses.iter().any(|bus| bus.id == *monitor));
    // A bus that is exported is a main output, or the bus that is monitored.
    let output = |bus: &String| {
        if mains.contains(&bus.as_str()) || monitor == Some(bus.as_str()) {
            Ok(())
        } else {
            Err(refused(
                format!("bus {bus} is neither a main output nor the bus monitored"),
                json!({"reason": "bus", "bus": bus}),
            ))
        }
    };
    let chosen: Vec<String> = match (&request.bus, &request.buses, monitor) {
        (Some(_), Some(_), _) => {
            return Err(refused(
                "the sound of an export is its bus, or its buses: not both",
                json!({"reason": "bus"}),
            ))
        }
        (None, Some(buses), _) => {
            if buses.is_empty() || buses.len() > MOST_TRACKS {
                return Err(refused(
                    format!("buses: 1 to {MOST_TRACKS} buses, each a track of the film"),
                    json!({"reason": "bus"}),
                ));
            }
            for (at, bus) in buses.iter().enumerate() {
                output(bus)?;
                if buses[..at].contains(bus) {
                    return Err(refused(
                        format!("buses: bus {bus} is named twice"),
                        json!({"reason": "bus", "bus": bus}),
                    ));
                }
            }
            buses.clone()
        }
        (Some(bus), None, _) => {
            output(bus)?;
            vec![bus.clone()]
        }
        (None, None, Some(monitor)) => vec![monitor.to_owned()],
        (None, None, None) => {
            vec![mains.first().map(|bus| (*bus).to_owned()).ok_or_else(|| {
                refused(
                    "the timeline has no main output to export",
                    json!({"reason": "bus"}),
                )
            })?]
        }
    };
    let split = request.split_channels;
    // The sound alone is one track.
    if !container.pictured() && (chosen.len() > 1 || split) {
        return Err(refused(
            "the sound alone is one track: several buses, or a track for each channel, are \
             written into a film (.mp4, .mov or .mxf)",
            json!({"reason": "tracks"}),
        ));
    }
    if chosen.len() > 1 && request.normalize.is_some() {
        return Err(refused(
            "Audio Normalization is of one bus: name one bus, or leave normalize out",
            json!({"reason": "normalize"}),
        ));
    }
    let mxf = container == Container::Mxf;
    let rate = request
        .rate
        .unwrap_or(if mxf { 48_000 } else { timeline.sample_rate });
    if !(RATES.0..=RATES.1).contains(&rate) {
        return Err(refused(
            format!(
                "a rate of sound from {} to {} samples a second",
                RATES.0, RATES.1
            ),
            json!({"reason": "rate", "rate": rate}),
        ));
    }
    if mxf && rate != 48_000 {
        return Err(refused(
            "an .mxf holds sound at 48000 samples a second",
            json!({"reason": "rate", "rate": rate}),
        ));
    }
    let wanted = request.codec.unwrap_or(container.codec());
    if !container.holds(wanted) {
        return Err(refused(
            "AAC is written in .mp4, .mov or .m4a; PCM in .mov or .wav, and of 24 bits in .mxf; \
             FLAC in .mp4 or .flac; MP3 in .mp4, .mov or .mp3; Opus in .mp4 or .opus",
            json!({"reason": "audio_codec"}),
        ));
    }
    let codec = match wanted {
        SoundCodec::Aac | SoundCodec::Mp3 | SoundCodec::Opus => {
            let bitrate = request.bitrate.unwrap_or(AUDIO_BIT_RATE);
            if !BIT_RATES.contains(&bitrate) {
                return Err(refused(
                    "AAC, MP3 and Opus are written at 128000, 192000, 256000 or 320000 bits a \
                     second",
                    json!({"reason": "bitrate", "bitrate": bitrate}),
                ));
            }
            match wanted {
                SoundCodec::Mp3 => AudioCodec::Mp3 { bitrate },
                SoundCodec::Opus => AudioCodec::Opus { bitrate },
                _ => AudioCodec::Aac { bitrate },
            }
        }
        _ if request.bitrate.is_some() => {
            return Err(refused(
                "PCM and FLAC take no rate of bits",
                json!({"reason": "bitrate"}),
            ))
        }
        SoundCodec::PcmS24le => AudioCodec::PcmS24,
        SoundCodec::PcmF32le => AudioCodec::PcmF32,
        SoundCodec::Flac => AudioCodec::Flac,
    };
    if matches!(codec, AudioCodec::Aac { .. }) && !AAC_RATES.contains(&rate) {
        return Err(refused(
            "AAC is written at a rate of the table of MPEG-4 audio, 7350 to 96000",
            json!({"reason": "rate", "rate": rate}),
        ));
    }
    if let Some(rates) = codec.rates() {
        if !rates.contains(&rate) {
            let rates: Vec<String> = rates.iter().map(u32::to_string).collect();
            return Err(refused(
                format!(
                    "{} is written at {} samples a second",
                    codec.name(),
                    rates.join(", ")
                ),
                json!({"reason": "rate", "rate": rate}),
            ));
        }
    }
    // A track has no more channels than its codec is written with; and a film no more tracks
    // than it holds.
    let channels = |id: &String| {
        timeline
            .buses
            .iter()
            .find(|bus| bus.id == *id)
            .map_or(0, |bus| usize::from(bus.format.channels()))
    };
    if let AudioCodec::Opus { bitrate } = &codec {
        if *bitrate > 256_000 && (split || chosen.iter().any(|id| channels(id) == 1)) {
            return Err(refused(
                "mono Opus has a maximum bitrate of 256000 bits per second",
                json!({"reason": "bitrate", "bitrate": bitrate, "maximum": 256_000}),
            ));
        }
    }
    let most = usize::from(codec.most_channels());
    if let Some(bus) = chosen.iter().find(|bus| !split && channels(bus) > most) {
        return Err(refused(
            format!(
                "{} is written with at most {most} channels, and bus {bus} has {}: ask for \
                 another codec, or for a track for each channel (split_channels)",
                codec.name(),
                channels(bus)
            ),
            json!({"reason": "channels", "bus": bus}),
        ));
    }
    if split && chosen.iter().map(channels).sum::<usize>() > MOST_TRACKS {
        return Err(refused(
            format!("a film holds {MOST_TRACKS} tracks of sound at the most"),
            json!({"reason": "tracks"}),
        ));
    }
    // The tracks are named after their buses where the buses were asked for by `buses`, or
    // each channel is a track.
    let names = if request.buses.is_some() || split {
        chosen
            .iter()
            .map(|id| {
                let bus = timeline.buses.iter().find(|bus| bus.id == *id);
                bus.map_or_else(|| id.clone(), |bus| bus.name.clone())
            })
            .collect()
    } else {
        Vec::new()
    };
    let normalize = request
        .normalize
        .map(|asked| normalizing(&asked, timeline))
        .transpose()?;
    let mut chosen = chosen.into_iter();
    let bus = chosen.next().unwrap_or_default();
    Ok(SoundPlan {
        bus,
        more: chosen.collect(),
        names,
        split,
        rate,
        codec,
        normalize,
    })
}

/// Audio Normalization as `asked`, to a standard of `clavilux_audio::standards`.
fn normalizing(asked: &NormalizeRequest, timeline: &Timeline) -> Result<Normalizing, Fault> {
    let standard = standards::by_id(&asked.standard).ok_or_else(|| {
        refused(
            format!("there is no standard of loudness {}", asked.standard),
            json!({"reason": "standard", "standard": asked.standard}),
        )
    })?;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a target of −36 to −10 LUFS"
    )]
    let target = asked
        .target
        .unwrap_or_else(|| f64::from(standard.target_or(timeline.audio.loudness.target as f32)));
    let (low, high) = clavilux_audio::constants::NORMALIZE_RANGE;
    if !target.is_finite() || target < f64::from(low) || target > f64::from(high) {
        return Err(refused(
            format!("a target of {low} to {high} LUFS"),
            json!({"reason": "target"}),
        ));
    }
    Ok(Normalizing {
        standard: standard.id,
        tolerance: f64::from(
            standard
                .tolerance
                .unwrap_or(clavilux_audio::constants::LOUDNESS_DEFAULT_TOLERANCE),
        ),
        mode: match asked.mode {
            NormalizeMode::Normalize => Mode::Normalize,
            NormalizeMode::Optimize => Mode::Optimize,
        },
        aim: Aim {
            level: Level::of(standard),
            target,
            true_peak: standard.true_peak.map(f64::from),
        },
    })
}

/// The speakers of the channels of `layout` in a file: the mask of libav's (`AV_CH_*`), and for
/// each channel of the file, in the order of the bits of the mask, the channel of the bus.
///
/// The surrounds of 5.0 and 5.1 are written as the back pair (5.1 is `0x3F`, as WAV and AAC have
/// it), those of 7.0 and 7.1 at the sides with the rears at the back (7.1 is `0x63F`); the one
/// surround of LCRS at the back centre.
pub(super) fn speakers(layout: Layout) -> (u64, Vec<usize>) {
    const FL: u64 = 0x1;
    const FR: u64 = 0x2;
    const FC: u64 = 0x4;
    const LFE: u64 = 0x8;
    const BL: u64 = 0x10;
    const BR: u64 = 0x20;
    const BC: u64 = 0x100;
    const SL: u64 = 0x200;
    const SR: u64 = 0x400;
    let roles = layout.roles();
    let rears = roles.contains(&Role::LeftRear);
    let bits: Option<Vec<u64>> = roles
        .iter()
        .map(|role| match role {
            Role::Mono | Role::Centre => Some(FC),
            Role::Left => Some(FL),
            Role::Right => Some(FR),
            Role::Lfe => Some(LFE),
            Role::Surround => Some(BC),
            Role::LeftSurround => Some(if rears { SL } else { BL }),
            Role::RightSurround => Some(if rears { SR } else { BR }),
            Role::LeftRear => Some(BL),
            Role::RightRear => Some(BR),
            Role::Discrete(_) => None,
        })
        .collect();
    match bits {
        Some(bits) => {
            let mut order: Vec<usize> = (0..bits.len()).collect();
            order.sort_by_key(|&channel| bits[channel]);
            (bits.iter().fold(0, |mask, bit| mask | bit), order)
        }
        None => (0, (0..roles.len()).collect()),
    }
}

/// The name of the speaker of a channel of a bus, as a track of one channel is named after
/// it: `L`, `R`, `C`, `LFE`, `S`, `Ls`, `Rs`, `Lrs`, `Rrs`; or the number of the channel in the
/// file, from 1, of a channel that has no speaker.
fn speaker(role: Role, channel: usize) -> String {
    let name = match role {
        Role::Mono => "M",
        Role::Left => "L",
        Role::Right => "R",
        Role::Centre => "C",
        Role::Lfe => "LFE",
        Role::Surround => "S",
        Role::LeftSurround => "Ls",
        Role::RightSurround => "Rs",
        Role::LeftRear => "Lrs",
        Role::RightRear => "Rrs",
        Role::Discrete(_) => return (channel + 1).to_string(),
    };
    name.to_owned()
}

/// The tracks of sound of a film of `plan`, whose buses are `mixes` in the order of the plan:
/// one for each bus, named after it where the buses were asked for by `buses`; or, where each
/// channel is a track, one of one channel for each channel of each bus, in the order that the
/// file has the channels, named after its bus and its speaker (after its bus alone, of a bus of
/// one channel). One bus asked for as it always was is one track without a name.
pub(super) fn tracks(plan: &SoundPlan, mixes: &[Mix]) -> Tracks {
    let mut sounds = Vec::new();
    for (at, mix) in mixes.iter().enumerate() {
        let name = plan.names.get(at);
        if !plan.split {
            sounds.push(SoundTrack {
                settings: settings(plan, mix.layout()),
                title: name.cloned(),
            });
            continue;
        }
        let roles = mix.layout().roles();
        for (channel, &of_bus) in mix.order.iter().enumerate() {
            let title = name.map(|name| {
                if roles.len() == 1 {
                    name.clone()
                } else {
                    format!("{name} {}", speaker(roles[of_bus], channel))
                }
            });
            sounds.push(SoundTrack {
                settings: AudioSettings {
                    rate: plan.rate,
                    channels: 1,
                    mask: 0,
                    codec: plan.codec,
                },
                title,
            });
        }
    }
    Tracks {
        sounds,
        subtitles: Vec::new(),
    }
}

/// The settings of the sound of a file of `plan` from a bus of `layout`.
pub(super) fn settings(plan: &SoundPlan, layout: Layout) -> AudioSettings {
    AudioSettings {
        rate: plan.rate,
        channels: u16::try_from(layout.channels()).unwrap_or(u16::MAX),
        mask: speakers(layout).0,
        codec: plan.codec,
    }
}

/// The sound of an export as it is written: the bus with its [`Finish`], at the rate of the
/// file, a run at a time.
pub(super) struct Mix {
    graph: Graph,
    feed: Feed,
    render: Render,
    /// The channel of the bus of each channel of the file.
    order: Vec<usize>,
    /// Whether what is written is clipped to −1…1: all but PCM of floats.
    clipped: bool,
}

impl Mix {
    /// The bus of `plan` of timeline `timeline` (its first, of several) with `finish` after
    /// it, from sample `at` of the timeline; its clips heard through `video`, the export's hooks.
    pub(super) fn start(
        project: &Arc<Project>,
        timeline: usize,
        plan: &SoundPlan,
        finish: Finish,
        at: i64,
        video: &Hooks,
    ) -> Result<Self, String> {
        Self::of_bus(project, timeline, plan, &plan.bus, finish, at, video)
    }

    /// As [`Mix::start`], of the bus `bus`: each bus of a film of several tracks is rendered
    /// by a graph of its own.
    pub(super) fn of_bus(
        project: &Arc<Project>,
        timeline: usize,
        plan: &SoundPlan,
        bus: &str,
        finish: Finish,
        at: i64,
        video: &Hooks,
    ) -> Result<Self, String> {
        let mut graph = Graph::build(project, timeline, Options::new(MAX_BLOCK, Purpose::Export))
            .map_err(|error| error.to_string())?;
        for clip in graph.unplayable() {
            crate::log::log("sound_of_a_clip_unplayable", &json!({ "clip": clip }));
        }
        let output = graph
            .output_of(bus)
            .ok_or_else(|| format!("bus {bus} is not an output of the timeline"))?;
        // An export fails where a clip that is heard cannot be read. It hears the stems of its
        // clips' sound by models through the export's hooks, as the monitor hears them (video
        // spec §15.1): the export waited for them before (`sound::ensure_for_export`).
        let mut feed = Feed::new(Arc::clone(project), timeline, graph.clips(), false)
            .with_video(video.clone());
        let render = Render::start(&mut graph, &mut feed, (output, finish), at, plan.rate)
            .map_err(|_| feed.take_error())?;
        let order = speakers(render.layout()).1;
        Ok(Mix {
            graph,
            feed,
            render,
            order,
            clipped: plan.codec != AudioCodec::PcmF32,
        })
    }

    /// The channels of the bus.
    pub(super) fn layout(&self) -> Layout {
        self.render.layout()
    }

    /// How many channels an instant of the file has of the bus ([`Mix::take`]).
    pub(super) fn channels(&self) -> usize {
        self.order.len()
    }

    /// The next `frames` samples of the bus, a vector for each of its channels.
    fn planar(&mut self, frames: usize) -> Result<Vec<Vec<f32>>, String> {
        self.render
            .take(&mut self.graph, &mut self.feed, frames)
            .map_err(|_| self.feed.take_error())
    }

    /// The next `frames` samples as the file has them: interleaved, on its speakers, clipped
    /// where the file is not of floats (the one place an export clips, T4b).
    pub(super) fn take(&mut self, frames: usize) -> Result<Vec<f32>, String> {
        let planar = self.planar(frames)?;
        let mut out = vec![0.0; frames * self.order.len()];
        for (at, &channel) in self.order.iter().enumerate() {
            let into = out.iter_mut().skip(at).step_by(self.order.len());
            for (into, &sample) in into.zip(&planar[channel]) {
                *into = if self.clipped {
                    sample.clamp(-1.0, 1.0)
                } else {
                    sample
                };
            }
        }
        Ok(out)
    }
}

/// How far Audio Normalization is: pass `pass` (from 1) of at most `passes`, `done` of
/// `frames` samples of it measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Measuring {
    pub(super) pass: u32,
    pub(super) passes: u32,
    pub(super) done: usize,
    pub(super) frames: usize,
}

/// What Audio Normalization of `plan` finds for `frames` samples of the file of the bus from
/// sample `at` of the timeline, measuring it with a graph of its own each time (a graph is not
/// run twice: `RNNoise` has no reset, T12), its clips heard through `video` (the export's hooks);
/// `progress` is told before each block, and stops it where it fails (the export is cancelled).
pub(super) fn normalize(
    project: &Arc<Project>,
    timeline: usize,
    plan: &SoundPlan,
    (at, frames): (i64, usize),
    video: &Hooks,
    progress: &mut dyn FnMut(Measuring) -> Result<(), String>,
) -> Result<Option<(Normalizing, Normalization)>, String> {
    let Some(normalizing) = plan.normalize else {
        return Ok(None);
    };
    let passes = match normalizing.mode {
        Mode::Normalize => 1,
        Mode::Optimize => MOST_PASSES,
    };
    let mut pass = 0;
    let found = normalization_with_tolerance(
        normalizing.mode,
        &normalizing.aim,
        normalizing.tolerance,
        |finish| {
            pass += 1;
            let mut told = |done| {
                progress(Measuring {
                    pass,
                    passes,
                    done,
                    frames,
                })
            };
            measure(
                project,
                timeline,
                plan,
                finish,
                (at, frames),
                video,
                &mut told,
            )
        },
    )?;
    Ok(Some((normalizing, found)))
}

/// The analysis of `frames` samples of the file of the bus of `plan` with `finish` after it,
/// from sample `at` of the timeline, its clips heard through `video`.
fn measure(
    project: &Arc<Project>,
    timeline: usize,
    plan: &SoundPlan,
    finish: Finish,
    (at, frames): (i64, usize),
    video: &Hooks,
    progress: &mut dyn FnMut(usize) -> Result<(), String>,
) -> Result<Analysis, String> {
    let mut mix = Mix::start(project, timeline, plan, finish, at, video)?;
    let mut analyzer = Analyzer::new(plan.rate, mix.layout(), true);
    let mut left = frames;
    while left > 0 {
        progress(frames - left)?;
        let count = left.min(MAX_BLOCK);
        let run = mix.planar(count)?;
        let channels: Vec<&[f32]> = run.iter().map(Vec::as_slice).collect();
        analyzer.take(&channels);
        left -= count;
    }
    Ok(analyzer.finish())
}

/// What `render.progress` tells of Audio Normalization: the standard and the mode, what was put
/// after the bus, the loudness and the true peak before and after, and whether it met the
/// standard.
pub(super) fn told(normalizing: &Normalizing, found: &Normalization) -> Value {
    let reading = |analysis: &Analysis| {
        json!({
            "integrated": analysis.integrated,
            "true_peak": finite(analysis.true_peak),
        })
    };
    let after = found.after.map_or_else(
        || {
            json!({
                "integrated": found
                    .before
                    .integrated
                    .map(|integrated| integrated + found.finish.gain_db),
                "true_peak": finite(found.before.true_peak + found.finish.gain_db),
            })
        },
        |after| reading(&after),
    );
    json!({
        "standard": normalizing.standard,
        "mode": match normalizing.mode { Mode::Normalize => "normalize", Mode::Optimize => "optimize" },
        "target": normalizing.aim.target,
        "tolerance": normalizing.tolerance,
        "true_peak_max": normalizing.aim.true_peak,
        "gain_db": found.finish.gain_db,
        "ceiling_db": found.finish.ceiling_db,
        "before": reading(&found.before),
        "after": after,
        "met": found.met,
    })
}

/// A number of JSON: none for −∞ (the true peak of silence).
fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
