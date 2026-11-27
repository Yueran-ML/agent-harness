//! Camera raw: files whose pictures are developed as they are read, by what is said of them
//! then (their settings), at the size that is asked for (a tier).
//!
//! A [`RawSource`] reads the files of some formats of camera raw; a [`RawClip`] is one file of
//! it, open. There are to be three kinds of source, and whoever asks for a frame does not know
//! which it has:
//!
//! - a plugin, a program apart from the engine that holds the library of the maker of a camera
//!   ([`crate::plugin`]): Blackmagic RAW. Its frames come developed, as R'G'B'A;
//! - `LibRaw`, in the engine: `CinemaDNG` and the raw files of photographs;
//! - libav and the engine's own developing: `ProRes` RAW ([`crate::prores_raw`]).
//!
//! All three are written (`LibRaw`'s in [`crate::cinema_dng`] and [`crate::raw_still`]). The
//! second and the third give their pictures as a mosaic
//! ([`crate::PictureFormat::Mosaic`]), which whoever draws the picture tells by its format as
//! it does for every other picture, and develops as it is uploaded.
//!
//! # Which source reads a file
//!
//! A [`Registry`] holds the sources that can be used, and says of a path what reads it
//! ([`Registry::route`]): a source that claims its extension, or libav, or nothing that is
//! there, for a format that is known to be read by a plugin that is not ([`KNOWN_RAW`]).
//! [`shared`] is the registry of the process, which [`crate::probe()`] asks before libav is given
//! a file: a file that a source claims, or of a known format of camera raw, is never opened by
//! libav, whoever asks.
//!
//! `ProRes` RAW is a `.mov` as ordinary video is, and is told by what it holds, not by its name:
//! by the codec of its picture ([`crate::prores_raw::CODEC`]), which [`crate::probe()`] finds as
//! it opens the file and which the facts of its media keep, so that it is routed by
//! [`Registry::route_media`]. libav opens it (its sound and its timecode are libav's); its
//! picture is read by its source, which libav decodes for.
//!
//! # Settings
//!
//! What a source lets be set of its developing it says itself ([`SettingSpec`]): the engine
//! knows no setting by its name. [`RawSettings`] are values by the ids of those specs; a
//! setting that is not among them is developed as the file (and its sidecar) says.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use columbina_model::{ColorRange, Facts};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{MediaError, NativePicture, PictureFormat};

/// How much of the size of a clip a frame is developed at: all of it, or a half, a quarter or an
/// eighth of its width and of its height, which the makers' libraries develop faster by as much.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// The whole size.
    Full,
    /// Half the width and half the height.
    Half,
    /// A quarter of each.
    Quarter,
    /// An eighth of each.
    Eighth,
}

impl Tier {
    /// Every tier, the largest first.
    pub const ALL: [Tier; 4] = [Tier::Full, Tier::Half, Tier::Quarter, Tier::Eighth];

    /// Its name, as the protocol of plugins writes it: `full`, `half`, `quarter` or `eighth`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Half => "half",
            Self::Quarter => "quarter",
            Self::Eighth => "eighth",
        }
    }

    /// The tier of a name, if it is one.
    #[must_use]
    pub fn parse(name: &str) -> Option<Tier> {
        Self::ALL.into_iter().find(|tier| tier.name() == name)
    }

    /// What the width and the height are divided by: 1, 2, 4 or 8.
    #[must_use]
    pub fn divisor(self) -> u32 {
        match self {
            Self::Full => 1,
            Self::Half => 2,
            Self::Quarter => 4,
            Self::Eighth => 8,
        }
    }
}

/// How the pixels of a developed frame are written: R, G, B and A, in that order, a pixel after
/// another and a row after another from the top, with nothing between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RawPixels {
    /// Four little-endian words of 16 bits a pixel, each a code at full scale (65535 is the
    /// most): for a picture encoded as log or for a display. It becomes
    /// [`PictureFormat::Rgba64`].
    Rgba16,
    /// Four little-endian half floats a pixel: for linear light, whose values go beyond 1 and
    /// below 0. It becomes [`PictureFormat::RgbaF16`].
    RgbaF16,
}

impl RawPixels {
    /// Both, the words first.
    pub const ALL: [RawPixels; 2] = [RawPixels::Rgba16, RawPixels::RgbaF16];
    /// The bytes of a pixel of either.
    pub const BYTES: u64 = 8;

    /// Its name, as the protocol of plugins writes it: `rgba16` or `rgbaf16`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Rgba16 => "rgba16",
            Self::RgbaF16 => "rgbaf16",
        }
    }

    /// The pixels of a name, if it is one.
    #[must_use]
    pub fn parse(name: &str) -> Option<RawPixels> {
        Self::ALL.into_iter().find(|pixels| pixels.name() == name)
    }

    /// The format of a picture that is laid out so.
    #[must_use]
    pub fn format(self) -> PictureFormat {
        match self {
            Self::Rgba16 => PictureFormat::Rgba64,
            Self::RgbaF16 => PictureFormat::RgbaF16,
        }
    }
}

