//! What the engine and a plugin say to each other, as JSON (`PROTOCOL.md`, The protocol of
//! plugins): the version of the protocol, the requests, and what a plugin answers them.
//!
//! Everything that a plugin writes is read leniently, so that a plugin of a later minor version
//! is read by this engine: a member that is not known is not looked at, a member that may be
//! left out is, and a name that is not known among names (a tier, a format of pixels, a kind of
//! setting) is left aside. What is read is then checked, since nothing of it is trusted
//! ([`Hello::check`], [`Probed::facts`]).

use std::collections::BTreeMap;

use columbina_model::project::LONGEST_REEL;
use columbina_model::{AudioFacts, AudioStream, Facts, Rate, Time, Timecode, VideoFacts};
use serde::{Deserialize, Serialize};

use crate::raw::{
    RawColor, RawFacts, RawPixels, RawSettings, RawSound, RawTarget, SettingSpec, Tier,
};

/// The major version of the protocol that this engine speaks. It changes when a plugin written
/// for the version before it would no longer be understood, or would no longer understand: the
/// bytes of a message are laid out otherwise, a request or a member is taken away, or what one
/// means changes.
pub const MAJOR: u32 = 1;

/// The minor version: it grows when something is added that an older plugin or engine can
/// ignore (a request, a member, a name among names).
pub const MINOR: u32 = 0;

/// Every major version that this engine speaks, which it offers a plugin as it greets it. An
/// engine keeps speaking a major version for as long as plugins of it are in use.
pub const MAJORS: [u32; 1] = [MAJOR];

/// The requests, by their names.
pub mod request {
    /// The greeting: the first request, answered by what the plugin is and can do.
    pub const HELLO: &str = "hello";
    /// What a file holds.
    pub const PROBE: &str = "probe";
    /// Open a file as a clip.
    pub const OPEN: &str = "open";
    /// Close a clip.
    pub const CLOSE: &str = "close";
    /// Develop a frame of a clip.
    pub const FRAME: &str = "frame";
    /// Read samples of the sound of a clip.
    pub const AUDIO: &str = "audio";
    /// Read the sidecar of a file.
    pub const SIDECAR_READ: &str = "sidecar.read";
    /// Write the sidecar of a file.
    pub const SIDECAR_WRITE: &str = "sidecar.write";
    /// Give up a request that is not answered yet.
    pub const CANCEL: &str = "cancel";
    /// End.
    pub const BYE: &str = "bye";

    /// The requests that a plugin answers where it does not say which it does.
    pub const BASE: [&str; 7] = [HELLO, PROBE, OPEN, CLOSE, FRAME, CANCEL, BYE];
}

/// The codes of the errors of a plugin. A code that is not among these is taken as
/// [`code::INTERNAL`].
pub mod code {
    /// The request, or what it asks for, is not one that the plugin knows.
    pub const UNSUPPORTED: &str = "unsupported";
    /// The params are not what the request takes.
    pub const INVALID: &str = "invalid";
    /// There is no such file.
    pub const NOT_FOUND: &str = "not_found";
    /// The file cannot be read.
    pub const UNREADABLE: &str = "unreadable";
    /// The file is not of a format of the plugin, or is broken.
    pub const NOT_MEDIA: &str = "not_media";
    /// There is no such clip: it was never opened, or was closed.
    pub const NO_CLIP: &str = "no_clip";
    /// There is no such frame, or no such sample.
    pub const OUT_OF_RANGE: &str = "out_of_range";
    /// The frame cannot be developed.
    pub const DECODE: &str = "decode";
    /// The request was cancelled.
    pub const CANCELLED: &str = "cancelled";
    /// More was asked at once than the plugin said it takes.
    pub const BUSY: &str = "busy";
    /// The graphics card that the plugin develops on failed.
    pub const DEVICE: &str = "device";
    /// The file cannot be written (a sidecar).
    pub const WRITE: &str = "write";
    /// Anything else.
    pub const INTERNAL: &str = "internal";
}

/// A version of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// See [`MAJOR`].
    pub major: u32,
    /// See [`MINOR`].
    #[serde(default)]
    pub minor: u32,
}

/// What a plugin is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Described {
    /// Its id, which is that of its manifest and of its folder.
    pub id: String,
    /// Its name, as it is shown.
    #[serde(default)]
    pub name: String,
    /// Its version.
    #[serde(default)]
    pub version: String,
    /// Who made what it holds (the maker of the camera), where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// The library that it develops with, and its version, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<String>,
}

/// A format of files that a plugin reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatSpec {
    /// Its id among the formats of the plugin (`braw`).
    pub id: String,
    /// Its name, as it is shown.
    #[serde(default)]
    pub name: String,
    /// The extensions of its files, without their dots.
    #[serde(default)]
    pub extensions: Vec<String>,
    /// The name that the codec of its pictures is kept by in the facts of media (`braw`); its
    /// id where it says none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
}

/// What a plugin says of the graphics card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gpu {
    /// Whether it can develop on a graphics card at all.
    #[serde(default)]
    pub decodes: bool,
    /// What it develops on now, as it names it (`cuda`, `opencl`); none on the processor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// What it can develop on, as it names them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pipelines: Vec<String>,
}

