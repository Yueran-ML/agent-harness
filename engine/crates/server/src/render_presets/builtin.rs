//! The presets that come with the studio (plan of phase 5, §2 item 5, Q3): one table, written
//! here and nowhere else. The clients are tested against it by a file that a test of this
//! module keeps (`tests/data/render-presets.json`); they have no copy of it.
//!
//! # Where the numbers are from
//!
//! - **`YouTube`**: "Recommended upload encoding settings" (support.google.com/youtube/answer/1722171):
//!   MP4, H.264 High, a key frame every half second, a varying rate of bits of 5, 8, 16 and
//!   35 to 45 Mb/s at 720p, 1080p, 1440p and 2160p up to 30 frames a second, and 7.5, 12, 24
//!   and 53 to 68 Mb/s above; AAC at 48 kHz. `YouTube` asks for 384 kb/s of stereo sound; the
//!   engine writes AAC at 320 kb/s at the most. Its two B-frames are left to the encoder, so that
//!   an encoder that has none does not fail the export. `YouTube` takes AV1 too, and publishes
//!   no rates of its own for it: the AV1 presets have those of H.264.
//! - **`TikTok`**: the Content Posting API's media transfer guide (developers.tiktok.com): MP4 and
//!   H.264 recommended, 23 to 60 frames a second, each side from 360 to 4096 pixels, 4 GB at the
//!   most; it lists no AV1, and publishes no rate of bits. Douyin publishes no specification.
//! - **Bilibili** publishes no specification of what it takes, and encodes every upload again.
//!
//! Where a platform publishes no figure, the preset has the engine's recommendation and says so
//! in its note; `official` is false.

use serde_json::{json, Map, Value};

use super::{Bitrate, Preset};

/// What the id of a preset of the studio starts with.
pub const PREFIX: &str = "builtin:";

/// A preset of the studio.
#[derive(Clone, Debug, PartialEq)]
pub struct Builtin {
    /// What follows [`PREFIX`] in its id.
    pub key: String,
    /// `bilibili`, `douyin`, `youtube`, `master` or `audio`.
    pub group: &'static str,
    /// Whether its numbers are those that its platform publishes.
    pub official: bool,
    pub preset: Preset,
}

impl Builtin {
    /// Its id: `builtin:<key>`.
    #[must_use]
    pub fn id(&self) -> String {
        format!("{PREFIX}{}", self.key)
    }
}

const YOUTUBE: &str = "YouTube's recommended upload settings: a key frame every half second, \
                       its rate of bits for this size (the higher one above 30 frames a second), \
                       AAC at 48 kHz (320 kb/s, the most that the engine writes; YouTube asks for \
                       384). B-frames are left to the encoder.";
const YOUTUBE_AV1: &str = "YouTube takes AV1 and publishes no rate of bits for it: this has the \
                           rates that it recommends for H.264 at this size.";
const BILIBILI: &str = "Bilibili publishes no upload specification and encodes every upload \
                        again: these are the engine's recommendation, the rates that YouTube asks \
                        for at this size.";
const DOUYIN: &str = "TikTok publishes the container, the codec (MP4 and H.264 recommended), the \
                      frame rates (23 to 60) and the sizes that it takes, but no rate of bits, and \
                      Douyin publishes no specification: the rate is the engine's recommendation. \
                      A landscape timeline is cut to its middle.";

/// The members of an object written with `json!`.
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(members) => members,
        _ => Map::new(),
    }
}

/// A rate of `average` and `max` megabits a second, in tenths of one.
const fn megabits(average: u64, max: u64) -> Bitrate {
    Bitrate {
        average: average * 100_000,
        max: Some(max * 100_000),
    }
}