/// The value of a setting of the developing of a clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    /// On or off.
    Toggle(bool),
    /// A number, whole or not.
    Number(f64),
    /// One of the choices of a list, by its value.
    Choice(String),
}

impl SettingValue {
    /// The value that some JSON is, if it is one: true or false, a number, or a string.
    #[must_use]
    pub fn of_json(value: &serde_json::Value) -> Option<SettingValue> {
        match value {
            serde_json::Value::Bool(on) => Some(Self::Toggle(*on)),
            serde_json::Value::Number(number) => number.as_f64().map(Self::Number),
            serde_json::Value::String(text) => Some(Self::Choice(text.clone())),
            _ => None,
        }
    }

    /// It as JSON; none of a number that is not finite, which JSON cannot write.
    #[must_use]
    pub fn to_json(&self) -> Option<serde_json::Value> {
        match self {
            Self::Toggle(on) => Some(serde_json::Value::Bool(*on)),
            Self::Number(number) => serde_json::Number::from_f64(*number).map(Into::into),
            Self::Choice(text) => Some(serde_json::Value::String(text.clone())),
        }
    }
}

/// Read a value of a setting where one may be written, taking anything else for none, so that
/// what a later plugin writes there does not keep the rest from being read.
fn lenient_value<'de, D: Deserializer<'de>>(from: D) -> Result<Option<SettingValue>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(SettingValue::of_json(&value))
}

/// Read a list of values of settings, leaving out what is no value.
fn lenient_values<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<SettingValue>, D::Error> {
    let values = Vec::<serde_json::Value>::deserialize(from)?;
    Ok(values.iter().filter_map(SettingValue::of_json).collect())
}

/// Settings of the developing of a clip: values by the ids of the settings of its source
/// ([`SettingSpec::id`]). One that is not there is as the file, and its sidecar, say.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RawSettings(pub BTreeMap<String, SettingValue>);

impl RawSettings {
    /// Whether nothing is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The settings that an object of JSON holds: each member that is a value of a setting, and
    /// no other. Nothing of what is not an object.
    #[must_use]
    pub fn of_json(value: &serde_json::Value) -> RawSettings {
        let Some(members) = value.as_object() else {
            return RawSettings::default();
        };
        RawSettings(
            members
                .iter()
                .filter_map(|(id, value)| Some((id.clone(), SettingValue::of_json(value)?)))
                .collect(),
        )
    }

    /// They as an object of JSON, in the order of their ids; a number that is not finite is left
    /// out.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::Value::Object(
            self.0
                .iter()
                .filter_map(|(id, value)| Some((id.clone(), value.to_json()?)))
                .collect(),
        )
    }

    /// A text that two settings share only if they are the same: what a frame developed with
    /// them is kept by, beside its clip, its number and its tier.
    #[must_use]
    pub fn key(&self) -> String {
        self.to_json().to_string()
    }
}

/// A choice of a setting that is a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What is set.
    pub value: String,
    /// What is shown; the value where it is empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// What kind of control a setting is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingKind {
    /// A number in a range, whole or not (`number`).
    Number,
    /// A whole number in a range (`integer`).
    Integer,
    /// On or off (`toggle`).
    Toggle,
    /// One of a list (`choice`).
    Choice,
}

/// A setting of the developing of clips that a source lets be set, as it describes it: the
/// Camera Raw palette is made of these, in their order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingSpec {
    /// What it is set by: 1 to 64 of `a`–`z`, `0`–`9` and `_`.
    pub id: String,
    /// Its name, in English, as it is shown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Its kind, as it is written: `number`, `integer`, `toggle` or `choice`
    /// ([`SettingSpec::known_kind`]). One of a kind that the engine does not know is kept, and not
    /// offered.
    #[serde(rename = "type")]
    pub kind: String,
    /// The least of a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// The most of a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// The step of a number, for a control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// The choices of a list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
    /// Its value where neither the file nor anyone says one.
    #[serde(
        default,
        deserialize_with = "lenient_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub default: Option<SettingValue>,
    /// What its number counts (`K`, `stops`), for a control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The name of the group of settings that it is shown in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The formats of the source that it is a setting of, by their ids; of all where empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<String>,
    /// When it can be set: for each setting named here, by its id, the values of that setting
    /// with which this one means something (a custom gamma's contrast only with the gammas
    /// that take one). Always where empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub when: BTreeMap<String, WhenValues>,
}

/// The values of another setting with which a setting can be set ([`SettingSpec::when`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WhenValues(#[serde(deserialize_with = "lenient_values")] pub Vec<SettingValue>);