/// How much a plugin does at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concurrency {
    /// How many requests one process of it answers at once: 1 where it answers them one after
    /// another.
    #[serde(default = "one")]
    pub requests: u32,
    /// How many processes of it may run at once. More than one is started only of a plugin that
    /// answers one request at a time.
    #[serde(default = "one")]
    pub processes: u32,
}

fn one() -> u32 {
    1
}

impl Default for Concurrency {
    fn default() -> Self {
        Self {
            requests: 1,
            processes: 1,
        }
    }
}

/// What a plugin answers the greeting with: what it is and what it can do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// The version of the protocol that it speaks: a major version among those that it was
    /// offered, and its own minor version.
    pub protocol: Version,
    /// What it is.
    pub plugin: Described,
    /// The formats that it reads.
    #[serde(default)]
    pub formats: Vec<FormatSpec>,
    /// The requests that it answers; those of [`request::BASE`] where it names none.
    #[serde(default)]
    pub requests: Vec<String>,
    /// The tiers that it develops at, by their names ([`Tier::name`]).
    #[serde(default)]
    pub tiers: Vec<String>,
    /// The pixels that it develops in, by their names ([`RawPixels::name`]).
    #[serde(default)]
    pub pixel_formats: Vec<String>,
    /// What it says of the graphics card.
    #[serde(default)]
    pub gpu: Gpu,
    /// How much it does at once.
    #[serde(default)]
    pub concurrency: Concurrency,
    /// The settings of the developing of its clips, in the order that they are shown in.
    #[serde(default)]
    pub settings: Vec<SettingSpec>,
    /// The colours that it develops to when they are asked for by name.
    #[serde(default)]
    pub targets: Vec<RawTarget>,
}

/// The most settings that a plugin may describe, and the most colours that it may be asked for.
const MOST_SETTINGS: usize = 512;

/// The most entries of what a camera wrote of a clip that are kept, and the most characters of
/// the name and of the text of each.
const MOST_METADATA: usize = 256;
const LONGEST_KEY: usize = 64;
const LONGEST_TEXT: usize = 1024;

/// The widest and the highest picture that a plugin may say a clip has.
const WIDEST: u32 = 32768;

/// The most frames a second.
const FASTEST: u32 = 1000;

/// Whether `id` is an id as the protocol writes them: 1 to 64 of `a`–`z`, `0`–`9`, `_` and `-`.
#[must_use]
pub fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte))
}

/// The settings among `settings` that can be kept: those whose ids are ids, the first of each
/// id, and no more than a palette could show.
fn kept_settings(settings: &[SettingSpec]) -> Vec<SettingSpec> {
    let mut kept: Vec<SettingSpec> = Vec::new();
    for spec in settings {
        if kept.len() < MOST_SETTINGS && is_id(&spec.id) && kept.iter().all(|k| k.id != spec.id) {
            kept.push(spec.clone());
        }
    }
    kept
}

impl Hello {
    /// Read what a plugin answered the greeting with.
    ///
    /// # Errors
    /// It is no JSON, or lacks what every greeting has; the error says which.
    pub fn read(body: &[u8]) -> Result<Hello, String> {
        serde_json::from_slice(body)
            .map_err(|error| format!("its greeting cannot be read: {error}"))
    }

    /// Check a greeting against what the manifest of the plugin said of it, and take out of it
    /// what cannot be kept: `id` is the id of the manifest, and `extensions` the extensions that
    /// the manifest claims.
    ///
    /// # Errors
    /// It speaks no version of the protocol that it was offered; it is another plugin than its
    /// manifest says; it does not read every extension that its manifest claims; it develops at
    /// no tier or in no pixels that the engine knows. The error says which, to be shown.
    pub fn check(mut self, id: &str, extensions: &[String]) -> Result<Hello, String> {
        if !MAJORS.contains(&self.protocol.major) {
            return Err(format!(
                "it speaks version {} of the protocol of plugins, and this engine speaks version \
                 {MAJOR}",
                self.protocol.major
            ));
        }
        if self.plugin.id != id {
            return Err(format!(
                "it says that it is the plugin {:?}, and its manifest says {id:?}",
                self.plugin.id
            ));
        }
        let read: Vec<String> = self
            .formats
            .iter()
            .flat_map(|format| &format.extensions)
            .map(|extension| extension.to_ascii_lowercase())
            .collect();
        if let Some(missing) = extensions.iter().find(|claimed| !read.contains(claimed)) {
            return Err(format!(
                "its manifest claims files of .{missing}, which it does not say that it reads"
            ));
        }
        if !self.tiers().contains(&Tier::Full) {
            return Err("it does not develop at the whole size".into());
        }
        if self.pixels().is_empty() {
            return Err("it develops in no pixels that the engine reads".into());
        }
        self.concurrency.requests = self.concurrency.requests.clamp(1, 64);
        self.concurrency.processes = self.concurrency.processes.clamp(1, 16);
        self.settings = kept_settings(&self.settings);
        self.targets.retain(|target| is_id(&target.id));
        self.targets.truncate(MOST_SETTINGS);
        Ok(self)
    }