/// What a preset of a platform is made of.
struct Platform {
    key: String,
    name: String,
    group: &'static str,
    official: bool,
    note: &'static str,
    codec: &'static str,
    /// The size of the picture, and how the timeline is made that size.
    size: (u32, u32, &'static str),
    /// The rate of bits up to 30 frames a second and above, each a mean and a most, in tenths
    /// of a megabit a second.
    rates: [(u64, u64); 2],
    /// Bits a second of its AAC.
    sound: u32,
    quick_export: bool,
}

impl Platform {
    fn preset(&self) -> Builtin {
        let [low, high] = self.rates;
        let low = megabits(low.0, low.1);
        let mut settings = object(json!({
            "codec": self.codec,
            "quality": "high",
            "size": {"width": self.size.0, "height": self.size.1, "scaling": self.size.2},
            "bitrate": {"average": low.average, "max": low.max},
            "audio": {"codec": "aac", "bitrate": self.sound, "rate": 48000},
        }));
        if self.codec == "h264" {
            settings.insert("profile".to_owned(), json!("high"));
        }
        Builtin {
            key: self.key.clone(),
            group: self.group,
            official: self.official,
            preset: Preset {
                name: self.name.clone(),
                note: self.note.to_owned(),
                extension: "mp4".to_owned(),
                settings,
                high_rate_bitrate: Some(megabits(high.0, high.1)),
                // A key frame every half second, of H.264 and HEVC, whose interval the engine
                // takes.
                keyframe_seconds: (self.codec != "av1").then_some(0.5),
                quick_export: self.quick_export,
            },
        }
    }
}

/// A master: the picture of the timeline as it is, at a constant quality.
fn master(key: &str, name: &str, note: &str, extension: &str, settings: Value) -> Builtin {
    Builtin {
        key: key.to_owned(),
        group: if key == "audio_only" {
            "audio"
        } else {
            "master"
        },
        official: true,
        preset: Preset {
            name: name.to_owned(),
            note: note.to_owned(),
            extension: extension.to_owned(),
            settings: object(settings),
            high_rate_bitrate: None,
            keyframe_seconds: None,
            quick_export: true,
        },
    }
}

/// A size of `YouTube`: what follows `youtube_` in the key, the name, the size, and the rates
/// up to 30 frames a second and above.
type YouTubeSize = (&'static str, &'static str, (u32, u32), [(u64, u64); 2]);

/// The four sizes of `YouTube`: what follows `youtube_` in the key, the name, the size, and the
/// rates up to 30 frames a second and above.
const YOUTUBE_SIZES: [YouTubeSize; 4] = [
    ("720p", "720p", (1280, 720), [(50, 75), (75, 112)]),
    ("1080p", "1080p", (1920, 1080), [(80, 120), (120, 180)]),
    ("1440p", "1440p", (2560, 1440), [(160, 240), (240, 360)]),
    ("4k", "4K", (3840, 2160), [(400, 450), (600, 680)]),
];

/// The presets of the studio, in the order they are listed.
#[must_use]
#[allow(clippy::too_many_lines, reason = "one preset after another")]
pub fn all() -> Vec<Builtin> {
    let mut presets = vec![
        Platform {
            key: "bilibili_1080p".to_owned(),
            name: "Bilibili 1080p".to_owned(),
            group: "bilibili",
            official: false,
            note: BILIBILI,
            codec: "h264",
            size: (1920, 1080, "fit"),
            rates: [(80, 120), (120, 180)],
            sound: 320_000,
            quick_export: true,
        }
        .preset(),
        Platform {
            key: "bilibili_4k".to_owned(),
            name: "Bilibili 4K".to_owned(),
            group: "bilibili",
            official: false,
            note: BILIBILI,
            codec: "hevc",
            size: (3840, 2160, "fit"),
            rates: [(400, 450), (600, 680)],
            sound: 320_000,
            quick_export: false,
        }
        .preset(),
        Platform {
            key: "douyin_vertical".to_owned(),
            name: "Douyin / TikTok Vertical".to_owned(),
            group: "douyin",
            official: false,
            note: DOUYIN,
            codec: "h264",
            size: (1080, 1920, "fill"),
            rates: [(80, 120), (120, 180)],
            sound: 256_000,
            quick_export: true,
        }
        .preset(),
    ];
    // Each size of YouTube as H.264, then each as AV1.
    for (codec, note) in [("h264", YOUTUBE), ("av1", YOUTUBE_AV1)] {
        for (key, name, (width, height), rates) in YOUTUBE_SIZES {
            let av1 = codec == "av1";
            presets.push(
                Platform {
                    key: format!("youtube_{key}{}", if av1 { "_av1" } else { "" }),
                    name: format!("YouTube {name}{}", if av1 { " AV1" } else { "" }),
                    group: "youtube",
                    official: !av1,
                    note,
                    codec,
                    size: (width, height, "fit"),
                    rates,
                    sound: 320_000,
                    quick_export: key == "1080p" && !av1,
                }
                .preset(),
            );
        }
    }
    presets.extend([
        master(
            "prores_master",
            "ProRes Master",
            "ProRes 422 HQ in QuickTime, written by FFmpeg's encoder, at the size and the frame \
             rate of the timeline, with PCM of 24 bits.",
            "mov",
            json!({
                "codec": "prores", "quality": "high", "profile": "hq",
                "audio": {"codec": "pcm_s24le"},
            }),
        ),
        master(
            "h264_master",
            "H.264 Master",
            "H.264 High in QuickTime at the highest constant quality, at the size and the frame \
             rate of the timeline, with AAC at 320 kb/s.",
            "mov",
            json!({
                "codec": "h264", "quality": "high", "profile": "high",
                "audio": {"codec": "aac", "bitrate": 320_000},
            }),
        ),
        master(
            "h265_master",
            "H.265 Master",
            "H.265 in QuickTime at the highest constant quality (Main, or Main 10 where the \
             project has more than 8 bits), at the size and the frame rate of the timeline, with \
             AAC at 320 kb/s.",
            "mov",
            json!({
                "codec": "hevc", "quality": "high",
                "audio": {"codec": "aac", "bitrate": 320_000},
            }),
        ),
        master(
            "audio_only",
            "Audio Only",
            "The sound alone, of the bus that is monitored, as a WAV of 24 bits at the rate of \
             the timeline.",
            "wav",
            json!({"video": null, "audio": {"codec": "pcm_s24le"}}),
        ),
    ]);
    presets
}

/// The preset of the studio whose id is `id`.
#[must_use]
pub fn find(id: &str) -> Option<Builtin> {
    let key = id.strip_prefix(PREFIX)?;
    all().into_iter().find(|preset| preset.key == key)
}