impl SettingSpec {
    /// Its kind, if it is one that the engine knows.
    #[must_use]
    pub fn known_kind(&self) -> Option<SettingKind> {
        match self.kind.as_str() {
            "number" => Some(SettingKind::Number),
            "integer" => Some(SettingKind::Integer),
            "toggle" => Some(SettingKind::Toggle),
            "choice" => Some(SettingKind::Choice),
            _ => None,
        }
    }

    /// Whether `value` is one that it takes: of its kind, a number that is finite and within
    /// its range (and whole, of an integer), a choice that is among its options. Nothing is
    /// taken by a setting of a kind that the engine does not know.
    #[must_use]
    #[allow(clippy::float_cmp, reason = "a whole number has no fraction at all")]
    pub fn takes(&self, value: &SettingValue) -> bool {
        match (self.known_kind(), value) {
            (Some(SettingKind::Toggle), SettingValue::Toggle(_)) => true,
            (
                Some(kind @ (SettingKind::Number | SettingKind::Integer)),
                SettingValue::Number(n),
            ) => {
                n.is_finite()
                    && self.min.is_none_or(|min| *n >= min)
                    && self.max.is_none_or(|max| *n <= max)
                    && (kind == SettingKind::Number || n.fract() == 0.0)
            }
            (Some(SettingKind::Choice), SettingValue::Choice(choice)) => {
                self.options.iter().any(|option| option.value == *choice)
            }
            _ => false,
        }
    }
}

/// The colours of a developed frame, as its source says them. A source says a gamut and a gamma
/// by the names that the model writes its own by ([`columbina_model::Gamut`],
/// [`columbina_model::Gamma`]: `rec2020`, `linear`) where they are among those, and else, or
/// besides, the name of a colour space of the configuration of OCIO (`BMDFilm WideGamut Gen5`).
/// What the engine makes of them is the matter of its colour management, not of this crate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RawColor {
    /// The gamut, as the model names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamut: Option<String>,
    /// The gamma, as the model names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma: Option<String>,
    /// The colour space, as the configuration of OCIO names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocio: Option<String>,
}

/// Colours that a source develops to when it is asked for them by name, whatever the settings of
/// the clip say of its gamut and its gamma: what colour management asks for, which decides the
/// space that camera raw is developed to itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawTarget {
    /// What it is asked for by.
    pub id: String,
    /// The colours of a frame developed to it.
    #[serde(default)]
    pub color: RawColor,
    /// The pixels that it is developed in (`rgba16` or `rgbaf16`); either where none is said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_format: Option<String>,
    /// The settings, by their ids, that mean nothing while it is asked for: a client shows them
    /// as not to be set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<String>,
}

/// The sound of a clip of camera raw, read through its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawSound {
    /// Its samples a second.
    pub rate: u32,
    /// How many channels it has.
    pub channels: u16,
    /// How many samples of each channel it has.
    pub frames: i64,
}

/// What a source says of a file of camera raw.
#[derive(Clone, Debug, PartialEq)]
pub struct RawFacts {
    /// What it holds, as the model keeps it of any media: its duration, the size, the rate and
    /// the codec of its picture, its sound, its timecode and its reel.
    pub facts: Facts,
    /// The id of the source that read it.
    pub source: String,
    /// The id of its format among those of the source (`braw`).
    pub format: String,
    /// How many frames it has, numbered from 0.
    pub frames: i64,
    /// The tiers that it is developed at, each with the width and the height of a frame of it,
    /// the largest first; [`Tier::Full`] is always there.
    pub sizes: Vec<(Tier, u32, u32)>,
    /// The pixels that it is developed in.
    pub pixels: Vec<RawPixels>,
    /// Its sound, if it has any that its source reads.
    pub sound: Option<RawSound>,
    /// What the camera wrote of the clip (its model, its lens, its ISO), by names of the
    /// source's own, as text.
    pub metadata: BTreeMap<String, String>,
    /// The settings of its developing, described for this clip: those of its source, each as
    /// the clip narrows it (the ISOs of its camera).
    pub settings: Vec<SettingSpec>,
    /// The values of those settings as the file says them.
    pub camera: RawSettings,
    /// Their values as its sidecar says them, if it has one: over those of the file, where a
    /// clip is developed as its camera's metadata says.
    pub sidecar: Option<RawSettings>,
    /// The colours that it is developed to when they are asked for by name.
    pub targets: Vec<RawTarget>,
}

impl RawFacts {
    /// The width and the height of a frame developed at `tier`, if it is developed at it.
    #[must_use]
    pub fn size(&self, tier: Tier) -> Option<(u32, u32)> {
        self.sizes
            .iter()
            .find(|(at, _, _)| *at == tier)
            .map(|&(_, width, height)| (width, height))
    }