    /// The tiers that it develops at, the largest first.
    #[must_use]
    pub fn tiers(&self) -> Vec<Tier> {
        Tier::ALL
            .into_iter()
            .filter(|tier| self.tiers.iter().any(|name| name == tier.name()))
            .collect()
    }

    /// The pixels that it develops in.
    #[must_use]
    pub fn pixels(&self) -> Vec<RawPixels> {
        RawPixels::ALL
            .into_iter()
            .filter(|pixels| self.pixel_formats.iter().any(|name| name == pixels.name()))
            .collect()
    }

    /// Whether it answers a request.
    #[must_use]
    pub fn answers(&self, request: &str) -> bool {
        if self.requests.is_empty() {
            request::BASE.contains(&request)
        } else {
            self.requests.iter().any(|name| name == request)
        }
    }
}

/// The picture of a clip, as a plugin says it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProbedVideo {
    /// Its width, at the whole size.
    pub width: u32,
    /// Its height, at the whole size.
    pub height: u32,
    /// Its rate of frames.
    pub rate: ProbedRate,
    /// How many frames it has.
    pub frames: i64,
    /// The bits of each sample of the sensor (12 of Blackmagic RAW); 16 where it says none.
    #[serde(default)]
    pub bits: Option<u8>,
}

/// A rate of frames, as a plugin says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct ProbedRate {
    /// The frames in `den` seconds.
    pub num: u32,
    /// The seconds that `num` frames last.
    pub den: u32,
}

/// A timecode, as a plugin says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct ProbedTimecode {
    /// The number of the first frame, from `00:00:00:00` at the rate of the clip.
    pub frame: i64,
    /// Whether it is written dropping frames.
    #[serde(default)]
    pub drop_frame: bool,
}

/// The sound of a clip, as a plugin says it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProbedAudio {
    /// Its samples a second.
    pub rate: u32,
    /// How many channels it has.
    pub channels: u16,
    /// How many samples of each channel it has.
    pub frames: i64,
    /// The name of its codec in the file, as libav names it (`pcm_s24le`), where it says.
    #[serde(default)]
    pub codec: Option<String>,
}

/// The size of the frames of a tier, as a plugin says it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProbedSize {
    /// The name of the tier.
    pub tier: String,
    /// The width of a frame of it.
    pub width: u32,
    /// The height of a frame of it.
    pub height: u32,
}

/// What a plugin says of a file: the answer to `probe`, and to `open`, which says the clip too.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Probed {
    /// The clip, of an answer to `open`: what its frames are asked by.
    #[serde(default)]
    pub clip: Option<u64>,
    /// The id of its format among those of the plugin.
    pub format: String,
    /// Its picture.
    pub video: ProbedVideo,
    /// The sizes of the tiers that it is developed at; the whole size alone where there is
    /// none.
    #[serde(default)]
    pub sizes: Vec<ProbedSize>,
    /// The timecode of its first frame.
    #[serde(default)]
    pub timecode: Option<ProbedTimecode>,
    /// The name of its reel.
    #[serde(default)]
    pub reel: Option<String>,
    /// Its sound.
    #[serde(default)]
    pub audio: Option<ProbedAudio>,
    /// What the camera wrote of it: an object whose members are texts, numbers, or true or
    /// false.
    #[serde(default)]
    pub metadata: serde_json::Value,
    /// The settings of its developing that the clip narrows, each described whole.
    #[serde(default)]
    pub settings: Vec<SettingSpec>,
    /// The values of its settings as the file says them.
    #[serde(default)]
    pub camera: serde_json::Value,
    /// Their values as its sidecar says them: an object, where it has a sidecar.
    #[serde(default)]
    pub sidecar: serde_json::Value,
}