    /// The smallest tier whose frames are at least `width` wide and `height` high, as a monitor
    /// of that size is drawn from; the whole size where none is.
    #[must_use]
    pub fn tier_for(&self, width: u32, height: u32) -> Tier {
        self.sizes
            .iter()
            .rev()
            .find(|&&(_, wide, high)| wide >= width && high >= height)
            .map_or(Tier::Full, |&(tier, _, _)| tier)
    }
}

/// What tells a source to give up what it was asked: whoever asked keeps a copy, and cancels
/// it from another thread; the call that it was given to then ends with
/// [`MediaError::Cancelled`], soon.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// One that is not cancelled.
    #[must_use]
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Cancel what it was given to.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether it was cancelled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A frame that is asked of a clip.
#[derive(Clone, Copy, Debug)]
pub struct RawRequest<'a> {
    /// Its number, from 0.
    pub frame: i64,
    /// The tier that it is developed at: one of [`RawFacts::sizes`].
    pub tier: Tier,
    /// The pixels that it is developed in: one of [`RawFacts::pixels`].
    pub pixels: RawPixels,
    /// The settings that it is developed with.
    pub settings: &'a RawSettings,
    /// The colours that it is developed to, by the id of one of [`RawFacts::targets`]; those
    /// that the settings say where none.
    pub target: Option<&'a str>,
    /// What cancels it.
    pub cancel: Option<&'a Cancel>,
    /// Whether it is for a render, which takes the best of a source's ways of developing at its
    /// tier where a source has more than one (Menon's demosaic of `ProRes` RAW at the whole size,
    /// where a timeline that plays takes a faster one). A plugin is told nothing of it.
    pub best: bool,
}

/// A frame of a clip, developed.
#[derive(Clone, Debug, PartialEq)]
pub struct RawFrame {
    /// The picture: of the size of its tier, opaque, of full range.
    pub picture: NativePicture,
    /// The tier that it was developed at.
    pub tier: Tier,
    /// Its colours, as the source says them.
    pub color: RawColor,
}

/// Samples of the sound of a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct RawAudio {
    /// The first sample, counted from the start of the clip.
    pub start: i64,
    /// Their rate, a second.
    pub rate: u32,
    /// How many channels they are of.
    pub channels: u16,
    /// The samples, a value of each channel after another, a sample after another: fewer than
    /// were asked for only at the end of the clip.
    pub samples: Vec<f32>,
}

/// The picture that the pixels of a developed frame are: `data` is `height` rows of `width`
/// pixels of 8 bytes, with nothing between them.
///
/// # Errors
/// `data` is not of that length.
pub fn picture_of(
    frame: i64,
    width: u32,
    height: u32,
    pixels: RawPixels,
    data: Vec<u8>,
) -> Result<NativePicture, MediaError> {
    let row = width as usize * 8;
    let rows = height as usize;
    if row.checked_mul(rows) != Some(data.len()) {
        return Err(MediaError::Decode(format!(
            "a frame of {width}x{height} is {} bytes, not {}",
            row.saturating_mul(rows),
            data.len()
        )));
    }
    // A row of a picture starts at a multiple of 64 bytes, as those that libav fills do.
    let stride = row.next_multiple_of(64);
    let luma = if stride == row {
        data
    } else {
        let mut padded = vec![0_u8; stride * rows];
        for (into, from) in padded.chunks_exact_mut(stride).zip(data.chunks_exact(row)) {
            into[..row].copy_from_slice(from);
        }
        padded
    };
    Ok(NativePicture {
        frame,
        width,
        height,
        format: pixels.format(),
        bits: 16,
        range: ColorRange::Full,
        luma,
        luma_stride: stride,
        ..NativePicture::default()
    })
}

/// A clip of camera raw that is open. Its frames may be asked for from several threads at once.
pub trait RawClip: Send + Sync {
    /// What its source said of it as it was opened.
    fn facts(&self) -> &RawFacts;

    /// Develop a frame. This blocks, for no longer than its source lets a frame take.
    ///
    /// # Errors
    /// There is no such frame ([`MediaError::OutOfRange`]); the tier, the pixels or the target
    /// is not one of the clip's ([`MediaError::Unsupported`]); the frame cannot be read or
    /// developed; its source failed ([`MediaError::Plugin`]); or it was cancelled
    /// ([`MediaError::Cancelled`]).
    fn frame(&self, request: &RawRequest<'_>) -> Result<RawFrame, MediaError>;

    /// Read `frames` samples of each channel of its sound from the sample `start`, as floats.
    /// This blocks.
    ///
    /// # Errors
    /// It has no sound that its source reads ([`MediaError::Unsupported`]); the samples are
    /// beyond it; they cannot be read; its source failed; or it was cancelled.
    fn audio(
        &self,
        start: i64,
        frames: u32,
        cancel: Option<&Cancel>,
    ) -> Result<RawAudio, MediaError>;
}

/// What reads the files of some formats of camera raw.
pub trait RawSource: Send + Sync {
    /// What it is known by (`blackmagic-raw`).
    fn id(&self) -> &str;

    /// Its name, as it is shown.
    fn name(&self) -> &str;

    /// The extensions of the files that it reads, in lowercase, without their dots.
    fn extensions(&self) -> Vec<String>;

    /// What a file holds. This blocks.
    ///
    /// # Errors
    /// The file is not there, or is not one that it reads; or the source failed.
    fn probe(&self, path: &Path) -> Result<RawFacts, MediaError>;

    /// Open a file, to develop its frames. This blocks.
    ///
    /// # Errors
    /// As [`RawSource::probe`].
    fn open(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError>;

    /// What a file holds, for its sound alone ([`crate::sounds`]): as [`RawSource::probe`]
    /// says it, which a source may find with less (`CinemaDNG` decodes no frame for it). This
    /// blocks.
    ///
    /// # Errors
    /// As [`RawSource::probe`].
    fn probe_sound(&self, path: &Path) -> Result<RawFacts, MediaError> {
        self.probe(path)
    }

    /// Open a file for its sound alone ([`RawClip::audio`]), whose frames are not asked for: as
    /// [`RawSource::open`], which a source may do with less. This blocks.
    ///
    /// # Errors
    /// As [`RawSource::open`].
    fn open_sound(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        self.open(path)
    }

    /// The settings that the sidecar of a file says, if it has one. This blocks.
    ///
    /// # Errors
    /// The source reads no sidecars ([`MediaError::Unsupported`], as this does); or it cannot
    /// be read; or the source failed.
    fn sidecar(&self, path: &Path) -> Result<Option<RawSettings>, MediaError> {
        let _ = path;
        Err(MediaError::Unsupported(format!(
            "{} reads no sidecars",
            self.name()
        )))
    }

    /// Write settings into the sidecar of a file, beside it, where other programs read them.
    /// This blocks.
    ///
    /// # Errors
    /// The source writes no sidecars ([`MediaError::Unsupported`], as this does); or it cannot
    /// be written; or the source failed.
    fn write_sidecar(&self, path: &Path, settings: &RawSettings) -> Result<(), MediaError> {
        let _ = (path, settings);
        Err(MediaError::Unsupported(format!(
            "{} writes no sidecars",
            self.name()
        )))
    }
}

/// A format of camera raw that the engine knows a plugin to read, so that a file of it is
/// refused by the name of that plugin where the plugin is not there, and never given to libav
/// (which opens the container of some of them, and has no decoder of what is in it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownRaw {
    /// The extension of its files, in lowercase, without its dot.
    pub extension: &'static str,
    /// The name of the format, as it is shown.
    pub format: &'static str,
    /// The id of the plugin that reads it.
    pub plugin: &'static str,
    /// The name of that plugin, as it is shown.
    pub plugin_name: &'static str,
}

/// The formats of camera raw that plugins read.
pub const KNOWN_RAW: [KnownRaw; 1] = [KnownRaw {
    extension: "braw",
    format: "Blackmagic RAW",
    plugin: "blackmagic-raw",
    plugin_name: "Blackmagic RAW",
}];

/// What reads a file.
#[derive(Clone)]
pub enum Route {
    /// libav, or whatever else the engine reads files with: it is no camera raw of a source.
    Libav,
    /// A source of camera raw.
    Raw(Arc<dyn RawSource>),
    /// A plugin that cannot be used: the error says which, and why.
    Needs(KnownRaw, Option<String>),
}

/// The extension of a path, in lowercase, without its dot.
#[must_use]
pub fn extension_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase)
}

#[derive(Default)]
struct Sources {
    /// The sources that can be used, in the order that they are asked in.
    usable: Vec<Arc<dyn RawSource>>,
    /// Plugins that are installed and cannot be used, by their ids, and why.
    unusable: Vec<(String, String)>,
}

/// The sources of camera raw that can be used.
#[derive(Default)]
pub struct Registry {
    sources: RwLock<Sources>,
    /// Whether `ProRes` RAW is switched off: on as the engine starts.
    prores_raw_off: AtomicBool,
}

impl Registry {
    /// A registry of no source.
    #[must_use]
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Put the sources that can be used in place of those that could, in the order that they
    /// are asked in; `unusable` names the plugins that are installed and cannot be used, by
    /// their ids, each with why, so that a file of theirs is refused with that.
    pub fn set(&self, usable: Vec<Arc<dyn RawSource>>, unusable: Vec<(String, String)>) {
        let mut sources = self.sources.write().unwrap_or_else(PoisonError::into_inner);
        *sources = Sources { usable, unusable };
    }

    /// The sources that can be used.
    #[must_use]
    pub fn sources(&self) -> Vec<Arc<dyn RawSource>> {
        self.sources
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .usable
            .clone()
    }