/// A text of at most `most` characters, with no control character in it.
fn text(value: &str, most: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// What a camera wrote of a clip, as text: the members of an object that are texts, numbers, or
/// true or false, by names that are short enough.
fn metadata(value: &serde_json::Value) -> BTreeMap<String, String> {
    let mut kept = BTreeMap::new();
    for (key, value) in value.as_object().into_iter().flatten() {
        let written = match value {
            serde_json::Value::String(written) => text(written, LONGEST_TEXT),
            serde_json::Value::Number(number) => number.to_string(),
            serde_json::Value::Bool(on) => on.to_string(),
            _ => continue,
        };
        let key = text(key, LONGEST_KEY);
        if kept.len() < MOST_METADATA && !key.is_empty() {
            kept.insert(key, written);
        }
    }
    kept
}

/// Whether a tier of `divisor` may have frames of `size`, of a clip that is `whole` wide or
/// high: what the whole divided by it is, rounded down or up (the libraries of the makers do
/// either).
fn plausible(whole: u32, size: u32, divisor: u32) -> bool {
    size >= 1 && size >= whole / divisor && size <= whole.div_ceil(divisor)
}

impl Probed {
    /// Read what a plugin answered `probe` or `open` with.
    ///
    /// # Errors
    /// It is no JSON, or lacks what every answer has; the error says which.
    pub fn read(body: &[u8]) -> Result<Probed, String> {
        serde_json::from_slice(body).map_err(|error| format!("its answer cannot be read: {error}"))
    }

    /// The sizes of the tiers that the clip is developed at, among those that the plugin
    /// develops at, the largest first.
    fn sizes(&self, hello: &Hello) -> Result<Vec<(Tier, u32, u32)>, String> {
        let (width, height) = (self.video.width, self.video.height);
        let mut sizes = vec![(Tier::Full, width, height)];
        for tier in hello.tiers() {
            if tier == Tier::Full {
                continue;
            }
            let Some(said) = self.sizes.iter().find(|size| size.tier == tier.name()) else {
                continue;
            };
            let divisor = tier.divisor();
            if !plausible(width, said.width, divisor) || !plausible(height, said.height, divisor) {
                return Err(format!(
                    "a {} of {width}x{height} that is {}x{}",
                    tier.name(),
                    said.width,
                    said.height
                ));
            }
            sizes.push((tier, said.width, said.height));
        }
        Ok(sizes)
    }

    /// What the answer says of the file, checked, as the facts of a clip of camera raw: `hello`
    /// is what the plugin said of itself.
    ///
    /// # Errors
    /// What it says cannot be: a format that is not the plugin's, a picture with no size or one
    /// beyond any camera's, no rate or frames, sound with no rate or channels, a tier whose size
    /// is not that of the clip divided. The error says which.
    #[allow(
        clippy::too_many_lines,
        reason = "each thing that is said of a clip, checked in its turn"
    )]
    pub fn facts(&self, hello: &Hello) -> Result<RawFacts, String> {
        let format = hello
            .formats
            .iter()
            .find(|format| format.id == self.format)
            .ok_or_else(|| format!("a format {:?} that is not one of its own", self.format))?;
        let video = &self.video;
        if !(1..=WIDEST).contains(&video.width) || !(1..=WIDEST).contains(&video.height) {
            return Err(format!("a picture of {}x{}", video.width, video.height));
        }
        let ProbedRate { num, den } = video.rate;
        if num == 0 || den == 0 || u64::from(num) > u64::from(den) * u64::from(FASTEST) {
            return Err(format!("a rate of {num}/{den} frames a second"));
        }
        let rate = Rate { num, den };
        if !(1..=i64::from(i32::MAX)).contains(&video.frames) {
            return Err(format!("a picture of {} frames", video.frames));
        }
        let sound = match &self.audio {
            Some(audio) => {
                let rate_is_one = (8000..=768_000).contains(&audio.rate);
                if !rate_is_one || !(1..=64).contains(&audio.channels) || audio.frames < 0 {
                    return Err(format!(
                        "sound of {} channels at {} Hz, of {} samples",
                        audio.channels, audio.rate, audio.frames
                    ));
                }
                Some(RawSound {
                    rate: audio.rate,
                    channels: audio.channels,
                    frames: audio.frames,
                })
            }
            None => None,
        };
        let timecode = self
            .timecode
            .filter(|timecode| timecode.frame >= 0)
            .map(|timecode| Timecode {
                frame: timecode.frame,
                drop_frame: timecode.drop_frame,
            });
        let reel = self
            .reel
            .as_deref()
            .map(|reel| text(reel, LONGEST_REEL))
            .filter(|reel| !reel.is_empty());
        let codec = format.codec.clone().unwrap_or_else(|| format.id.clone());
        let facts = Facts {
            // A frame lasts `den / num` of a second: counted in ticks of `1 / num`, `den` each.
            duration: Time {
                ticks: video.frames * i64::from(den),
                scale: num,
            },
            video: Some(VideoFacts {
                still: false,
                width: video.width,
                height: video.height,
                rate,
                codec,
                bits: video
                    .bits
                    .filter(|bits| (8..=32).contains(bits))
                    .unwrap_or(16),
                rotation: 0,
                mirror: false,
                color: None,
            }),
            audio: self.audio.as_ref().map(|audio| AudioFacts {
                rate: audio.rate,
                channels: audio.channels,
                codec: audio
                    .codec
                    .as_deref()
                    .map(|codec| text(codec, LONGEST_KEY))
                    .filter(|codec| !codec.is_empty())
                    .unwrap_or_else(|| "pcm".to_owned()),
                layout: None,
                // One stream, which is the plugin's to read: so that nothing looks for the
                // streams of the file with libav, which is never given it.
                streams: Some(vec![AudioStream {
                    index: 0,
                    channels: audio.channels,
                    layout: None,
                }]),
            }),
            timecode,
            reel,
            time_reference: None,
        };
        // The settings of the plugin, each as the clip narrows it, in the order of the plugin;
        // then what the clip alone has.
        let narrowed = kept_settings(&self.settings);
        let mut settings: Vec<SettingSpec> = hello
            .settings
            .iter()
            .filter(|spec| spec.formats.is_empty() || spec.formats.contains(&self.format))
            .map(|spec| {
                narrowed
                    .iter()
                    .find(|narrow| narrow.id == spec.id)
                    .unwrap_or(spec)
                    .clone()
            })
            .collect();
        for narrow in &narrowed {
            if settings.iter().all(|spec| spec.id != narrow.id) {
                settings.push(narrow.clone());
            }
        }
        Ok(RawFacts {
            facts,
            source: hello.plugin.id.clone(),
            format: self.format.clone(),
            frames: video.frames,
            sizes: self.sizes(hello)?,
            pixels: hello.pixels(),
            sound,
            metadata: metadata(&self.metadata),
            settings,
            camera: RawSettings::of_json(&self.camera),
            sidecar: self
                .sidecar
                .is_object()
                .then(|| RawSettings::of_json(&self.sidecar)),
            targets: hello.targets.clone(),
        })
    }
}

/// What a plugin says of a frame that it developed: the answer to `frame`, whose payload is the
/// pixels.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Framed {
    /// The number of the frame.
    pub frame: i64,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// The pixels that it is in, by their name.
    pub pixel_format: String,
    /// Its colours.
    #[serde(default)]
    pub color: RawColor,
}

/// What a plugin says of samples that it read: the answer to `audio`, whose payload is the
/// samples, little-endian floats of 32 bits, a value of each channel after another.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Sounded {
    /// The first sample.
    pub start: i64,
    /// How many samples of each channel the payload holds.
    pub frames: u32,
    /// Their rate.
    pub rate: u32,
    /// How many channels they are of.
    pub channels: u16,
}

/// What a plugin says of a sidecar: the answer to `sidecar.read`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Sidecar {
    /// Whether the file has one.
    #[serde(default)]
    pub exists: bool,
    /// The settings that it says.
    #[serde(default)]
    pub settings: serde_json::Value,
}

/// An error of a plugin: the body of a message of the kind of errors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Refusal {
    /// What went wrong, for a program to read: one of [`code`].
    #[serde(default)]
    pub code: String,
    /// What went wrong, in English.
    #[serde(default)]
    pub message: String,
    /// The last frame or sample that there is, of [`code::OUT_OF_RANGE`], where it says.
    #[serde(default)]
    pub last: Option<i64>,
}