    /// Why the plugin of the id `plugin` cannot be used, where it is installed and cannot; none
    /// of one that can be used, or that is not installed.
    #[must_use]
    pub fn problem_of(&self, plugin: &str) -> Option<String> {
        self.sources
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .unusable
            .iter()
            .find(|(id, _)| id == plugin)
            .map(|(_, why)| why.clone())
    }

    /// What reads the file at a path, by its extension: the first source that claims it; else,
    /// of a DNG, [`crate::cinema_dng`], and of the raw file of a camera,
    /// [`crate::raw_still`]; else, of a format of [`KNOWN_RAW`], the plugin that is not there;
    /// else libav.
    #[must_use]
    pub fn route(&self, path: &Path) -> Route {
        let Some(extension) = extension_of(path) else {
            return Route::Libav;
        };
        let sources = self.sources.read().unwrap_or_else(PoisonError::into_inner);
        let claimed = sources
            .usable
            .iter()
            .find(|source| source.extensions().contains(&extension));
        if let Some(source) = claimed {
            return Route::Raw(Arc::clone(source));
        }
        // What LibRaw reads in the engine: a DNG as a frame of CinemaDNG, and the raw files of
        // cameras as stills.
        if extension == crate::cinema_dng::EXTENSION {
            return Route::Raw(crate::cinema_dng::source());
        }
        if crate::raw_still::EXTENSIONS.contains(&extension.as_str()) {
            return Route::Raw(crate::raw_still::source());
        }
        let Some(known) = KNOWN_RAW
            .into_iter()
            .find(|known| known.extension == extension)
        else {
            return Route::Libav;
        };
        let problem = sources
            .unusable
            .iter()
            .find(|(id, _)| id == known.plugin)
            .map(|(_, why)| why.clone());
        Route::Needs(known, problem)
    }

    /// Switch the reading of `ProRes` RAW on or off: off, its files are refused as files whose
    /// plugin cannot be used are, and its media is told unavailable.
    pub fn set_prores_raw(&self, on: bool) {
        self.prores_raw_off.store(!on, Ordering::Release);
    }

    /// Whether `ProRes` RAW is read (switched on, [`Registry::set_prores_raw`]).
    #[must_use]
    pub fn prores_raw_on(&self) -> bool {
        !self.prores_raw_off.load(Ordering::Acquire)
    }

    /// What reads the file at a path whose picture is of the codec `codec`, as libav names it
    /// (the codec of the facts of its media; none of a file whose picture is not known): what
    /// [`Registry::route`] says by its name; where that is libav and the picture is `ProRes` RAW
    /// ([`crate::prores_raw::CODEC`]), its source, or, where that cannot be used (switched off,
    /// or libav before FFmpeg 9), nothing, with why ([`crate::prores_raw::route`]).
    #[must_use]
    pub fn route_media(&self, path: &Path, codec: Option<&str>) -> Route {
        // Media read by LibRaw says so by its codec: a DNG taken in as a still is no frame of
        // CinemaDNG, whatever its name says.
        match codec {
            Some(crate::raw_still::CODEC) => return Route::Raw(crate::raw_still::source()),
            Some(crate::cinema_dng::CODEC) => return Route::Raw(crate::cinema_dng::source()),
            _ => {}
        }
        match self.route(path) {
            Route::Libav if codec == Some(crate::prores_raw::CODEC) => crate::prores_raw::route(
                self.prores_raw_on(),
                crate::prores_raw::avcodec_major(),
                crate::prores_raw::has_decoder(),
            ),
            route => route,
        }
    }

    /// What reads the file of media: [`Registry::route_media`] of its path and the codec of its
    /// picture.
    #[must_use]
    pub fn route_of(&self, media: &columbina_model::Media) -> Route {
        let codec = media.facts.video.as_ref().map(|video| video.codec.as_str());
        self.route_media(Path::new(&media.path), codec)
    }

    /// Open a file of camera raw, to develop its frames. This blocks.
    ///
    /// # Errors
    /// No source of the registry reads it: it is not camera raw ([`MediaError::Unsupported`]),
    /// or its plugin cannot be used ([`MediaError::NeedsPlugin`]); or as [`RawSource::open`].
    pub fn open(&self, path: &Path) -> Result<Box<dyn RawClip>, MediaError> {
        match self.route(path) {
            Route::Raw(source) => source.open(path),
            Route::Needs(known, problem) => Err(needed(known, problem)),
            Route::Libav => Err(MediaError::Unsupported(
                "it is not camera raw that a source reads".into(),
            )),
        }
    }
}

/// The refusal of a file whose plugin cannot be used.
pub(crate) fn needed(known: KnownRaw, problem: Option<String>) -> MediaError {
    MediaError::NeedsPlugin {
        plugin: known.plugin.to_owned(),
        name: known.plugin_name.to_owned(),
        format: known.format.to_owned(),
        problem,
    }
}