impl Refusal {
    /// Read the body of an error; one that cannot be read is an error of [`code::INTERNAL`]
    /// that says so.
    #[must_use]
    pub fn read(body: &[u8]) -> Refusal {
        serde_json::from_slice(body).unwrap_or_else(|error| Refusal {
            code: code::INTERNAL.to_owned(),
            message: format!("an error that cannot be read: {error}"),
            last: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::raw::SettingValue;

    /// What a plugin of this version says of itself, in full.
    fn greeting() -> serde_json::Value {
        json!({
            "protocol": {"major": 1, "minor": 0},
            "plugin": {
                "id": "fake-raw", "name": "Fake RAW", "version": "1.2.3",
                "vendor": "Columbina", "sdk": "none"
            },
            "formats": [
                {"id": "fraw", "name": "Fake RAW", "extensions": ["fraw", "FRW"], "codec": "fraw"}
            ],
            "requests": [
                "hello", "probe", "open", "close", "frame", "audio", "sidecar.read",
                "sidecar.write", "cancel", "bye"
            ],
            "tiers": ["full", "half", "quarter", "eighth"],
            "pixel_formats": ["rgba16", "rgbaf16"],
            "gpu": {"decodes": true, "active": "cuda", "pipelines": ["cuda", "opencl"]},
            "concurrency": {"requests": 4, "processes": 1},
            "settings": [
                {"id": "exposure", "label": "Exposure", "type": "number", "min": -5, "max": 5,
                 "step": 0.01, "default": 0, "unit": "stops", "group": "Exposure"},
                {"id": "iso", "label": "ISO", "type": "choice", "default": "800",
                 "options": [{"value": "400"}, {"value": "800"}, {"value": "1600"}]},
                {"id": "gamma", "label": "Gamma", "type": "choice", "default": "film",
                 "options": [{"value": "film", "label": "Film"}, {"value": "video"}]},
                {"id": "contrast", "label": "Contrast", "type": "number", "min": 0, "max": 2,
                 "default": 1, "when": {"gamma": ["film"]}}
            ],
            "targets": [
                {"id": "linear_rec2020", "color": {"gamut": "rec2020", "gamma": "linear"},
                 "pixel_format": "rgbaf16", "overrides": ["gamma"]}
            ]
        })
    }

    fn hello(value: &serde_json::Value) -> Result<Hello, String> {
        Hello::read(value.to_string().as_bytes())?.check("fake-raw", &["fraw".to_owned()])
    }

    #[test]
    fn a_greeting_is_read_whole_and_written_again_as_it_was() {
        let read = hello(&greeting()).unwrap();
        assert_eq!(read.protocol, Version { major: 1, minor: 0 });
        assert_eq!(read.plugin.sdk.as_deref(), Some("none"));
        assert_eq!(read.tiers(), Tier::ALL);
        assert_eq!(read.pixels(), RawPixels::ALL);
        assert_eq!(
            read.concurrency,
            Concurrency {
                requests: 4,
                processes: 1
            }
        );
        assert_eq!(read.gpu.active.as_deref(), Some("cuda"));
        assert_eq!(read.settings.len(), 4);
        assert_eq!(read.settings[0].default, Some(SettingValue::Number(0.0)));
        assert_eq!(read.targets[0].color.gamma.as_deref(), Some("linear"));
        assert!(read.answers("sidecar.write"));
        assert!(!read.answers("trim"));
        // What a client is told of it is what it said: read again, it is the same.
        let written = serde_json::to_value(&read).unwrap();
        assert_eq!(Hello::read(written.to_string().as_bytes()).unwrap(), read);
    }

    #[test]
    fn a_greeting_of_a_later_minor_version_is_read_for_what_is_known_of_it() {
        let mut later = greeting();
        later["protocol"] = json!({"major": 1, "minor": 7, "patch": 2});
        later["tiers"] = json!(["full", "half", "sixteenth"]);
        later["pixel_formats"] = json!(["rgba16", "rgb48", "bayer16"]);
        later["requests"] = json!(["hello", "probe", "open", "close", "frame", "trim"]);
        later["settings"][0]["curve"] = json!([[0, 0], [1, 1]]);
        later["settings"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "curve", "type": "curve", "points": 16}));
        later["immersive"] = json!({"eyes": 2});
        let read = hello(&later).unwrap();
        assert_eq!(read.protocol.minor, 7);
        assert_eq!(read.tiers(), [Tier::Full, Tier::Half]);
        assert_eq!(read.pixels(), [RawPixels::Rgba16]);
        assert!(read.answers("trim"));
        assert!(!read.answers("audio"));
        assert_eq!(read.settings.len(), 5);
        assert_eq!(read.settings[4].known_kind(), None);
    }

    #[test]
    fn the_least_greeting_takes_what_is_left_out_as_the_least() {
        let least = json!({
            "protocol": {"major": 1},
            "plugin": {"id": "fake-raw"},
            "formats": [{"id": "fraw", "extensions": ["fraw"]}],
            "tiers": ["full"],
            "pixel_formats": ["rgbaf16"],
        });
        let read = hello(&least).unwrap();
        assert_eq!(read.protocol.minor, 0);
        assert_eq!(read.concurrency, Concurrency::default());
        assert_eq!(read.gpu, Gpu::default());
        assert!(read.answers("frame"));
        assert!(!read.answers("audio"));
        assert!(!read.answers("sidecar.write"));
        assert_eq!(read.settings, [] as [SettingSpec; 0]);
    }

    #[test]
    fn a_greeting_that_cannot_be_is_refused_with_why() {
        let refused = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut said = greeting();
            change(&mut said);
            hello(&said).unwrap_err()
        };
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["protocol"]["major"] = json!(2)),
            "it speaks version 2 of the protocol of plugins, and this engine speaks version 1"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["plugin"]["id"] = json!("another")),
            "it says that it is the plugin \"another\", and its manifest says \"fake-raw\""
        );
        assert_eq!(
            refused(
                &|said: &mut serde_json::Value| said["formats"][0]["extensions"] = json!(["frw"])
            ),
            "its manifest claims files of .fraw, which it does not say that it reads"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["tiers"] = json!(["half"])),
            "it does not develop at the whole size"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["pixel_formats"] = json!(["rgb48"])),
            "it develops in no pixels that the engine reads"
        );
        assert!(
            refused(&|said: &mut serde_json::Value| said["protocol"] = json!("1.0"))
                .starts_with("its greeting cannot be read: ")
        );
        assert!(Hello::read(b"CUDA initialised\n")
            .unwrap_err()
            .starts_with("its greeting cannot be read: "));
    }

    #[test]
    fn what_a_greeting_says_beyond_measure_is_cut_to_measure() {
        let mut said = greeting();
        said["concurrency"] = json!({"requests": 100_000, "processes": 0});
        let settings = said["settings"].as_array_mut().unwrap();
        // The same id twice, an id that is none, and more settings than any palette shows.
        settings.push(json!({"id": "exposure", "type": "toggle"}));
        settings.push(json!({"id": "Not An Id", "type": "toggle"}));
        for number in 0..600 {
            settings.push(json!({"id": format!("s{number}"), "type": "toggle"}));
        }
        said["targets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "", "color": {}}));
        let read = hello(&said).unwrap();
        assert_eq!(
            read.concurrency,
            Concurrency {
                requests: 64,
                processes: 1
            }
        );
        assert_eq!(read.settings.len(), 512);
        assert_eq!(
            read.settings[0].kind, "number",
            "the first of an id is kept"
        );
        assert!(read.settings.iter().all(|spec| is_id(&spec.id)));
        assert_eq!(read.targets.len(), 1);
    }

    /// What a plugin says of a clip, in full.
    fn clip() -> serde_json::Value {
        json!({
            "clip": 3,
            "format": "fraw",
            "video": {
                "width": 6144, "height": 3456, "rate": {"num": 24000, "den": 1001},
                "frames": 240, "bits": 12
            },
            "sizes": [
                {"tier": "full", "width": 6144, "height": 3456},
                {"tier": "half", "width": 3072, "height": 1728},
                {"tier": "quarter", "width": 1536, "height": 864},
                {"tier": "eighth", "width": 768, "height": 432},
                {"tier": "sixteenth", "width": 384, "height": 216}
            ],
            "timecode": {"frame": 86400, "drop_frame": false},
            "reel": "  A001_C012  ",
            "audio": {"rate": 48000, "channels": 2, "frames": 480_480, "codec": "pcm_s24le"},
            "metadata": {
                "camera_type": "Fake Cinema Camera 6K", "iso": 800, "anamorphic": false,
                "lens": {"focal": 35}, "": "no name"
            },
            "settings": [
                {"id": "iso", "label": "ISO", "type": "choice", "default": "400",
                 "options": [{"value": "400"}, {"value": "3200"}]},
                {"id": "lut", "label": "Apply LUT", "type": "toggle", "default": false}
            ],
            "camera": {"exposure": 0.0, "iso": "400", "gamma": "film"},
            "sidecar": {"exposure": 0.5}
        })
    }

    fn facts(value: &serde_json::Value) -> Result<RawFacts, String> {
        Probed::read(value.to_string().as_bytes())?.facts(&hello(&greeting()).unwrap())
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "each thing that is said of a clip, read in its turn"
    )]
    fn what_a_plugin_says_of_a_clip_becomes_the_facts_of_media() {
        let read = facts(&clip()).unwrap();
        let video = read.facts.video.as_ref().unwrap();
        assert_eq!((video.width, video.height, video.bits), (6144, 3456, 12));
        assert_eq!(
            video.rate,
            Rate {
                num: 24000,
                den: 1001
            }
        );
        assert_eq!(video.codec, "fraw");
        assert!(!video.still);
        // 240 frames of 1001/24000 of a second each.
        assert_eq!(
            read.facts.duration,
            Time {
                ticks: 240_240,
                scale: 24000
            }
        );
        assert_eq!(
            read.facts.timecode,
            Some(Timecode {
                frame: 86400,
                drop_frame: false
            })
        );
        assert_eq!(read.facts.reel.as_deref(), Some("A001_C012"));
        let audio = read.facts.audio.as_ref().unwrap();
        assert_eq!(
            (audio.rate, audio.channels, audio.codec.as_str()),
            (48000, 2, "pcm_s24le")
        );
        // Its sound is one stream, the plugin's: none is left to be looked for.
        assert_eq!(
            audio.streams,
            Some(vec![AudioStream {
                index: 0,
                channels: 2,
                layout: None
            }])
        );
        assert_eq!(
            read.sound,
            Some(RawSound {
                rate: 48000,
                channels: 2,
                frames: 480_480
            })
        );
        assert_eq!(
            (read.source.as_str(), read.format.as_str(), read.frames),
            ("fake-raw", "fraw", 240)
        );
        assert_eq!(
            read.sizes,
            [
                (Tier::Full, 6144, 3456),
                (Tier::Half, 3072, 1728),
                (Tier::Quarter, 1536, 864),
                (Tier::Eighth, 768, 432)
            ]
        );
        assert_eq!(read.pixels, RawPixels::ALL);
        // Texts, numbers and true or false, by names that are names.
        let metadata: Vec<(&str, &str)> = read
            .metadata
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            metadata,
            [
                ("anamorphic", "false"),
                ("camera_type", "Fake Cinema Camera 6K"),
                ("iso", "800")
            ]
        );
        // The settings of the plugin in its order, the ISO as the clip narrows it, then what the
        // clip alone has.
        let ids: Vec<&str> = read.settings.iter().map(|spec| spec.id.as_str()).collect();
        assert_eq!(ids, ["exposure", "iso", "gamma", "contrast", "lut"]);
        assert_eq!(read.settings[1].options.len(), 2);
        assert_eq!(
            read.settings[1].default,
            Some(SettingValue::Choice("400".to_owned()))
        );
        assert_eq!(
            read.camera.0["gamma"],
            SettingValue::Choice("film".to_owned())
        );
        assert_eq!(
            read.sidecar.as_ref().map(|sidecar| &sidecar.0["exposure"]),
            Some(&SettingValue::Number(0.5))
        );
        assert_eq!(read.targets.len(), 1);
    }

    #[test]
    fn the_least_that_is_said_of_a_clip_is_a_picture_at_the_whole_size() {
        let least = json!({
            "format": "fraw",
            "video": {"width": 1920, "height": 1080, "rate": {"num": 25, "den": 1}, "frames": 1},
        });
        let read = facts(&least).unwrap();
        assert_eq!(read.sizes, [(Tier::Full, 1920, 1080)]);
        assert_eq!(
            read.facts.duration,
            Time {
                ticks: 1,
                scale: 25
            }
        );
        assert_eq!(read.facts.video.as_ref().unwrap().bits, 16);
        assert_eq!(read.facts.audio, None);
        assert_eq!(read.facts.timecode, None);
        assert_eq!(read.sidecar, None);
        assert_eq!(read.camera, RawSettings::default());
        assert_eq!(read.settings.len(), 4, "those of the plugin");
    }

    #[test]
    fn what_cannot_be_of_a_clip_is_refused_with_what_it_is() {
        let refused = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut said = clip();
            change(&mut said);
            facts(&said).unwrap_err()
        };
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["format"] = json!("r3d")),
            "a format \"r3d\" that is not one of its own"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["video"]["width"] = json!(0)),
            "a picture of 0x3456"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["video"]["height"] = json!(40000)),
            "a picture of 6144x40000"
        );
        assert_eq!(
            refused(
                &|said: &mut serde_json::Value| said["video"]["rate"] = json!({"num": 0, "den": 1})
            ),
            "a rate of 0/1 frames a second"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["video"]["rate"] =
                json!({"num": 1_000_001, "den": 1000})),
            "a rate of 1000001/1000 frames a second"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["video"]["frames"] = json!(0)),
            "a picture of 0 frames"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["video"]["frames"] = json!(1_i64 << 40)),
            "a picture of 1099511627776 frames"
        );
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["audio"]["channels"] = json!(0)),
            "sound of 0 channels at 48000 Hz, of 480480 samples"
        );
        // A half that is the whole: the frames of the tier would be read as four times what
        // they are.
        assert_eq!(
            refused(&|said: &mut serde_json::Value| said["sizes"][1] =
                json!({"tier": "half", "width": 6144, "height": 3456})),
            "a half of 6144x3456 that is 6144x3456"
        );
        assert!(
            refused(&|said: &mut serde_json::Value| said["video"]["width"] = json!(-1))
                .starts_with("its answer cannot be read: ")
        );
        assert!(refused(&|said: &mut serde_json::Value| {
            said.as_object_mut().unwrap().remove("video");
        })
        .starts_with("its answer cannot be read: "));
    }

    #[test]
    fn a_tier_of_an_odd_size_is_the_whole_divided_and_rounded_either_way() {
        assert!(plausible(4609, 2304, 2));
        assert!(plausible(4609, 2305, 2));
        assert!(!plausible(4609, 2303, 2));
        assert!(!plausible(4609, 2306, 2));
        assert!(plausible(7, 1, 8));
        assert!(!plausible(7, 0, 8));
    }

    #[test]
    fn the_answers_to_the_other_requests_are_read_with_what_a_later_version_adds() {
        let framed: Framed = serde_json::from_value(json!({
            "frame": 12, "width": 3072, "height": 1728, "pixel_format": "rgba16",
            "color": {"gamut": "rec2020", "gamma": "linear", "white": "d65"},
            "gpu_ms": 4.5,
        }))
        .unwrap();
        assert_eq!(
            (framed.frame, framed.width, framed.height),
            (12, 3072, 1728)
        );
        assert_eq!(framed.color.gamut.as_deref(), Some("rec2020"));
        assert_eq!(framed.color.ocio, None);
        let sounded: Sounded = serde_json::from_value(json!({
            "start": 48000, "frames": 1024, "rate": 48000, "channels": 2, "format": "f32",
        }))
        .unwrap();
        assert_eq!(
            (sounded.start, sounded.frames, sounded.channels),
            (48000, 1024, 2)
        );
        let sidecar: Sidecar =
            serde_json::from_value(json!({"exists": true, "settings": {"iso": "800"}})).unwrap();
        assert!(sidecar.exists);
        assert_eq!(
            RawSettings::of_json(&sidecar.settings).0["iso"],
            SettingValue::Choice("800".to_owned())
        );
        let none: Sidecar = serde_json::from_value(json!({})).unwrap();
        assert!(!none.exists);
    }

    #[test]
    fn an_error_is_read_and_one_that_cannot_be_read_is_an_error_all_the_same() {
        let refusal = Refusal::read(
            br#"{"code": "out_of_range", "message": "there is no frame 300", "last": 239, "x": 1}"#,
        );
        assert_eq!(
            (
                refusal.code.as_str(),
                refusal.message.as_str(),
                refusal.last
            ),
            ("out_of_range", "there is no frame 300", Some(239))
        );
        assert_eq!(Refusal::read(b"{}"), Refusal::default());
        let broken = Refusal::read(b"\xff\xfe");
        assert_eq!(broken.code, "internal");
        assert!(broken.message.starts_with("an error that cannot be read: "));
    }

    #[test]
    fn ids_are_short_and_of_lowercase_letters_digits_and_two_marks() {
        let (longest, longer) = ("a".repeat(64), "a".repeat(65));
        for id in [
            "a",
            "blackmagic-raw",
            "white_balance",
            "s0",
            longest.as_str(),
        ] {
            assert!(is_id(id), "{id}");
        }
        for id in ["", "ISO", "white balance", "a.b", "é", longer.as_str()] {
            assert!(!is_id(id), "{id}");
        }
    }
}