/// The registry of the process: what [`crate::probe()`] and every reader of libav ask of a path
/// before libav is given it. Whoever finds the plugins sets it ([`Registry::set`]); until then
/// it holds no source, and files of [`KNOWN_RAW`] are refused by the names of their plugins.
#[must_use]
pub fn shared() -> &'static Registry {
    static SHARED: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    SHARED.get_or_init(Registry::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source that claims `.fake`, and reads nothing.
    struct Claims;

    impl RawSource for Claims {
        fn id(&self) -> &'static str {
            "claims"
        }

        fn name(&self) -> &'static str {
            "Claims"
        }

        fn extensions(&self) -> Vec<String> {
            vec!["fake".to_owned()]
        }

        fn probe(&self, _: &Path) -> Result<RawFacts, MediaError> {
            Err(MediaError::NoStreams)
        }

        fn open(&self, _: &Path) -> Result<Box<dyn RawClip>, MediaError> {
            Err(MediaError::NoStreams)
        }
    }

    fn route_name(route: &Route) -> String {
        match route {
            Route::Libav => "libav".to_owned(),
            Route::Raw(source) => format!("raw {}", source.id()),
            Route::Needs(known, problem) => format!("needs {} {problem:?}", known.plugin),
        }
    }

    #[test]
    fn a_file_is_read_by_the_source_that_claims_its_extension_whatever_its_case() {
        let registry = Registry::new();
        registry.set(vec![Arc::new(Claims)], Vec::new());
        assert_eq!(
            route_name(&registry.route(Path::new("a.FAKE"))),
            "raw claims"
        );
        assert_eq!(
            route_name(&registry.route(Path::new("a.fake"))),
            "raw claims"
        );
        assert_eq!(route_name(&registry.route(Path::new("a.mp4"))), "libav");
        assert_eq!(route_name(&registry.route(Path::new("fake"))), "libav");
    }

    #[test]
    fn a_known_format_of_camera_raw_that_no_source_claims_needs_its_plugin() {
        let registry = Registry::new();
        assert_eq!(
            route_name(&registry.route(Path::new("A001.braw"))),
            "needs blackmagic-raw None"
        );
        registry.set(
            Vec::new(),
            vec![(
                "blackmagic-raw".to_owned(),
                "its manifest is no JSON".to_owned(),
            )],
        );
        assert_eq!(
            route_name(&registry.route(Path::new("A001.BRAW"))),
            "needs blackmagic-raw Some(\"its manifest is no JSON\")"
        );
        let error = registry.open(Path::new("A001.braw")).err().unwrap();
        assert_eq!(error.reason(), "needs_plugin");
        assert_eq!(
            error.to_string(),
            "it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and \
             that plugin cannot be used: its manifest is no JSON"
        );
    }

    #[test]
    fn a_plugin_that_is_not_installed_is_named_so() {
        let error = needed(KNOWN_RAW[0], None);
        assert_eq!(
            error.to_string(),
            "it is Blackmagic RAW, which the plugin Blackmagic RAW (blackmagic-raw) reads, and \
             that plugin is not installed"
        );
    }

    #[test]
    fn tiers_and_pixels_are_named_as_the_protocol_writes_them() {
        for tier in Tier::ALL {
            assert_eq!(Tier::parse(tier.name()), Some(tier));
        }
        assert_eq!(Tier::parse("sixteenth"), None);
        assert_eq!(
            Tier::ALL.map(Tier::divisor),
            [1, 2, 4, 8],
            "the largest first"
        );
        for pixels in RawPixels::ALL {
            assert_eq!(RawPixels::parse(pixels.name()), Some(pixels));
        }
        assert_eq!(RawPixels::parse("rgb48"), None);
    }

    #[test]
    fn settings_are_read_leniently_and_keyed_by_their_values() {
        let read = RawSettings::of_json(&serde_json::json!({
            "exposure": 0.5, "iso": 800, "recover": true, "gamma": "film",
            "later": {"a": 1}, "none": null,
        }));
        let mut expected = BTreeMap::new();
        expected.insert("exposure".to_owned(), SettingValue::Number(0.5));
        expected.insert("iso".to_owned(), SettingValue::Number(800.0));
        expected.insert("recover".to_owned(), SettingValue::Toggle(true));
        expected.insert("gamma".to_owned(), SettingValue::Choice("film".to_owned()));
        assert_eq!(read, RawSettings(expected));
        assert_eq!(
            read.key(),
            r#"{"exposure":0.5,"gamma":"film","iso":800.0,"recover":true}"#
        );
        let mut other = read.clone();
        other
            .0
            .insert("exposure".to_owned(), SettingValue::Number(0.25));
        assert_ne!(read.key(), other.key());
        // A number that JSON cannot write is not sent.
        other
            .0
            .insert("exposure".to_owned(), SettingValue::Number(f64::NAN));
        assert_eq!(other.to_json().get("exposure"), None);
    }

    fn spec(text: &str) -> SettingSpec {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_setting_takes_the_values_of_its_kind_within_its_range() {
        let exposure = spec(
            r#"{"id": "exposure", "label": "Exposure", "type": "number", "min": -5, "max": 5,
                "default": 0, "later": [1, 2]}"#,
        );
        assert_eq!(exposure.known_kind(), Some(SettingKind::Number));
        assert_eq!(exposure.default, Some(SettingValue::Number(0.0)));
        assert!(exposure.takes(&SettingValue::Number(-5.0)));
        assert!(!exposure.takes(&SettingValue::Number(5.5)));
        assert!(!exposure.takes(&SettingValue::Number(f64::NAN)));
        assert!(!exposure.takes(&SettingValue::Toggle(true)));
        let iso = spec(r#"{"id": "iso", "type": "integer", "min": 100, "max": 25600}"#);
        assert!(iso.takes(&SettingValue::Number(800.0)));
        assert!(!iso.takes(&SettingValue::Number(800.5)));
        let gamma = spec(
            r#"{"id": "gamma", "type": "choice", "default": {"not": "a value"},
                "options": [{"value": "film", "label": "Film"}, {"value": "video"}]}"#,
        );
        assert_eq!(gamma.default, None, "what is no value is none");
        assert!(gamma.takes(&SettingValue::Choice("video".to_owned())));
        assert!(!gamma.takes(&SettingValue::Choice("log".to_owned())));
        let contrast =
            spec(r#"{"id": "contrast", "type": "number", "when": {"gamma": ["film", 3, null]}}"#);
        assert_eq!(
            contrast.when["gamma"],
            WhenValues(vec![
                SettingValue::Choice("film".to_owned()),
                SettingValue::Number(3.0)
            ])
        );
        // A kind of a later version is kept, and takes nothing.
        let curve = spec(r#"{"id": "curve", "type": "curve"}"#);
        assert_eq!(curve.known_kind(), None);
        assert!(!curve.takes(&SettingValue::Number(1.0)));
    }

    #[test]
    fn the_pixels_of_a_frame_become_a_picture_whose_rows_start_at_multiples_of_64() {
        // 8 pixels across: a row is 64 bytes, and the bytes are kept where they are.
        let data: Vec<u8> = (0..=255).cycle().take(8 * 2 * 8).collect();
        let picture = picture_of(7, 8, 2, RawPixels::Rgba16, data.clone()).unwrap();
        assert_eq!(
            (picture.frame, picture.width, picture.height, picture.bits),
            (7, 8, 2, 16)
        );
        assert_eq!(picture.format, PictureFormat::Rgba64);
        assert_eq!(picture.range, ColorRange::Full);
        assert_eq!((picture.luma_stride, &picture.luma), (64, &data));
        // 3 pixels across: each row of 24 bytes is put at the start of 64.
        let data: Vec<u8> = (1..=48).collect();
        let picture = picture_of(0, 3, 2, RawPixels::RgbaF16, data.clone()).unwrap();
        assert_eq!(picture.format, PictureFormat::RgbaF16);
        assert_eq!((picture.luma_stride, picture.luma.len()), (64, 128));
        assert_eq!(picture.luma[..24], data[..24]);
        assert_eq!(picture.luma[64..88], data[24..]);
        assert_eq!(picture.rgba(2, 1), [0x2a29, 0x2c2b, 0x2e2d, 0x302f]);
        // Bytes that are not those of the size are refused.
        let error = picture_of(0, 3, 2, RawPixels::Rgba16, vec![0; 47]).unwrap_err();
        assert_eq!(error.reason(), "decode");
    }

    #[test]
    fn the_tier_of_a_monitor_is_the_smallest_that_covers_it() {
        let facts = RawFacts {
            facts: Facts {
                duration: columbina_model::Time {
                    ticks: 24,
                    scale: 24,
                },
                video: None,
                audio: None,
                timecode: None,
                reel: None,
                time_reference: None,
            },
            source: "claims".to_owned(),
            format: "fake".to_owned(),
            frames: 24,
            sizes: vec![
                (Tier::Full, 6144, 3456),
                (Tier::Half, 3072, 1728),
                (Tier::Quarter, 1536, 864),
            ],
            pixels: vec![RawPixels::Rgba16],
            sound: None,
            metadata: BTreeMap::new(),
            settings: Vec::new(),
            camera: RawSettings::default(),
            sidecar: None,
            targets: Vec::new(),
        };
        assert_eq!(facts.size(Tier::Half), Some((3072, 1728)));
        assert_eq!(facts.size(Tier::Eighth), None);
        assert_eq!(facts.tier_for(1280, 720), Tier::Quarter);
        assert_eq!(facts.tier_for(1920, 1080), Tier::Half);
        assert_eq!(facts.tier_for(3840, 2160), Tier::Full);
        assert_eq!(facts.tier_for(8192, 4320), Tier::Full);
    }
}
